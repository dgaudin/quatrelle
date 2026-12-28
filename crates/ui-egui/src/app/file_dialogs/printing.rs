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
use crate::panes::print::{Ask, Memo, MemosOf, Place, PrintPage, What};
use crate::services::{PrintJob, Printers, Sides};
use quatrelle_engine::print::{Doc, Made, Picked};
use quatrelle_engine::{FilesWork, MemosWork, PageMarks, PageSetup, Paper, PdfMaker};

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
    /// Written there: Save as PDF, which asked where first, or a command.
    To(ToFile),
}

/// A PDF to write.
#[derive(Clone, Debug)]
struct ToFile {
    path: PathBuf,
    /// For a viewer, not the user's own.
    handed: bool,
    /// Which one asked for it is ([`quatrelle_engine::PdfAsked`]).
    id: u64,
}

/// The pages to send, being made: where they go, and what gives them up.
struct Preparing {
    pages: mpsc::Receiver<Result<Made, String>>,
    way: Way,
    stop: Arc<AtomicBool>,
}

/// What printing has under way.
#[derive(Default)]
pub(crate) struct Sending {
    /// The document the print page shows, being made.
    making: Option<(mpsc::Receiver<Result<Laid, String>>, Arc<AtomicBool>)>,
    /// The pages to send, being made.
    preparing: Option<Preparing>,
    /// What came of the PDFs commands asked for, for the agents that wait for them.
    saved: Vec<(u64, Result<Value, String>)>,
    /// The files asked for that closing left unwritten, told at the next start.
    unsaved: Vec<PathBuf>,
    /// Handed to the system: its answer is awaited. True for one on its way to a printer, false
    /// for the system's print window.
    awaited: Option<bool>,
    /// The printer picked last by hand, for the next time the page opens.
    printer: Option<String>,
    /// A PDF to save, while the system asks where; its name.
    pdf: Option<(String, Vec<u8>)>,
    /// Why Quick print failed, for the page it opens.
    refused: Option<String>,
}

impl Sending {
    /// What's being made for the page is of no use any more.
    fn stop_making(&mut self) {
        if let Some((_, stop)) = self.making.take() {
            stop.store(true, Ordering::Relaxed);
        }
    }

    /// Nor are the pages made to be saved or viewed from the page.
    fn stop_preparing(&mut self) {
        if let Some(p) = self.preparing.take_if(|p| matches!(p.way, Way::Save(_) | Way::View(_))) {
            p.stop.store(true, Ordering::Relaxed);
        }
    }
}

/// Quatrelle closes: nothing goes on being made for it.
impl Drop for Sending {
    fn drop(&mut self) {
        self.stop_making();
        if let Some(p) = &self.preparing {
            p.stop.store(true, Ordering::Relaxed);
        }
    }
}

/// What the print page's document is made from.
enum Source {
    /// Made here: short work.
    Here(Box<Doc>),
    /// The messages read for the document shown, laid out again, and how many are left out.
    Read(Arc<Doc>, usize),
    /// Messages still to be read.
    Memos(Box<MemosWork>),
}

/// The making of the print page's document, whole: done off the window's thread (hundreds of
/// messages to read, pictures to pack).
struct Layout {
    source: Source,
    memos: Option<MemosOf>,
    setup: PageSetup,
    marks: PageMarks,
    paper: Paper,
    attached: Option<Arc<attached::Made>>,
    maker: PdfMaker,
    language: i18n::Lang,
}

/// The document made.
struct Laid {
    doc: Arc<Doc>,
    made: Made,
    left_out: usize,
    memos: Option<MemosOf>,
}

