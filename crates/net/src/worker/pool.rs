// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The pool: a worker started for each account, the jobs handed to them, and the events they report back.

use super::*;

mod checking;
mod data_file;
mod handing_over;
mod importing;
#[cfg(test)]
pub(super) use importing::{kept, said_copied};
mod llm;
pub(super) mod talk;
pub(super) mod teams;

/// What the edit writer's thread is handed, in order.
pub(super) enum Edit {
    /// A change: the account, the change, the account's thread to tell after, and how many times
    /// the account had been removed when it was made ([`Store::while_kept`]).
    Apply(String, Op, Option<Sender<Job>>, u64),
    /// Message files to put into a folder of an account on this computer.
    File(String, String, Vec<String>),
    /// IMAP mail to archive for an account whose worker isn't running: into the Archives
    /// account, and the folder of it given, if any.
    Archive(Box<AccountConfig>, Vec<MessageKey>, String, Option<String>),
    /// Answered once every change handed over before it is in the cache ([`edits_written`]).
    Flush(Sender<()>),
}

/// How long an export waits for the changes made before it to be in the cache.
const FLUSH_WAIT: Duration = Duration::from_secs(10);

/// The account whose changes wait for the test holding [`HOLD_EDITS`].
#[cfg(test)]
pub(super) const HELD_ACCOUNT: &str = "held-edits";

/// Held by a test: the edit writer waits before making a change to [`HELD_ACCOUNT`].
#[cfg(test)]
pub(super) static HOLD_EDITS: Mutex<()> = Mutex::new(());

/// Tests: what runs once between a change's two writes (the queue for the server, then the
/// cache), for the account named: a change held there while something else goes on.
#[cfg(test)]
pub(super) static BETWEEN_WRITES: Mutex<Vec<(String, Box<dyn FnOnce() + Send>)>> = Mutex::new(Vec::new());

/// Tests: what [`BETWEEN_WRITES`] holds for `account`, run once.
#[cfg(test)]
pub(super) fn between_writes(account: &str) {
    let mut held = BETWEEN_WRITES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(at) = held.iter().position(|(a, _)| a == account) else { return };
    let (_, then) = held.remove(at);
    drop(held);
    then();
}

/// The thread writing edits, in the order they were made, until the pool shuts down. It waits
/// out a file another program holds for seconds ([`quatrelle_store::patient`]): an antivirus
/// scanning a folder's list just written held it past a rename's short retries, and a mark
/// wasn't made in the cache (the origin's e6329421). Nothing waits on this thread but an export
/// and closing.
fn edit_writer(store: Store, sink: Sink, rx: Receiver<Edit>) {
    quatrelle_store::patient();
    for edit in rx {
        match edit {
            Edit::Apply(account, op, worker, seen) => {
                #[cfg(test)]
                let _held = (account == HELD_ACCOUNT).then(|| HOLD_EDITS.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
                write_edit(&store, &sink, account, op, worker, seen);
            }
            Edit::File(account, folder, paths) => {
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| changes::file_here(&store, &sink, &account, &folder, &paths))).is_err() {
                    log::error!("{account}: putting message files in a folder failed unexpectedly");
                }
            }
            Edit::Archive(account, keys, to_account, to_folder) => {
                let archive = || changes::archive_here(&store, &sink, &account, keys, &to_account, to_folder.as_deref());
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(archive)).is_err() {
                    log::error!("{}: archiving failed unexpectedly", account.id);
                }
            }
            Edit::Flush(done) => {
                let _ = done.send(());
            }
        }
    }
}

/// Wait (a while at most) until every change handed to the edit writer through `edits` before
/// now is in the cache: before what reads the cache as a whole (an export), a mark made a moment
/// before it is there. `edits` goes once that's answered, so the pool's shutdown, which waits
/// for the writer to end, never waits on it.
fn edits_written(edits: Option<Sender<Edit>>) {
    let Some(tx) = edits else { return };
    let (done, wait) = mpsc::channel();
    if tx.send(Edit::Flush(done)).is_err() {
        return;
    }
    drop(tx);
    if let Err(RecvTimeoutError::Timeout) = wait.recv_timeout(FLUSH_WAIT) {
        log::warn!("changes to mail: still being saved after {} s; exported without them", FLUSH_WAIT.as_secs());
    }
}

impl Pool {
    /// The sign-ins of the running accounts, for tests outside this module.
    #[cfg(test)]
    pub(crate) fn sign_ins(&self) -> &SignIns {
        &self.sign_ins
    }

