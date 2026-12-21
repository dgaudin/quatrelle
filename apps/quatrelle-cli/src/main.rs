// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Quatrelle on the command line.
//!
//! ```text
//! quatrelle-cli [--data DIR] <command>
//!   sample                         create the local sample mailbox in DIR
//!   accounts                       list accounts and folders
//!   add --email E [--name N] [--username U] [--imap HOST:PORT] [--smtp HOST:PORT]
//!       [--imap-security tls|starttls|none] [--smtp-security tls|starttls|none]
//!       [--jmap SESSION-URL]   (a JMAP account instead of IMAP and SMTP)
//!       [--accept-found]       (use servers found through DNS records alone)
//!                                  add an account (servers guessed from the address)
//!   test [--account ID]            sign in to IMAP and list the folders
//!   sync [--account ID]            download new mail into the cache
//!   list [--account ID] [--folder PATH] [--limit N]
//!   read KEY                       print a message (KEY from `list`)
//!   search QUERY                   search the cache (from:, subject:, has:attachment…)
//!   send --to ADDR --subject S --body TEXT [--account ID] [--attach FILE]
//!   mcp                            Quatrelle's MCP server for AI assistants, on stdin and stdout:
//!                                  the open Quatrelle's window when it lets AI agents in (File ›
//!                                  Options › AI agents), else this data folder read here
//!   commands                       every engine command, as JSON
//!   run [--online ACCOUNT] ID [JSON] [ID [JSON]]… [--timeout SECS]
//!                                  run engine commands against the cache, in turn (their
//!                                  changes to mail go to the server with the next `sync`);
//!                                  the network work each queues runs on the accounts it's
//!                                  for only, followed to its answer (180 s at most) before
//!                                  the next; what isn't done is said, and the exit code
//!                                  isn't 0. --online starts the account first and waits
//!                                  until it's online (permissions, sharing)
//!   teams check [--client ID] [--tenant ID] [--write CHAT] [--files CHAT] [--hour] [--call CHAT]
//!                                  sign in to Microsoft 365 and check what Graph gives of
//!                                  Teams chats: numbers only (docs/teams.md)
//!   teams check --channels         the same for Teams' teams and channels, reading only
//!   --version                      print the version
//!   --help                         print this help (no data folder is opened)
//! ```
//!
//! Passwords are read from `QUATRELLE_PASSWORD` or asked for on the terminal; the CLI never
//! stores them. For `run`, `QUATRELLE_PASSWORD` is used only when one account is started (it
//! never goes to another), each account's is asked for on the terminal otherwise, and without a
//! terminal (a script's input) nothing is read: the work is said not done.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

use std::io::{BufRead, Write};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use quatrelle_engine::Session;
use quatrelle_engine::model::dates::{Clock, full_time};
use quatrelle_engine::model::job::Secret;
use quatrelle_engine::model::{Event, Job, SyncStatus};
use quatrelle_engine::store::Store;
use quatrelle_net::worker::{MemoryCredentials, Pool};
use serde_json::{Value, json};

use output::{CliLogger, progress, sender_warning_text};

// Output that a closed pipe can't turn into a panic (`quatrelle-cli list | head` closes it
// early; `println!` panicked there).
// What's printed is made printable first (`printable`): a subject, a sender, a folder's name or
// a server's error can't drive the terminal.
macro_rules! outln {
    ($($t:tt)*) => {{
        let _ = writeln!(std::io::stdout(), "{}", crate::printable(&format!($($t)*)));
    }};
}
macro_rules! errln {
    ($($t:tt)*) => {{
        let _ = writeln!(std::io::stderr(), "{}", crate::printable(&format!($($t)*)));
    }};
}

// After the macros: the modules print with them.
mod mcp;
mod output;
mod running;
mod teams;
#[cfg(windows)]
mod windows_program;

/// `text` as it's shown in a terminal: a control character in it (an escape, a lone carriage
/// return, one of C1's) written as its escape (`\\u{1b}`), so mail and what a server says can't
/// move the cursor, change the colours, retitle the window or rewrite a line that was printed
/// (a subject is a header anyone sends, and its encoded words decode to any character). Line
/// ends and tabs stay. The log does it too.
pub(crate) fn printable(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        // U+2028/U+2029 (Zl/Zp, not control characters) are escaped too: a terminal may show
        // them as a line break.
        let kept = (!c.is_control() && c != '\u{2028}' && c != '\u{2029}') || matches!(c, '\n' | '\t') || (c == '\r' && chars.peek() == Some(&'\n'));
        if kept {
            out.push(c);
        } else {
            out.extend(c.escape_default());
        }
    }
    out
}

struct Args {
    rest: Vec<String>,
}

