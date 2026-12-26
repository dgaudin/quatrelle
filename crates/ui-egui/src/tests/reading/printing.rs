// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Printing (R26, upstream #329): Ctrl+P, ⋯ › Print and File › Print show the print page, with the
//! pages as they'll print (`printing/page.rs`); what's chosen there goes to the printer, to the
//! system's print window or to a PDF, and Quick print to the default printer at once
//! (`printing/sending.rs`). Never a real printer: a stand-in that keeps what it's given.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use super::*;
use crate::panes::print::{Ask, Place, PrintPage, What};
use crate::{Abilities, PrintJob, PrintOutcome, Printer, Printers, Sides};

mod bodies;
mod page;
mod safe;
mod sending;

/// What the window asked of the desktop, and how the desktop answers, shared with the test.
struct Desk {
    /// The printers; what each can do; the system has a print window.
    printers: Printers,
    abilities: Abilities,
    window: bool,
    downloads: bool,
    /// Documents sent to a printer, and to the print window (their title and bytes).
    sent: Vec<PrintJob>,
    windowed: Vec<(String, Vec<u8>)>,
    /// How that went, once the test says; how many were stopped.
    answer: Option<PrintOutcome>,
    stopped: usize,
    /// Names suggested by Save dialogs, and the answer waiting.
    saves: Vec<String>,
    saved: Option<Vec<PathBuf>>,
    /// Files opened in the viewer, and those handed over as downloads.
    opened: Vec<PathBuf>,
    downloaded: Vec<(String, Vec<u8>)>,
    /// How many times the system's paper was asked for, and how many before it's known.
    papers: usize,
    paper_late: usize,
    /// Printers asked what they can do.
    asked: Vec<String>,
    /// There's a printing thread, and this is what it was given and hasn't done.
    held: Option<Vec<crate::Work>>,
}

impl Default for Desk {
    fn default() -> Self {
        let printer = |id: &str, default| Printer { id: id.into(), default };
        Desk {
            printers: Printers::Found(vec![printer("Photo", false), printer("Studio_Laser", true)]),
            abilities: Abilities { papers: vec!["a4", "letter"], paper: Some("a4"), two_sided: Some(true), copies: None },
            window: true,
            downloads: false,
            sent: Vec::new(),
            windowed: Vec::new(),
            answer: None,
            stopped: 0,
            saves: Vec::new(),
            saved: None,
            opened: Vec::new(),
            downloaded: Vec::new(),
            papers: 0,
            paper_late: 0,
            asked: Vec::new(),
            held: None,
        }
    }
}

/// A desktop with printers, whose Save dialog answers in `dir`.
struct Desktop {
    dir: PathBuf,
    desk: Rc<RefCell<Desk>>,
}