    pub fn new(store: Store, creds: Arc<dyn Credentials>) -> Pool {
        let (tx, rx) = mpsc::channel();
        let sink = Sink { tx, wake: Arc::new(Mutex::new(None)), stored: Arc::default() };
        let sign_ins = SignIns::default();
        let tokens = meetings::OrgTokens::new(sign_ins.clone(), creds.clone(), sink.clone());
        let (etx, erx) = mpsc::channel();
        let (st, sk) = (store.clone(), sink.clone());
        let edits_thread = std::thread::Builder::new().name("mail-edits".into()).spawn(move || edit_writer(st, sk, erx)).ok();
        Pool {
            edits: edits_thread.is_some().then_some(etx),
            edits_thread,
            store,
            creds,
            sign_ins,
            sink,
            rx,
            workers: HashMap::new(),
            configs: HashMap::new(),
            opts: SyncOptions::default(),
            sieve_port: crate::sieve::PORT,
            fetcher: None,
            webex_jobs: None,
            nextcloud_jobs: meetings::NextcloudJobs::new(tokens),
            offline: false,
            search: Arc::new(AtomicU64::new(0)),
            imports: Arc::default(),
            teams: None,
            talk: HashMap::new(),
            talk_locks: HashMap::new(),
            #[cfg(test)]
            teams_test: teams::Test::default(),
            #[cfg(test)]
            no_threads: false,
        }
    }

    /// `work` on a thread of its own named `name`: started, or why not (the system out of
    /// threads or memory). The caller answers then: nothing waits for an answer that never comes.
    pub(super) fn own_thread(&self, name: &str, work: impl FnOnce() + Send + 'static) -> std::io::Result<()> {
        #[cfg(test)]
        if self.no_threads {
            return Err(std::io::Error::other("no thread can start"));
        }
        std::thread::Builder::new().name(name.into()).spawn(work).map(drop)
    }

    /// Browser sign-in for an OAuth account, on its own thread: the page opens through the UI
    /// (`Event::OpenUrl`), the refresh token goes to the keychain, then the account starts.
    fn sign_in(&mut self, account: AccountConfig) {
        // An OpenID Connect account signs in through its own issuer, checked against the
        // account's address.
        if account.oauth.as_deref() == Some("oidc") {
            return self.sign_in_oidc(account);
        }
        let Some(p) = crate::oauth::provider_for_account(&account) else {
            let error = format!("signing in with {} isn't set up in this copy of Quatrelle", account.oauth.as_deref().unwrap_or("that provider"));
            return self.sink.emit(Event::Status { account: account.id, status: SyncStatus::NeedsPassword { error } });
        };
        let (sink, creds) = (self.sink.clone(), self.creds.clone());
        let spawned = std::thread::Builder::new().name("mail-sign-in".into()).spawn(move || {
            let mut open = |url: &str| -> std::result::Result<(), String> {
                sink.emit(Event::OpenUrl { url: url.to_string() });
                Ok(())
            };
            match crate::oauth::authorize(&p, &account.email, &mut open, Duration::from_secs(5 * 60)) {
                Ok(t) => match t.refresh {
                    Some(r) => match creds.set(&account, &r) {
                        Ok(()) => sink.emit(Event::SignedIn { account: account.id, user: t.user }),
                        Err(e) => sink.emit(Event::Status {
                            account: account.id,
                            status: SyncStatus::NeedsPassword { error: format!("the sign-in couldn't be kept in the keychain: {e}") },
                        }),
                    },
                    None => sink.emit(Event::Status {
                        account: account.id,
                        status: SyncStatus::NeedsPassword { error: format!("{} gave no lasting sign-in; try again", p.name) },
                    }),
                },
                Err(e) => sink.emit(Event::Status { account: account.id, status: SyncStatus::NeedsPassword { error: e.to_string() } }),
            }
        });
        if let Err(e) = spawned {
            log::warn!("sign-in: {e}");
        }
    }

    /// Browser sign-in through the account's OpenID Connect issuer, on its own thread: the page
    /// opens through the UI, the ID token is checked against the account's address, and the
    /// refresh token goes to the keychain. A sign-in that came back without a lasting token
    /// says so once: it will be asked again when the provider's session ends.
    fn sign_in_oidc(&mut self, account: AccountConfig) {
        let (sink, creds) = (self.sink.clone(), self.creds.clone());
        let spawned = std::thread::Builder::new().name("oidc-sign-in".into()).spawn(move || {
            let mut open = |url: &str| -> std::result::Result<(), String> {
                sink.emit(Event::OpenUrl { url: url.to_string() });
                Ok(())
            };
            match crate::oauth::oidc::oidc_sign_in(&account, &mut open, Duration::from_secs(5 * 60)) {
                Ok(s) => {
                    if !s.lasting {
                        sink.emit(Event::Notice {
                            account: account.id.clone(),
                            message: "this sign-in isn't lasting: the provider will ask again when its session ends".into(),
                        });
                    }
                    match &s.tokens.refresh {
                        Some(r) => match creds.set(&account, r) {
                            Ok(()) => sink.emit(Event::SignedIn { account: account.id, user: s.tokens.user }),
                            Err(e) => sink.emit(Event::Status {
                                account: account.id,
                                status: SyncStatus::NeedsPassword { error: format!("the sign-in couldn't be kept in the keychain: {e}") },
                            }),
                        },
                        None if s.lasting => sink.emit(Event::Status {
                            account: account.id,
                            status: SyncStatus::NeedsPassword { error: "the provider gave no lasting sign-in; try again".into() },
                        }),
                        // Not lasting and no refresh token: the access token works for this
                        // session; the sign-in will be asked again at the next start.
                        None => sink.emit(Event::SignedIn { account: account.id, user: s.tokens.user }),
                    }
                }
                Err(e) => sink.emit(Event::Status { account: account.id, status: SyncStatus::NeedsPassword { error: e.to_string() } }),
            }
        });
        if let Err(e) = spawned {
            log::warn!("oidc sign-in: {e}");
        }
    }