impl Layout {
    fn lay_out(self, stop: &Arc<AtomicBool>) -> Result<Laid, String> {
        // The thread's own: a message's dates are written in it.
        i18n::set_current(self.language);
        let (mut doc, left_out) = match self.source {
            Source::Here(doc) => (*doc, 0),
            Source::Read(doc, left_out) => ((*doc).clone(), left_out),
            Source::Memos(work) => work.make(stop).map_err(|e| e.to_string())?,
        };
        doc.setup = self.marks.setup(&self.setup, &doc.title);
        doc.setup.paper = self.paper;
        if let Some(made) = self.attached {
            doc.blocks.extend(made.blocks.iter().cloned());
        }
        let made = self.maker.pages_unless(&doc, &Picked::default(), Some(stop.clone()))?;
        Ok(Laid { doc: Arc::new(doc), made, left_out, memos: self.memos })
    }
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
                listed: crate::panes::people::shown(s, &self.ui).iter().map(|p| p.who.clone()).collect(),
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
        let work = self.session.read_work().ok()?;
        let files = r.parsed.as_ref()?.attachments.iter().filter(|a| !a.inline).map(|a| a.name.clone()).collect();
        let title = r.parsed.as_ref()?.subject.clone();
        Some(Memo { key: r.key.clone(), title, work: Arc::new(work), files, encrypted: self.session.opened_encrypted(&r.key) })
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
        if let Err(e) = self.session.read_work() {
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
        self.ui.files.sending.stop_making();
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
        self.make_asked();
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
            self.ui.files.sending.stop_making();
            self.ui.files.sending.stop_preparing();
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

    /// The printers once they're known: the one picked last by hand, or the system's default one,
    /// and what it can do. Never another, even alone: one on the network announces itself, and a
    /// stranger's isn't chosen, nor asked anything, until the user picks it.
    fn follow_printers(&mut self, page: &mut PrintPage) {
        if page.printers == Printers::Asking {
            page.printers = self.services.printers(false);
        }
        if let Printers::Found(list) = &page.printers
            && page.printer.as_ref().is_none_or(|p| !list.iter().any(|x| x.id == *p))
        {
            let last = self.ui.files.sending.printer.as_ref().and_then(|p| list.iter().find(|x| x.id == *p));
            page.chosen = last.is_some();
            page.printer = last.or_else(|| list.iter().find(|p| p.default)).map(|p| p.id.clone());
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
                let work = match self.files_of(&key) {
                    Ok(work) => work,
                    Err(e) => {
                        page.files = false;
                        page.error = Some(crate::i18n::error(&e));
                        return;
                    }
                };
                let (fonts, stop) = (self.ui.fonts.clone(), Arc::new(AtomicBool::new(false)));
                let (stopped, language) = (stop.clone(), i18n::current());
                let rx = self.off_the_window(stop.clone(), move || {
                    // The thread's own: an attached message's date is written in it.
                    i18n::set_current(language);
                    let files = work.read(&stopped).map_err(|e| e.to_string())?;
                    Ok(attached::make(files, &fonts, &stopped))
                });
                page.attached = Attached::Making(stop, rx);
            }
            Attached::Making(_, rx) => match rx.try_recv() {
                Ok(Ok(made)) => (page.attached, page.changed) = (Attached::Made(Arc::new(made)), true),
                Ok(Err(e)) => {
                    (page.files, page.attached) = (false, Attached::None);
                    page.error = Some(crate::i18n::error(&e));
                }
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
    fn files_of(&mut self, key: &MessageKey) -> Result<FilesWork, String> {
        if self.session.reading.as_ref().is_some_and(|r| r.key == *key) {
            return self.session.print_files().map_err(|e| e.to_string());
        }
        let mut files = Err(tl!("The message isn't open any more").to_string());
        self.in_window(key.clone(), |app, _| files = app.session.print_files().map_err(|e| e.to_string()));
        files
    }

    /// The document made again when something in it changed, and taken once it's made. Nothing
    /// is shown, nor sent, of one that couldn't be.
    fn make_document(&mut self, page: &mut PrintPage) {
        let failed = |page: &mut PrintPage, e: String| {
            (page.preview.shown, page.memos) = (None, None);
            page.broken = Some(e);
        };
        if page.changed {
            (page.changed, page.broken) = (false, None);
            self.ui.files.sending.stop_making();
            match self.layout(page) {
                Ok(layout) => {
                    let stop = Arc::new(AtomicBool::new(false));
                    let stopped = stop.clone();
                    let rx = self.off_the_window(stop.clone(), move || layout.lay_out(&stopped));
                    self.ui.files.sending.making = Some((rx, stop));
                }
                Err(e) => failed(page, crate::i18n::error(&e)),
            }
        }
        page.making = false;
        let Some((rx, _)) = &self.ui.files.sending.making else { return };
        match rx.try_recv() {
            Ok(Ok(Laid { doc, made, left_out, memos })) => {
                (page.left_out, page.cut, page.alone, page.memos) = (left_out, made.cut, made.alone, memos);
                page.preview.show(doc, made.pdf, made.pages);
            }
            Ok(Err(e)) => failed(page, crate::i18n::error(&e)),
            Err(mpsc::TryRecvError::Empty) => {
                page.making = true;
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => failed(page, tl!("The pages couldn't be laid out").to_string()),
        }
        self.ui.files.sending.making = None;
    }

    /// What the page's document is made from, as it's set up.
    fn layout(&self, page: &PrintPage) -> Result<Layout, String> {
        let s = &self.session;
        let here = |doc: Doc| Source::Here(Box::new(doc));
        let printed = |id: &str, v: Value| s.printout(id, &v).map(here).map_err(|e| e.to_string());
        let mut memos = None;
        let source = match &page.what {
            What::Mail { table: true, only_selected, selected, .. } => here(s.list_doc((*only_selected).then_some(selected.as_slice()))),
            What::Mail { selected, .. } if selected.len() > 1 => {
                let of = (selected.clone(), page.language, (page.setup.text, page.setup.links));
                let read =
                    page.preview.shown.as_ref().filter(|_| page.memos.as_ref() == Some(&of)).map(|d| Source::Read(d.doc.clone(), page.left_out));
                memos = Some(of);
                read.unwrap_or_else(|| Source::Memos(Box::new(s.memos_work(selected))))
            }
            // As it was when it was asked for, once the reading pane has gone on.
            What::Mail { open: Some(m), .. } => {
                let now = if s.reading.as_ref().is_some_and(|r| r.key == m.key) { s.read_work().ok() } else { None };
                let mut work = now.unwrap_or_else(|| (*m.work).clone());
                work.set_up(&page.setup);
                Source::Memos(Box::new(work))
            }
            What::Mail { .. } => return Err("open a message first".into()),
            What::Calendar { from, to, style } => printed("calendar.exportPdf", json!({"from": from, "to": to, "style": style.code()}))?,
            What::People { picked: Some(uid), only_picked: true, .. } => printed("contact.exportPdf", crate::people::picking::about(uid, json!({})))?,
            What::People { listed, .. } => here(s.people_doc(listed)),
            What::Tasks { picked: Some(uid), only_picked: true, .. } => printed("task.exportPdf", json!({"uid": uid}))?,
            What::Tasks { list: (list, query, completed), .. } => here(s.tasks_doc(list, query, *completed)),
            What::Form { id, params, .. } => printed(id, params.clone())?,
        };
        // Only with the message by itself: not after the list, once that's chosen.
        let attached = match &page.attached {
            Attached::Made(made) if page.files && page.what.with_files().is_some() => Some(made.clone()),
            _ => None,
        };
        let (setup, marks, paper) = (page.setup.clone(), s.page_marks(), page.paper_used());
        Ok(Layout { source, memos, setup, marks, paper, attached, maker: s.pdf_maker(), language: i18n::current() })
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
                let picture = crate::thumbs::own_pdf_page(&pdf, n, crate::thumbs::Fit::Width(px), limit, fonts);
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
