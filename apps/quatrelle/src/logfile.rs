// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The log file, for working out what happened when something misbehaves on an account (its
//! servers' errors, its statuses, how long syncing took). `quatrelle.log` in the data folder:
//! a new one each time Quatrelle starts (the last run's renamed `quatrelle.old.log`), up to
//! [`MAX`] a run, both readable by their owner only (0600, the folder 0700, as everything
//! Quatrelle writes). Quatrelle's own lines from Info up (`RUST_LOG` lowers or raises that for
//! them: [`Levels`]), other libraries' warnings (the HTML reader's errors only). Lines name
//! accounts, folders and errors; never a message's content or a password (Quatrelle doesn't log
//! either anywhere).
//!
//! Lines are written on a thread of the log's own: a line logged is handed over and the caller
//! goes on. Written where it was logged, a line from the window's thread (a slow wait it reports,
//! what a search spent its time on) waited there for the disk, which a big data file being
//! flushed can hold for hundreds of milliseconds. Lines are written in the order they were
//! logged; past [`WAITING_MAX`] waiting, more are left out and counted (the count written after)
//! rather than held. Closing ([`log::Log::flush`]) waits for what was handed over.

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

use log::{Level, LevelFilter, Metadata, Record};

/// Most written in one run (the rest of the run goes unlogged, and says so).
const MAX: u64 = 4 << 20;
/// Most text waiting for the log's thread: past it, lines are left out and counted.
const WAITING_MAX: usize = 1 << 20;
/// How long a flush waits for the log's thread at most.
const FLUSH_WAIT: Duration = Duration::from_secs(2);

pub const NAME: &str = "quatrelle.log";
const OLD: &str = "quatrelle.old.log";

struct FileLog {
    /// The open file and how much has gone into it.
    out: Mutex<Option<(File, u64)>>,
    /// How much of Quatrelle's own lines is kept.
    levels: Levels,
    /// Lines also go to the terminal (a debug build, or `--log`).
    echo: bool,
    /// What waits for the log's thread.
    waiting: Mutex<Waiting>,
    /// Lines were handed over, or the thread wrote what it took.
    moved: Condvar,
}

#[derive(Default)]
struct Waiting {
    /// The log's thread runs (without it, lines are written where they're logged).
    threaded: bool,
    /// Lines handed over and not taken yet.
    text: String,
    /// Lines left out since the last taken, too many waiting.
    dropped: u64,
    /// The thread is writing what it took.
    writing: bool,
}

/// A line to the terminal; a terminal gone (standard error closed, or a broken pipe once the
/// program that started Quatrelle has ended) is passed over. `eprint!` panicked there, and
/// the next line logged ended Quatrelle.
fn echo(to: &mut dyn Write, line: &str) {
    let _ = to.write_all(line.as_bytes());
}

impl FileLog {
    fn new(file: Option<File>, echo: bool) -> FileLog {
        FileLog { out: Mutex::new(file.map(|f| (f, 0))), levels: Levels::default(), echo, waiting: Mutex::default(), moved: Condvar::new() }
    }

    fn waiting(&self) -> std::sync::MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lines written on a thread of the log's own from now on (where they're logged, when none
    /// could be started).
    fn start_thread(&'static self) {
        let started = std::thread::Builder::new().name("log".into()).spawn(move || self.write_on()).is_ok();
        self.waiting().threaded = started;
    }

    /// The log's thread: what's handed over, written in order, for as long as Quatrelle runs.
    fn write_on(&self) {
        loop {
            let (text, dropped) = {
                let mut w = self.waiting();
                while w.text.is_empty() && w.dropped == 0 {
                    w = self.moved.wait(w).unwrap_or_else(PoisonError::into_inner);
                }
                w.writing = true;
                (std::mem::take(&mut w.text), std::mem::take(&mut w.dropped))
            };
            self.write_line(&text);
            if dropped > 0 {
                self.write_line(&format!("... {dropped} lines left out here: more came than the disk took\n"));
            }
            self.waiting().writing = false;
            self.moved.notify_all();
        }
    }