impl Args {
    fn opt(&self, name: &str) -> Option<String> {
        self.rest.iter().position(|a| a == name).and_then(|i| self.rest.get(i + 1)).cloned()
    }
    /// `--timeout SECS`, `default_secs` without it: a week at most, so that the clock can always
    /// count to it (a larger one overflowed `Instant` and ended the CLI).
    fn timeout(&self, default_secs: u64) -> Duration {
        let secs = self.opt("--timeout").and_then(|t| t.parse().ok()).unwrap_or(default_secs);
        Duration::from_secs(secs.min(MAX_TIMEOUT_SECS))
    }
    /// A switch given (`--headers`); it goes after the positional arguments.
    fn flag(&self, name: &str) -> bool {
        self.rest.iter().any(|a| a == name)
    }
    fn positional(&self, n: usize) -> Option<String> {
        let mut skip = false;
        let mut i = 0;
        for a in &self.rest {
            if skip {
                skip = false;
                continue;
            }
            if a.starts_with("--") {
                skip = true;
                continue;
            }
            if i == n {
                return Some(a.clone());
            }
            i += 1;
        }
        None
    }
}

fn clock() -> Clock {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    let offset = jiff::Timestamp::from_second(now).map_or(0, |at| jiff::tz::TimeZone::system().to_offset(at).seconds());
    let zone = iana_time_zone::get_timezone().ok().and_then(|z| quatrelle_engine::model::zone::Zone::named(&z));
    Clock::new(now, offset).in_zone(zone.filter(|z| z.offset_at(now) == i64::from(offset)))
}

/// `QUATRELLE_PASSWORD` if it is set, otherwise asked on the terminal.
fn password(prompt_for: &str) -> Result<Secret, String> {
    if let Some(p) = env_password() {
        return Ok(p);
    }
    ask_password(prompt_for)
}

/// `QUATRELLE_PASSWORD`, if set and not empty, put in a wiped-on-drop `Secret` at once: the
/// string the environment lookup made is moved, never copied. (The process environment itself
/// keeps its own copy: it is the system's buffer.)
fn env_password() -> Option<Secret> {
    std::env::var("QUATRELLE_PASSWORD").ok().filter(|p| !p.is_empty()).map(Secret::from)
}

/// A password typed for `prompt_for` (the account's address, so it's known whose is asked). It is
/// read into a buffer made with room for it and cut to size in place, so the text is never copied
/// to another string. (`stdin`'s own buffer is the library's: it is not wiped.)
fn ask_password(prompt_for: &str) -> Result<Secret, String> {
    let _ = write!(std::io::stderr(), "{}", printable(&format!("Password for {prompt_for}: ")));
    let _ = std::io::stderr().flush();
    let mut line = Secret::field();
    std::io::stdin().lock().read_line(&mut line.0).map_err(|e| e.to_string())?;
    let kept = line.0.trim_end_matches(['\r', '\n']).len();
    line.0.truncate(kept);
    if line.0.is_empty() { Err("no password given".into()) } else { Ok(line) }
}

fn pick_account(s: &Session, args: &Args) -> Result<String, String> {
    match args.opt("--account") {
        Some(a) if s.account(&a).is_some() => Ok(a),
        Some(a) => Err(format!("no account `{a}` (see `accounts`)")),
        None => s
            .accounts
            .iter()
            .find(|a| !a.is_local())
            .or(s.accounts.first())
            .map(|a| a.config.id.clone())
            .ok_or_else(|| "no accounts yet: use `add`".into()),
    }
}

/// Start the account's worker and run until `done` says so (or the timeout passes), printing
/// progress and feeding events to the session.
fn drive(s: &mut Session, pool: &mut Pool, timeout: Duration, mut done: impl FnMut(&Event) -> Option<Result<(), String>>) -> Result<(), String> {
    for j in s.take_jobs() {
        pool.submit(j);
    }
    let end = Instant::now() + timeout;
    while Instant::now() < end {
        let Some(e) = pool.wait(Duration::from_millis(250)) else { continue };
        let verdict = done(&e);
        take(s, pool, e);
        if let Some(v) = verdict {
            return v;
        }
    }
    Err("timed out".into())
}

/// One event taken in: its progress line, the session's answer, the jobs that answer queues.
fn take(s: &mut Session, pool: &mut Pool, e: Event) {
    if let Some(line) = progress(&e) {
        errln!("{line}");
    }
    s.apply(e);
    for j in s.take_jobs() {
        pool.submit(j);
    }
}

/// The longest `--timeout` taken: a week.
const MAX_TIMEOUT_SECS: u64 = 7 * 24 * 3600;
/// Once `sync` is online, it goes on taking in what the account sends until this long passes
/// without an event: the messages downloaded ahead just after, and what the fraud watch finds
/// in them, are in the cache when it ends.
const SETTLE_QUIET: Duration = Duration::from_secs(5);
/// At most this long, though: an account downloading a large mailbox ahead never goes quiet
/// (the app goes on with it; the CLI ends).
const SETTLE_MAX: Duration = Duration::from_secs(60);

