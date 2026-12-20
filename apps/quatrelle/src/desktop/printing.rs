// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Printing through the system's print window (`Services::print`), nothing saved first.
//!
//! - **Linux and the BSDs:** the XDG print portal (`org.freedesktop.portal.Print`), which GNOME
//!   (its `gtk` portal) and KDE answer. `PreparePrint` shows the print window (printer, pages,
//!   copies, two-sided) and, on Print, answers with a token; `Print` then prints the document
//!   with the settings chosen, handed over as a file descriptor open for reading. Each answer is
//!   a `Response` signal on a `Request` object, waited for on a thread of its own: the window
//!   goes on drawing meanwhile, and looks for the outcome each frame. zbus 6 has no blocking
//!   calls: that thread runs the whole printing in one `zbus::block_on`, over the session bus
//!   connection the desktop's portals share (`appearance/portal.rs`), opened before the
//!   process is closed.
//! - **Windows and macOS:** no print window here yet; the window falls back on the PDF opened
//!   in the viewer.
//!
//! Quick print goes to the default printer at once, nothing asked (`printing/direct.rs`).
//!
//! The PDF is written to a temporary file only long enough to open it: the file is removed at
//! once, and the open descriptor keeps its bytes for the portal to read.

use std::sync::mpsc;

use quatrelle_ui_egui::PrintOutcome;

mod direct;
pub(crate) mod paper;

/// The printing under way, if any: its outcome to come from the thread that waits on it.
#[derive(Default)]
pub(crate) struct Printing {
    answer: Option<mpsc::Receiver<PrintOutcome>>,
}

impl Printing {
    /// Print `pdf`, called `title`, through the print window, on a thread of its own. False when
    /// there's no print window here, or the thread couldn't start.
    #[cfg(all(unix, not(target_os = "macos")))]
    pub(crate) fn start(&mut self, title: &str, pdf: Vec<u8>) -> bool {
        let (tx, rx) = mpsc::channel();
        let title = title.to_string();
        let spawned = std::thread::Builder::new().name("print".into()).spawn(move || {
            let _ = tx.send(portal::print(&title, &pdf));
        });
        match spawned {
            Ok(_) => {
                self.answer = Some(rx);
                true
            }
            Err(e) => {
                log::warn!("printing: no thread for the print window: {e}");
                false
            }
        }
    }

    #[cfg(not(all(unix, not(target_os = "macos"))))]
    pub(crate) fn start(&mut self, _title: &str, _pdf: Vec<u8>) -> bool {
        false
    }

    /// Print `pdf`, called `title`, at once on the default printer (Quick print,
    /// `printing/direct.rs`), on a thread of its own. False when there's no way here (no `lp`,
    /// no print command for PDFs), or the thread couldn't start.
    pub(crate) fn start_now(&mut self, title: &str, pdf: Vec<u8>) -> bool {
        let Some(printer) = direct::Printer::find() else { return false };
        let (tx, rx) = mpsc::channel();
        let title = title.to_string();
        let spawned = std::thread::Builder::new().name("print-now".into()).spawn(move || {
            let _ = tx.send(printer.print(&title, &pdf));
        });
        match spawned {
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

    /// The outcome, once the thread has it; a thread gone without one failed.
    pub(crate) fn take(&mut self) -> Option<PrintOutcome> {
        let outcome = match self.answer.as_ref()?.try_recv() {
            Ok(o) => o,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => PrintOutcome::Failed("the print thread stopped".into()),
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
                log::warn!("printing through the portal: {e}");
                PrintOutcome::Failed(e)
            }
        }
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
        let (code, _) = request(bus, "Print", &handle, bus.call_method(Some(DESKTOP), PATH, Some(PRINT), "Print", &body)).await?;
        Ok(printed(code))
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
        assert!(matches!(p.take(), Some(PrintOutcome::Failed(_))));
    }
}