    /// `line` handed to the log's thread (written here when there's none).
    fn hand_over(&self, line: &str) {
        let mut w = self.waiting();
        if !w.threaded {
            drop(w);
            self.write_line(line);
            return;
        }
        if w.text.len().saturating_add(line.len()) > WAITING_MAX {
            w.dropped = w.dropped.saturating_add(1);
        } else {
            w.text.push_str(line);
        }
        drop(w);
        self.moved.notify_all();
    }

    fn write_line(&self, line: &str) {
        let mut out = self.out.lock().unwrap_or_else(PoisonError::into_inner);
        let Some((file, written)) = out.as_mut() else { return };
        if *written >= MAX {
            return;
        }
        let bytes = line.as_bytes();
        let ok = file.write_all(bytes).is_ok();
        *written = written.saturating_add(bytes.len() as u64);
        if !ok {
            *out = None;
        } else if *written >= MAX {
            let _ = file.write_all(b"... the log is full: the rest of this run isn't written\n");
            let _ = file.flush();
        }
    }

    /// Wait ([`FLUSH_WAIT`] at most) for the lines handed over to be written.
    fn wait_written(&self) {
        let began = std::time::Instant::now();
        let mut w = self.waiting();
        while w.threaded && (!w.text.is_empty() || w.dropped > 0 || w.writing) {
            let left = FLUSH_WAIT.saturating_sub(began.elapsed());
            if left.is_zero() {
                return;
            }
            w = match self.moved.wait_timeout(w, left) {
                Ok((w, _)) => w,
                Err(e) => e.into_inner().0,
            };
        }
    }
}

impl log::Log for FileLog {
    fn enabled(&self, m: &Metadata) -> bool {
        enabled(&self.levels, m.target(), m.level())
    }

    fn log(&self, r: &Record) {
        if !self.enabled(r.metadata()) {
            return;
        }
        let line = line(&stamp(), r.level(), r.target(), &r.args().to_string());
        if self.echo {
            echo(&mut std::io::stderr(), &line);
        }
        self.hand_over(&line);
    }

    fn flush(&self) {
        self.wait_written();
        if let Some((f, _)) = self.out.lock().unwrap_or_else(PoisonError::into_inner).as_mut() {
            let _ = f.flush();
        }
    }
}

/// How much of Quatrelle's own lines is kept: from Info up, unless `RUST_LOG` says otherwise —
/// a level for all of them (`debug`), or for those of a part (`quatrelle_net=debug`, the
/// longest name that fits a line's place winning). Other libraries' lines stay as [`enabled`]
/// keeps them whatever it says: what an HTTP or TLS library writes below its warnings can carry
/// what it sends (a header with a password), which the log never holds.
#[derive(Clone, Debug, PartialEq)]
struct Levels {
    own: LevelFilter,
    parts: Vec<(String, LevelFilter)>,
}

impl Default for Levels {
    fn default() -> Self {
        Levels { own: LevelFilter::Info, parts: Vec::new() }
    }
}

/// The most directives of `RUST_LOG` read.
const DIRECTIVES_MAX: usize = 32;

impl Levels {
    /// What `RUST_LOG` (`value`) asks for: what isn't a level, or names another library, is
    /// passed over.
    fn from_env(value: Option<&str>) -> Levels {
        let mut out = Levels::default();
        for d in value.unwrap_or("").split(',').map(str::trim).filter(|d| !d.is_empty()).take(DIRECTIVES_MAX) {
            match d.split_once('=') {
                None => {
                    if let Ok(l) = d.parse::<LevelFilter>() {
                        out.own = l;
                    }
                }
                Some((part, l)) => {
                    let part = part.trim();
                    if let (true, Ok(l)) = (part.starts_with("quatrelle"), l.trim().parse::<LevelFilter>()) {
                        out.parts.push((part.to_string(), l));
                    }
                }
            }
        }
        out
    }