/// What comes after online, until [`SETTLE_QUIET`] passes without an event or `until` comes.
fn settle(s: &mut Session, pool: &mut Pool, until: Instant) {
    let mut last = Instant::now();
    while Instant::now() < until && last.elapsed() < SETTLE_QUIET {
        let Some(e) = pool.wait(Duration::from_millis(250)) else { continue };
        last = Instant::now();
        take(s, pool, e);
    }
}

fn start(s: &mut Session, store: &Store, account: &str) -> Result<Pool, String> {
    let config = s.account(account).map(|a| a.config.clone()).ok_or("no such account")?;
    if config.is_local() {
        return Err("the sample account has no server".into());
    }
    let pw = password(&config.email)?;
    let mut pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    pool.opts.parallel = 2;
    // Session::open queued Start jobs without passwords; replace them with one that has it.
    let _ = s.take_jobs();
    pool.submit(Job::Start { account: config, password: Some(pw) });
    Ok(pool)
}

/// The pool stopped, its accounts' threads waited for (30 s at most) before the CLI ends: one
/// cut off as it writes the cache leaves it to be repaired at the next start.
fn finish(pool: Pool) {
    if !pool.shutdown_within(Duration::from_secs(30)) {
        errln!("an account was still busy after 30 s, and was stopped as the CLI ended");
    }
}

/// A message `compose.send` held to be looked at first: why, as an error (nothing was sent).
fn held(answer: &Value) -> Result<(), String> {
    let Some(found) = answer.get("check").and_then(Value::as_array) else { return Ok(()) };
    let why: Vec<String> = found
        .iter()
        .map(|c| match c["kind"].as_str() {
            Some("lookalike") => {
                format!(
                    "{} looks like an address at {}, but isn't one",
                    c["address"].as_str().unwrap_or_default(),
                    c["like"].as_str().unwrap_or_default()
                )
            }
            Some("exposed") => format!("{} people who may not know each other would all see each other's addresses", c["count"]),
            Some("missingAttachment") => "the message says something is attached, but nothing is (--attach FILE adds one)".into(),
            _ => c.to_string(),
        })
        .collect();
    Err(format!("not sent: {}; add --checked to send it anyway", why.join("; ")))
}

fn print(v: &Value) {
    outln!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
}

/// `--version`: the version, plus the commit and date of release builds (packaging/common.sh).
fn version_line() -> String {
    let v = format!("quatrelle-cli {}", env!("CARGO_PKG_VERSION"));
    match (option_env!("QUATRELLE_BUILD_SHA"), option_env!("QUATRELLE_BUILD_DATE")) {
        (Some(sha), Some(date)) if !sha.is_empty() => format!("{v} ({}, {date})", sha.get(..9).unwrap_or(sha)),
        _ => v,
    }
}

/// The commands the CLI knows, besides `teams` (which opens no data folder) and the help.
const COMMANDS: [&str; 14] =
    ["sample", "accounts", "commands", "add", "test", "sync", "rules", "list", "read", "source", "search", "send", "run", "mcp"];

const RULES_USAGE: &str = "usage: quatrelle-cli rules audit [--account X] [--json] [--timeout N]";

/// Open the data folder's store: the data files in `files`, as the app has them.
pub(crate) fn open_store(root: &std::path::Path, files: &std::path::Path) -> Result<Store, String> {
    Store::open_packed(root, files).map_err(|e| e.to_string())
}