    /// Message files into a folder of an account on this computer, after the changes before.
    fn file_here(&mut self, account: String, folder: String, paths: Vec<String>) {
        let edit = Edit::File(account, folder, paths);
        let unsent = match &self.edits {
            Some(tx) => tx.send(edit).err().map(|mpsc::SendError(e)| e),
            None => Some(edit),
        };
        if let Some(Edit::File(account, folder, paths)) = unsent {
            changes::file_here(&self.store, &self.sink, &account, &folder, &paths);
        }
    }

    fn fetch_url(&mut self, url: String) {
        if self.fetcher.is_none() {
            let (tx, rx) = mpsc::channel::<String>();
            let sink = self.sink.clone();
            let spawned = std::thread::Builder::new().name("mail-pictures".into()).spawn(move || {
                for url in rx {
                    // A message's picture: from the internet only, never this computer's network.
                    let r = crate::http::get_public(&url, MAX_PICTURE);
                    let e = match r {
                        Ok(resp) if resp.ok() => Event::Fetched { url, data: Some(resp.body), error: None },
                        Ok(resp) => Event::Fetched { url, data: None, error: Some(format!("HTTP {}", resp.status)) },
                        Err(e) => Event::Fetched { url, data: None, error: Some(e.to_string()) },
                    };
                    sink.emit(e);
                }
            });
            match spawned {
                Ok(_) => self.fetcher = Some(tx),
                Err(e) => return self.sink.emit(Event::Fetched { url, data: None, error: Some(e.to_string()) }),
            }
        }
        if let Some(tx) = &self.fetcher {
            let _ = tx.send(url);
        }
    }

    /// Read a calendar subscribed to by its link (issue #7) on a thread of its own: the link the
    /// user gave (their network's too: a calendar server at home), HTTPS never left for HTTP.
    fn fetch_calendar(&mut self, account: String, calendar: String, url: String, etag: String, modified: String) {
        let sink = self.sink.clone();
        let (acc, cal) = (account.clone(), calendar.clone());
        let spawned = std::thread::Builder::new().name("mail-calendar".into()).spawn(move || {
            let e = match crate::web_calendar::fetch(&url, &etag, &modified) {
                Ok(crate::web_calendar::Fetched::Unchanged) => {
                    Event::CalendarFetched { account, calendar, ics: None, etag, modified, unchanged: true, error: None }
                }
                Ok(crate::web_calendar::Fetched::Calendar { ics, etag, modified }) => {
                    Event::CalendarFetched { account, calendar, ics: Some(ics), etag, modified, unchanged: false, error: None }
                }
                Err(e) => Event::CalendarFetched {
                    account,
                    calendar,
                    ics: None,
                    etag: String::new(),
                    modified: String::new(),
                    unchanged: false,
                    error: Some(e.to_string()),
                },
            };
            sink.emit(e);
        });
        if let Err(e) = spawned {
            self.sink.emit(Event::CalendarFetched {
                account: acc,
                calendar: cal,
                ics: None,
                etag: String::new(),
                modified: String::new(),
                unchanged: false,
                error: Some(e.to_string()),
            });
        }
    }

    /// Called (from worker threads) after every event, e.g. to request a UI repaint.
    pub fn set_waker(&self, f: Arc<dyn Fn() + Send + Sync>) {
        if let Ok(mut w) = self.sink.wake.lock() {
            *w = Some(f);
        }
    }