    /// The level kept for one of Quatrelle's own places (`quatrelle_net::worker`).
    fn of(&self, target: &str) -> LevelFilter {
        self.parts.iter().filter(|(p, _)| target.starts_with(p.as_str())).max_by_key(|(p, _)| p.len()).map_or(self.own, |(_, l)| *l)
    }

    /// The most detailed level any line is kept at (others' warnings always).
    fn most(&self) -> LevelFilter {
        self.parts.iter().map(|(_, l)| *l).chain([self.own, LevelFilter::Warn]).max().unwrap_or(LevelFilter::Info)
    }
}

/// Whether a line is kept: Quatrelle's from Info up (or as `RUST_LOG` says, [`Levels`]),
/// everyone else's warnings — but the HTML reader's, which warns of every table a message's HTML
/// lays out loosely (hundreds of lines a quarter of an hour, nothing wrong).
fn enabled(levels: &Levels, target: &str, level: Level) -> bool {
    if target.starts_with("quatrelle") {
        level <= levels.of(target)
    } else if target.starts_with("html5ever") {
        level <= Level::Error
    } else {
        level <= Level::Warn
    }
}

/// One line as written: when (UTC), how serious, where from, what (a message over several lines
/// indented under it). What a server or a file put in a message can't pass for a line of its own
/// or steer the terminal it's echoed to: a carriage return and every other control character but
/// a tab are written as escapes (`\r`, `\u{1b}`), and so are the Unicode line separators
/// U+2028/U+2029 (`\u{2028}`), which are not control characters but render as line breaks.
fn line(stamp: &str, level: Level, target: &str, msg: &str) -> String {
    let mut out = format!("{stamp} {level:<5} {target}: ");
    for c in msg.trim_end().replace("\r\n", "\n").chars() {
        match c {
            '\n' => out.push_str("\n    "),
            '\t' => out.push('\t'),
            c if c.is_control() => out.extend(c.escape_default()),
            // U+2028/U+2029 are Zl/Zp, not control characters, but a terminal or an editor may
            // show them as a line break: escaped like the controls.
            c if c == '\u{2028}' || c == '\u{2029}' => out.extend(c.escape_default()),
            c => out.push(c),
        }
    }
    out.push('\n');
    out
}

/// Now, as `2026-10-19 14:03:07.250` (UTC, to the millisecond: how soon new mail is read after
/// the server tells of it is a matter of a few hundred).
fn stamp() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let secs = i64::try_from(now.as_secs()).unwrap_or(0);
    let (y, m, d) = quatrelle_engine::model::dates::civil_from_days(secs.div_euclid(86_400));
    let t = secs.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}.{:03}", t / 3600, t % 3600 / 60, t % 60, now.subsec_millis())
}

/// Start logging into `dir` (the previous run's log kept as the old one). Without a folder, or
/// when the file can't be made, lines go to the terminal only if `echo`.
pub fn start(dir: Option<&Path>, echo: bool) -> Option<PathBuf> {
    let path = dir.map(|d| d.join(NAME));
    let file = dir.and_then(open_in);
    let opened = file.is_some();
    let levels = Levels::from_env(std::env::var("RUST_LOG").ok().as_deref());
    let most = levels.most();
    let logger: &'static FileLog = Box::leak(Box::new(FileLog { levels, ..FileLog::new(file, echo) }));
    if log::set_logger(logger).is_ok() {
        log::set_max_level(most);
        logger.start_thread();
    }
    path.filter(|_| opened)
}

