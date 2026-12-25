// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What's chosen on the print page sent where it goes — a printer, the system's print window, a PDF
//! saved or opened in its viewer — and Quick print.

use super::*;

impl MailApp {
    /// Quick print: the open message at once on the default printer, where the system has a way
    /// (else the print page). Refused there (no default printer, say), the page opens and says so.
    pub(crate) fn quick_print(&mut self) {
        if self.ui.files.sending.awaited.is_some() || self.ui.files.sending.preparing.is_some() {
            return self.session.notice(tl!("Another document is being sent to the printer"), true);
        }
        let doc = match self.session.message_doc() {
            Ok(doc) => doc,
            Err(e) => return self.session.notice(e.to_string(), true),
        };
        if self.services.printers(false) == Printers::NoWay {
            return self.act(Action::Print);
        }
        let job = PrintJob {
            title: self.message_file_name(),
            pdf: Vec::new(),
            printer: None,
            copies: 1,
            paper: doc.setup.paper,
            landscape: doc.setup.landscape,
            sides: None,
        };
        let maker = self.session.pdf_maker();
        let rx = self.off_the_window(Arc::default(), move || maker.pages(&doc, &Picked::default()).map(|m| m.pdf));
        self.ui.files.sending.preparing = Some((rx, Way::Printer(Box::new(job))));
        // Refused, the page opens for the message it was, in its window.
        self.ui.files.sending.awaited = None;
        self.ui.files.printing = Some(self.where_asked(Action::Print));
    }

    /// The pages asked for made, to go where `ask` says.
    pub(super) fn send_pages(&mut self, page: &mut PrintPage, ask: Ask) {
        if self.ui.files.sending.awaited.is_some() || self.ui.files.sending.preparing.is_some() {
            page.error = Some(tl!("Another document is being sent to the printer").to_string());
            return;
        }
        let Some(shown) = page.preview.shown.clone() else { return };
        let mut picked = match page.picked() {
            Ok(p) => p,
            Err(wrong) => {
                page.error = Some(tl!(wrong).to_string());
                return;
            }
        };
        page.error = None;
        let title = self.printed_name(&page.what);
        let way = match ask {
            Ask::Print => {
                let mut copies = page.copies.max(1);
                // More than the printer makes by itself are written in the document.
                if page.abilities.as_ref().and_then(|a| a.copies).is_some_and(|most| most < copies) {
                    (picked.copies, picked.two_sided) = (copies, page.sides != Sides::One);
                    copies = 1;
                }
                self.ui.files.sending.printer = page.printer.clone();
                let sides = page.abilities.as_ref().is_none_or(|a| a.two_sided != Some(false)).then_some(page.sides);
                let job = PrintJob {
                    title,
                    pdf: Vec::new(),
                    printer: page.printer.clone(),
                    copies,
                    paper: page.paper_used(),
                    landscape: shown.size.0 > shown.size.1,
                    sides,
                };
                Way::Printer(Box::new(job))
            }
            Ask::Window => Way::Window(title),
            Ask::Save => Way::Save(title),
            _ => Way::View(title),
        };
        page.sending = matches!(way, Way::Printer(_) | Way::Window(_));
        let rx = if picked == Picked::default() {
            // The document shown is the one sent.
            let (tx, rx) = mpsc::channel();
            let _ = tx.send(Ok(shown.pdf.to_vec()));
            rx
        } else {
            match self.document(page) {
                Ok(doc) => {
                    let maker: PdfMaker = self.session.pdf_maker();
                    self.off_the_window(Arc::default(), move || maker.pages(&doc, &picked).map(|m| m.pdf))
                }
                Err(e) => {
                    page.sending = false;
                    page.error = Some(crate::i18n::error(&e));
                    return;
                }
            }
        };
        self.ui.files.sending.preparing = Some((rx, way));
    }

    /// What the printer's queue and a file saved call what's printed: a title isn't a path, its
    /// slashes stay, as `_` (issue #468).
    fn printed_name(&self, what: &What) -> String {
        let s = &self.session;
        let name = match what {
            What::Mail { table: true, .. } => crate::view_title(s),
            What::Mail { open: Some(m), selected, .. } if selected.len() < 2 => m.doc.title.clone(),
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
        let Some((rx, _)) = &self.ui.files.sending.preparing else { return };
        let made = match rx.try_recv() {
            Ok(made) => made,
            Err(mpsc::TryRecvError::Empty) => return ctx.request_repaint_after(POLL),
            Err(mpsc::TryRecvError::Disconnected) => Err(tl!("The pages couldn't be laid out").to_string()),
        };
        let Some((_, way)) = self.ui.files.sending.preparing.take() else { return };
        ctx.request_repaint();
        let pdf = match made {
            Ok(pdf) => pdf,
            Err(e) => return self.not_printed(&crate::i18n::error(&e)),
        };
        match way {
            Way::Printer(mut job) => {
                job.pdf = pdf;
                if self.services.print_on(*job) {
                    self.ui.files.sending.awaited = Some(self.ui.files.printing.is_some());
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
        match std::fs::write(&path, &pdf) {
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
            PrintOutcome::Failed(why) => self.not_printed(&why),
        }
        ctx.request_repaint();
    }
}
