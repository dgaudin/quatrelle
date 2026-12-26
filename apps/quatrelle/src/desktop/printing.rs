// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Printing, from where the window runs (`Services::printers`, `print_on`, `print`).
//!
//! - **Linux, the BSDs and macOS:** CUPS (`printing/cups.rs`). On Linux and the BSDs, the system's
//!   own print window too, and alone where CUPS isn't (a Flatpak): the XDG print portal
//!   (`org.freedesktop.portal.Print`), which GNOME (its `gtk` portal) and KDE answer.
//!   `PreparePrint` shows the print window (printer, pages, copies, two-sided) and, on Print,
//!   answers with a token; `Print` then prints the document with the settings chosen, handed over
//!   as a file descriptor open for reading. Each answer is a `Response` signal on a `Request`
//!   object, waited for on a thread of its own: the window goes on drawing meanwhile, and looks for
//!   the outcome each frame. zbus 6 has no blocking calls: that thread runs the whole printing in
//!   one `zbus::block_on`, over the session bus connection the desktop's portals share
//!   (`appearance/portal.rs`), opened before the process is closed.
//! - **Windows:** the print spooler (`printing/spooler.rs`).
//!
//! What asks the system anything runs on a thread: a print server may be out of reach. It runs
//! guarded: a driver's or a server's answer that breaks what reads it leaves Quatrelle as it was,
//! and is said. What was given up, or broke, once a document had begun to go is said to be perhaps
//! printed, never to have failed: tried again, it would print twice.
//!
//! The PDF is written to a file of its own only long enough to be handed over
//! (`printing/file.rs`); for the portal, removed as soon as it's open: the open descriptor keeps
//! its bytes for the portal to read.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, mpsc};

use quatrelle_engine::model::pim::teams::short_line;
use quatrelle_ui_egui::{Abilities, PrintJob, PrintOutcome, Printer, Printers};

#[cfg(unix)]
mod cups;
#[cfg(any(unix, windows))]
mod file;
pub(crate) mod paper;
#[cfg(windows)]
mod spooler;

/// Something asked of the system on a thread, there once it's answered.
type Answer<T> = Arc<OnceLock<T>>;

/// The printing under way, if any: its outcome to come from the thread that waits on it; and what
/// is known of the printers.
#[derive(Default)]
pub(crate) struct Printing {
    answer: Option<mpsc::Receiver<PrintOutcome>>,
    /// Set to give up the document being sent.
    stop: Arc<AtomicBool>,
    /// None: they couldn't be asked for.
    printers: Option<Answer<Option<Vec<Printer>>>>,
    abilities: HashMap<String, Answer<Abilities>>,
    /// Whether the desktop has a print window (its portal's Print).
    window: Option<Answer<bool>>,
}

/// `ask` done on a thread of its own, its answer to come; the default one when it breaks down on
/// what it's told (always answered: the page waits for it), and at once when no thread starts.
fn asked<T: Default + Send + Sync + 'static>(name: &'static str, ask: impl FnOnce() -> T + Send + 'static) -> Answer<T> {
    let answer: Answer<T> = Arc::default();
    let slot = answer.clone();
    let run = move || {
        let said = catch_unwind(AssertUnwindSafe(ask)).unwrap_or_else(|_| {
            log::warn!("printing: {name}: the system's answer couldn't be read");
            T::default()
        });
        let _ = slot.set(said);
    };
    if let Err(e) = std::thread::Builder::new().name(name.into()).spawn(run) {
        log::warn!("printing: no thread to ask the system with: {e}");
        let _ = answer.set(T::default());
    }
    answer
}

/// `print`, told where to note that the document has begun to go (`begun`): broken down before, it
/// failed; after, nobody knows.
fn guarded(begun: &AtomicBool, print: impl FnOnce() -> PrintOutcome) -> PrintOutcome {
    catch_unwind(AssertUnwindSafe(print)).unwrap_or_else(|_| {
        let why = quatrelle_ui_egui::SENDING_BROKE.to_string();
        if begun.load(Ordering::Relaxed) { PrintOutcome::Perhaps(why) } else { PrintOutcome::Failed(why) }
    })
}

