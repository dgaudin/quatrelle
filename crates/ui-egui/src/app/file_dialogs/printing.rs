// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Printing the message read (Ctrl+P, ⋯ › Print, File › Print) through the system's print
//! window, without waiting: its PDF, the one Save as PDF writes, is handed over, and nothing is
//! saved first. Where there's no print window (a desktop without the print portal, Windows,
//! macOS), or it fails, the PDF is saved where asked and opened in the viewer to print from
//! there, as Print did before, and the status bar says why.
//!
//! Quick print hands it to the default printer at once where the system has a way
//! (`Services::print_now`), else asks as Print does. Calendar, People and Tasks print the same
//! way (upstream issue #329): File › Print there (Ctrl+P) asks what, as Outlook's print page
//! does (the calendar's style and days; the list, or the one picked), and the engine's print
//! commands make the PDF. An event's or a contact's form prints what it holds, saved or not.

use super::*;
use crate::dialogs::PrintForm;
use quatrelle_engine::CalStyle;

/// Most numbered folders a print preview is tried in, while the viewer still has the last one
/// open (Windows won't write over it).
const PRINT_COPIES: usize = 20;

/// Something of Calendar, People or Tasks to print.
#[derive(Clone, Debug, PartialEq)]
pub enum PrintWhat {
    /// The calendar's days `from` to `to` (`YYYY-MM-DD`, the last one printed too) in a style.
    Calendar { from: String, to: String, style: CalStyle },
    /// People as a list: these (uids), in this order.
    People(Vec<String>),
    /// A contact's details (its uid).
    Contact(String),
    /// A My Tasks list as it's shown: its id, its search, the completed ones too or not.
    Tasks { list: String, query: String, completed: bool },
    /// A task's details (its uid).
    Task(String),
    /// What an open form holds, saved or not, as Outlook prints an open form: the print command
    /// (`event.exportPdf`, `contact.exportPdf`) with the fields its Save would send.
    Form { name: String, id: &'static str, params: Value },
}

impl MailApp {
    /// PDFs on the system's paper (upstream issue #329: always A4, Letter's users' pages scaled
    /// down), asked for as each is made until it's known (it's read off the window's thread).
    pub(crate) fn paper_for_pdfs(&mut self) {
        if !self.ui.files.paper_known
            && let Some(p) = self.services.paper()
        {
            self.ui.files.paper_known = true;
            self.session.print_paper = p;
        }
    }

    /// Print the open message: its PDF to the system's print window, else [`Self::print_as_pdf`].
    pub(crate) fn print(&mut self) {
        // Its print window is open already: that one prints.
        if self.ui.files.printing.is_some() {
            return;
        }
        let pdf = match self.session.message_pdf() {
            Ok(pdf) => pdf,
            Err(e) => return self.session.notice(e.to_string(), true),
        };
        if self.services.print(&self.message_file_name(), pdf) {
            self.ui.files.printing = Some(self.where_asked(Action::PrintAsPdf));
        } else {
            self.print_as_pdf();
        }
    }

    /// Quick print: the open message at once on the default printer, where the system has a way
    /// (else as Print). Refused there (no default printer, say), the print window asks.
    pub(crate) fn quick_print(&mut self) {
        if self.ui.files.printing.is_some() {
            return;
        }
        let pdf = match self.session.message_pdf() {
            Ok(pdf) => pdf,
            Err(e) => return self.session.notice(e.to_string(), true),
        };
        if self.services.print_now(&self.message_file_name(), pdf) {
            self.ui.files.printing = Some(self.where_asked(Action::Print));
        } else {
            self.print();
        }
    }

    /// File › Print (Ctrl+P): in Calendar, People and Tasks the window that asks what to print;
    /// in Mail the open message.
    pub(crate) fn print_ask(&mut self) {
        let s = &self.session;
        let form = match s.module {
            Module::Calendar => match s.calendar_print_of(&json!({})) {
                Ok((from, to, style)) => PrintForm::calendar(from, to - 1, style),
                Err(e) => return self.session.notice(e.to_string(), true),
            },
            Module::People => {
                let listed = crate::panes::people::shown(s, &self.ui).iter().map(|p| p.card.uid.clone()).collect();
                let picked = self.ui.person.clone().filter(|uid| s.find_person(uid).is_some());
                PrintForm::people(listed, picked)
            }
            Module::Tasks => {
                let t = &self.ui.tasks;
                let picked = t.selected.clone().filter(|uid| s.find_task(uid).is_some());
                PrintForm::tasks(&t.list, &t.query, t.completed, picked)
            }
            Module::Mail => return self.act(Action::Print),
            _ => return,
        };
        self.ui.dialog = Some(Dialog::Print(Box::new(form)));
    }

    /// What `what` is printed as: its file's name, and the command that writes it, with its params.
    fn print_command(&self, what: &PrintWhat) -> (String, &'static str, Value) {
        let s = &self.session;
        let (name, id, params) = match what {
            PrintWhat::Calendar { from, to, style } => {
                (tl!("Calendar").to_string(), "calendar.exportPdf", json!({"from": from, "to": to, "style": style.code()}))
            }
            PrintWhat::People(uids) => (tl!("Contacts").to_string(), "people.exportPdf", json!({"uids": uids})),
            PrintWhat::Contact(uid) => {
                let name = s.find_person(uid).map(|p| p.card.display()).unwrap_or_default();
                (name, "contact.exportPdf", json!({"uid": uid}))
            }
            PrintWhat::Tasks { list, query, completed } => {
                (tl!("Tasks").to_string(), "tasks.exportPdf", json!({"list": list, "query": query, "completed": completed}))
            }
            PrintWhat::Task(uid) => (s.find_task(uid).map(|t| t.task.subject).unwrap_or_default(), "task.exportPdf", json!({"uid": uid})),
            PrintWhat::Form { name, id, params } => (name.clone(), *id, params.clone()),
        };
        let name = quatrelle_engine::mime::sanitize_filename(if name.trim().is_empty() { "Quatrelle" } else { &name });
        (name.chars().take(80).collect(), id, params)
    }