    pub fn submit(&mut self, job: Job) {
        if let Job::SearchServer { search, .. } = &job {
            self.search.store(*search, Ordering::Relaxed);
        }
        match job {
            Job::FetchUrl { url } => self.fetch_url(url),
            Job::FetchCalendar { account, calendar, url, etag, modified } => self.fetch_calendar(account, calendar, url, etag, modified),
            Job::StopSearch => self.search.store(0, Ordering::Relaxed),
            Job::CheckUpdates => {
                let sink = self.sink.clone();
                let spawned = std::thread::Builder::new().name("mail-updates".into()).spawn(move || {
                    let (releases, error) = match crate::updates::releases() {
                        Ok(r) => (r, None),
                        Err(e) => (Vec::new(), Some(e.to_string())),
                    };
                    sink.emit(Event::Releases { releases, error });
                });
                if let Err(e) = spawned {
                    self.sink.emit(Event::Releases { releases: Vec::new(), error: Some(e.to_string()) });
                }
            }
            Job::SignIn { account } => self.sign_in(account),
            // The organisation sign-in page or client id changed: the kept sign-in (the refresh
            // token in the keychain) is no good for the new one — forgotten, not asked again.
            Job::ForgetSignIn { account } => {
                self.creds.delete(&account);
            }
            Job::Discover { email } => {
                let sink = self.sink.clone();
                let spawned = std::thread::Builder::new().name("mail-discover".into()).spawn(move || {
                    let found = crate::autoconfig::discover(&email);
                    let (config, source, unverified) = match found {
                        Some(f) => (Some(Box::new(f.config)), f.source, f.unverified),
                        None => (None, String::new(), false),
                    };
                    sink.emit(Event::Discovered { email, config, source, unverified });
                });
                if let Err(e) = spawned {
                    log::warn!("autoconfiguration: {e}");
                }
            }
            // What a Kerberos sign-in would need for the address: asked of the Autodiscover
            // candidates on a thread of its own, no credential sent anywhere.
            Job::FindKdcs { email, user, account } => {
                let sink = self.sink.clone();
                let spawned = std::thread::Builder::new().name("mail-find-kdcs".into()).spawn(move || {
                    let trust = Trust::of(&account, &[]);
                    let proposal = crate::ews::kerberos_proposal(&email, &user, None, &trust);
                    sink.emit(Event::KdcsProposed { email, proposal });
                });
                if let Err(e) = spawned {
                    log::warn!("kerberos proposal: {e}");
                }
            }
            Job::CheckAccount { check, account, password, smtp_password } => self.check_account(check, account, password, smtp_password),
            Job::ImportPst { account, path } => self.import_pst(account, path, None),
            Job::ResumeImport { account, path, allow_changed } => self.import_pst(account, path, Some(allow_changed)),
            Job::StopImport { account } => self.stop_import(&account),
            Job::ReadMessageFile { path } => self.read_message_file(path),
            // Into an account on this computer: with the other changes to its mail. An account
            // with a server that isn't connected can't take them now.
            Job::FileMessages { account, folder, paths } if !self.workers.contains_key(&account) => {
                if self.configs.contains_key(&account) {
                    let failed = paths.iter().map(|p| (changes::file_name(p), "the account is offline".to_string())).collect();
                    self.sink.emit(Event::MessagesFiled { account, folder, added: 0, failed });
                } else {
                    self.file_here(account, folder, paths);
                }
            }
            Job::CompactDataFile { account } => self.compact(account),
            j @ (Job::AskLlm { .. } | Job::ListLlmModels { .. } | Job::SetLlmKey { .. }) => self.llm(j),
            Job::LocalFolderSizes { account } => self.local_sizes(account),
            j @ (Job::ImportIdentity { .. }
            | Job::ForgetIdentity { .. }
            | Job::ForgetOlderIdentity { .. }
            | Job::UseOlderIdentity { .. }
            | Job::Protect { .. }
            | Job::Decrypt { .. }
            | Job::CheckRevocation { .. }
            | Job::FindHeldKeys { .. }
            | Job::UseHeldKey { .. }) => self.smime(j),
            Job::Pgp { account, work } => self.pgp(account, work),
            j @ (Job::WebexSignIn { .. }
            | Job::WebexSignOut
            | Job::SetWebexSecret { .. }
            | Job::WebexCreate { .. }
            | Job::WebexUpdate { .. }
            | Job::WebexDelete { .. }) => self.webex(j),
            Job::Cloud { job } if job.is_transfer() => self.cloud_transfer(job),
            j @ (Job::NextcloudCheck { .. }
            | Job::NextcloudSignIn { .. }
            | Job::NextcloudCancelSignIn { .. }
            | Job::NextcloudSignInPassword { .. }
            | Job::NextcloudSignOut { .. }
            | Job::TalkCreate { .. }
            | Job::TalkUpdate { .. }
            | Job::TalkDelete { .. }
            | Job::Cloud { .. }) => self.nextcloud(j),
            Job::Teams { job } => self.teams_job(job),
            Job::Talk { job } => self.talk_job(job),
            Job::SealDraft { account, raw, folder, replaces, keep } => {
                let raw = self.seal(&account, raw.0);
                let account = account.id;
                self.submit(if keep { Job::KeepDraft { account, raw, folder, replaces } } else { Job::SaveDraft { account, raw, folder, replaces } });
            }
            Job::ExportPst { account, path, name, marks } => self.export_pst(account, path, name, marks),
            Job::SetSync { days, messages, full } => {
                let window = if messages == 0 { usize::MAX } else { messages as usize };
                let opts = SyncOptions { window, since_days: days, full, ..self.opts };
                if opts.window != self.opts.window || opts.since_days != self.opts.since_days || opts.full != self.opts.full {
                    self.opts = opts;
                    // Connected accounts start again with it (a rare change, from Options).
                    let running: Vec<AccountConfig> = self.workers.keys().filter_map(|id| self.configs.get(id).cloned()).collect();
                    for c in running {
                        self.start(c, None);
                    }
                }
            }
            Job::WorkOffline { on } => {
                self.offline = on;
                self.nextcloud_jobs.tokens.set_offline(on);
                // Teams too: its worker asks nothing while it's on.
                if let Some(teams) = &self.teams {
                    teams.work_offline(on);
                }
                for talk in self.talk.values() {
                    talk.work_offline(on);
                }
                if on {
                    let ids: Vec<String> = self.workers.keys().cloned().collect();
                    for id in ids {
                        self.stop(&id);
                        self.sink.emit(Event::Status { account: id, status: SyncStatus::Offline });
                    }
                } else {
                    let configs: Vec<AccountConfig> = self.configs.values().cloned().collect();
                    for c in configs {
                        self.start(c, None);
                    }
                }
            }
            Job::Start { account, password } if self.offline => {
                self.nextcloud_jobs.tokens.forget(&account.id);
                // Working offline: remembered (and its password kept) for when that's turned off.
                if let Some(p) = &password
                    && let Err(e) = self.creds.set(&account, &p.0)
                {
                    // In the log too: a notice alone was gone by the time the next start asked again (#260).
                    log::warn!("{}: the password could not be saved in the keychain: {e}", account.id);
                    self.sink.emit(Event::Notice {
                        account: account.id.clone(),
                        message: format!("the password could not be saved in the keychain: {e}"),
                    });
                }
                self.sink.emit(Event::Status { account: account.id.clone(), status: SyncStatus::Offline });
                self.configs.insert(account.id.clone(), account);
            }
            Job::Start { account, password } => self.start(account, password),
            Job::SmtpPassword { account, password } => {
                if let Err(e) = self.creds.set_smtp(&account, &password.0) {
                    log::warn!("{}: the outgoing server's password could not be saved in the keychain: {e}", account.id);
                    self.sink.emit(Event::Notice {
                        account: account.id.clone(),
                        message: format!("the outgoing server's password could not be saved in the keychain: {e}"),
                    });
                }
            }
            Job::Remove { account } => {
                // Its conversations' copy goes with it.
                self.talk_stop(&account, true);
                self.stop(&account);
                self.forget(&account);
            }
            Job::HandOverOutbox { from, to } => self.hand_over_outbox(from, to),
            Job::Search { account, query, .. } if !self.workers.contains_key(&account) => {
                // No connection: the local index's answer stands.
                self.sink.emit(Event::Found { account, query, items: Vec::new(), error: Some("the account is offline".into()) });
            }
            Job::FetchBody { key } | Job::FetchTextFirst { key } if !self.workers.contains_key(&key.account) => {
                // Offline or not started: the cache may still have it.
                match self.store.read_body(&key) {
                    Some(raw) => self.sink.emit(Event::Body { key, raw }),
                    None => self.sink.emit(Event::BodyFailed { key, error: "not downloaded yet, and the account is offline".into() }),
                }
            }
            Job::Send { account, id, raw, from, recipients, sent_folder } if !self.workers.contains_key(&account) => {
                // Not connected: straight into the Outbox.
                let item = OutboxItem { id, from, recipients, sent_folder, queued: now(), attempts: 0, error: Some("offline".into()), not_before: 0 };
                match self.store.outbox_add(&account, &item, &raw) {
                    Ok(()) => self.sink.emit(Event::Queued { account, id, error: "offline".into() }),
                    Err(e) => self.sink.emit(Event::SendFailed { account, id, error: e.to_string(), unconfirmed: false }),
                }
            }
            // Offline: changes wait in the cache for the next sync.
            Job::SyncDav { account } | Job::SyncCalendars { account, .. } if !self.workers.contains_key(&account) => {}
            Job::SearchServer { account, query, .. } if !self.workers.contains_key(&account) => {
                self.sink.emit(Event::ServerSearched { account, query, keys: Vec::new(), error: Some("the account is offline".into()), done: true });
            }
            // Working offline: nothing connects, by choice.
            Job::SyncAll { account } | Job::SyncFolder { account, .. } | Job::FlushOutbox { account }
                if self.offline && !self.workers.contains_key(&account) => {}
            // Closing with a message written: on disk before the app goes (the worker may be busy
            // or about to stop); filed on the server at the next connection, as offline drafts.
            Job::KeepDraft { account, raw, folder, replaces } => {
                if let Err(e) = keep_draft(&self.store, &account, &folder, replaces, raw) {
                    log::warn!("{account}: the draft couldn't be kept: {e}");
                }
            }
            Job::SaveDraft { account, raw, folder, replaces } if !self.workers.contains_key(&account) => {
                let raw_kept = raw.clone();
                match keep_draft(&self.store, &account, &folder, replaces, raw) {
                    Ok(()) => self.sink.emit(Event::DraftNotice {
                        account,
                        message: "the draft is kept on this computer; it goes to Drafts when you're back online".into(),
                    }),
                    // Not on the server, not on the disk: back to the screen, not lost.
                    Err(e) => self.sink.emit(Event::DraftReturned {
                        account,
                        raw: raw_kept,
                        error: format!("the account is offline and this computer's disk refused the draft: {e}"),
                    }),
                }
            }
            Job::Vote { key, choice } if !self.workers.contains_key(&key.account) => {
                self.sink.emit(Event::Voted { key, choice, error: Some("the account is offline".into()) });
            }
            Job::GetVacation { account } | Job::SetVacation { account, .. } if !self.workers.contains_key(&account) => {
                self.sink.emit(Event::Vacation { account, vacation: None, error: Some("the account is offline".into()) });
            }
            Job::AuditSignals { account, .. } if !self.workers.contains_key(&account) => {
                fn off<T>() -> quatrelle_model::organize::rulewatch::signals::Maybe<T> {
                    quatrelle_model::organize::rulewatch::signals::Maybe::err("the account is offline")
                }
                self.sink.emit(Event::SignalsFetched {
                    account,
                    signals: quatrelle_model::organize::rulewatch::signals::Signals {
                        oof: off(),
                        delegates: off(),
                        permissions: off(),
                        hidden_folders: off(),
                        associated_rules: off(),
                    },
                });
            }
            Job::ServerFolderSizes { account } if !self.workers.contains_key(&account) => {
                let error = Some("the account is offline".to_string());
                self.sink.emit(Event::FolderSizes { account, server: true, folders: Vec::new(), quota: None, error });
            }
            Job::ListRecoverable { account, ask, offset } if !self.workers.contains_key(&account) => {
                let error = Some("the account is offline".to_string());
                self.sink.emit(Event::Recoverable { account, ask, offset, items: Vec::new(), more: false, error });
            }
            Job::RestoreRecoverable { account, ask, purge, .. } if !self.workers.contains_key(&account) => {
                let error = Some("the account is offline".to_string());
                self.sink.emit(Event::RecoverableDone { account, ask, done: Vec::new(), purge, error });
            }
            Job::FolderPermissions { account, ask, .. } if !self.workers.contains_key(&account) => {
                let error = Some("the account is offline".to_string());
                self.sink.emit(Event::FolderPermissions { account, ask, read: None, wrote: false, error });
            }
            // Not connected: the copy waits, and its step goes again once the account is.
            Job::CopyFolder { account, ask, from, to, after, validity, made, mark, .. } if !self.workers.contains_key(&account) => {
                let error = Some("the account is offline".to_string());
                self.sink.emit(Event::FolderCopied {
                    account,
                    ask,
                    from,
                    to,
                    copied: 0,
                    last: after,
                    validity,
                    made,
                    more: true,
                    error,
                    lost: true,
                    mark,
                });
            }
            Job::ReplaceOutlookRules { account } if !self.workers.contains_key(&account) => {
                self.sink
                    .emit(Event::Notice { account, message: "the account is offline: connect it, then replace Outlook's copy of the rules".into() });
            }
            Job::FindCertificates { account, .. } if !self.workers.contains_key(&account) => {
                self.sink.emit(Event::DirectoryCertificates { account, found: Vec::new(), error: Some("the account is offline".into()) });
            }
            Job::SearchDirectory { account, query } if !self.workers.contains_key(&account) => {
                let error = Some("the account is offline".to_string());
                self.sink.emit(Event::DirectoryPeople { account, query, people: Vec::new(), more: false, error });
            }
            Job::ExpandList { account, address, item_id } if !self.workers.contains_key(&account) => {
                let error = Some("the account is offline".to_string());
                self.sink.emit(Event::ListExpanded { account, address, item_id, members: Vec::new(), more: false, total: 0, error });
            }
            Job::GetRooms { account } if !self.workers.contains_key(&account) => {
                self.sink.emit(Event::Rooms { account, lists: Vec::new(), rooms: Vec::new(), error: Some("the account is offline".into()) });
            }
            Job::GetAvailability { account, emails, from, to } if !self.workers.contains_key(&account) => {
                let error = "the account is offline".to_string();
                let people = emails
                    .into_iter()
                    .map(|email| quatrelle_model::scheduling::Availability { email, slots: Vec::new(), error: Some(error.clone()) })
                    .collect();
                self.sink.emit(Event::Availability { account, from, to, people, error: Some(error) });
            }
            Job::GetMailTips { account, ask, .. } if !self.workers.contains_key(&account) => {
                self.sink.emit(Event::MailTips { account, ask, tips: Vec::new(), error: Some("the account is offline".into()) });
            }
            // Working offline: what the cache keeps whole is archived, the deletions wait in the journal.
            Job::Archive { account, keys, to_account, to_folder } if !self.workers.contains_key(&account) => {
                let Some(acc) = self.configs.get(&account).cloned() else {
                    let kept = keys.into_iter().map(|k| (k, "the account isn't known".to_string())).collect();
                    return self.sink.emit(Event::Archived { account, moved: Vec::new(), kept });
                };
                let edit = Edit::Archive(Box::new(acc), keys, to_account, to_folder);
                let unsent = match &self.edits {
                    Some(tx) => tx.send(edit).err().map(|mpsc::SendError(e)| e),
                    None => Some(edit),
                };
                if let Some(Edit::Archive(acc, keys, to_account, to_folder)) = unsent {
                    changes::archive_here(&self.store, &self.sink, &acc, keys, &to_account, to_folder.as_deref());
                }
            }
            Job::PutBack { account, keys, .. } if !self.workers.contains_key(&account) => {
                let kept = keys.into_iter().map(|k| (k, "the account is offline".to_string())).collect();
                self.sink.emit(Event::PutBack { account, back: Vec::new(), kept });
            }
            // The change goes into the cache and the journal here, on the caller's thread, before
            // the account thread is free: it may be minutes into a full sync. Waiting meant a
            // folder refresh could paint the server's old state over the edit, and closing the
            // app dropped it. A POP account's worker keeps its own bookkeeping, so it still goes
            // that way.
            Job::Apply { account, op } if self.records_edits(&account) => {
                // Into the cache and the journal on the edit writer's thread (in order, before the
                // account's thread hears of it): not on the window's.
                let worker = self.workers.get(&account).map(|h| h.tx.clone());
                // The account's files go at once on the window's thread when it's removed, before
                // the pool hears of it: a change queued before that isn't made after.
                let seen = self.store.removals(&account);
                let unsent = match &self.edits {
                    Some(tx) => tx.send(Edit::Apply(account, op, worker, seen)).err().map(|mpsc::SendError(e)| e),
                    None => Some(Edit::Apply(account, op, worker, seen)),
                };
                if let Some(Edit::Apply(account, op, worker, seen)) = unsent {
                    write_edit(&self.store, &self.sink, account, op, worker, seen);
                }
            }
            other => {
                let id = other.account().to_string();
                let quick = self.configs.get(&id).is_some_and(|c| quick_job(&other, c));
                match self.workers.get(&id) {
                    Some(h) => {
                        // A message opened while the main connection syncs a folder, or the
                        // calendars, doesn't wait for that to end (issue #24).
                        h.opened.offer(&other);
                        // Sending and automatic replies go on the second connection; if it has
                        // stopped, the main one does it (after its sync).
                        let other = match h.quick.as_ref().filter(|_| quick) {
                            Some(q) => match q.send(other) {
                                Ok(()) => return,
                                Err(mpsc::SendError(j)) => j,
                            },
                            None => other,
                        };
                        if h.tx.send(other).is_err() {
                            self.sink.emit(Event::Notice {
                                account: id,
                                message: "the account's connection stopped; restart it from the account menu".into(),
                            });
                        }
                    }
                    None => self.sink.emit(Event::Notice { account: id, message: "the account is not connected".into() }),
                }
            }
        }
    }

