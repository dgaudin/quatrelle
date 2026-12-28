// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What's chosen on the print page sent where it goes — a printer, the system's print window, a PDF
//! saved or opened in its viewer — and Quick print.

use quatrelle_engine::PdfAsked;
use quatrelle_engine::model::pim::teams::short_line;

use super::*;

/// The longest a program's or a system's words of why it didn't print are shown and logged.
const WHY_CHARS: usize = 300;
/// What the printer's queue calls a message that came encrypted: never its subject.
const NEUTRAL: &str = "Quatrelle";
/// Most PDFs whose fate is kept to be told.
const MOST_TOLD: usize = 20;

impl MailApp {
    /// Quick print: the open message at once on the default printer, where the system has a way
    /// (else the print page). Refused there (no default printer, say), the page opens and says so.
    pub(crate) fn quick_print(&mut self) {
        if self.ui.files.sending.awaited.is_some() || self.ui.files.sending.preparing.is_some() {
            return self.session.notice(tl!("Another document is being sent to the printer"), true);
        }
        let work = match self.session.read_work() {
            Ok(work) => work,
            Err(e) => return self.session.notice(e.to_string(), true),
        };
        match self.services.printers(false) {
            Printers::NoWay => return self.act(Action::Print),
            // None is picked for the user: the page has them all.
            Printers::Found(list) if !list.iter().any(|p| p.default) => {
                self.ui.files.sending.refused = Some(tl!("This computer has no default printer: pick the one to print on").to_string());
                return self.act(Action::Print);
            }
            _ => {}
        }
        let encrypted = self.session.reading.as_ref().is_some_and(|r| self.session.opened_encrypted(&r.key));
        let setup = self.session.print_setup("memo", "");
        let job = PrintJob {
            title: if encrypted { NEUTRAL.to_string() } else { self.message_file_name() },
            pdf: Vec::new(),
            printer: None,
            copies: 1,
            paper: setup.paper,
            landscape: setup.landscape,
            sides: None,
        };
        self.prepare(work, Way::Printer(Box::new(job)));
        // Refused, the page opens for the message it was, in its window.
        self.ui.files.sending.awaited = None;
        self.ui.files.printing = Some(self.where_asked(Action::Print));
    }

    /// The pages of the messages `work` reads, made off the window's thread, to go `way`.
    fn prepare(&mut self, work: MemosWork, way: Way) {
        let (maker, language) = (self.session.pdf_maker(), i18n::current());
        let (setup, marks) = (self.session.prefs.print_setups.of("memo"), self.session.page_marks());
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let pages = self.off_the_window(stop.clone(), move || {
            // The thread's own: the message's date is written in it.
            i18n::set_current(language);
            let (mut doc, left) = work.make(&stopped).map_err(|e| e.to_string())?;
            quatrelle_engine::all_there(left).map_err(|e| e.to_string())?;
            doc.setup = marks.setup(&setup, &doc.title);
            maker.pages_unless(&doc, &Picked::default(), Some(stopped))
        });
        self.ui.files.sending.preparing = Some(Preparing { pages, way, stop });
    }

    /// The message read saved as a PDF at `path`, its pages made off the window's thread.
    pub(crate) fn save_as_pdf(&mut self, path: PathBuf) {
        self.session.pdf_asked = None;
        self.run_now("message.exportPdf", json!({"path": path.to_string_lossy()}));
        // (The path as the system gave it, which a command's words may not say whole.)
        let asked = self.session.pdf_asked;
        if let Some(a) = self.session.pdfs_asked.iter_mut().find(|a| Some(a.id) == asked) {
            a.path = path;
        }
        self.make_asked();
    }

    /// The next PDF a command asked for (the user's, one given at start-up, an agent's), once
    /// nothing else is being made.
    pub(super) fn make_asked(&mut self) {
        if self.ui.files.sending.preparing.is_none() && !self.session.pdfs_asked.is_empty() {
            let PdfAsked { id, path, handed, work } = self.session.pdfs_asked.remove(0);
            self.prepare(work, Way::To(ToFile { path, handed, id }));
        }
    }

    /// A PDF asked for by a command, made or not: written, and said.
    fn write_asked(&mut self, to: ToFile, made: Result<Made, String>) {
        let saved = made.and_then(|m| quatrelle_engine::save_pdf(&to.path, &m.pdf, to.handed).map_err(|e| e.to_string()));
        match &saved {
            Ok(_) if to.handed => {}
            Ok(_) => self.session.notice(tf!("Saved {path}", path = to.path.display()), false),
            Err(e) => self.session.notice(crate::i18n::error(e), true),
        }
        let said = &mut self.ui.files.sending.saved;
        said.push((to.id, saved));
        // (Only an agent takes them.)
        let past = said.len().saturating_sub(MOST_TOLD);
        said.drain(..past);
    }