    /// `what` printed through the system's print window, as Print prints a message (else saved
    /// and opened in the viewer); in the browser, downloaded as a PDF.
    pub(crate) fn print_item(&mut self, what: PrintWhat) {
        if self.ui.files.printing.is_some() {
            return;
        }
        let (name, id, params) = self.print_command(&what);
        let pdf = match self.session.printout(id, &params).and_then(|doc| self.session.pdf_of(&doc)) {
            Ok(pdf) => pdf,
            Err(e) => return self.session.notice(e.to_string(), true),
        };
        if self.services.downloads() {
            self.services.download(&format!("{name}.pdf"), &pdf);
            return self.session.notice(tl!("Downloaded as a PDF: print it from the viewer"), false);
        }
        if self.services.print(&name, pdf) {
            self.ui.files.printing = Some(Action::PrintItemAsPdf(what));
        } else {
            self.print_item_as_pdf(what);
        }
    }

    /// `what` as a PDF, saved where asked, then opened to print from the viewer.
    pub(crate) fn print_item_as_pdf(&mut self, what: PrintWhat) {
        let (name, id, mut params) = self.print_command(&what);
        let Some(path) = self.file_answer_one(FileAsk::Save(format!("{name}.pdf")), Action::PrintItemAsPdf(what)) else { return };
        params["path"] = json!(path.to_string_lossy());
        match self.session.run(id, &params) {
            Ok(_) => match self.services.open_path(&path) {
                Ok(()) => self.session.notice(tl!("The system's print window isn't available: opened as a PDF, print it from the viewer"), false),
                Err(e) => self.session.notice(tf!("The PDF couldn't be opened: {error}", error = e), true),
            },
            Err(e) => self.session.notice(e.to_string(), true),
        }
    }

    /// Print preview (issue #323): the open message as it prints, opened in the PDF viewer to
    /// look over and print from there, whatever the system's printing can do. Its PDF goes to
    /// the scratch folder, never asked where to save; in the browser, downloaded.
    pub(crate) fn print_preview(&mut self) {
        if self.services.downloads() {
            let pdf = match self.session.message_pdf() {
                Ok(pdf) => pdf,
                Err(e) => return self.session.notice(e.to_string(), true),
            };
            self.services.download(&format!("{}.pdf", self.message_file_name()), &pdf);
            return self.session.notice(tl!("Downloaded as a PDF: look it over in the viewer"), false);
        }
        let name = quatrelle_engine::mime::sanitize_filename(&format!("{}.pdf", self.message_file_name()));
        let Some(dir) = quatrelle_engine::store::scratch_dir("print") else {
            return self.session.notice(tl!("There's no folder to put the print preview in"), true);
        };
        // The viewer may still have the last preview open (Windows won't write over it): a
        // numbered folder beside it, under the same name, as an attachment opened again does.
        // The PDF is handed to the viewer, not saved by the user: written read-only.
        let mut path = dir.join(&name);
        let mut written = self.session.run("message.exportPdf", &json!({"path": path.to_string_lossy(), "handed": true}));
        for n in 1..PRINT_COPIES {
            if written.is_ok() {
                break;
            }
            // The numbered folder is made for the occasion (one already there doesn't stop the
            // next preview) and is the user's alone, like the folder the files are handed in.
            let sub = dir.join(n.to_string());
            if sub.is_dir() || std::fs::create_dir_all(&sub).is_ok() {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o700)).ok();
                }
                path = sub.join(&name);
                written = self.session.run("message.exportPdf", &json!({"path": path.to_string_lossy(), "handed": true}));
            }
        }
        match written {
            Ok(_) => {
                if let Err(e) = self.services.open_path(&path) {
                    self.session.notice(tf!("The PDF couldn't be opened: {error}", error = e), true);
                }
            }
            Err(e) => self.session.notice(e.to_string(), true),
        }
    }

    /// The open message as a PDF, saved where asked, then opened to print from the viewer.
    pub(crate) fn print_as_pdf(&mut self) {
        let Some(path) = self.file_answer_one(FileAsk::Save(format!("{}.pdf", self.message_file_name())), Action::PrintAsPdf) else { return };
        match self.session.run("message.exportPdf", &json!({"path": path.to_string_lossy()})) {
            Ok(_) => match self.services.open_path(&path) {
                Ok(()) => self.session.notice(tl!("The system's print window isn't available: opened as a PDF, print it from the viewer"), false),
                Err(e) => self.session.notice(tf!("The PDF couldn't be opened: {error}", error = e), true),
            },
            Err(e) => self.session.notice(e.to_string(), true),
        }
    }

    /// Each frame while the print window is open: once it's answered, printed is said, Cancel
    /// says nothing, and a failure falls back on the viewer; until then the window looks again
    /// shortly.
    pub(crate) fn print_answers(&mut self, ctx: &egui::Context) {
        if self.ui.files.printing.is_none() {
            return;
        }
        let Some(outcome) = self.services.take_printed() else {
            ctx.request_repaint_after(ANSWER_POLL);
            return;
        };
        let Some(fallback) = self.ui.files.printing.take() else { return };
        match outcome {
            PrintOutcome::Sent => self.session.notice(tl!("Sent to the printer"), false),
            PrintOutcome::Cancelled => {}
            PrintOutcome::Failed(why) => {
                log::warn!("the system's print window failed ({why}): the PDF opens in the viewer");
                self.act(fallback);
            }
        }
        ctx.request_repaint();
    }
}
