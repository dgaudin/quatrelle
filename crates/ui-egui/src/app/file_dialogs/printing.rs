// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Printing: File › Print (Ctrl+P) opens the print page (`panes/print.rs`) on what's shown — the
//! message read or those selected, the list, the calendar's days, people, tasks, what a form
//! holds — and this makes its document, its pages and what it sends, off the window's thread.
//!
//! What's chosen there goes three ways: to the printer (`Services::print_on`), to the system's own
//! print window where there's one (`Services::print`), or to a PDF, saved or opened in its viewer.
//! The pages asked for alone are written in the document that goes, so they're the same whatever
//! prints them. Quick print sends the message read to the default printer at once, nothing asked;
//! refused, the print page opens and says why.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

use super::*;
use crate::backstage::{Backstage, Page};
use crate::panes::print::attached::{self, Attached};
use crate::panes::print::preview::Done;
use crate::panes::print::{Ask, Memo, Place, PrintPage, What};
use crate::services::{PrintJob, Printers, Sides};
use quatrelle_engine::PdfMaker;
use quatrelle_engine::print::{Doc, Made, Picked};

mod sending;
mod window;

/// What an open form holds, saved or not, as Outlook prints an open form: the print command
/// (`event.exportPdf`, `contact.exportPdf`) with the fields its Save would send.
#[derive(Clone, Debug, PartialEq)]
pub struct PrintForm {
    pub name: String,
    pub id: &'static str,
    pub params: Value,
}

/// Where the pages made to be sent go.
#[derive(Clone, Debug)]
enum Way {
    /// To a printer; the document is put in once it's made.
    Printer(Box<PrintJob>),
    /// To the system's print window, under this title.
    Window(String),
    /// Saved, or opened in the viewer, under this name.
    Save(String),
    View(String),
}

/// What printing has under way.
#[derive(Default)]
pub(crate) struct Sending {
    /// The document the print page shows, being made.
    making: Option<(mpsc::Receiver<Result<Made, String>>, (f32, f32), Arc<AtomicBool>)>,
    /// The pages to send, being made.
    preparing: Option<(mpsc::Receiver<Result<Vec<u8>, String>>, Way)>,
    /// Handed to the system: its answer is awaited. True for one asked without the print page.
    awaited: Option<bool>,
    /// The printer chosen last, for the next time the page opens.
    printer: Option<String>,
    /// A PDF to save, while the system asks where; its name.
    pdf: Option<(String, Vec<u8>)>,
    /// Why Quick print failed, for the page it opens.
    refused: Option<String>,
}