    /// What came of the PDF `id` a command asked for: none while it's being made.
    pub(crate) fn pdf_answer(&mut self, id: u64) -> Option<Result<Value, String>> {
        let sending = &mut self.ui.files.sending;
        if let Some(at) = sending.saved.iter().position(|(n, _)| *n == id) {
            return Some(sending.saved.remove(at).1);
        }
        let under_way = sending.preparing.as_ref().is_some_and(|p| matches!(&p.way, Way::To(to) if to.id == id));
        (!under_way && !self.session.pdfs_asked.iter().any(|a| a.id == id)).then(|| Err("the PDF wasn't made".into()))
    }

    /// The files asked for (PDFs, `.msg` files) that aren't written, for the next start to say so (kept with the
    /// window's settings, which are written as it closes).
    pub(crate) fn unsaved_pdfs(&self) -> Vec<String> {
        let sending = &self.ui.files.sending;
        let making = sending.preparing.as_ref().and_then(|p| if let Way::To(to) = &p.way { Some((&to.path, to.handed)) } else { None });
        let waiting = self.session.pdfs_asked.iter().map(|a| (&a.path, a.handed));
        let theirs = making.into_iter().chain(waiting).filter(|(_, handed)| !handed).map(|(path, _)| path);
        let pdfs = sending.unsaved.iter().chain(theirs).map(|p| p.to_string_lossy().into_owned());
        pdfs.chain(self.session.msgs.pending.iter().map(|m| m.to.clone())).take(MOST_TOLD).collect()
    }

    /// Those the last start left so.
    pub(crate) fn tell_unsaved_pdfs(&mut self, paths: Vec<String>) {
        for path in paths.iter().take(MOST_TOLD) {
            let shown = short_line(path, WHY_CHARS);
            let said = if path.to_ascii_lowercase().ends_with(".pdf") {
                tf!("{path} wasn't saved: Quatrelle closed before the PDF was made", path = shown)
            } else {
                tf!("{path}: Quatrelle closed before everything was saved there", path = shown)
            };
            self.session.notice(said, true);
        }
    }

    /// The pages asked for made, to go where `ask` says: those of the document shown, never of one
    /// before it.
    pub(super) fn send_pages(&mut self, page: &mut PrintPage, ask: Ask) {
        if self.ui.files.sending.awaited.is_some() || self.ui.files.sending.preparing.is_some() {
            page.error = Some(tl!("Another document is being sent to the printer").to_string());
            return;
        }
        let Some(shown) = page.preview.shown.clone().filter(|_| page.up_to_date()) else {
            page.error = Some(tl!("The pages aren't ready yet: print once they're shown").to_string());
            return;
        };
        if ask == Ask::Print && !page.has_printer() {
            page.error = Some(tl!("No printer is chosen: pick the one to print on").to_string());
            return;
        }
        let mut picked = match page.picked() {
            Ok(p) => p,
            Err(wrong) => {
                page.error = Some(tl!(wrong).to_string());
                return;
            }
        };
        page.error = None;
        let title = self.printed_name(&page.what);
        let encrypted = matches!(&page.what, What::Mail { open: Some(m), table: false, selected, .. } if m.encrypted && selected.len() < 2);
        let queue = |title: String| if encrypted { NEUTRAL.to_string() } else { title };
        let way = match ask {
            Ask::Print => {
                let mut copies = page.copies.max(1);
                // More than the printer makes by itself are written in the document.
                if page.abilities.as_ref().and_then(|a| a.copies).is_some_and(|most| most < copies) {
                    (picked.copies, picked.two_sided) = (copies, page.sides != Sides::One);
                    copies = 1;
                    if !picked.fits(shown.pages) {
                        page.error = Some(tl!("That's more pages than one document holds: ask for fewer pages, or fewer copies").to_string());
                        return;
                    }
                }
                if page.chosen {
                    self.ui.files.sending.printer = page.printer.clone();
                }
                let sides = page.abilities.as_ref().is_none_or(|a| a.two_sided != Some(false)).then_some(page.sides);
                let job = PrintJob {
                    title: queue(title),
                    pdf: Vec::new(),
                    printer: page.printer.clone(),
                    copies,
                    paper: page.paper_used(),
                    landscape: shown.size.0 > shown.size.1,
                    sides,
                };
                Way::Printer(Box::new(job))
            }
            Ask::Window => Way::Window(queue(title)),
            Ask::Save => Way::Save(title),
            _ => Way::View(title),
        };
        page.sending = matches!(way, Way::Printer(_) | Way::Window(_));
        let stop = Arc::new(AtomicBool::new(false));
        let pages = if picked == Picked::default() {
            // The document shown is the one sent.
            let (tx, rx) = mpsc::channel();
            let _ = tx.send(Ok(Made { pdf: shown.pdf.to_vec(), pages: shown.pages, cut: false, alone: false }));
            rx
        } else {
            let maker = self.session.pdf_maker();
            let stopped = stop.clone();
            self.off_the_window(stop.clone(), move || maker.pages_unless(&shown.doc, &picked, Some(stopped)))
        };
        self.ui.files.sending.preparing = Some(Preparing { pages, way, stop });
    }