/// The log's file in `dir`, made anew: the last run's kept as the old one; both, and the
/// folder, readable by their owner only on Unix (the log names accounts, folders and servers).
fn open_in(dir: &Path) -> Option<File> {
    let _ = std::fs::create_dir_all(dir);
    owner_only(dir, 0o700);
    let path = dir.join(NAME);
    let old = dir.join(OLD);
    if std::fs::rename(&path, &old).is_ok() {
        // An earlier version made it readable by all.
        owner_only(&old, 0o600);
    }
    let mut new = File::options();
    new.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut new, 0o600);
    let file = match new.open(&path) {
        Ok(f) => f,
        // Still there (it couldn't be renamed): written over, and closed to others.
        Err(_) => {
            let f = File::options().write(true).truncate(true).open(&path).ok()?;
            owner_only(&path, 0o600);
            f
        }
    };
    Some(file)
}

/// On Unix, `path` closed to everyone but its owner (`mode`) when others can get at it. Best
/// effort: a log that can't be closed is still written.
fn owner_only(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if std::fs::symlink_metadata(path).is_ok_and(|m| !m.file_type().is_symlink() && m.permissions().mode() & 0o077 != 0) {
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
        }
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
}

/// Every panic, on any thread, goes into the log too (then on to the default hook, which prints
/// it): a command's panic is caught and turned into an error (`Session::run`), but one on a worker
/// thread (a sync, IDLE, the state writer) reached only standard error, which a window launched
/// from the desktop doesn't have (as PhotoCraft's crash guard). Only where it happened and on
/// which thread: a panic's message can quote the text it was handling, and the log never holds
/// a message's content.
pub fn log_panics() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        // The log's own thread can't log its own panic (it may hold what logging takes).
        if thread.name() != Some("log") {
            log::error!("{}", panic_line(thread.name(), info.location().map(|l| (l.file(), l.line()))));
        }
        default(info);
    }));
}

/// What's said of a panic that stopped the window from opening, in the log and on the screen:
/// that it happened. Where is in the log already ([`log_panics`]); what it said is written
/// nowhere, as it can quote what was being read (a subject, a line of a message).
pub fn panic_said(_: &(dyn std::any::Any + Send)) -> String {
    "it stopped unexpectedly (the log says where)".into()
}