/// `print` (guarded) on a thread of its own, waited for: it's told of `stop`, and once stopped has
/// `grace` to end. What can't be interrupted (Windows' spooler, once it has the last page) is left
/// to end alone: Cancel is answered all the same.
#[cfg(any(windows, test))]
fn stoppable(
    stop: &Arc<AtomicBool>,
    grace: std::time::Duration,
    print: impl FnOnce(&AtomicBool, &AtomicBool) -> PrintOutcome + Send + 'static,
) -> PrintOutcome {
    const STEP: std::time::Duration = std::time::Duration::from_millis(50);
    let begun = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel();
    let (told, started) = (stop.clone(), begun.clone());
    let run = move || _ = tx.send(guarded(&started, || print(&told, &started)));
    if let Err(e) = std::thread::Builder::new().name("print-send".into()).spawn(run) {
        return PrintOutcome::Failed(format!("no thread to print with: {e}"));
    }
    let mut stopped: Option<std::time::Instant> = None;
    loop {
        match rx.recv_timeout(STEP) {
            Ok(outcome) => return outcome,
            Err(mpsc::RecvTimeoutError::Disconnected) => return PrintOutcome::Perhaps("the print thread stopped".into()),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        if stop.load(Ordering::Relaxed) && stopped.get_or_insert_with(std::time::Instant::now).elapsed() >= grace {
            // Not begun, it won't: `print` looks at `stop` once it has said that it begins.
            return if begun.load(Ordering::SeqCst) {
                PrintOutcome::Perhaps("cancelled, but the printing system had it all".into())
            } else {
                PrintOutcome::Cancelled
            };
        }
    }
}

/// What a program, a server or a driver says of why it didn't print: on one line, no character in
/// it that hides or turns what it says, no longer than a line or two.
fn said(why: &str) -> String {
    short_line(why, 300)
}

impl Printing {
    /// The printers there are, asked for the first time (and `again`); none without a way to them.
    #[cfg(any(unix, windows))]
    pub(crate) fn printers(&mut self, again: bool) -> Printers {
        #[cfg(unix)]
        let Some(cups) = cups::Cups::find() else { return Printers::NoWay };
        if again {
            self.printers = None;
            self.abilities.clear();
        }
        let printers = self.printers.get_or_insert_with(|| {
            #[cfg(unix)]
            let ask = move || Some(cups.printers());
            #[cfg(windows)]
            let ask = spooler::printers;
            asked("printers", ask)
        });
        printers.get().map_or(Printers::Asking, |p| p.clone().map_or(Printers::Unknown, Printers::Found))
    }

    #[cfg(not(any(unix, windows)))]
    pub(crate) fn printers(&mut self, _again: bool) -> Printers {
        Printers::NoWay
    }

    /// What `printer` can do, once it has said (nothing in it when it says nothing).
    #[cfg(any(unix, windows))]
    pub(crate) fn abilities(&mut self, printer: &str) -> Option<Abilities> {
        #[cfg(unix)]
        let Some(cups) = cups::Cups::find() else { return Some(Abilities::default()) };
        let of = printer.to_string();
        let answer = self.abilities.entry(of.clone()).or_insert_with(|| {
            #[cfg(unix)]
            let ask = move || cups.abilities(&of);
            #[cfg(windows)]
            let ask = move || spooler::abilities(&of);
            asked("printer-abilities", ask)
        });
        answer.get().cloned()
    }

    #[cfg(not(any(unix, windows)))]
    pub(crate) fn abilities(&mut self, _printer: &str) -> Option<Abilities> {
        Some(Abilities::default())
    }

    /// Send `job` to its printer, on a thread of its own. False when there's no way to a printer
    /// here, one is being sent, or the thread couldn't start.
    #[cfg(any(unix, windows))]
    pub(crate) fn send(&mut self, job: PrintJob) -> bool {
        if self.answer.is_some() {
            return false;
        }
        #[cfg(unix)]
        let Some(cups) = cups::Cups::find() else { return false };
        self.stop = Arc::default();
        let stop = self.stop.clone();
        self.on_a_thread("print", move || {
            #[cfg(unix)]
            let outcome = cups.print(&job, &stop);
            #[cfg(windows)]
            let outcome = spooler::print(job, &stop);
            outcome
        })
    }

    #[cfg(not(any(unix, windows)))]
    pub(crate) fn send(&mut self, _job: PrintJob) -> bool {
        false
    }

    /// Give up the document being sent, as far as it can be: the thread says so once it has.
    pub(crate) fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// `print` on a thread of its own, its outcome to come; false when none could start.
    #[cfg_attr(not(any(unix, windows)), allow(dead_code))]
    fn on_a_thread(&mut self, name: &str, print: impl FnOnce() -> PrintOutcome + Send + 'static) -> bool {
        let (tx, rx) = mpsc::channel();
        // Begun as soon as it runs: each way knows better what it had done when it says so.
        let run = move || _ = tx.send(guarded(&AtomicBool::new(true), print));
        match std::thread::Builder::new().name(name.into()).spawn(run) {
            Ok(_) => {
                self.answer = Some(rx);
                true
            }
            Err(e) => {
                log::warn!("printing: no thread to print with: {e}");
                false
            }
        }
    }

    /// Whether the desktop has a print window of its own, once it's known (asked the first time).
    #[cfg(all(unix, not(target_os = "macos")))]
    pub(crate) fn has_window(&mut self) -> bool {
        self.window.get_or_insert_with(|| asked("print-window", portal::is_there)).get().copied().unwrap_or(false)
    }

    #[cfg(not(all(unix, not(target_os = "macos"))))]
    pub(crate) fn has_window(&mut self) -> bool {
        self.window.is_some()
    }

    /// Print `pdf`, called `title`, through the print window, on a thread of its own. False when
    /// there's no print window here, or the thread couldn't start.
    #[cfg(all(unix, not(target_os = "macos")))]
    pub(crate) fn start(&mut self, title: &str, pdf: Vec<u8>) -> bool {
        if self.answer.is_some() {
            return false;
        }
        let title = title.to_string();
        self.on_a_thread("print-window", move || portal::print(&title, &pdf))
    }

    #[cfg(not(all(unix, not(target_os = "macos"))))]
    pub(crate) fn start(&mut self, _title: &str, _pdf: Vec<u8>) -> bool {
        false
    }

    /// The outcome, once the thread has it; a thread gone without one leaves nothing known.
    pub(crate) fn take(&mut self) -> Option<PrintOutcome> {
        let outcome = match self.answer.as_ref()?.try_recv() {
            Ok(o) => o,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => PrintOutcome::Perhaps("the print thread stopped".into()),
        };
        self.answer = None;
        Some(outcome)
    }
}

/// Write `pdf` to a new file in `dir`, open it for reading, and remove it: the open file keeps
/// the bytes, and nothing is left behind (Unix keeps a removed file while it's open).
#[cfg(all(unix, not(target_os = "macos")))]
fn unlinked_copy(dir: &std::path::Path, pdf: &[u8]) -> Result<std::fs::File, String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = dir.join(format!("quatrelle-print-{}-{n}.pdf", std::process::id()));
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .and_then(|mut f| f.write_all(pdf).and_then(|()| f.sync_all()))
        .and_then(|()| std::fs::File::open(&path));
    // Removed whatever happened, before anything else can fail.
    let _ = std::fs::remove_file(&path);
    written.map_err(|e| format!("the PDF couldn't be made ready to print: {e}"))
}