impl crate::Services for Desktop {
    fn clock(&self) -> (i64, i32) {
        (NOW, 0)
    }
    // A computer in the US.
    fn paper(&mut self) -> Option<quatrelle_engine::Paper> {
        let mut desk = self.desk.borrow_mut();
        desk.papers += 1;
        (desk.papers > desk.paper_late).then_some(quatrelle_engine::Paper::LETTER)
    }
    fn printers(&mut self, _again: bool) -> Printers {
        self.desk.borrow().printers.clone()
    }
    fn printer_abilities(&mut self, id: &str) -> Option<Abilities> {
        let mut desk = self.desk.borrow_mut();
        desk.asked.push(id.to_string());
        Some(desk.abilities.clone())
    }
    fn background(&mut self, lane: crate::Lane, work: crate::Work) -> Result<(), crate::Work> {
        match self.desk.borrow_mut().held.as_mut().filter(|_| lane == crate::Lane::Printing) {
            Some(held) => {
                held.push(work);
                Ok(())
            }
            None => Err(work),
        }
    }
    fn print_on(&mut self, job: PrintJob) -> bool {
        let mut desk = self.desk.borrow_mut();
        let way = desk.printers != Printers::NoWay;
        if way {
            desk.sent.push(job);
        }
        way
    }
    fn stop_printing(&mut self) {
        self.desk.borrow_mut().stopped += 1;
    }
    fn has_print_window(&mut self) -> bool {
        self.desk.borrow().window
    }
    fn print(&mut self, title: &str, pdf: Vec<u8>) -> bool {
        let mut desk = self.desk.borrow_mut();
        let window = desk.window;
        if window {
            desk.windowed.push((title.to_string(), pdf));
        }
        window
    }
    fn take_printed(&mut self) -> Option<PrintOutcome> {
        self.desk.borrow_mut().answer.take()
    }
    fn ask_file(&mut self, ask: crate::FileAsk) -> bool {
        let crate::FileAsk::Save(name) = ask else { return false };
        let mut desk = self.desk.borrow_mut();
        desk.saved = Some(vec![self.dir.join(&name)]);
        desk.saves.push(name);
        true
    }
    fn take_file_answer(&mut self) -> Option<Vec<PathBuf>> {
        self.desk.borrow_mut().saved.take()
    }
    fn open_path(&mut self, path: &std::path::Path) -> Result<(), String> {
        self.desk.borrow_mut().opened.push(path.to_path_buf());
        Ok(())
    }
    fn downloads(&self) -> bool {
        self.desk.borrow().downloads
    }
    fn download(&mut self, name: &str, bytes: &[u8]) {
        self.desk.borrow_mut().downloaded.push((name.to_string(), bytes.to_vec()));
    }
}

/// The sample with its first message read, over a desktop with printers.
fn reading(name: &str) -> (MailApp, PathBuf, Rc<RefCell<Desk>>) {
    let (mut a, dir) = app(name);
    let desk = Rc::new(RefCell::new(Desk::default()));
    let saves = dir.join("saved");
    std::fs::create_dir_all(&saves).unwrap();
    a.services = Box::new(Desktop { dir: saves, desk: desk.clone() });
    let k = a.session.list[0].key.clone();
    a.run("list.open", json!({"key": k.to_id()}));
    (a, dir, desk)
}

fn ctrl_p(ctx: &egui::Context, a: &mut MailApp) {
    frame(ctx, a, vec![key(Key::P, Modifiers::COMMAND)]);
    settle(ctx, a);
}

/// Frames until the pages are made and drawn (there's no thread here: a few).
fn settle(ctx: &egui::Context, a: &mut MailApp) {
    for _ in 0..4 {
        frame(ctx, a, vec![]);
    }
}

/// The print page open.
fn shown(a: &mut MailApp) -> &mut PrintPage {
    a.ui.print_page.as_mut().expect("the print page")
}

/// The text its PDF draws, and its first page's size.
fn printed_text(a: &mut MailApp) -> (String, String) {
    let pdf = shown(a).preview.shown.clone().expect("the document made").pdf;
    (quatrelle_engine::print::text_of(&pdf), media_box(&pdf))
}

fn media_box(pdf: &[u8]) -> String {
    String::from_utf8_lossy(pdf).split("/MediaBox [").nth(1).and_then(|b| b.split(']').next()).unwrap_or_default().to_string()
}

const LETTER: &str = "0 0 612.00 792.00";

/// `ask` of the page, as its button does, and the frames it takes.
fn ask(ctx: &egui::Context, a: &mut MailApp, what: Ask) {
    shown(a).ask = Some(what);
    settle(ctx, a);
}

fn last_notice(a: &MailApp) -> Option<(String, bool)> {
    a.session.notices.last().map(|n| (n.text.clone(), n.error))
}

/// What a screen reader is told of: each node's label and where it is.
fn nodes(ctx: &egui::Context, a: &mut MailApp) -> Vec<(String, egui::Rect)> {
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    let tree = out.platform_output.accesskit_update.expect("AccessKit is on");
    tree.nodes
        .iter()
        .filter_map(|(_, n)| {
            let b = n.bounds()?;
            let label = n.label().or(n.value()).unwrap_or_default().to_string();
            Some((label, egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32))))
        })
        .collect()
}