/// The log's line for a panic on thread `thread` at `at` (file and line).
fn panic_line(thread: Option<&str>, at: Option<(&str, u32)>) -> String {
    let at = at.map_or_else(|| "an unknown place".to_string(), |(file, line)| format!("{file}:{line}"));
    format!("internal error: a panic on thread {} at {at}", thread.unwrap_or("(unnamed)"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A message's line stays one line: control characters are escaped, and so are the Unicode
    /// separators U+2028/U+2029 (Zl/Zp, not controls, but shown as line breaks by terminals).
    #[test]
    fn a_log_line_stays_one_line() {
        let l = line("2026-12-12 00:00:00.000", Level::Info, "quatrelle", "denied\u{2028}forged\u{2029}again and \u{1b}[31mred");
        assert!(l.contains("denied\\u{2028}forged\\u{2029}again and \\u{1b}[31mred"), "{l:?}");
        assert!(!l[..l.len() - 1].contains('\u{2028}') && !l[..l.len() - 1].contains('\u{2029}'), "{l:?}");
    }

    /// A panic's line says where and on which thread, never what it said.
    #[test]
    fn a_panic_is_logged_by_where_it_happened() {
        assert_eq!(
            panic_line(Some("sync a1"), Some(("crates/net/src/sync.rs", 42))),
            "internal error: a panic on thread sync a1 at crates/net/src/sync.rs:42"
        );
        assert_eq!(panic_line(None, None), "internal error: a panic on thread (unnamed) at an unknown place");
    }

    /// A panic that stops the window from opening is said to have happened, never in its words
    /// (they can quote what it was working on: a subject, a line of a message), whatever they are.
    #[test]
    fn a_panics_words_are_never_said() {
        let said: [Box<dyn std::any::Any + Send>; 3] =
            [Box::new("Subject: the payroll for October"), Box::new(String::from("Subject: the payroll for October")), Box::new(42_u8)];
        for p in said {
            let text = panic_said(p.as_ref());
            assert!(!text.contains("payroll") && text.contains("stopped unexpectedly"), "{text}");
        }
    }

    /// A terminal that's gone doesn't end Quatrelle (found when its starter exited).
    #[test]
    fn a_closed_terminal_is_passed_over() {
        struct Gone;
        impl Write for Gone {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe))
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe))
            }
        }
        echo(
            &mut Gone, "a line
",
        );
        let log = FileLog::new(None, true);
        log.hand_over(
            "still here
",
        );
    }

    #[test]
    fn lines_and_levels() {
        let enabled = |target: &str, level: Level| enabled(&Levels::default(), target, level);
        assert!(enabled("quatrelle_net::worker", Level::Info));
        assert!(!enabled("quatrelle_net::worker", Level::Debug));
        assert!(!enabled("rustls::client", Level::Info));
        assert!(enabled("rustls::client", Level::Warn));
        assert!(!enabled("html5ever::tree_builder", Level::Warn));
        assert!(enabled("html5ever::tree_builder", Level::Error));
        // Client Push's WebSocket library traces the frames it sends.
        assert!(!enabled("tungstenite::protocol", Level::Debug));
        assert_eq!(line("2026-10-19 14:03:07", Level::Warn, "x", "a\r\nb\n"), "2026-10-19 14:03:07 WARN  x: a\n    b\n");
        // A server's text can't forge a line, move the terminal's cursor or clear its screen.
        let forged = line("2026-10-19 14:03:07", Level::Warn, "x", "no\r2026-10-19 14:03:08 INFO  y: fine\x1b[2J\u{7}\tend");
        assert_eq!(forged, "2026-10-19 14:03:07 WARN  x: no\\r2026-10-19 14:03:08 INFO  y: fine\\u{1b}[2J\\u{7}\tend\n");
        assert_eq!(forged.lines().count(), 1);
        let s = stamp();
        assert_eq!((s.len(), s.as_bytes()[4], s.as_bytes()[13], s.as_bytes()[19]), (23, b'-', b':', b'.'));
    }

    /// `RUST_LOG` lowers or raises the level of Quatrelle's own lines, all of them or a part's;
    /// another library's lines stay at their warnings whatever it says (they could carry what an
    /// HTTP library sends), and what isn't a level is passed over.
    #[test]
    fn rust_log_sets_quatrelles_own_levels() {
        let kept = |rust_log: &str, target: &str, level: Level| enabled(&Levels::from_env(Some(rust_log)), target, level);
        assert!(kept("debug", "quatrelle_net::worker", Level::Debug) && !kept("debug", "quatrelle_net::worker", Level::Trace));
        assert!(!kept("debug", "rustls::client", Level::Debug) && !kept("trace", "ureq::unit", Level::Info), "others' lines stay out");
        assert!(kept("quatrelle_net=trace", "quatrelle_net::worker", Level::Trace));
        assert!(!kept("quatrelle_net=trace", "quatrelle_engine::session", Level::Debug), "another part keeps Info");
        assert!(kept("debug,quatrelle_net::worker=warn", "quatrelle_net::sync", Level::Debug));
        assert!(!kept("debug,quatrelle_net::worker=warn", "quatrelle_net::worker::idle", Level::Info), "the longest name wins");
        assert!(!kept("off", "quatrelle::main", Level::Error));
        assert!(!kept("rustls=trace", "rustls::client", Level::Info), "another library isn't raised");
        assert_eq!(Levels::from_env(Some("loud, =debug, quatrelle=nonsense")), Levels::default(), "nonsense is passed over");
        assert_eq!(Levels::from_env(None), Levels::default());
        assert_eq!(Levels::from_env(Some("quatrelle_net=trace")).most(), LevelFilter::Trace);
        assert_eq!(Levels::default().most(), LevelFilter::Info);
    }

    /// The log and the last run's are readable by their owner only, and their folder too, even
    /// where an earlier version left them readable by all (probe: they were 0644).
    #[cfg(unix)]
    #[test]
    fn the_log_is_its_owners_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("quatrelle-log-private-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(dir.join(NAME), "last run\n").unwrap();
        std::fs::set_permissions(dir.join(NAME), std::fs::Permissions::from_mode(0o644)).unwrap();
        let mut file = open_in(&dir).expect("the log is made");
        file.write_all(b"this run\n").unwrap();
        drop(file);
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&dir.join(NAME)), mode(&dir.join(OLD)), mode(&dir)), (0o600, 0o600, 0o700));
        assert_eq!(std::fs::read_to_string(dir.join(OLD)).unwrap(), "last run\n", "the last run's kept");
        assert_eq!(std::fs::read_to_string(dir.join(NAME)).unwrap(), "this run\n");
        // A folder made for it is its owner's too.
        let fresh = dir.join("fresh");
        drop(open_in(&fresh).expect("made in a new folder"));
        assert_eq!((mode(&fresh), mode(&fresh.join(NAME))), (0o700, 0o600));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_full_log_stops_and_says_so() {
        let dir = std::env::temp_dir().join(format!("quatrelle-log-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(NAME);
        let log = FileLog::new(Some(File::create(&path).unwrap()), false);
        if let Some(out) = log.out.lock().unwrap().as_mut() {
            out.1 = MAX - 10;
        }
        log.write_line("0123456789abcdef\n");
        log.write_line("never written\n");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("0123456789abcdef\n... the log is full"), "{text}");
        assert!(!text.contains("never written"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A line logged while the disk holds the log's writes (a write that takes seconds while a
    /// big data file is flushed) doesn't wait for it: it's written after, in order, and a flush
    /// waits for it.
    #[test]
    fn a_line_logged_while_writes_are_held_returns_at_once() {
        use log::Log;
        let dir = std::env::temp_dir().join(format!("quatrelle-log-wait-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(NAME);
        let log: &'static FileLog = Box::leak(Box::new(FileLog::new(Some(File::create(&path).unwrap()), false)));
        log.start_thread();
        let record = |msg: &str| log.log(&Record::builder().level(Level::Warn).target("quatrelle::x").args(format_args!("{msg}")).build());
        record("first");
        log.flush();
        let held = log.out.lock().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let logging = std::thread::spawn(move || {
            record("while the disk is busy");
            record("and another");
            let _ = tx.send(());
        });
        let at_once = rx.recv_timeout(std::time::Duration::from_millis(500)).is_ok();
        drop(held);
        logging.join().unwrap();
        log.flush();
        assert!(at_once, "logging waited for the disk");
        let text = std::fs::read_to_string(&path).unwrap();
        let (first, busy, another) = (text.find("x: first\n"), text.find("x: while the disk is busy\n"), text.find("x: and another\n"));
        assert!(first < busy && busy < another && first.is_some() && text.ends_with("x: and another\n"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Past what may wait, lines are left out and counted rather than held.
    #[test]
    fn too_many_lines_waiting_are_counted_not_kept() {
        use log::Log;
        let dir = std::env::temp_dir().join(format!("quatrelle-log-full-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(NAME);
        let log: &'static FileLog = Box::leak(Box::new(FileLog::new(Some(File::create(&path).unwrap()), false)));
        log.start_thread();
        let held = log.out.lock().unwrap();
        let long = "x".repeat(WAITING_MAX / 2 + 1);
        for _ in 0..3 {
            log.hand_over(&format!("{long}\n"));
        }
        // The first taken by the thread (held by the disk) or waiting, then at most one more.
        assert!(log.waiting().text.len() <= WAITING_MAX);
        drop(held);
        log.flush();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("lines left out here: more came than the disk took"), "{} bytes", text.len());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