fn run() -> Result<(), String> {
    // `args()` panics on an argument that isn't Unicode (a file name in another encoding).
    let raw: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    if raw.iter().any(|a| a == "--version" || a == "-V") {
        outln!("{}", version_line());
        return Ok(());
    }
    let args = Args { rest: raw };
    // Teams' check touches no data folder: nothing of it is written to disk.
    if args.positional(0).as_deref() == Some("teams")
        && let Some(at) = args.rest.iter().position(|a| a == "teams")
    {
        return teams::run(args.rest.get(at + 1..).unwrap_or_default());
    }
    // What only prints opens no data folder, not even the usual one: the help, a command the CLI
    // doesn't know, or none at all.
    let cmd = match args.positional(0) {
        _ if args.flag("--help") => None,
        Some(c) if c == "help" || c == "-h" => None,
        c => c,
    };
    let Some(cmd) = cmd else {
        outln!("{}", include_str!("help.txt"));
        return Ok(());
    };
    if !COMMANDS.contains(&cmd.as_str()) {
        return Err(format!("{cmd}: no such command (quatrelle-cli --help lists them)"));
    }
    if cmd == "rules" && args.positional(1).as_deref() != Some("audit") {
        return Err(RULES_USAGE.into());
    }
    let env_data = quatrelle_engine::store::env_data_dir();
    // A portable copy's own folder, beside it, as the app beside it keeps (issue #255: its MCP
    // server looked in the user's folder, and found no window); a folder chosen comes first.
    let portable = (args.opt("--data").is_none() && env_data.is_none())
        .then(std::env::current_exe)
        .and_then(Result::ok)
        .and_then(|exe| exe.parent().and_then(quatrelle_engine::store::location::portable_data));
    let root = args
        .opt("--data")
        .map(std::path::PathBuf::from)
        .or_else(|| portable.clone())
        .or_else(quatrelle_engine::store::default_root)
        .ok_or("no data folder: pass --data DIR")?;
    // The same data files as the app: in Documents\Quatrelle Files (or where they were moved),
    // or beside a folder given with --data, or a portable copy's.
    let files = match (args.opt("--data"), env_data, portable) {
        (None, None, None) => quatrelle_engine::store::location::files_dir(&root),
        _ => root.join(quatrelle_engine::store::location::FILES_FOLDER),
    };
    // Quatrelle's MCP server (upstream #255): the open window's, else this data folder read here;
    // the data files open only when it reads them itself.
    if cmd == "mcp" {
        return mcp::serve(root, files);
    }
    let store = open_store(&root, &files)?;
    if cmd == "sample" {
        let c = clock();
        let made = quatrelle_engine::sample::seed_if_empty_at(&store, c.now, i64::from(c.offset)).map_err(|e| e.to_string())?;
        outln!("{}", if made { format!("sample mailbox created in {}", root.display()) } else { "the data folder already has accounts".into() });
        return Ok(());
    }
    let mut s = Session::open(Some(store.clone()), clock());
    // The list of accounts couldn't be read: none shown, and nothing that changes them goes on.
    if cmd != "commands"
        && let Some(why) = &s.accounts_unread
    {
        return Err(format!("{}: {why}", quatrelle_engine::ACCOUNTS_UNREAD));
    }
    // An account's data file the app has open can't be read here: say so, where its folders came
    // out empty (found testing issue #20).
    for a in &s.accounts {
        if let Err(e) = store.load_folders(&a.config.id)
            && e.to_string().contains("another copy of Quatrelle")
        {
            // The data file's own words, without the file inside it that was asked for.
            let e = e.to_string();
            return Err(format!("{}: close Quatrelle first", e.split_once(": ").map_or(e.as_str(), |(_, rest)| rest)));
        }
    }
    match cmd.as_str() {
        "accounts" => print(&s.run("account.list", &json!({})).map_err(|e| e.to_string())?),
        "commands" => print(&s.registry().describe()),
        "add" => {
            let email = args.opt("--email").ok_or("--email is required")?;
            let mut p = json!({"email": email});
            for (flag, key) in [
                ("--name", "name"),
                ("--username", "username"),
                ("--imap-security", "imapSecurity"),
                ("--smtp-security", "smtpSecurity"),
                ("--jmap", "jmap"),
            ] {
                if let Some(v) = args.opt(flag) {
                    p[key] = json!(v);
                }
            }
            // No servers given: look them up (the domain's autoconfig, the ISP database, DNS).
            if args.opt("--imap").is_none() && args.opt("--smtp").is_none() && args.opt("--jmap").is_none() {
                match quatrelle_net::autoconfig::discover(&email) {
                    // Found through DNS records nothing vouches for: shown, and used only once
                    // accepted (the password would go to them).
                    Some(f) if f.unverified && !args.flag("--accept-found") => {
                        return Err(format!(
                            "the servers found for this address came from DNS records nothing vouches for: {}:{} (incoming) and {}:{} (outgoing). If they are your mail provider's, add --accept-found; otherwise give --imap and --smtp",
                            f.config.imap.host, f.config.imap.port, f.config.smtp.host, f.config.smtp.port
                        ));
                    }
                    Some(f) => {
                        errln!("settings found: {}", f.source);
                        p["imapHost"] = json!(f.config.imap.host);
                        p["imapPort"] = json!(f.config.imap.port);
                        p["imapSecurity"] = json!(f.config.imap.security.code());
                        p["smtpHost"] = json!(f.config.smtp.host);
                        p["smtpPort"] = json!(f.config.smtp.port);
                        p["smtpSecurity"] = json!(f.config.smtp.security.code());
                        if args.opt("--username").is_none() {
                            p["username"] = json!(f.config.username);
                        }
                    }
                    None => errln!("no published settings for this domain: guessing (check with `accounts`)"),
                }
            }
            for (flag, host, port) in [("--imap", "imapHost", "imapPort"), ("--smtp", "smtpHost", "smtpPort")] {
                if let Some(v) = args.opt(flag) {
                    let (h, n) = v.rsplit_once(':').ok_or(format!("{flag} wants HOST:PORT"))?;
                    p[host] = json!(h);
                    p[port] = json!(n.parse::<u16>().map_err(|_| format!("{flag}: bad port"))?);
                }
            }
            // The CLI never stores passwords: `test`, `sync` and `send` ask each time.
            p["deferSignIn"] = json!(true);
            let r = s.run("account.add", &p).map_err(|e| e.to_string())?;
            print(&r);
            print(&s.run("account.list", &json!({})).map_err(|e| e.to_string())?);
        }
        "test" | "sync" => {
            let account = pick_account(&s, &args)?;
            let test = cmd == "test";
            // No window says which calendars are looked at: a sync reads every one ticked,
            // colleagues' opened ones too, as the app's does with the calendar shown (away from
            // it, Exchange's reads the account's own alone).
            if !test {
                s.module = quatrelle_engine::Module::Calendar;
            }
            let mut pool = start(&mut s, &store, &account)?;
            let timeout = args.timeout(if test { 60 } else { 900 });
            let end = Instant::now() + timeout;
            let mut folders_seen = false;
            let r = drive(&mut s, &mut pool, timeout, |e| match e {
                Event::Folders { folders, .. } if test && !folders_seen => {
                    folders_seen = true;
                    outln!("signed in; {} folders:", folders.len());
                    for f in folders {
                        outln!("  {:<10} {}", f.role.code(), quatrelle_engine::model::utf7::decode(&f.path));
                    }
                    Some(Ok(()))
                }
                Event::Status { status: SyncStatus::Online { .. }, .. } => Some(Ok(())),
                Event::Status { status: SyncStatus::NeedsPassword { error }, .. } => Some(Err(format!("sign-in failed: {error}"))),
                // Waits for an answer, as for a password: nothing more comes until then.
                Event::Status { status: SyncStatus::NeedsTrust { site }, .. } => Some(Err(format!("{site} isn't allowed for this account"))),
                _ => None,
            });
            if r.is_ok() && !test {
                settle(&mut s, &mut pool, end.min(Instant::now() + SETTLE_MAX));
            }
            finish(pool);
            r?;
            if !test {
                print(&s.run("account.list", &json!({})).map_err(|e| e.to_string())?);
            }
        }
        "rules" => {
            let account = pick_account(&s, &args)?;
            let mut pool = start(&mut s, &store, &account)?;
            // Queues the read; the answer here is the last audit's.
            s.run("security.rules.audit", &json!({"account": account})).map_err(|e| e.to_string())?;
            let timeout = args.timeout(120);
            let acc = account.clone();
            // Both reads answer: the rules' and the other signals' (whichever comes first).
            let (mut rules_read, mut signals_read) = (false, false);
            let answered = drive(&mut s, &mut pool, timeout, |e| {
                match e {
                    Event::ServerRules { account, .. } if *account == acc => rules_read = true,
                    Event::SignalsFetched { account, .. } if *account == acc => signals_read = true,
                    Event::Status { status: SyncStatus::NeedsPassword { error }, .. } => return Some(Err(format!("sign-in failed: {error}"))),
                    Event::Status { status: SyncStatus::NeedsTrust { site }, .. } => {
                        return Some(Err(format!("{site} isn't allowed for this account")));
                    }
                    _ => {}
                }
                (rules_read && signals_read).then_some(Ok(()))
            });
            // The account's thread is waited for before the CLI ends, whatever the answer.
            finish(pool);
            answered?;
            let report = s.run("security.rules.audit", &json!({"account": account})).map_err(|e| e.to_string())?;
            // The fraud watch's findings (bank account numbers, vanished messages) too.
            let fraud = s.run("security.fraud.report", &json!({"account": account})).map_err(|e| e.to_string())?;
            if args.flag("--json") {
                let mut report = report.clone();
                report["fraud"] = fraud.clone();
                print(&report);
            } else {
                outln!("account {account}: {} rules on the server, watch {}", report["rules"], report["state"]);
                if let Some(err) = report["lastError"].as_str() {
                    outln!("  last error: {err}");
                }
                let findings = report["findings"].as_array().cloned().unwrap_or_default();
                for f in &findings {
                    outln!(
                        "  {} {} \"{}\": {}",
                        f["severity"].as_str().unwrap_or("?"),
                        f["change"].as_str().unwrap_or("?"),
                        f["ruleName"].as_str().unwrap_or(""),
                        f["reasons"]
                    );
                }
                if let Some(states) = report["signalStates"].as_object() {
                    for (signal, state) in states {
                        outln!("  signal {signal}: {state}");
                    }
                }
                let signal_findings = report["signalFindings"].as_array().cloned().unwrap_or_default();
                for f in &signal_findings {
                    outln!(
                        "  {} {} [{}] {}",
                        f["severity"].as_str().unwrap_or("?"),
                        f["change"].as_str().unwrap_or("?"),
                        f["signal"].as_str().unwrap_or(""),
                        f["reason"]
                    );
                }
                let fraud_findings = fraud["findings"].as_array().cloned().unwrap_or_default();
                for f in &fraud_findings {
                    outln!("  {} fraud: {}", f["severity"].as_str().unwrap_or("?"), f["kind"]);
                }
                for v in fraud["vanished"].as_array().into_iter().flatten() {
                    outln!("  vanished: {} from {}", v["at"], v["folder"]);
                }
                if findings.is_empty() && signal_findings.is_empty() && fraud_findings.is_empty() {
                    outln!("  no finding");
                }
            }
            // A Critical finding means a non-zero exit, for scripts.
            let critical = |fs: &serde_json::Value| fs.as_array().is_some_and(|fs| fs.iter().any(|f| f["severity"] == "critical"));
            if critical(&report["findings"]) || critical(&report["signalFindings"]) || critical(&fraud["findings"]) {
                // The cache closed first: an exit skips what would close it.
                drop(s);
                drop(store);
                std::process::exit(2);
            }
        }
        "list" => {
            if let Some(folder) = args.opt("--folder") {
                let account = pick_account(&s, &args)?;
                s.run("folder.open", &json!({"account": account, "folder": folder})).map_err(|e| e.to_string())?;
            } else if let Some(a) = args.opt("--account") {
                let inbox = s
                    .account(&a)
                    .and_then(|x| x.folder(quatrelle_engine::model::FolderRole::Inbox))
                    .map(|f| f.path.clone())
                    .unwrap_or_else(|| "INBOX".into());
                s.run("folder.open", &json!({"account": a, "folder": inbox})).map_err(|e| e.to_string())?;
            }
            let limit = args.opt("--limit").and_then(|l| l.parse::<u64>().ok()).unwrap_or(30);
            let r = s.run("list.messages", &json!({"limit": limit})).map_err(|e| e.to_string())?;
            outln!("{} ({} messages)", r["view"].as_str().unwrap_or(""), r["total"]);
            for m in r["messages"].as_array().into_iter().flatten() {
                let mark = if m["unread"].as_bool() == Some(true) { "●" } else { " " };
                let flag = if m["flagged"].as_bool() == Some(true) {
                    "⚑"
                } else if m["complete"].as_bool() == Some(true) {
                    "✓"
                } else {
                    " "
                };
                let att = if m["attachments"].as_bool() == Some(true) { "📎" } else { "  " };
                let when = full_time(m["date"].as_i64().unwrap_or(0), &s.clock);
                // Who it's from doesn't add up, or it's from outside the organisation (issue #29).
                let check = if m["senderWarning"].as_bool() == Some(true) { "⚠ " } else { "" };
                let external = if m["external"].as_bool() == Some(true) { " [External]" } else { "" };
                outln!(
                    "{mark}{flag}{att} {when}  {check}{:<28}  {}{external}",
                    m["from"].as_str().unwrap_or(""),
                    m["subject"].as_str().unwrap_or("")
                );
                outln!("      key: {}", m["key"].as_str().unwrap_or(""));
            }
        }
        "read" => {
            let key = args.positional(1).ok_or("read KEY")?;
            let k = quatrelle_engine::model::MessageKey::from_id(&key).ok_or("bad key")?;
            s.open_view(quatrelle_engine::View::Folder { account: k.account.clone(), folder: k.folder.clone() });
            let mut r = s.run("message.read", &json!({"key": key})).map_err(|e| e.to_string())?;
            if r.get("pending").is_some() {
                // Not cached: download it.
                let mut pool = start(&mut s, &store, &k.account)?;
                pool.submit(Job::FetchBody { key: k.clone() });
                let got = drive(&mut s, &mut pool, Duration::from_secs(120), |e| match e {
                    Event::Body { key, .. } if *key == k => Some(Ok(())),
                    Event::BodyFailed { key, error } if *key == k => Some(Err(error.clone())),
                    _ => None,
                });
                finish(pool);
                got?;
                r = s.run("message.read", &json!({})).map_err(|e| e.to_string())?;
            }
            let external = if r["external"].as_bool() == Some(true) { " [External]" } else { "" };
            outln!("From:    {}{external}", r["from"].as_str().unwrap_or(""));
            if let Some(w) = r.get("warning").filter(|w| !w.is_null()) {
                outln!("Careful: {}", sender_warning_text(w));
            }
            outln!("To:      {}", r["to"].as_str().unwrap_or(""));
            if r["cc"].as_str().is_some_and(|c| !c.is_empty()) {
                outln!("Cc:      {}", r["cc"].as_str().unwrap_or(""));
            }
            outln!("Date:    {}", full_time(r["date"].as_i64().unwrap_or(0), &s.clock));
            outln!("Subject: {}", r["subject"].as_str().unwrap_or(""));
            for a in r["attachments"].as_array().into_iter().flatten() {
                outln!("Attached: [{}] {} ({}, {} bytes)", a["index"], a["name"].as_str().unwrap_or(""), a["mime"].as_str().unwrap_or(""), a["size"]);
            }
            outln!("\n{}", r["text"].as_str().unwrap_or(""));
        }
        "source" => {
            // A message as it came, headers and all (issue #27): what View message source shows.
            let key = args.positional(1).ok_or("source KEY")?;
            let k = quatrelle_engine::model::MessageKey::from_id(&key).ok_or("bad key")?;
            s.open_view(quatrelle_engine::View::Folder { account: k.account.clone(), folder: k.folder.clone() });
            let params = json!({"key": key, "headers": args.flag("--headers")});
            let mut r = s.run("message.source", &params).map_err(|e| e.to_string())?;
            if r["pending"].as_bool() == Some(true) {
                // Not cached: download it, whole (Exchange's text first comes as another event).
                let mut pool = start(&mut s, &store, &k.account)?;
                pool.submit(Job::FetchBody { key: k.clone() });
                let got = drive(&mut s, &mut pool, Duration::from_secs(300), |e| match e {
                    Event::Body { key, .. } if *key == k => Some(Ok(())),
                    Event::BodyFailed { key, error } if *key == k => Some(Err(error.clone())),
                    _ => None,
                });
                finish(pool);
                got?;
                r = s.run("message.source", &params).map_err(|e| e.to_string())?;
            }
            if let Some(e) = r["error"].as_str() {
                return Err(e.to_string());
            }
            let _ = write!(std::io::stdout(), "{}", printable(r["text"].as_str().unwrap_or("")));
            if r["truncated"].as_bool() == Some(true) {
                errln!("(only the start of {} bytes is shown)", r["size"]);
            }
        }
        "search" => {
            let q = args.positional(1).ok_or("search QUERY")?;
            let r = s.run("search.run", &json!({"query": q})).map_err(|e| e.to_string())?;
            outln!("{} results", r["results"]);
            let r = s.run("list.messages", &json!({"limit": 50})).map_err(|e| e.to_string())?;
            for m in r["messages"].as_array().into_iter().flatten() {
                outln!(
                    "{}  {:<28}  {}\n      key: {}",
                    full_time(m["date"].as_i64().unwrap_or(0), &s.clock),
                    m["from"].as_str().unwrap_or(""),
                    m["subject"].as_str().unwrap_or(""),
                    m["key"].as_str().unwrap_or("")
                );
            }
        }
        "send" => {
            let account = pick_account(&s, &args)?;
            s.run("mail.new", &json!({"account": account})).map_err(|e| e.to_string())?;
            let body = args.opt("--body").unwrap_or_default();
            s.run("compose.update", &json!({"to": args.opt("--to").ok_or("--to is required")?, "cc": args.opt("--cc").unwrap_or_default(), "subject": args.opt("--subject").unwrap_or_default(), "body": body}))
                .map_err(|e| e.to_string())?;
            if let Some(f) = args.opt("--attach") {
                s.run("compose.attach", &json!({"path": f})).map_err(|e| e.to_string())?;
            }
            let local = s.account(&account).is_some_and(|a| a.is_local());
            // Sent even if a check holds it, once looked at (`--checked`).
            let send = json!({"allowEmptySubject": true, "checked": args.flag("--checked")});
            if local {
                let sent = s.run("compose.send", &send).map_err(|e| e.to_string())?;
                held(&sent)?;
                print(&sent);
                return Ok(());
            }
            let pool = start(&mut s, &store, &account)?;
            return send_and_file(&mut s, pool, &account, &send);
        }
        "run" => running::run_command(&mut s, &store, &args)?,
        _ => {
            outln!("{}", include_str!("help.txt"));
        }
    }
    Ok(())
}