    /// Whether this side writes an account's edit to the cache and the journal: always when no
    /// thread runs for it, and for a running one unless it is POP (whose thread does it, with
    /// bookkeeping of its own).
    fn records_edits(&self, account: &str) -> bool {
        match self.workers.get(account) {
            None => true,
            Some(_) => matches!(self.configs.get(account), Some(c) if c.pop.is_none()),
        }
    }

    /// Events reported since the last call.
    pub fn poll(&self) -> Vec<Event> {
        self.rx.try_iter().collect()
    }

    /// Block until an event arrives or `timeout` passes (for the CLI).
    pub fn wait(&self, timeout: Duration) -> Option<Event> {
        self.rx.recv_timeout(timeout).ok()
    }

    fn start(&mut self, account: AccountConfig, password: Option<Secret>) {
        // The account's threads from before end first: one still saving its numbering after
        // the new one read it took the numbers it gave last with it (messages not found again).
        let before = self.stopping(&account.id);
        // Its Kerberos service tickets kept in memory go when the credentials or the settings
        // they were got with may have changed.
        if let Some(old) = self.configs.get(&account.id)
            && (password.is_some() || old.kerberos != account.kerberos || old.username != account.username || old.email != account.email)
        {
            crate::exchange::kerberos::forget_tickets_of(old);
        }
        // A password typed is sent, the same as the one refused or not: a refusal held from
        // before (a busy server's, a controller not up to date yet) doesn't keep it back.
        if password.is_some() {
            crate::exchange::kerberos::lift_refusals_of(&account);
        }
        // Every start is a new connection (a session's beginning, a password or a sign-in given,
        // a setting changed, back online; a refusal never starts one, so this never loops): the
        // organization's token is tried afresh. A sign-in by the browser starts with no password.
        self.nextcloud_jobs.tokens.forget(&account.id);
        self.nextcloud_jobs.tokens.set_current(&account);
        if let Some(p) = &password
            && let Err(e) = self.creds.set(&account, &p.0)
        {
            self.sink.emit(Event::Notice { account: account.id.clone(), message: format!("the password could not be saved in the keychain: {e}") });
        }
        let pw = password.map(|p| p.0).or_else(|| self.creds.get(&account));
        let Some(pw) = pw else {
            self.sink.emit(Event::Status { account: account.id.clone(), status: SyncStatus::NeedsPassword { error: String::new() } });
            return;
        };
        // The workers are set up on the account's own thread: each reads the account's numbering
        // (tens of megabytes for a big Exchange mailbox), which froze the window at every start,
        // password typed, Work offline and settings change. Jobs sent meanwhile wait in the
        // channels.
        let (tx, rx) = mpsc::channel();
        let (qtx, qrx) = mpsc::channel();
        let auth = Auth::shared(pw);
        self.sign_ins.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(account.id.clone(), Arc::clone(&auth));
        let (creds, store, sink, opts, sieve_port, search) =
            (self.creds.clone(), self.store.clone(), self.sink.clone(), self.opts, self.sieve_port, self.search.clone());
        let (acc, main_tx, stop) = (account.clone(), tx.clone(), Arc::<AtomicBool>::default());
        // Whole messages and messages opened while the main connection works, shared with it.
        let mut rest = rest::Rest::new(store.clone(), sink.clone());
        rest.stop_on(Arc::clone(&stop));
        let opened = Arc::new(opening::Opened::new(Arc::new(rest), tx.clone(), store.clone(), sink.clone()));
        let for_worker = Arc::clone(&opened);
        let spawned = std::thread::Builder::new().name(format!("mail-{}", account.id)).spawn(move || {
            for t in before {
                let _ = t.join();
            }
            // Its servers, whose connections File › Info tells of.
            crate::stream::seen::start(&acc, sieve_port);
            let mut w = Worker::new(acc.clone(), auth.clone(), store.clone(), sink.clone(), opts);
            w.creds = Some(creds.clone());
            w.sieve_port = sieve_port;
            w.search = search;
            w.rest = for_worker.rest();
            w.opened = Some(for_worker);
            // The second connection: quiet (the account's status is the main one's), connecting
            // only when there's something to do. Should it not start, its jobs go to the main one.
            let mut q = Worker::with_numbering(acc.clone(), auth, store, sink, opts, acc.ews.is_none());
            q.creds = Some(creds);
            q.sieve_port = sieve_port;
            q.main = Some(main_tx);
            let quick = std::thread::Builder::new().name(format!("mail-{}-quick", acc.id)).spawn(move || q.run_quick(qrx)).ok();
            w.run(rx);
            if let Some(t) = quick {
                let _ = t.join();
            }
        });
        match spawned {
            Ok(thread) => {
                self.workers.insert(account.id.clone(), Handle { tx, thread: Some(thread), quick: Some(qtx), quick_thread: None, stop, opened });
            }
            Err(e) => {
                self.sign_ins.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&account.id);
                self.sink.emit(Event::Status { account: account.id.clone(), status: SyncStatus::Error { error: e.to_string() } });
            }
        }
        self.configs.insert(account.id.clone(), account);
    }

    /// An account gone: its passwords, its certificates' keys and its OpenPGP keys go with it.
    fn forget(&mut self, account: &str) {
        crate::stream::seen::forget(account);
        if let Some(c) = self.configs.remove(account) {
            crate::exchange::kerberos::forget_tickets_of(&c);
            self.creds.delete(&c);
            self.creds.delete_smtp(&c);
            smime::forget_all(self.creds.as_ref(), &c);
            pgp::forget_all(self.creds.as_ref(), &c);
        }
    }

    fn stop(&mut self, account: &str) {
        for t in self.stopping(account) {
            // Without a thread to wait on it (the system short of resources), it's left to end
            // on its own: `std::thread::spawn` panicked here.
            if let Err(e) = std::thread::Builder::new().name("worker-end".into()).spawn(move || {
                let _ = t.join();
            }) {
                log::warn!("{account}: {e}");
            }
        }
    }

    /// Tell an account's threads to stop; the threads, to wait for. They notice the closed
    /// channel within half a second (IDLE slices), or once a slow network call ends: never
    /// waited for on the window's thread.
    fn stopping(&mut self, account: &str) -> Vec<JoinHandle<()>> {
        self.nextcloud_jobs.tokens.drop_current(account);
        self.sign_ins.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(account);
        let Some(mut h) = self.workers.remove(account) else { return Vec::new() };
        h.stop.store(true, Ordering::SeqCst);
        h.opened.close();
        drop(h.tx);
        drop(h.quick.take());
        [h.thread.take(), h.quick_thread.take()].into_iter().flatten().collect()
    }

    pub fn shutdown(&mut self) {
        // Every edit made is written before the app goes (closing must not drop one).
        drop(self.edits.take());
        if let Some(t) = self.edits_thread.take() {
            let _ = t.join();
        }
        let ids: Vec<String> = self.workers.keys().cloned().collect();
        let threads: Vec<JoinHandle<()>> = ids.iter().flat_map(|id| self.stopping(id)).collect();
        // No service ticket stays in memory past the clean stop: now, and again once the threads
        // that were signing in are over (one that deposits later is refused anyway).
        crate::exchange::kerberos::clear_tickets();
        if !threads.is_empty()
            && let Err(e) = std::thread::Builder::new().name("worker-end".into()).spawn(move || {
                for t in threads {
                    let _ = t.join();
                }
                crate::exchange::kerberos::clear_tickets();
            })
        {
            log::warn!("{e}");
        }
    }

    /// Shut down as [`Pool::shutdown`] does, then wait for every account's threads to end,
    /// `within` at most: a program about to end (the CLI) doesn't cut one off in the middle of
    /// writing the cache. Whether they all ended.
    pub fn shutdown_within(mut self, within: Duration) -> bool {
        drop(self.edits.take());
        if let Some(t) = self.edits_thread.take() {
            let _ = t.join();
        }
        let ids: Vec<String> = self.workers.keys().cloned().collect();
        let threads: Vec<JoinHandle<()>> = ids.iter().flat_map(|id| self.stopping(id)).collect();
        let deadline = Instant::now() + within;
        while threads.iter().any(|t| !t.is_finished()) {
            if Instant::now() >= deadline {
                crate::exchange::kerberos::clear_tickets();
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        // The threads are over: nothing can keep one more ticket after this.
        crate::exchange::kerberos::clear_tickets();
        true
    }
}

#[cfg(test)]
impl Pool {
    /// Shut down, waiting for every account's threads to end (by a deadline): nothing writes in
    /// the test's folder after, when it's removed.
    pub(crate) fn shutdown_and_wait(self) {
        assert!(self.shutdown_within(Duration::from_secs(60)), "the pool's account threads didn't end");
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.shutdown();
    }
}