fn press(ctx: &egui::Context, a: &mut MailApp, at: egui::Pos2) {
    let b = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    frame(ctx, a, vec![Event::PointerMoved(at)]);
    frame(ctx, a, vec![b(true)]);
    frame(ctx, a, vec![b(false)]);
    frame(ctx, a, vec![]);
}

/// Upstream issue #291: icons in a message (a calendar, a clock) printed as empty boxes: the
/// PDF's font hasn't them, and it had no other. The window's fallback fonts draw them, as on
/// screen: one is embedded only when the message has something for it.
#[test]
fn what_the_pdfs_font_lacks_is_drawn_with_the_windows_fallbacks() {
    let (mut a, _) = app("print-fallbacks");
    // egui's own text font, which has letters and not emoji: the same on every system.
    let defaults = egui::FontDefinitions::default();
    let text_font = defaults.font_data.get("Ubuntu-Light").map(|d| (*d.font).as_ref().to_vec()).expect("egui's text font");
    a.session.print_fonts = Some((text_font.into(), None));
    assert!(!a.session.print_fallbacks.is_empty(), "the window gives its fallbacks");
    let open_saying = |a: &mut MailApp, uid: u32, text: &str| {
        let store = a.session.store.clone().unwrap();
        let mut inbox = store.load_folder("sample", "INBOX").unwrap();
        let key = quatrelle_engine::model::MessageKey { account: "sample".into(), folder: "INBOX".into(), validity: inbox.validity, uid };
        let raw =
            format!("From: Ann <ann@news.example>\r\nSubject: Summit\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{text}\r\n").into_bytes();
        inbox.messages.insert(0, quatrelle_engine::mime::summary_from_full(&raw, key.clone(), Default::default(), 0, NOW));
        store.save_folder("sample", "INBOX", &inbox).unwrap();
        store.write_body(&key, &raw).unwrap();
        a.session.apply(quatrelle_engine::model::Event::FolderChanged { account: "sample".into(), folder: "INBOX".into() });
        a.run("folder.open", json!({"account": "sample", "folder": "INBOX"}));
        a.run("list.open", json!({"key": key.to_id()}));
    };
    // A font past the regular and bold ones (`/F1`, `/F2`) named on the pages: a fallback.
    let fallback_in_pdf = |a: &MailApp| {
        let pdf = String::from_utf8_lossy(&a.session.message_pdf().unwrap()).into_owned();
        (3..40).any(|n| pdf.contains(&format!("/F{n} ")))
    };
    open_saying(&mut a, 9983, "\u{1F4C5} Thursday \u{1F552} 10:00");
    assert!(fallback_in_pdf(&a), "a fallback is embedded and named");
    open_saying(&mut a, 9984, "Thursday 10:00");
    assert!(!fallback_in_pdf(&a), "none is, with nothing for it");
    // Without fallbacks, as before: none.
    a.session.print_fallbacks.clear();
    open_saying(&mut a, 9985, "\u{1F4C5} Thursday");
    assert!(!fallback_in_pdf(&a));
}

/// The message `raw`, come to the Inbox and opened.
fn open_raw(a: &mut MailApp, uid: u32, raw: &[u8]) {
    let store = a.session.store.clone().unwrap();
    let mut inbox = store.load_folder("sample", "INBOX").unwrap();
    let key = quatrelle_engine::model::MessageKey { account: "sample".into(), folder: "INBOX".into(), validity: inbox.validity, uid };
    inbox.messages.insert(0, quatrelle_engine::mime::summary_from_full(raw, key.clone(), Default::default(), 0, NOW));
    store.save_folder("sample", "INBOX", &inbox).unwrap();
    store.write_body(&key, raw).unwrap();
    a.session.apply(quatrelle_engine::model::Event::FolderChanged { account: "sample".into(), folder: "INBOX".into() });
    a.run("folder.open", json!({"account": "sample", "folder": "INBOX"}));
    a.run("list.open", json!({"key": key.to_id()}));
}