/// The message being written sent from `account` (started in `pool`), waited for, then its copy
/// in Sent Items; the pool finished either way.
fn send_and_file(s: &mut Session, mut pool: Pool, account: &str, send: &Value) -> Result<(), String> {
    let r = sent_and_filed(s, &mut pool, account, send);
    finish(pool);
    r
}

fn sent_and_filed(s: &mut Session, pool: &mut Pool, account: &str, send: &Value) -> Result<(), String> {
    let sending = s.run("compose.send", send).map_err(|e| e.to_string())?;
    // Held to be looked at: said at once, nothing sent (it waited for a send that never came).
    held(&sending)?;
    let me = sending["sending"].as_u64();
    // This message's word only: one waiting in the Outbox goes out as the account connects,
    // and its word ended the wait before this one was sent (issue #19's testing).
    drive(s, pool, Duration::from_secs(180), |e| match e {
        Event::Sent { id, .. } if Some(*id) == me => Some(Ok(())),
        Event::SendFailed { id, error, .. } if Some(*id) == me => Some(Err(error.clone())),
        // Kept in the Outbox to go later (it waited there unsaid until the time ran out).
        Event::Queued { id, error, .. } if Some(*id) == me => Some(Err(format!("not sent yet, kept in the Outbox: {error}"))),
        _ => None,
    })?;
    outln!("sent");
    // The copy in Sent Items is filed after the message goes (issue #19: the CLI stopped
    // before, and none was kept): wait for it, or for word it couldn't be.
    let mut sent = s.account(account).and_then(|a| a.folder(quatrelle_engine::model::FolderRole::Sent)).map(|f| f.path.clone());
    let filed = drive(s, pool, Duration::from_secs(60), |e| match e {
        Event::Folders { folders, .. } => {
            if let Some(f) = folders.iter().find(|f| f.role == quatrelle_engine::model::FolderRole::Sent) {
                sent = Some(f.path.clone());
            }
            None
        }
        Event::FolderChanged { folder, .. } | Event::FolderSynced { folder, .. } if sent.as_deref() == Some(folder.as_str()) => Some(Ok(())),
        Event::Notice { message, .. } if message.contains("no copy was saved") => Some(Err(message.clone())),
        _ => None,
    });
    match (filed, s.account(account).and_then(|a| a.folder(quatrelle_engine::model::FolderRole::Sent))) {
        (Ok(()), Some(f)) => outln!("a copy is in {}", quatrelle_engine::model::utf7::decode(&f.path)),
        (Ok(()), None) => {}
        (Err(e), _) => errln!("note: {e}"),
    }
    Ok(())
}