    /// What the printer's queue and a file saved call what's printed: a title isn't a path, its
    /// slashes stay, as `_` (issue #468).
    fn printed_name(&self, what: &What) -> String {
        let s = &self.session;
        let name = match what {
            What::Mail { table: true, .. } => crate::view_title(s),
            What::Mail { open: Some(m), selected, .. } if selected.len() < 2 => m.title.clone(),
            What::Mail { selected, .. } => tf!("{n} messages", n = selected.len()),
            What::Calendar { .. } => tl!("Calendar").to_string(),
            What::People { picked: Some(uid), only_picked: true, .. } => s.find_person(uid).map(|p| p.card.display()).unwrap_or_default(),
            What::People { .. } => tl!("Contacts").to_string(),
            What::Tasks { picked: Some(uid), only_picked: true, .. } => s.task_ref(uid).map(|t| t.task.subject.clone()).unwrap_or_default(),
            What::Tasks { .. } => tl!("Tasks").to_string(),
            What::Form { name, .. } => name.clone(),
        };
        let name = if name.trim().is_empty() { tl!("(no title)").to_string() } else { name };
        quatrelle_engine::mime::title_filename(&name).chars().take(80).collect()
    }

    /// The pages to send, once they're made, go where they were asked for.
    pub(super) fn prepared(&mut self, ctx: &egui::Context) {
        let Some(Preparing { pages, .. }) = &self.ui.files.sending.preparing else { return };
        let made = match pages.try_recv() {
            Ok(made) => made,
            Err(mpsc::TryRecvError::Empty) => return ctx.request_repaint_after(POLL),
            Err(mpsc::TryRecvError::Disconnected) => Err(tl!("The pages couldn't be laid out").to_string()),
        };
        let Some(Preparing { way, .. }) = self.ui.files.sending.preparing.take() else { return };
        ctx.request_repaint();
        let way = match way {
            Way::To(to) => return self.write_asked(to, made),
            way => way,
        };
        let pdf = match made {
            // Sent unseen, with nobody told that its end is missing: the page says it.
            Ok(made) if made.cut && self.ui.files.printing.is_some() => {
                let n = quatrelle_engine::print::MAX_PAGES;
                return self.not_printed(&tf!("it has more than {n} pages, and one document holds no more", n = n));
            }
            Ok(made) => made.pdf,
            Err(e) => return self.not_printed(&crate::i18n::error(&e)),
        };
        match way {
            Way::To(_) => {}
            Way::Printer(mut job) => {
                job.pdf = pdf;
                if self.services.print_on(*job) {
                    self.ui.files.sending.awaited = Some(true);
                } else {
                    self.not_printed(tl!("there's no way to a printer from here"));
                }
            }
            Way::Window(title) => {
                if self.services.print(&title, pdf) {
                    self.ui.files.sending.awaited = Some(false);
                } else {
                    self.not_printed(tl!("the system's print window isn't available"));
                }
            }
            Way::Save(name) if self.services.downloads() => {
                self.services.download(&format!("{name}.pdf"), &pdf);
                self.session.notice(tl!("Downloaded as a PDF: print it from the viewer"), false);
            }
            Way::Save(name) => {
                self.ui.files.sending.pdf = Some((name, pdf));
                self.act(Action::SavePrinted);
            }
            Way::View(name) => match self.session.hand_pdf(&name, &pdf) {
                Ok(path) => {
                    if let Err(e) = self.services.open_path(&path) {
                        self.page_error(tf!("The PDF couldn't be opened: {error}", error = e));
                    }
                }
                Err(e) => self.page_error(crate::i18n::error(&e.to_string())),
            },
        }
    }

    /// The pages saved as a PDF where the system's window says.
    pub(crate) fn save_printed(&mut self) {
        let Some(name) = self.ui.files.sending.pdf.as_ref().map(|(n, _)| n.clone()) else { return };
        let Some(path) = self.file_answer_one(FileAsk::Save(format!("{name}.pdf")), Action::SavePrinted) else { return };
        let Some((_, pdf)) = self.ui.files.sending.pdf.take() else { return };
        self.write_pdf(&path, &pdf);
    }

    fn write_pdf(&mut self, path: &std::path::Path, pdf: &[u8]) {
        match std::fs::write(path, pdf) {
            Ok(()) => self.session.notice(tf!("Saved {path}", path = path.display()), false),
            Err(e) => self.page_error(format!("{}: {e}", path.display())),
        }
    }

