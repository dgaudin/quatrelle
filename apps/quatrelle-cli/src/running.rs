// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! `quatrelle-cli run [--online ACCOUNT] ID [JSON] [ID [JSON]]…`: engine commands run against
//! the cache, one after the other in one session, each followed by what it queued: changes to
//! mail kept for the next `sync`, calendars subscribed to by their links read, and the network
//! jobs run on their accounts (started once for the whole run).

use std::io::{IsTerminal, Write};
use std::sync::Arc;
use std::time::{Duration, Instant};

use quatrelle_engine::Session;
use quatrelle_engine::model::job::Secret;
use quatrelle_engine::model::{Checked, Event, Job, SyncStatus};
use quatrelle_engine::store::Store;
use quatrelle_net::worker::{MemoryCredentials, Pool, pop_change_here};
use serde_json::{Value, json};

use crate::output::progress;
use crate::{Args, print};

/// The most commands one `run` takes.
const MOST_COMMANDS: usize = 64;

/// `run [--online ACCOUNT] ID [JSON] [ID [JSON]]…`: each command in turn, in one session, each
/// one's network work followed to its answer before the next (what the next needs may be in that
/// answer: a folder's permissions read before they're changed). `--online` starts the account
/// first and waits until it's online, its calendars and contacts read (and an Exchange
/// mailbox's work time): what the server keeps (permissions, sharing) can be asked for then.
pub(crate) fn run_command(s: &mut Session, store: &Store, args: &Args) -> Result<(), String> {
    let commands = commands_of(args)?;
    let within = args.timeout(180);
    // Session::open queued a start for each account with a server (and Teams'): not this
    // command's work. What the commands queue themselves is all that runs.
    let _ = s.take_jobs();
    let mut net = Accounts::new(store);
    let mut undone = Vec::new();
    let ran = run_all(s, store, &mut net, args.opt("--online"), &commands, within, &mut undone);
    // Every account's threads end before the CLI does, whatever came of the commands.
    net.finish();
    ran?;
    if undone.is_empty() {
        return Ok(());
    }
    for (account, what, why) in &undone {
        errln!("not done: {what} for {account}: {why}");
    }
    Err(format!("{} job(s) not done (see above)", undone.len()))
}

/// The commands `run` was given, in order: each id with the JSON after it (`{}` without one).
fn commands_of(args: &Args) -> Result<Vec<(String, Value)>, String> {
    let mut out: Vec<(String, Option<Value>)> = Vec::new();
    let mut n = 1;
    while let Some(a) = args.positional(n) {
        n += 1;
        let looks_json = a.trim_start().starts_with(['{', '[']);
        match out.last_mut() {
            Some((_, params @ None)) if looks_json => *params = Some(serde_json::from_str(&a).map_err(|e| format!("params: {e}"))?),
            Some((_, params @ None)) if serde_json::from_str::<Value>(&a).is_ok() => *params = serde_json::from_str(&a).ok(),
            _ if looks_json => return Err(format!("params without a command before them: {a}")),
            _ => out.push((a, None)),
        }
        if out.len() > MOST_COMMANDS {
            return Err(format!("at most {MOST_COMMANDS} commands in one run"));
        }
    }
    if out.is_empty() {
        return Err("run [--online ACCOUNT] ID [JSON] [ID [JSON]]…".into());
    }
    Ok(out.into_iter().map(|(id, p)| (id, p.unwrap_or_else(|| json!({})))).collect())
}