/// The XDG print portal.
#[cfg(all(unix, not(target_os = "macos")))]
mod portal {
    use std::collections::HashMap;

    use quatrelle_ui_egui::PrintOutcome;
    use zbus::{Fd, OwnedVariant, Variant};

    use crate::desktop::appearance::portal::{DESKTOP, PATH, bus, request};

    const PRINT: &str = "org.freedesktop.portal.Print";

    /// A method's options (`a{sv}`).
    pub(super) type Options<'a> = HashMap<&'static str, Variant<'a>>;
    /// `PreparePrint`'s arguments: the parent window, the title, the print settings, the page
    /// setup, the options.
    pub(super) type PrepareBody<'a> = (&'a str, &'a str, Options<'a>, Options<'a>, Options<'a>);
    /// `Print`'s: the parent window, the title, the document, the options.
    pub(super) type PrintBody<'a> = (&'a str, &'a str, Fd<'a>, Options<'a>);

    /// Each print's requests named apart.
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

    /// What `PreparePrint` answered.
    #[derive(Debug, PartialEq, Eq)]
    pub(super) enum Prepared {
        /// Print was pressed: `Print` with this token prints with the settings chosen.
        Print(u32),
        Cancelled,
        Failed(String),
    }

    /// Print `pdf` through the portal: the print window, then the printing.
    pub(super) fn print(title: &str, pdf: &[u8]) -> PrintOutcome {
        let printed = match bus() {
            Some(bus) => zbus::block_on(run(&bus, title, pdf)),
            None => Err("no session bus".to_string()),
        };
        match printed {
            Ok(outcome) => outcome,
            Err(e) => {
                let e = super::said(&e);
                log::warn!("printing through the portal: {e}");
                PrintOutcome::Failed(e)
            }
        }
    }

    /// Whether the desktop answers the print portal: its version, read as any property is.
    pub(super) fn is_there() -> bool {
        let Some(bus) = bus() else { return false };
        zbus::block_on(async {
            let said = bus.call_method(Some(DESKTOP), PATH, Some("org.freedesktop.DBus.Properties"), "Get", &(PRINT, "version")).await;
            said.is_ok()
        })
    }

    /// Each method call has the shared connection's limit, 2 s: the portal answers a call at
    /// once, and the print window's own answer, a `Response` signal, is waited for as long as
    /// the window is open.
    async fn run(bus: &zbus::Connection, title: &str, pdf: &[u8]) -> Result<PrintOutcome, String> {
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let prepare = format!("quatrelle_prepare_print_{n}");
        let body: PrepareBody<'_> = ("", title, Options::new(), Options::new(), prepare_options(&prepare));
        let (code, results) =
            request(bus, "PreparePrint", &prepare, bus.call_method(Some(DESKTOP), PATH, Some(PRINT), "PreparePrint", &body)).await?;
        let token = match prepared(code, &results) {
            Prepared::Print(token) => token,
            Prepared::Cancelled => return Ok(PrintOutcome::Cancelled),
            Prepared::Failed(e) => return Err(e),
        };
        let file = super::unlinked_copy(&std::env::temp_dir(), pdf)?;
        let handle = format!("quatrelle_print_{n}");
        let body: PrintBody<'_> = ("", title, Fd::from(&file), print_options(&handle, token));
        // The desktop has the document: its answer lost isn't a failure.
        match request(bus, "Print", &handle, bus.call_method(Some(DESKTOP), PATH, Some(PRINT), "Print", &body)).await {
            Ok((code, _)) => Ok(printed(code)),
            Err(e) => Ok(PrintOutcome::Perhaps(e)),
        }
    }

    /// `PreparePrint`'s options: the request's name, and a window that waits for an answer.
    pub(super) fn prepare_options(handle: &str) -> Options<'_> {
        HashMap::from([("handle_token", Variant::from(handle)), ("modal", Variant::from(true))])
    }

    /// `Print`'s options: the request's name, and the token `PreparePrint` gave, so it prints
    /// as chosen there without asking again.
    pub(super) fn print_options(handle: &str, token: u32) -> Options<'_> {
        let mut o = prepare_options(handle);
        o.insert("token", Variant::from(token));
        o
    }

    /// `PreparePrint`'s response: 0 is Print (with its token), 1 Cancel, anything else a failure.
    pub(super) fn prepared(code: u32, results: &HashMap<String, OwnedVariant>) -> Prepared {
        match code {
            0 => match results.get("token").and_then(|t| u32::try_from(t).ok()) {
                Some(token) => Prepared::Print(token),
                None => Prepared::Failed("PreparePrint: no token in its answer".into()),
            },
            1 => Prepared::Cancelled,
            n => Prepared::Failed(format!("PreparePrint: answered {n}")),
        }
    }

    /// `Print`'s response: 0 printed, 1 cancelled, anything else a failure.
    pub(super) fn printed(code: u32) -> PrintOutcome {
        match code {
            0 => PrintOutcome::Sent,
            1 => PrintOutcome::Cancelled,
            n => PrintOutcome::Failed(format!("Print: answered {n}")),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn owned(v: Variant<'_>) -> OwnedVariant {
            v.try_to_owned().unwrap()
        }

        #[test]
        fn the_options_name_the_request_and_carry_the_token() {
            let p = prepare_options("quatrelle_prepare_print_7");
            assert_eq!(p.get("handle_token"), Some(&Variant::from("quatrelle_prepare_print_7")));
            assert_eq!(p.get("modal"), Some(&Variant::from(true)));
            assert_eq!(p.len(), 2);
            let o = print_options("quatrelle_print_7", 99);
            assert_eq!(o.get("handle_token"), Some(&Variant::from("quatrelle_print_7")));
            assert_eq!(o.get("token"), Some(&Variant::U32(99)));
            // The arguments' D-Bus signatures, as the portal's methods take them.
            use zbus::Type;
            assert_eq!(<PrepareBody<'_> as Type>::SIGNATURE.to_string(), "(ssa{sv}a{sv}a{sv})");
            assert_eq!(<PrintBody<'_> as Type>::SIGNATURE.to_string(), "(ssha{sv})");
        }

        #[test]
        fn the_answers_are_read() {
            let token = HashMap::from([("token".to_string(), owned(Variant::U32(5))), ("settings".to_string(), owned(Variant::from("x")))]);
            assert_eq!(prepared(0, &token), Prepared::Print(5));
            assert!(matches!(prepared(0, &HashMap::new()), Prepared::Failed(_)), "no token");
            let wrong = HashMap::from([("token".to_string(), owned(Variant::from("5")))]);
            assert!(matches!(prepared(0, &wrong), Prepared::Failed(_)), "a token of the wrong type");
            assert_eq!(prepared(1, &token), Prepared::Cancelled);
            assert!(matches!(prepared(2, &token), Prepared::Failed(_)));
            assert_eq!(printed(0), PrintOutcome::Sent);
            assert_eq!(printed(1), PrintOutcome::Cancelled);
            assert!(matches!(printed(2), PrintOutcome::Failed(_)));
            assert!(matches!(printed(u32::MAX), PrintOutcome::Failed(_)));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// The PDF handed over reads back whole from its descriptor, and no file is left.
    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn the_pdf_is_handed_over_and_no_file_is_left() {
        use std::io::Read;
        let dir = std::env::temp_dir().join(format!("quatrelle-print-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let pdf = b"%PDF-1.7\n% a message\n%%EOF\n".repeat(100);
        let mut file = unlinked_copy(&dir, &pdf).unwrap();
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "removed at once");
        let mut back = Vec::new();
        file.read_to_end(&mut back).unwrap();
        assert_eq!(back, pdf);
        assert!(unlinked_copy(&dir.join("gone"), &pdf).is_err(), "no folder: an error, not a panic");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The outcome comes once; a thread gone without one is a failure, not a wait for ever.
    #[test]
    fn the_outcome_comes_once() {
        let mut p = Printing::default();
        assert_eq!(p.take(), None);
        let (tx, rx) = mpsc::channel();
        p.answer = Some(rx);
        assert_eq!(p.take(), None, "still open");
        tx.send(PrintOutcome::Cancelled).unwrap();
        assert_eq!(p.take(), Some(PrintOutcome::Cancelled));
        assert_eq!(p.take(), None);
        let (tx, rx) = mpsc::channel::<PrintOutcome>();
        p.answer = Some(rx);
        drop(tx);
        assert!(matches!(p.take(), Some(PrintOutcome::Perhaps(_))));
    }

    /// A panic as a third-party reader's: unwound without the panic hook.
    fn breaks_down<T>() -> T {
        std::panic::resume_unwind(Box::new("an answer that breaks what reads it"))
    }

    /// The outcome of `p`, waited for.
    fn outcome(p: &mut Printing) -> PrintOutcome {
        (0..500).find_map(|_| p.take().or_else(|| (std::thread::sleep(Duration::from_millis(20)), None).1)).expect("an outcome")
    }

    /// Review 1.15, B1: a driver's answer that broke what reads it left the page asking for ever; one
    /// that breaks the sending is said, a failure when nothing had gone, else perhaps printed.
    #[test]
    fn what_breaks_down_is_answered() {
        let answer = asked::<Option<Vec<Printer>>>("test", breaks_down);
        let said = (0..500).find_map(|_| answer.get().or_else(|| (std::thread::sleep(Duration::from_millis(20)), None).1));
        assert_eq!(said, Some(&None), "answered: they couldn't be asked for");
        let mut p = Printing::default();
        assert!(p.on_a_thread("test", breaks_down));
        assert!(matches!(outcome(&mut p), PrintOutcome::Perhaps(_)));
        let stop = Arc::default();
        assert!(matches!(stoppable(&stop, Duration::ZERO, |_, _| breaks_down()), PrintOutcome::Failed(_)), "before it began");
        let late = stoppable(&stop, Duration::ZERO, |_, begun| {
            begun.store(true, Ordering::Relaxed);
            breaks_down()
        });
        assert!(matches!(late, PrintOutcome::Perhaps(_)));
    }

    /// Review 1.15, B6: once the last page was given over, Cancel did nothing for up to twenty
    /// minutes. It's answered shortly, and what had gone isn't called cancelled; one that hears it
    /// says what it did.
    #[test]
    fn cancel_is_answered_whatever_the_spooler_does() {
        let stop = Arc::new(AtomicBool::new(true));
        let began = std::time::Instant::now();
        let deaf = |begins: bool| {
            stoppable(&stop, Duration::from_millis(100), move |_, begun| {
                begun.store(begins, Ordering::SeqCst);
                std::thread::sleep(Duration::from_secs(20));
                PrintOutcome::Sent
            })
        };
        assert!(matches!(deaf(true), PrintOutcome::Perhaps(_)));
        assert_eq!(deaf(false), PrintOutcome::Cancelled, "nothing had gone, and nothing will");
        assert!(began.elapsed() < Duration::from_secs(10));
        let hears =
            stoppable(
                &stop,
                Duration::from_secs(30),
                |stop, _| {
                    if stop.load(Ordering::Relaxed) { PrintOutcome::Cancelled } else { PrintOutcome::Sent }
                },
            );
        assert_eq!(hears, PrintOutcome::Cancelled);
        assert_eq!(stoppable(&Arc::default(), Duration::ZERO, |_, _| PrintOutcome::Sent), PrintOutcome::Sent);
    }
}