    /// Said on the print page while it's open, else in the status bar.
    fn page_error(&mut self, said: String) {
        match self.ui.print_page.as_mut() {
            Some(page) => page.error = Some(said),
            None => self.session.notice(said, true),
        }
    }

    /// It couldn't be printed, and why: said on the print page; Quick print opens it, for the
    /// message it was asked for.
    fn not_printed(&mut self, why: &str) {
        // A program's or a server's words, or a driver's.
        let why = short_line(why, WHY_CHARS);
        log::warn!("printing: {why}");
        let said = tf!("It couldn't be printed: {error}", error = why);
        if let Some(page) = self.ui.print_page.as_mut() {
            page.sending = false;
            page.error = Some(said);
            self.ui.files.printing = None;
        } else if let Some(again) = self.ui.files.printing.take() {
            self.ui.files.sending.refused = Some(said.clone());
            self.act(again);
            // Nothing opened (the message is gone): said all the same.
            if self.ui.files.sending.refused.take().is_some() {
                self.session.notice(said, true);
            }
        } else {
            self.session.notice(said, true);
        }
    }

    /// Each frame while the system has a document: once it's answered, printed is said and the
    /// print page goes; Cancel says nothing; a failure says why.
    pub(super) fn print_answers(&mut self, ctx: &egui::Context) {
        if self.ui.files.sending.awaited.is_none() {
            return;
        }
        let Some(outcome) = self.services.take_printed() else {
            ctx.request_repaint_after(ANSWER_POLL);
            return;
        };
        self.ui.files.sending.awaited = None;
        match outcome {
            PrintOutcome::Sent => {
                self.ui.files.printing = None;
                if let Some(page) = self.ui.print_page.as_mut().filter(|p| p.sending) {
                    page.closing = true;
                }
                self.session.notice(tl!("Sent to the printer"), false);
            }
            PrintOutcome::Cancelled => {
                self.ui.files.printing = None;
                if let Some(page) = self.ui.print_page.as_mut() {
                    page.sending = false;
                }
            }
            PrintOutcome::Failed(why) => self.not_printed(&crate::i18n::error(&why)),
            PrintOutcome::Perhaps(why) => {
                log::warn!("printing: it may have gone all the same: {}", short_line(&why, WHY_CHARS));
                self.ui.files.printing = None;
                if let Some(page) = self.ui.print_page.as_mut() {
                    page.sending = false;
                }
                self.page_error(tl!("It may have been printed: look at the printer's queue before you try again").to_string());
            }
        }
        ctx.request_repaint();
    }
    /// As Quatrelle closes: what was asked of a printer goes on to it, its pages still being made
    /// too, and messages saved as `.msg` files are written. True while it isn't there yet; the app waits a moment at most. The system's own print
    /// window isn't waited for: it's the user's to answer.
    pub fn printing_closing(&mut self) -> bool {
        if self.msgs_closing() {
            return true;
        }
        self.make_asked();
        let sending = &mut self.ui.files.sending;
        if let Some(Preparing { pages, way: Way::To(_), .. }) = &sending.preparing {
            let made = match pages.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return true,
                Ok(made) => made,
                Err(mpsc::TryRecvError::Disconnected) => Err(tl!("The pages couldn't be laid out").to_string()),
            };
            if let Some(Preparing { way: Way::To(to), .. }) = sending.preparing.take() {
                let (path, handed, id) = (to.path.clone(), to.handed, to.id);
                self.write_asked(to, made);
                let sending = &mut self.ui.files.sending;
                if !handed && sending.saved.iter().any(|(n, saved)| *n == id && saved.is_err()) {
                    log::warn!("saving a PDF: Quatrelle closes without it");
                    sending.unsaved.push(path);
                }
            }
            return !self.session.pdfs_asked.is_empty();
        }
        if let Some(Preparing { pages, way: Way::Printer(_), .. }) = &sending.preparing {
            let made = match pages.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return true,
                made => made,
            };
            let Some(Preparing { way: Way::Printer(mut job), .. }) = sending.preparing.take() else { return false };
            let Ok(Ok(made)) = made else {
                log::warn!("printing: closed before its pages could be made");
                return false;
            };
            job.pdf = made.pdf;
            if !self.services.print_on(*job) {
                return false;
            }
            self.ui.files.sending.awaited = Some(true);
        }
        if self.ui.files.sending.awaited != Some(true) {
            return false;
        }
        match self.services.take_printed() {
            None => true,
            Some(outcome) => {
                self.ui.files.sending.awaited = None;
                if let PrintOutcome::Failed(why) | PrintOutcome::Perhaps(why) = outcome {
                    log::warn!("printing, as Quatrelle closed: {}", short_line(&why, WHY_CHARS));
                }
                false
            }
        }
    }
}