/// Each command run, and its work done, in turn; the first refused stops the others (they may
/// need what it would have done).
fn run_all(
    s: &mut Session,
    store: &Store,
    net: &mut Accounts,
    online: Option<String>,
    commands: &[(String, Value)],
    within: Duration,
    undone: &mut Vec<(String, &'static str, String)>,
) -> Result<(), String> {
    let hint = online.is_none();
    if let Some(a) = online {
        net.online(s, store, &a, within)?;
    }
    for (id, params) in commands {
        let ran = s.run(id, params).map_err(|e| {
            let e = if commands.len() > 1 { format!("{id}: {e}") } else { e.to_string() };
            // What the server keeps needs the account online first: said how.
            if hint && e.contains("connect first") { format!("{e} (`run --online ACCOUNT {id} …` starts it first)") } else { e }
        })?;
        // Messages saved as `.msg` files: said once they're there (`applied`).
        if s.msgs.asked.take().is_none() {
            print(&ran);
        }
        undone.extend(after_command(s, store, net, within)?);
    }
    Ok(())
}

/// What a command queued, done: calendars subscribed to read, changes to mail kept for `sync`,
/// what's the app's said, and the network work run on its accounts. What wasn't done, and why.
fn after_command(s: &mut Session, store: &Store, net: &mut Accounts, within: Duration) -> Result<Vec<(String, &'static str, String)>, String> {
    // Calendars subscribed to by their links (issue #7) are read now, needing no account's
    // sign-in: what came of each is said.
    let (calendars, jobs): (Vec<Job>, Vec<Job>) = s.take_jobs().into_iter().partition(|j| matches!(j, Job::FetchCalendar { .. }));
    if !calendars.is_empty() {
        let mut pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
        let mut waiting: Vec<String> =
            calendars.iter().filter_map(|j| if let Job::FetchCalendar { calendar, .. } = j { Some(calendar.clone()) } else { None }).collect();
        for j in calendars {
            pool.submit(j);
        }
        let end = Instant::now() + Duration::from_secs(120);
        while !waiting.is_empty() && Instant::now() < end {
            let Some(e) = pool.wait(Duration::from_millis(250)) else { continue };
            if let Event::CalendarFetched { account, calendar, error, unchanged, .. } = &e {
                waiting.retain(|c| c != calendar);
                let (account, calendar) = (account.clone(), calendar.clone());
                let (error, unchanged) = (error.clone(), *unchanged);
                s.apply(e);
                let events = s.pim.get(&account).map_or(0, |p| p.events.iter().filter(|x| x.calendar == calendar).count());
                let name =
                    s.pim.get(&account).and_then(|p| p.calendars.iter().find(|c| c.id == calendar)).map(|c| c.name.clone()).unwrap_or_default();
                match error {
                    Some(e) => errln!("{name}: couldn't be read: {e}"),
                    None if unchanged => errln!("{name}: unchanged, {events} event(s)"),
                    None => errln!("{name}: read, {events} event(s)"),
                }
            }
        }
        if !waiting.is_empty() {
            errln!("{} calendar(s) didn't answer in time", waiting.len());
        }
    }
    let (queued, other) = keep_changes(store, jobs).map_err(|e| format!("a change to mail couldn't be kept: {e}"))?;
    if queued > 0 {
        errln!("{queued} change(s) queued for the server: `sync` sends them");
    }
    let mut app: Vec<&'static str> = Vec::new();
    let mut work: Vec<(Job, Work)> = Vec::new();
    for j in other {
        // Whom an invitation opened came for: a question beside the command, asked of an account
        // online already (`--online`), never one to start an account and ask its password for.
        if let Job::ReceivedFor { account, ask, messages, .. } = &j
            && !net.started.contains(account)
        {
            let told = messages.iter().map(|(key, _)| (key.clone(), Err("the account is offline".to_string()))).collect();
            s.apply(Event::ReceivedFor { account: account.clone(), ask: *ask, told });
            continue;
        }
        match work_of(&j) {
            Work::App(what) => {
                if !app.contains(&what) {
                    app.push(what);
                }
            }
            Work::Nothing => {}
            w => work.push((j, w)),
        }
    }
    if !app.is_empty() {
        errln!("left to the app, where they run: {}", app.join(", "));
    }
    if work.is_empty() {
        return Ok(Vec::new());
    }
    Ok(net.run(s, store, work, within))
}

/// What `run` does with a job a command queued.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Work {
    /// Run on the account's own connection, which is started for it: what it is.
    Account(&'static str),
    /// A start of the account asked for by the command (its settings changed, a password given).
    Start,
    /// Run by the pool itself, no account started (an update check, a language model's answer, a
    /// draft kept on this computer): what it is.
    Pool(&'static str),
    /// Left to the app, where it runs: an import or an export, a folder copied a step at a time
    /// (its plan lives in the app's memory), a sign-in in the browser, a secret or a key for the
    /// system's keychain (the CLI's is in memory, and would lose it as it ends).
    App(&'static str),
    /// Nothing to do in a run that ends now (an option of the pool, an account's worker stopped).
    Nothing,
}

/// What `run` does with `j`. Every kind of job is named: a new one has to be decided here.
fn work_of(j: &Job) -> Work {
    use Work::{Account, App, Nothing, Pool};
    match j {
        Job::Start { .. } => Work::Start,
        Job::SyncAll { .. } => Account("the sync"),
        Job::SyncFolder { .. } | Job::MoreMail { .. } => Account("a folder's sync"),
        Job::Older { .. } => Account("older mail"),
        Job::SyncDav { .. } | Job::SyncCalendars { .. } => Account("the calendars' and contacts' sync"),
        Job::Send { .. } => Account("sending a message"),
        Job::ForwardEvent { .. } => Account("forwarding a meeting"),
        Job::SearchServer { .. } | Job::Search { .. } => Account("a search on the server"),
        Job::FetchBody { .. } | Job::FetchTextFirst { .. } | Job::ReadOnline { .. } => Account("a message's download"),
        Job::ReadArchiveTag { .. } => Account("a message's archive tag"),
        Job::GetVacation { .. } | Job::SetVacation { .. } => Account("the automatic replies"),
        Job::SetServerRules { .. }
        | Job::GetServerRules { .. }
        | Job::AuditRules { .. }
        | Job::SetServerRuleEnabled { .. }
        | Job::SetServerRule { .. }
        | Job::DeleteServerRule { .. } => Account("the server's rules"),
        Job::AuditSignals { .. } => Account("the mailbox watch's other signals"),
        Job::FolderPermissions { .. } => Account("a folder's permissions"),
        Job::Delegates { .. } => Account("the mailbox's delegates"),
        Job::ReceivedFor { .. } => Account("whom a meeting's message came for"),
        Job::AnswerFor { .. } => Account("an answer in someone else's name"),
        Job::FindSharees { .. } => Account("the people to share with"),
        Job::ShareInvitations { .. } => Account("the calendars shared with it"),
        Job::Subscriptions { .. } => Account("the folders' subscriptions"),
        Job::GetAvailability { .. } => Account("availability"),
        Job::GetRooms { .. } => Account("the rooms"),
        Job::GetMailTips { .. } => Account("mail tips"),
        Job::WorkTime { .. } => Account("the mailbox's work time"),
        Job::ServerFolderSizes { .. } => Account("the server's folder sizes"),
        Job::ListRecoverable { .. } | Job::RestoreRecoverable { .. } => Account("recovering deleted items"),
        Job::FindCertificates { .. } => Account("certificates from the directory"),
        Job::SearchDirectory { .. } | Job::ExpandList { .. } | Job::Directory { .. } => Account("the directory"),
        Job::Archive { .. } | Job::PutBack { .. } => Account("archiving"),
        Job::FileMessages { .. } => Account("messages filed from files"),
        Job::Vote { .. } => Account("a vote"),
        Job::FetchPhoto { .. } => Account("a picture"),
        Job::FetchEventFile { .. } => Account("an appointment's file"),
        Job::FetchUrl { .. } => Pool("a picture"),
        Job::Discover { .. } => Pool("finding an address's servers"),
        Job::CheckAccount { .. } => Pool("checking an account's settings"),
        Job::FindSignInPage { .. } => Pool("finding an address's sign-in page"),
        Job::CheckUpdates => Pool("the update check"),
        Job::AskLlm { .. } | Job::ListLlmModels { .. } => Pool("the language model"),
        Job::CheckRevocation { .. } => Pool("a certificate's revocation"),
        Job::LocalFolderSizes { .. } => Pool("this computer's folder sizes"),
        Job::SaveMsg { .. } => Pool("saving as Outlook message files"),
        // Kept on this computer, saved to Drafts at the next sync (never lost with the run).
        Job::KeepDraft { .. } | Job::SaveDraft { .. } => Pool("a draft kept on this computer"),
        Job::ImportPst { .. } | Job::StopImport { .. } | Job::ResumeImport { .. } | Job::ReadMessageFile { .. } => App("imports"),
        Job::ExportPst { .. } | Job::CompactDataFile { .. } => App("data files"),
        Job::CopyFolder { .. } => App("copying a folder"),
        // Its carnet is on disk: the app goes on from there.
        Job::Transfer { .. } => App("mail going to another account"),
        Job::FlushOutbox { .. } => App("the Outbox (`sync` sends it too)"),
        Job::ReplaceOutlookRules { .. } => App("the server's rules"),
        Job::SignIn { .. } | Job::WebexSignIn { .. } | Job::WebexSignOut | Job::Teams { .. } | Job::Talk { .. } | Job::WebexChat { .. } => {
            App("signing in")
        }
        Job::ForgetSignIn { .. } => App("forgetting the kept sign-in"),
        Job::WebexCreate { .. } | Job::WebexUpdate { .. } | Job::WebexDelete { .. } => App("Webex meetings"),
        // Left to the app, as Webex's: a sign-in in the browser, an app password for the keychain
        // (the CLI's is in memory), meetings for a window; the CLI ignores their answers.
        Job::NextcloudCheck { .. }
        | Job::NextcloudSignIn { .. }
        | Job::NextcloudCancelSignIn { .. }
        | Job::NextcloudSignInPassword { .. }
        | Job::NextcloudSignOut { .. }
        | Job::TalkCreate { .. }
        | Job::TalkUpdate { .. }
        | Job::TalkDelete { .. }
        | Job::Cloud { .. } => App("Nextcloud and Talk"),
        Job::SmtpPassword { .. } | Job::SetLlmKey { .. } | Job::SetWebexSecret { .. } => App("secrets for the keychain"),
        Job::ImportIdentity { .. }
        | Job::ForgetIdentity { .. }
        | Job::ForgetOlderIdentity { .. }
        | Job::UseOlderIdentity { .. }
        | Job::UseHeldKey { .. }
        | Job::FindHeldKeys { .. }
        | Job::Protect { .. }
        | Job::Decrypt { .. }
        | Job::SealDraft { .. }
        | Job::Pgp { .. } => App("keys and certificates"),
        Job::Apply { .. } | Job::FetchCalendar { .. } => Nothing,
        // The CLI's keychain is in memory and its sign-ins are left to the app: no token of an
        // OpenID Connect issuer to give back.
        Job::Remove { .. }
        | Job::RevokeSignIn { .. }
        | Job::HandOverOutbox { .. }
        | Job::WorkOffline { .. }
        | Job::SetSync { .. }
        | Job::StopSearch
        | Job::FindKdcs { .. }
        | Job::StopFindingSignInPage
        | Job::StopCheck { .. } => Nothing,
    }
}

/// Whether `e` answers `j`, and how: `Ok`, or what went wrong. `None`: it's about something else.
fn answer(j: &Job, e: &Event) -> Option<Result<(), String>> {
    let said = |error: &Option<String>| error.clone().map_or(Ok(()), Err);
    match (j, e) {
        (Job::SyncAll { account } | Job::SyncFolder { account, .. } | Job::MoreMail { account, .. }, Event::Status { account: a, status })
            if a == account && matches!(status, SyncStatus::Online { .. }) =>
        {
            Some(Ok(()))
        }
        (Job::SyncFolder { account, folder } | Job::MoreMail { account, folder, .. }, Event::FolderSynced { account: a, folder: f, .. })
            if a == account && f == folder =>
        {
            Some(Ok(()))
        }
        (Job::Older { account, folder, .. }, Event::Older { account: a, folder: f, error, .. }) if a == account && f == folder => Some(said(error)),
        (Job::SyncDav { account } | Job::SyncCalendars { account, .. }, Event::DavSynced { account: a, sync }) if a == account => {
            Some(if sync.errors.is_empty() { Ok(()) } else { Err(sync.errors.join("; ")) })
        }
        (Job::Send { id, .. } | Job::ForwardEvent { id, .. }, Event::Sent { id: i, .. }) if i == id => Some(Ok(())),
        (Job::Send { id, .. } | Job::ForwardEvent { id, .. }, Event::SendFailed { id: i, error, .. }) if i == id => Some(Err(error.clone())),
        (Job::Send { id, .. }, Event::Queued { id: i, error, .. }) if i == id => Some(Err(format!("kept in the Outbox: {error}"))),
        (Job::SearchServer { account, .. }, Event::ServerSearched { account: a, error, done: true, .. }) if a == account => Some(said(error)),
        (Job::Search { account, query, .. }, Event::Found { account: a, query: q, error, .. }) if a == account && q == query => Some(said(error)),
        (Job::FetchBody { key } | Job::FetchTextFirst { key } | Job::ReadOnline { key }, Event::Body { key: k, .. }) if k == key => Some(Ok(())),
        (Job::FetchBody { key } | Job::FetchTextFirst { key } | Job::ReadOnline { key }, Event::BodyFailed { key: k, error }) if k == key => {
            Some(Err(error.clone()))
        }
        (Job::ReadArchiveTag { key }, Event::ArchiveTagRead { key: k, .. }) if k == key => Some(Ok(())),
        (Job::GetVacation { account } | Job::SetVacation { account, .. }, Event::Vacation { account: a, error, .. }) if a == account => {
            Some(said(error))
        }
        // A read is answered by any list of the account's rules. A change, by the answer that
        // gives its number back, never by a read nor by the answer to another change (one the
        // session sent again on connecting, whose success ended the wait though the command's own
        // was refused after it).
        (Job::GetServerRules { account, .. } | Job::AuditRules { account, .. }, Event::ServerRules { account: a, error, .. }) if a == account => {
            Some(said(error))
        }
        (
            Job::SetServerRules { account, .. }
            | Job::SetServerRuleEnabled { account, .. }
            | Job::SetServerRule { account, .. }
            | Job::DeleteServerRule { account, .. },
            Event::ServerRules { account: a, error, change: Some(n), .. },
        ) if a == account && j.rule_change() == Some(*n) => Some(said(error)),
        // Each signal carries its own error: the read itself is answered.
        (Job::AuditSignals { account, .. }, Event::SignalsFetched { account: a, .. }) if a == account => Some(Ok(())),
        (Job::FolderPermissions { account, ask, .. }, Event::FolderPermissions { account: a, ask: k, error, .. }) if a == account && k == ask => {
            Some(said(error))
        }
        (Job::Delegates { account, ask, .. }, Event::Delegates { account: a, ask: k, answer }) if a == account && k == ask => {
            // Someone refused is said as a failure, the others done all the same.
            let refused = answer.refused.iter().map(|r| match &r.who {
                Some(who) => format!("{}: {}", if who.address.is_empty() { &who.name } else { &who.address }, r.why),
                None => r.why.clone(),
            });
            let refused = refused.collect::<Vec<_>>().join("; ");
            Some(said(&answer.error.clone().or((!refused.is_empty()).then_some(refused))))
        }
        // A message that couldn't be asked about says so when it's answered: the command was done.
        (Job::ReceivedFor { account, ask, .. }, Event::ReceivedFor { account: a, ask: k, .. }) if a == account && k == ask => Some(Ok(())),
        (Job::AnswerFor { account, ask, .. }, Event::AnsweredFor { account: a, ask: k, outcome, .. }) if a == account && k == ask => {
            Some(outcome.failure().map_or(Ok(()), Err))
        }
        (Job::FindSharees { account, ask, .. }, Event::Sharees { account: a, ask: k, error, .. }) if a == account && k == ask => Some(said(error)),
        (Job::ShareInvitations { account, ask, .. }, Event::ShareInvitations { account: a, ask: k, error, .. }) if a == account && k == ask => {
            Some(said(error))
        }
        (Job::Subscriptions { account, ask, .. }, Event::Subscriptions { account: a, ask: k, error, .. }) if a == account && k == ask => {
            Some(said(error))
        }
        (Job::GetAvailability { account, from, to, .. }, Event::Availability { account: a, from: f, to: t, error, .. })
            if a == account && f == from && t == to =>
        {
            Some(said(error))
        }
        (Job::GetRooms { account }, Event::Rooms { account: a, error, .. }) if a == account => Some(said(error)),
        (Job::GetMailTips { account, ask, .. }, Event::MailTips { account: a, ask: k, error, .. }) if a == account && k == ask => Some(said(error)),
        (Job::WorkTime { account, request, .. }, Event::WorkTime { account: a, request: r, error, .. }) if a == account && r == request => {
            Some(said(error))
        }
        (Job::ServerFolderSizes { account }, Event::FolderSizes { account: a, server: true, error, .. }) if a == account => Some(said(error)),
        (Job::LocalFolderSizes { account }, Event::FolderSizes { account: a, server: false, error, .. }) if a == account => Some(said(error)),
        (Job::ListRecoverable { account, ask, .. }, Event::Recoverable { account: a, ask: k, error, .. }) if a == account && k == ask => {
            Some(said(error))
        }
        (Job::RestoreRecoverable { account, ask, .. }, Event::RecoverableDone { account: a, ask: k, error, .. }) if a == account && k == ask => {
            Some(said(error))
        }
        (Job::FindCertificates { account, .. }, Event::DirectoryCertificates { account: a, error, .. }) if a == account => Some(said(error)),
        (Job::SearchDirectory { account, query }, Event::DirectoryPeople { account: a, query: q, error, .. }) if a == account && q == query => {
            Some(said(error))
        }
        (Job::Directory { account, ask }, Event::Directory { account: a, ask: q, answer }) if a == account && q == ask => {
            Some(answer.as_ref().map(|_| ()).map_err(|no| format!("{no:?}")))
        }
        (Job::ExpandList { account, address, .. }, Event::ListExpanded { account: a, address: x, error, .. }) if a == account && x == address => {
            Some(said(error))
        }
        (Job::Archive { account, .. }, Event::Archived { account: a, kept, .. })
        | (Job::PutBack { account, .. }, Event::PutBack { account: a, kept, .. })
            if a == account =>
        {
            Some(if kept.is_empty() { Ok(()) } else { Err(format!("{} message(s) stayed where they were", kept.len())) })
        }
        (Job::FileMessages { account, folder, .. }, Event::MessagesFiled { account: a, folder: f, failed, .. }) if a == account && f == folder => {
            Some(if failed.is_empty() { Ok(()) } else { Err(format!("{} file(s) weren't filed", failed.len())) })
        }
        (Job::Vote { key, .. }, Event::Voted { key: k, error, .. }) if k == key => Some(said(error)),
        (Job::FetchPhoto { email, contact, .. }, Event::Photo { email: m, contact: c, error, .. }) if m == email && c == contact => Some(said(error)),
        (Job::FetchEventFile { ask, .. }, Event::EventFile { ask: k, error, .. }) if k == ask => Some(said(error)),
        (Job::FetchUrl { url }, Event::Fetched { url: u, error, .. }) if u == url => Some(said(error)),
        (Job::Discover { email }, Event::Discovered { email: m, .. }) if m == email => Some(Ok(())),
        (Job::CheckAccount { check, .. }, Event::AccountChecked { check: c, incoming, outgoing }) if c == check => {
            let failed: Vec<String> = [incoming, outgoing]
                .into_iter()
                .filter_map(|c| if let Checked::Failed { error, .. } = c { Some(error.clone()) } else { None })
                .collect();
            Some(if failed.is_empty() { Ok(()) } else { Err(failed.join("; ")) })
        }
        (Job::FindSignInPage { find, .. }, Event::SignInPageFound { find: f, .. }) if f == find => Some(Ok(())),
        (Job::CheckUpdates, Event::Releases { error, .. }) => Some(said(error)),
        (Job::AskLlm { id, .. }, Event::LlmAnswered { id: i, error, .. }) if i == id => Some(said(error)),
        (Job::ListLlmModels { url }, Event::LlmModels { url: u, error, .. }) if u == url => Some(said(error)),
        (Job::CheckRevocation { .. }, Event::Revocation { .. }) => Some(Ok(())),
        (Job::SaveMsg { ask, .. }, Event::MsgSaved { ask: a, failed, .. }) if a == ask => {
            Some(if failed.is_empty() { Ok(()) } else { Err(failed.join("; ")) })
        }
        (Job::SaveDraft { account, .. }, Event::Notice { account: a, .. }) if a == account => Some(Ok(())),
        (Job::SaveDraft { account, .. }, Event::DraftReturned { account: a, error, .. }) if a == account => Some(Err(error.clone())),
        _ => None,
    }
}

/// Whether the pool answers `j` with an event (`KeepDraft` is written before `submit` returns).
fn answered_later(j: &Job) -> bool {
    !matches!(j, Job::KeepDraft { .. })
}

/// A job handed to the pool, waiting for its answer.
struct Waiting {
    job: Job,
    account: String,
    what: &'static str,
}

/// The jobs waiting that `e` answers, taken out of `waiting`; those it says weren't done go into
/// `undone`, with why. `failed`: an account that won't come online, and why.
fn settle(waiting: &mut Vec<Waiting>, e: &Event, failed: Option<&(String, String)>, undone: &mut Vec<(String, &'static str, String)>) {
    let mut i = 0;
    while let Some(w) = waiting.get(i) {
        let outcome = answer(&w.job, e).or_else(|| failed.filter(|(a, _)| *a == w.account).map(|(_, why)| Err(why.clone())));
        match outcome {
            Some(r) => {
                let w = waiting.remove(i);
                if let Err(why) = r {
                    undone.push((w.account, w.what, why));
                }
            }
            None => i += 1,
        }
    }
}

/// Why no account's password can come from the environment or the terminal here, or `None`:
/// `QUATRELLE_PASSWORD` is one account's (it never goes to another), and the terminal is asked
/// only when there's one (a script's input is never read: it may never end).
fn password_refusal(starting: usize, from_env: bool, terminal: bool) -> Option<&'static str> {
    match (from_env, terminal) {
        (true, _) if starting == 1 => None,
        (_, true) => None,
        (true, false) => Some("QUATRELLE_PASSWORD is used only when one account is started, and there's no terminal to ask each one's on"),
        (false, false) => Some("no password: set QUATRELLE_PASSWORD (for one account) or run this from a terminal"),
    }
}

/// The accounts a `run` starts, on one pool for the whole run: each started once, with its own
/// password, and kept online for the commands after; those that couldn't be, and why.
struct Accounts {
    pool: Pool,
    started: Vec<String>,
    refused: Vec<(String, String)>,
}

impl Accounts {
    fn new(store: &Store) -> Accounts {
        let mut pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
        pool.opts.parallel = 4;
        Accounts { pool, started: Vec::new(), refused: Vec::new() }
    }

    /// Start the accounts in `needed` not started yet, each with the password given for it
    /// (`given`), from the environment or the terminal. Those that can't be are noted, with why.
    fn start(&mut self, s: &Session, needed: Vec<String>, given: &[(String, Secret)]) {
        let mut starting: Vec<(quatrelle_engine::model::AccountConfig, Option<Secret>)> = Vec::new();
        for a in needed {
            if self.started.contains(&a) || self.refused.iter().any(|(x, _)| *x == a) {
                continue;
            }
            match s.account(&a).map(|x| x.config.clone()) {
                None => self.refused.push((a, "no such account".into())),
                Some(c) if c.is_local() => self.refused.push((a, "this account has no server".into())),
                Some(c) if c.oauth.as_deref() == Some("oidc") => {
                    self.refused.push((a, "it signs in on your organisation's own page: run this in the app (the command line has no OpenID Connect sign-in in this version)".into()))
                }
                Some(c) if c.oauth.is_some() => self.refused.push((a, "it signs in through the browser: run this in the app".into())),
                // This computer's session signs in for it: it takes no password, not even the
                // environment's, which stays another account's.
                Some(c) if c.signs_in_with_session() => {
                    self.started.push(c.id.clone());
                    self.pool.submit(Job::Start { account: c, password: None });
                }
                Some(c) => {
                    let pw = given.iter().find(|(x, _)| *x == a).map(|(_, p)| p.clone());
                    starting.push((c, pw));
                }
            }
        }
        let env = crate::env_password();
        let terminal = std::io::stdin().is_terminal();
        // The environment's password is one account's in the whole run: never another's.
        let by_session = |id: &String| s.account(id).is_some_and(|x| x.config.signs_in_with_session());
        let accounts = starting.len() + self.started.iter().filter(|id| !by_session(id)).count();
        let asking = starting.iter().filter(|(_, p)| p.is_none()).count();
        let refusal = if asking == 0 { None } else { password_refusal(accounts, env.is_some(), terminal) };
        for (c, pw) in starting {
            let pw = match (pw, &env, refusal) {
                (Some(p), _, _) => Ok(p),
                (None, _, Some(why)) => Err(why.to_string()),
                (None, Some(p), None) if accounts == 1 => Ok(p.clone()),
                (None, _, None) => crate::ask_password(&c.email),
            };
            match pw {
                Ok(p) => {
                    self.started.push(c.id.clone());
                    self.pool.submit(Job::Start { account: c, password: Some(p) });
                }
                Err(why) => self.refused.push((c.id.clone(), why)),
            }
        }
    }

    /// Start `account` and wait until it's online and, an Exchange account, its calendars and
    /// contacts are read, and its mailbox's work time, asked once they are (`within` at most;
    /// online without them, the run goes on, saying so). The work time's answer came after the
    /// command before, and was lost with the run: the command saw the hours kept here.
    fn online(&mut self, s: &mut Session, store: &Store, account: &str, within: Duration) -> Result<(), String> {
        self.start(s, vec![account.to_string()], &[]);
        if let Some((_, why)) = self.refused.iter().find(|(a, _)| a == account) {
            return Err(format!("{account} can't be started: {why}"));
        }
        let mut pim = s.account(account).is_some_and(|a| a.config.ews.is_some());
        let mut online = false;
        // The asks of the mailbox's work time handed on, by number, until each is answered.
        let mut work: Vec<u64> = Vec::new();
        let end = Instant::now() + within;
        while !(online && !pim && work.is_empty()) {
            if Instant::now() >= end {
                if online {
                    // What needs no calendar can still be done.
                    if pim {
                        errln!("{account}: its calendars and contacts weren't read after {} s", within.as_secs());
                    } else {
                        errln!("{account}: its mailbox's work time wasn't read after {} s", within.as_secs());
                    }
                    break;
                }
                return Err(format!("{account}: it isn't online after {} s (--timeout SECS waits longer)", within.as_secs()));
            }
            let Some(e) = self.pool.wait(Duration::from_millis(250)) else { continue };
            let failed = match &e {
                Event::Status { account: a, status } if a == account => match status {
                    SyncStatus::Online { .. } => {
                        online = true;
                        None
                    }
                    SyncStatus::NeedsPassword { error } => Some(format!("sign-in failed: {error}")),
                    SyncStatus::NeedsTrust { site } => Some(format!("{site} isn't allowed for this account (allow it in the app)")),
                    SyncStatus::Error { error } => Some(format!("the connection failed: {error}")),
                    _ => None,
                },
                Event::DavSynced { account: a, .. } if a == account => {
                    pim = false;
                    None
                }
                Event::WorkTime { account: a, request, .. } if a == account => {
                    work.retain(|r| r != request);
                    None
                }
                _ => None,
            };
            let asked = applied(s, store, &mut self.pool, &self.started, e);
            work.extend(asked.into_iter().filter(|(a, _)| a == account).map(|(_, r)| r));
            if let Some(why) = failed {
                return Err(format!("{account}: {why}"));
            }
        }
        errln!("{account} is online");
        Ok(())
    }

    /// Run the network jobs a command queued (an event pushed to its calendar, an answer to an
    /// invitation sent): only the accounts they belong to are started, each with its own
    /// password, and each job is followed to its answer (`within` at most). What wasn't done,
    /// and why: the account, what the job was, the reason.
    fn run(&mut self, s: &mut Session, store: &Store, work: Vec<(Job, Work)>, within: Duration) -> Vec<(String, &'static str, String)> {
        let mut undone: Vec<(String, &'static str, String)> = Vec::new();
        // The accounts to start: those the jobs need, each with the password the command was
        // given for it when it was (a start asked for alone starts nothing: the run ends at once).
        let mut given: Vec<(String, Secret)> = Vec::new();
        let mut needed: Vec<String> = Vec::new();
        for (j, w) in &work {
            let a = j.account().to_string();
            match (j, w) {
                (Job::Start { password: Some(p), .. }, Work::Start) if !given.iter().any(|(x, _)| *x == a) => given.push((a, p.clone())),
                (_, Work::Account(_)) if !needed.contains(&a) => needed.push(a),
                _ => {}
            }
        }
        let refused_before = self.refused.len();
        self.start(s, needed, &given);
        let mut waiting: Vec<Waiting> = Vec::new();
        for (j, w) in work {
            let account = j.account().to_string();
            let what = match w {
                Work::Account(what) => what,
                Work::Pool(what) => what,
                _ => continue,
            };
            if let Work::Account(_) = w
                && let Some((_, why)) = self.refused.iter().find(|(a, _)| *a == account)
            {
                undone.push((account, what, why.clone()));
                continue;
            }
            let later = answered_later(&j);
            self.pool.submit(j.clone());
            if later {
                waiting.push(Waiting { job: j, account, what });
            }
        }
        if !waiting.is_empty() {
            errln!("running {} network job(s)…", waiting.len());
        }
        let end = Instant::now() + within;
        while !waiting.is_empty() && Instant::now() < end {
            let Some(e) = self.pool.wait(Duration::from_millis(250)) else { continue };
            // An account that won't come online: what waits on it isn't done.
            let failed = match &e {
                Event::Status { account, status: SyncStatus::NeedsPassword { error } } => Some((account.clone(), format!("sign-in failed: {error}"))),
                Event::Status { account, status: SyncStatus::NeedsTrust { site } } => {
                    Some((account.clone(), format!("{site} isn't allowed for this account (allow it in the app)")))
                }
                Event::Status { account, status: SyncStatus::Error { error } } => Some((account.clone(), format!("the connection failed: {error}"))),
                _ => None,
            };
            settle(&mut waiting, &e, failed.as_ref(), &mut undone);
            applied(s, store, &mut self.pool, &self.started, e);
        }
        for w in waiting {
            undone.push((w.account, w.what, format!("no answer within {} s (--timeout SECS waits longer)", within.as_secs())));
        }
        // An account not started now whose jobs were all said already isn't said again.
        for (a, why) in self.refused.iter().skip(refused_before) {
            if !undone.iter().any(|(x, ..)| x == a) {
                undone.push((a.clone(), "starting the account", why.clone()));
            }
        }
        undone
    }

    /// Every account's threads end before the CLI does: one cut off while it writes the cache
    /// would leave it to be repaired at the next start.
    fn finish(self) {
        crate::finish(self.pool);
    }
}

/// An event from the pool: said when it says something, applied to the session, and the jobs
/// that brings handed on: changes to mail kept for `sync`, as `run` keeps them; the work of an
/// account started for the command on its connection. Nothing else: no account is started or
/// signed in again (its worker would be stopped and started over), and none that wasn't started
/// is reached. The asks of a mailbox's work time handed on: their accounts and numbers.
fn applied(s: &mut Session, store: &Store, pool: &mut Pool, started: &[String], e: Event) -> Vec<(String, u64)> {
    if let Some(p) = progress(&e) {
        errln!("{p}");
    }
    s.apply(e);
    for save in std::mem::take(&mut s.msgs.done) {
        print(&json!({"saved": save.saved, "missing": save.missing, "failed": save.failed}));
    }
    let mut asked = Vec::new();
    for j in s.take_jobs() {
        match (&j, work_of(&j)) {
            (Job::Apply { .. }, _) => {
                if let Err(e) = keep_changes(store, vec![j]) {
                    errln!("a change to mail couldn't be kept: {e}");
                }
            }
            (_, Work::Account(_)) if started.iter().any(|a| a == j.account()) => {
                if let Job::WorkTime { account, request, .. } = &j {
                    asked.push((account.clone(), *request));
                }
                pool.submit(j);
            }
            _ => {}
        }
    }
    asked
}

/// Changes to mail (moves, flags, deletions, folders) kept as the app keeps them: made in the
/// cache and queued for the server, which the next `sync` sends (they were dropped before). A POP
/// account's are made here and done: its mail is on this computer alone. In order, up to the first that
/// can't be made. How many wait for a server, and the other jobs (sending, fetching).
fn keep_changes(store: &Store, jobs: Vec<Job>) -> Result<(usize, Vec<Job>), String> {
    let mut queued = 0;
    let mut other = Vec::new();
    for job in jobs {
        match job {
            Job::Apply { account, op } => {
                if pop_change_here(store, &account, &op)? {
                    continue;
                }
                store.apply_op(&account, &op).map_err(|e| e.to_string())?;
                store.add_op(&account, op).map_err(|e| e.to_string())?;
                queued += 1;
            }
            j => other.push(j),
        }
    }
    Ok((queued, other))
}

#[cfg(test)]
mod tests {
    use super::*;
    use quatrelle_engine::model::job::Op;
    use quatrelle_engine::model::{Flag, MessageKey};

    /// A folder copied a step at a time, an import, a secret or a key for the keychain and a
    /// sign-in are left to the app; a start asked for alone and an option of the pool do nothing;
    /// a calendars' sync runs on its account, an update check on the pool alone.
    #[test]
    fn each_job_is_run_here_or_left_to_the_app() {
        let copy = Job::CopyFolder {
            account: "a1".into(),
            ask: 1,
            from: "Plans".into(),
            to: "Clients/Plans".into(),
            after: 0,
            validity: 0,
            mark: Default::default(),
            made: false,
            retry: false,
            whole: false,
            messages: true,
        };
        assert_eq!(work_of(&copy), Work::App("copying a folder"));
        assert_eq!(work_of(&Job::ImportPst { account: "a1".into(), path: "x.pst".into() }), Work::App("imports"));
        assert_eq!(work_of(&Job::SetLlmKey { key: Secret::from("k") }), Work::App("secrets for the keychain"));
        assert_eq!(work_of(&Job::SignIn { account: Default::default() }), Work::App("signing in"));
        assert_eq!(work_of(&Job::Start { account: Default::default(), password: None }), Work::Start);
        assert_eq!(work_of(&Job::WorkOffline { on: true }), Work::Nothing);
        assert_eq!(work_of(&Job::SyncDav { account: "a1".into() }), Work::Account("the calendars' and contacts' sync"));
        assert_eq!(work_of(&Job::CheckUpdates), Work::Pool("the update check"));
    }

    /// QUATRELLE_PASSWORD is for one account started; past that each is asked on the terminal,
    /// and with none (a script's input) nothing is read and nothing is started.
    #[test]
    fn a_password_comes_from_the_environment_for_one_account_only() {
        assert_eq!(password_refusal(1, true, false), None);
        assert!(password_refusal(2, true, false).is_some_and(|w| w.contains("QUATRELLE_PASSWORD") && w.contains("terminal")));
        assert_eq!(password_refusal(2, true, true), None, "each asked on the terminal");
        assert!(password_refusal(1, false, false).is_some_and(|w| w.contains("terminal")));
        assert_eq!(password_refusal(1, false, true), None);
    }

    /// A job's answer is told from another's: its account, its number; an error in it is a job
    /// not done.
    #[test]
    fn a_job_is_answered_by_its_own_event() {
        let dav = Job::SyncDav { account: "a1".into() };
        let synced = |account: &str, errors: Vec<String>| Event::DavSynced {
            account: account.into(),
            sync: Box::new(quatrelle_engine::model::pim::DavSync { errors, ..Default::default() }),
        };
        assert_eq!(answer(&dav, &synced("a2", Vec::new())), None);
        assert_eq!(answer(&dav, &synced("a1", Vec::new())), Some(Ok(())));
        assert_eq!(answer(&dav, &synced("a1", vec!["refused".into()])), Some(Err("refused".into())));
        let send = Job::Send {
            account: "a1".into(),
            id: 7,
            raw: Vec::new(),
            from: String::new(),
            recipients: Vec::new(),
            sent_folder: None,
            options: Default::default(),
        };
        assert_eq!(answer(&send, &Event::Sent { account: "a1".into(), id: 8 }), None);
        assert_eq!(answer(&send, &Event::Sent { account: "a1".into(), id: 7 }), Some(Ok(())));
        assert!(
            matches!(answer(&send, &Event::Queued { account: "a1".into(), id: 7, error: "offline".into() }), Some(Err(e)) if e.contains("Outbox"))
        );
    }

    /// The server's rules as an answer says them: to the change `change`, or a read (`None`).
    fn listed(account: &str, change: Option<u64>, error: Option<&str>) -> Event {
        Event::ServerRules {
            account: account.into(),
            ids: Vec::new(),
            others: Vec::new(),
            cleared: Vec::new(),
            error: error.map(str::to_string),
            watch: Vec::new(),
            read: change.is_none(),
            change,
            now: None,
        }
    }

    fn set_rules(change: u64) -> Job {
        Job::SetServerRules { account: "a1".into(), rules: Vec::new(), delete: Vec::new(), categories: Vec::new(), order: Vec::new(), change }
    }

    /// A change to the server's rules is answered by the answer that gives its number back, not
    /// by a read on connecting or the rule watch's, which may come before it went: the CLI
    /// quit then, and the id of the rule made there was never kept. A read is answered by any.
    #[test]
    fn a_rules_change_is_answered_by_its_own_number() {
        let changes = [
            set_rules(4),
            Job::SetServerRuleEnabled { account: "a1".into(), id: "R1".into(), enabled: false, ours: Vec::new(), categories: Vec::new(), change: 4 },
            Job::DeleteServerRule { account: "a1".into(), id: "R1".into(), ours: Vec::new(), categories: Vec::new(), change: 4 },
        ];
        for job in &changes {
            assert_eq!(answer(job, &listed("a1", None, None)), None, "{job:?}: a read isn't its answer");
            assert_eq!(answer(job, &listed("a1", None, Some("unreadable"))), None, "{job:?}: nor one that failed");
            assert_eq!(answer(job, &listed("a2", Some(4), None)), None, "{job:?}");
            assert_eq!(answer(job, &listed("a1", Some(3), None)), None, "{job:?}: nor another change's");
            assert_eq!(answer(job, &listed("a1", Some(4), None)), Some(Ok(())), "{job:?}");
            assert_eq!(answer(job, &listed("a1", Some(4), Some("refused"))), Some(Err("refused".into())), "{job:?}");
        }
        let read = Job::GetServerRules { account: "a1".into(), ours: Vec::new(), categories: Vec::new() };
        assert_eq!(answer(&read, &listed("a1", None, None)), Some(Ok(())));
        assert_eq!(answer(&read, &listed("a1", Some(4), None)), Some(Ok(())));
    }

    /// The session sends a rule again on connecting, then the command's change goes: the first
    /// answer (the rule made) isn't the command's; the second, refused, is, and the command's job
    /// isn't done, with what the server said of the rule.
    #[test]
    fn a_rules_change_isnt_answered_by_the_one_before_it() {
        let mut waiting = vec![Waiting { job: set_rules(2), account: "a1".into(), what: "the server's rules" }];
        let mut undone = Vec::new();
        settle(&mut waiting, &listed("a1", Some(1), None), None, &mut undone);
        assert_eq!(waiting.len(), 1, "not answered by the change before it");
        let why = "the server refused: The rule operations aren't valid. (ErrorInboxRulesValidationError): \"Invoices\": RuleId RuleNotFound";
        settle(&mut waiting, &listed("a1", Some(2), Some(why)), None, &mut undone);
        assert!(waiting.is_empty());
        assert_eq!(undone, vec![("a1".to_string(), "the server's rules", why.to_string())], "not done, with why");
    }

    /// A message saved as a `.msg` file is there when its command is over; one that couldn't be
    /// written is work not done, with why.
    #[test]
    fn a_msg_is_written_before_the_run_goes_on() {
        let dir = std::env::temp_dir().join(format!("quatrelle-cli-msg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::open(&dir).unwrap();
        let key = MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid: 7 };
        store.write_body(&key, b"From: ana@studio.example\r\nSubject: Plans\r\n\r\nHello\r\n").unwrap();
        let mut s = Session::open(Some(store.clone()), quatrelle_engine::model::dates::Clock::new(1_790_000_000, 0));
        let mut net = Accounts::new(&store);
        let mut save = |path: &std::path::Path| {
            let command = ("messages.saveAs".to_string(), json!({"keys": [key.to_id()], "path": path.to_string_lossy()}));
            let mut undone = Vec::new();
            run_all(&mut s, &store, &mut net, None, &[command], Duration::from_secs(60), &mut undone).unwrap();
            undone
        };
        assert_eq!(save(&dir.join("plans.msg")), []);
        assert!(std::fs::read(dir.join("plans.msg")).unwrap().starts_with(&[0xD0, 0xCF, 0x11, 0xE0]));
        let undone = save(&dir.join("no folder").join("plans.msg"));
        assert!(undone.len() == 1 && undone[0].2.contains("no folder"), "{undone:?}");
        net.finish();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A change made with `run` waits for `sync` instead of being dropped.
    #[test]
    fn changes_made_with_run_are_kept_for_sync() {
        let dir = std::env::temp_dir().join(format!("quatrelle-cli-keep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::open(&dir).unwrap();
        let key = MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid: 7 };
        let op = Op::SetFlag { keys: vec![key], flag: Flag::Flagged, on: true, all: false };
        let jobs = vec![Job::Apply { account: "a1".into(), op: op.clone() }, Job::SyncAll { account: "a1".into() }];
        assert_eq!(keep_changes(&store, jobs).unwrap(), (1, vec![Job::SyncAll { account: "a1".into() }]));
        assert_eq!(store.load_ops("a1").unwrap(), vec![op]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