/// How often, at most, the window looks for an answer while something is under way.
const POLL: std::time::Duration = std::time::Duration::from_millis(60);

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

    /// File › Print (Ctrl+P) in the main window: what the module shows.
    pub(crate) fn print(&mut self) {
        let s = &self.session;
        let what = match s.module {
            Module::Mail => {
                let selected = s.own_messages();
                let selected = if selected.len() > 1 { selected } else { Vec::new() };
                let open = self.memo_open();
                // Nothing to print whole: the list.
                let table = open.is_none() && selected.is_empty();
                if table && s.list.is_empty() {
                    return self.session.notice(tl!("There's nothing to print here"), true);
                }
                What::Mail { open, selected, table, only_selected: false }
            }
            Module::Calendar => match s.calendar_print_of(&json!({})) {
                Ok((from, to, style)) => {
                    let day = quatrelle_engine::model::dates::day_string;
                    What::Calendar { from: day(from), to: day(to - 1), style }
                }
                Err(e) => return self.session.notice(e.to_string(), true),
            },
            Module::People => What::People {
                listed: crate::panes::people::shown(s, &self.ui).iter().map(|p| p.card.uid.clone()).collect(),
                picked: self.ui.person.clone().filter(|uid| s.find_person(uid).is_some()),
                only_picked: false,
            },
            Module::Tasks => {
                let t = &self.ui.tasks;
                let picked = t.selected.clone().filter(|uid| s.task_ref(uid).is_some());
                What::Tasks { list: (t.list.clone(), t.query.clone(), t.completed), picked, only_picked: false }
            }
            _ => return,
        };
        self.open_print(Place::Main, what);
    }

    /// File › Print as a command at start-up opens it (`--cmd ui.print`), on `style`, with the
    /// attachments (`files`) and every choice of the page setup shown (`more`) when it says so.
    pub fn open_print_page(&mut self, v: &Value) {
        self.act(Action::Print);
        let Some(page) = self.ui.print_page.as_mut() else { return };
        let yes = |k: &str| v.get(k).and_then(Value::as_bool).unwrap_or(false);
        page.files = yes("files");
        page.show_every_choice(yes("more"));
        match (&mut page.what, v.get("style").and_then(Value::as_str)) {
            (What::Mail { table, .. }, Some("table")) => *table = true,
            (What::Calendar { style, .. }, Some(code)) => *style = quatrelle_engine::CalStyle::from_code(code).unwrap_or(*style),
            _ => {}
        }
    }

    /// The message read, as it's printed now.
    fn memo_open(&self) -> Option<Memo> {
        let r = self.session.reading.as_ref()?;
        let doc = self.session.message_doc().ok()?;
        let files = r.parsed.as_ref()?.attachments.iter().filter(|a| !a.inline).map(|a| a.name.clone()).collect();
        Some(Memo { key: r.key.clone(), doc: Arc::new(doc), files })
    }

    /// Print in the own window of the message `key`, which stands in as the one read: there.
    pub(crate) fn print_in_window(&mut self, key: &MessageKey) {
        // Its window gone meanwhile (Quick print refused late): in the main one, which reads it.
        if !self.session.windows.iter().any(|w| w.key == *key) {
            return self.print();
        }
        let Some(open) = self.memo_open() else { return self.quietly_refused() };
        self.open_print(Place::Message(key.clone()), What::Mail { open: Some(open), selected: Vec::new(), table: false, only_selected: false });
    }

    /// Why the message read can't be printed.
    fn quietly_refused(&mut self) {
        if let Err(e) = self.session.message_doc() {
            self.session.notice(e.to_string(), true);
        }
    }

    /// Print what an open form holds, in a window beside it.
    pub(crate) fn print_form(&mut self, f: PrintForm) {
        let at = if self.ui.own_windows { Place::Apart } else { Place::Main };
        self.open_print(at, What::Form { name: f.name, id: f.id, params: f.params });
    }

    fn open_print(&mut self, at: Place, what: What) {
        self.paper_for_pdfs();
        let mut page = PrintPage::new(at, what);
        page.downloads = self.services.downloads();
        page.window = self.services.has_print_window();
        page.printers = self.services.printers(false);
        page.error = self.ui.files.sending.refused.take();
        if page.at == Place::Main {
            self.ui.backstage = Some(Backstage::new(Page::Print));
            self.ui.focus_main |= page.error.is_some();
        }
        self.ui.files.sending.making = None;
        self.ui.print_page = Some(Box::new(page));
    }

    /// `make` done on the printing thread (here, where there's none), its result to come.
    fn off_the_window<T: Send + 'static>(&mut self, stop: Arc<AtomicBool>, make: impl FnOnce() -> T + Send + 'static) -> mpsc::Receiver<T> {
        let (tx, rx) = mpsc::channel();
        let stopped = stop.clone();
        let run = Box::new(move || {
            if !stopped.load(Ordering::Relaxed) {
                let _ = tx.send(make());
            }
        });
        if let Err(work) = self.services.background(Lane::Printing, Work { run, cancelled: stop, first: false }) {
            (work.run)();
        }
        rx
    }

    /// Each frame: what's under way for the print page and the printer goes on.
    pub(crate) fn printing_goes_on(&mut self, ctx: &egui::Context) {
        self.print_answers(ctx);
        self.prepared(ctx);
        let Some(mut page) = self.ui.print_page.take() else { return };
        // Its place gone (the File page left, the message's window closed), it goes too.
        let there = match &page.at {
            Place::Main => self.ui.backstage.as_ref().is_some_and(|b| b.page == Page::Print),
            Place::Message(key) => self.session.windows.iter().any(|w| w.key == *key),
            Place::Apart => true,
        };
        if page.closing || !there {
            if page.at == Place::Main && self.ui.backstage.as_ref().is_some_and(|b| b.page == Page::Print) {
                self.ui.backstage = None;
            }
            ctx.request_repaint();
            return;
        }
        // Known a little after it's asked, on a desktop that has one.
        page.window = self.services.has_print_window();
        self.follow_printers(&mut page);
        self.follow_setup(&mut page);
        self.follow_files(&mut page);
        self.make_document(&mut page);
        self.draw_pages(&mut page, ctx);
        if let Some(ask) = page.ask.take() {
            self.answer_page(&mut page, ask);
        }
        let asking = page.printers == Printers::Asking || page.printer.is_some() && page.abilities.is_none();
        if asking || self.ui.files.sending.making.is_some() || matches!(page.attached, Attached::Making(..)) {
            ctx.request_repaint_after(POLL);
        }
        self.ui.print_page = Some(page);
    }

    /// The printers once they're known: the one chosen last, or the default one; and what the
    /// one chosen can do.
    fn follow_printers(&mut self, page: &mut PrintPage) {
        if page.printers == Printers::Asking {
            page.printers = self.services.printers(false);
        }
        if let Printers::Found(list) = &page.printers
            && page.printer.as_ref().is_none_or(|p| !list.iter().any(|x| x.id == *p))
        {
            let last = self.ui.files.sending.printer.as_ref().and_then(|p| list.iter().find(|x| x.id == *p));
            page.printer =
                last.or_else(|| list.iter().find(|p| p.default)).or_else(|| list.first().filter(|_| list.len() == 1)).map(|p| p.id.clone());
            page.abilities = None;
        }
        if page.abilities.is_none()
            && let Some(id) = &page.printer
        {
            let paper = page.paper_used();
            page.abilities = self.services.printer_abilities(id);
            page.changed |= page.paper_used() != paper;
            if page.abilities.as_ref().and_then(|a| a.two_sided) == Some(false) {
                page.sides = Sides::One;
            }
        }
    }

    /// The page setup kept for the style shown, and the system's paper.
    fn follow_setup(&mut self, page: &mut PrintPage) {
        self.paper_for_pdfs();
        let (setup, paper) = (self.session.prefs.print_setups.of(page.what.style()), self.session.print_paper);
        if page.setup != setup || page.paper != paper {
            (page.setup, page.paper, page.changed) = (setup, paper, true);
        }
        let language = i18n::current().code();
        if page.language != language {
            (page.language, page.changed) = (language, true);
        }
    }

    /// The message's attachments made pages, once they're asked for.
    fn follow_files(&mut self, page: &mut PrintPage) {
        if !page.files {
            return;
        }
        match &page.attached {
            Attached::None => {
                let Some(key) = page.what.with_files().map(|m| m.key.clone()) else { return };
                let files = match self.files_of(&key) {
                    Ok(files) => files,
                    Err(e) => {
                        page.files = false;
                        page.error = Some(crate::i18n::error(&e));
                        return;
                    }
                };
                let (fonts, stop) = (self.ui.fonts.clone(), Arc::new(AtomicBool::new(false)));
                let stopped = stop.clone();
                let rx = self.off_the_window(stop.clone(), move || attached::make(files, &fonts, &stopped));
                page.attached = Attached::Making(stop, rx);
            }
            Attached::Making(_, rx) => match rx.try_recv() {
                Ok(made) => (page.attached, page.changed) = (Attached::Made(made), true),
                Err(mpsc::TryRecvError::Empty) => {}
                // What drew them broke down: none is printed, and that's said.
                Err(mpsc::TryRecvError::Disconnected) => {
                    page.files = false;
                    page.attached = Attached::None;
                    page.error = Some(tl!("The attachments couldn't be made ready to print").to_string());
                }
            },
            Attached::Made(_) => {}
        }
    }

    /// The files attached to the message `key`, read in the reading pane or in a window.
    fn files_of(&mut self, key: &MessageKey) -> Result<Vec<quatrelle_engine::PrintFile>, String> {
        if self.session.reading.as_ref().is_some_and(|r| r.key == *key) {
            return self.session.print_files().map_err(|e| e.to_string());
        }
        let mut files = Err(tl!("The message isn't open any more").to_string());
        self.in_window(key.clone(), |app, _| files = app.session.print_files().map_err(|e| e.to_string()));
        files
    }

    /// The document made again when something in it changed, and taken once it's made.
    fn make_document(&mut self, page: &mut PrintPage) {
        if page.changed {
            page.changed = false;
            if let Some((_, _, stop)) = self.ui.files.sending.making.take() {
                stop.store(true, Ordering::Relaxed);
            }
            match self.document(page) {
                Ok(doc) => {
                    let (maker, size) = (self.session.pdf_maker(), doc.setup.size());
                    let stop = Arc::new(AtomicBool::new(false));
                    let rx = self.off_the_window(stop.clone(), move || maker.pages(&doc, &Picked::default()));
                    self.ui.files.sending.making = Some((rx, size, stop));
                }
                Err(e) => {
                    page.preview.shown = None;
                    page.broken = Some(crate::i18n::error(&e));
                }
            }
        }
        let Some((rx, size, _)) = &self.ui.files.sending.making else { return };
        match rx.try_recv() {
            Ok(Ok(made)) => page.preview.show(made.pdf, made.pages, *size),
            Ok(Err(e)) => page.broken = Some(crate::i18n::error(&e)),
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => page.broken = Some(tl!("The pages couldn't be laid out").to_string()),
        }
        self.ui.files.sending.making = None;
    }

    /// The document the page prints, as it's set up.
    fn document(&self, page: &mut PrintPage) -> Result<Doc, String> {
        let s = &self.session;
        page.broken = None;
        page.left_out = 0;
        let mut doc = match &page.what {
            What::Mail { table: true, only_selected, selected, .. } => s.list_doc((*only_selected).then_some(selected.as_slice())),
            What::Mail { selected, .. } if selected.len() > 1 => {
                let (doc, left) = s.memos(selected).map_err(|e| e.to_string())?;
                page.left_out = left;
                doc
            }
            // As it was when it was asked for, once the reading pane has gone on.
            What::Mail { open: Some(m), .. } => match s.message_doc().ok().filter(|_| s.reading.as_ref().is_some_and(|r| r.key == m.key)) {
                Some(now) => now,
                None => (*m.doc).clone(),
            },
            What::Mail { .. } => return Err("open a message first".into()),
            What::Calendar { from, to, style } => {
                s.printout("calendar.exportPdf", &json!({"from": from, "to": to, "style": style.code()})).map_err(|e| e.to_string())?
            }
            What::People { picked: Some(uid), only_picked: true, .. } => {
                s.printout("contact.exportPdf", &json!({"uid": uid})).map_err(|e| e.to_string())?
            }
            What::People { listed, .. } => s.people_doc(listed),
            What::Tasks { picked: Some(uid), only_picked: true, .. } => {
                s.printout("task.exportPdf", &json!({"uid": uid})).map_err(|e| e.to_string())?
            }
            What::Tasks { list: (list, query, completed), .. } => s.tasks_doc(list, query, *completed),
            What::Form { id, params, .. } => s.printout(id, params).map_err(|e| e.to_string())?,
        };
        doc.setup = s.setup_as(&page.setup, &doc.title);
        doc.setup.paper = page.paper_used();
        // Only with the message by itself: not after the list, once that's chosen.
        if page.files
            && page.what.with_files().is_some()
            && let Attached::Made(made) = &page.attached
        {
            doc.blocks.extend(made.blocks.iter().cloned());
        }
        Ok(doc)
    }

    /// The pages on screen drawn on the printing thread, those done taken.
    fn draw_pages(&mut self, page: &mut PrintPage, ctx: &egui::Context) {
        if page.preview.take_done(ctx) {
            ctx.request_repaint();
        }
        let wanted = std::mem::take(&mut page.preview.wanted);
        let Some(shown) = page.preview.shown.clone().filter(|_| !wanted.is_empty()) else { return };
        let limit = ctx.input(|i| i.max_texture_side).try_into().unwrap_or(u32::MAX);
        for (n, px) in wanted {
            let (pdf, version, fonts) = (shown.pdf.clone(), shown.version, self.ui.fonts.clone());
            let (tx, stale, ctx) = (page.preview.done.0.clone(), page.preview.stale.clone(), ctx.clone());
            let stop = stale.clone();
            let run = Box::new(move || {
                if stale.load(Ordering::Relaxed) {
                    return;
                }
                let picture = crate::thumbs::pdf_page(&pdf, n, crate::thumbs::Fit::Width(px), limit, fonts).map(|(img, _)| img);
                let _ = tx.send(Done { page: n, px, version, picture });
                ctx.request_repaint();
            });
            if let Err(work) = self.services.background(Lane::Printing, Work { run, cancelled: stop, first: false }) {
                (work.run)();
            }
        }
        ctx.request_repaint_after(POLL);
    }

    /// What the page asked for.
    fn answer_page(&mut self, page: &mut PrintPage, ask: Ask) {
        match ask {
            Ask::Printers => {
                page.printers = self.services.printers(true);
                page.abilities = None;
            }
            Ask::Stop => {
                self.ui.files.sending.preparing = None;
                self.services.stop_printing();
                page.sending = self.ui.files.sending.awaited.is_some();
            }
            Ask::Print | Ask::Window | Ask::Save | Ask::View => self.send_pages(page, ask),
        }
    }
}