fn main() -> ExitCode {
    static LOGGER: CliLogger = CliLogger;
    let _ = log::set_logger(&LOGGER);
    log::set_max_level(log::LevelFilter::Trace);
    quatrelle_shield::harden().log();
    let code = match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            errln!("error: {e}");
            ExitCode::FAILURE
        }
    };
    quatrelle_shield::wipe_keys_at_exit();
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What's printed can't drive the terminal: an escape (colours, the window's title, clearing
    /// the screen), a bell, a lone carriage return (which rewrote the start of a From line) and
    /// C1's one-byte escape are shown as escapes; text, line ends (CRLF too) and tabs as they are.
    #[test]
    fn printed_text_cant_drive_the_terminal() {
        assert_eq!(printable("Re: Quarterly figures, 2026 \u{2014} Zoë"), "Re: Quarterly figures, 2026 \u{2014} Zoë");
        assert_eq!(printable("one\ntwo\r\nthree\tfour"), "one\ntwo\r\nthree\tfour");
        assert_eq!(printable("\u{1b}]0;pwned\u{7}\u{1b}[31mred"), "\\u{1b}]0;pwned\\u{7}\\u{1b}[31mred");
        assert_eq!(printable("Riley\rSpoofed"), "Riley\\rSpoofed");
        assert_eq!(printable("a\u{9b}2Jb\u{7f}c\0d"), "a\\u{9b}2Jb\\u{7f}c\\u{0}d");
        assert_eq!(printable("ends with\r"), "ends with\\r");
        // The Unicode line/paragraph separators are not control characters but render as line
        // breaks: escaped too.
        assert_eq!(printable("denied\u{2028}forged\u{2029}again"), "denied\\u{2028}forged\\u{2029}again");
    }

    /// A `--timeout` too large for the clock (u64::MAX seconds overflowed `Instant` and ended the
    /// CLI) is taken as a week; a usual one, or none, as asked.
    #[test]
    fn a_huge_timeout_is_kept_within_what_the_clock_counts() {
        let args = |rest: &[&str]| Args { rest: rest.iter().map(|a| (*a).to_string()).collect() };
        let huge = args(&["--timeout", "18446744073709551615"]).timeout(60);
        assert_eq!(huge, Duration::from_secs(MAX_TIMEOUT_SECS));
        assert!(Instant::now().checked_add(huge).is_some());
        assert_eq!(args(&["--timeout", "30"]).timeout(60), Duration::from_secs(30));
        assert_eq!(args(&["--timeout", "soon"]).timeout(60), Duration::from_secs(60));
        assert_eq!(args(&[]).timeout(900), Duration::from_secs(900));
    }
}
