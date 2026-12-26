// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! File › Print (Ctrl+P), on every system: the pages as they'll print at the right, what's chosen
//! at the left (printer, copies, style, pages, sides, paper, margins, what's said over and under
//! each page, the attachments), as Outlook's print page has them. The preview draws the very PDF
//! that's sent, here, with no other program (`print/preview.rs`); making it is off the window's
//! thread (`app/file_dialogs/printing.rs`).
//!
//! It takes the place of the main window's File page, or of a message's in its own window; what a
//! form in a window of its own prints has a window beside it.

use std::sync::Arc;

use egui::{Margin, RichText, Ui, vec2};
use quatrelle_engine::model::MessageKey;
use quatrelle_engine::print::{Doc, Paper, Picked, page_ranges};
use quatrelle_engine::{CalStyle, MemosWork, PageSetup, Session};

use crate::icons::Icon;
use crate::services::{Abilities, Printers, Sides};
use crate::theme::{self, Tokens};
use crate::{Action, widgets};

pub(crate) mod attached;
mod options;
pub(crate) mod preview;

use preview::Preview;

/// The narrowest the page keeps the choices beside the preview; narrower, one is over the other.
const BESIDE: f32 = 620.0;
const OPTIONS_W: f32 = 300.0;

/// Where the print page is shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    /// In the main window's File page.
    Main,
    /// In the own window of this message.
    Message(MessageKey),
    /// In a window of its own, beside the form it prints.
    Apart,
}

/// A message to print, as it was when it was asked for.
#[derive(Clone)]
pub(crate) struct Memo {
    pub(crate) key: MessageKey,
    pub(crate) title: String,
    /// What its document is made from, whatever is read next.
    pub(crate) work: Arc<MemosWork>,
    /// Its attachments' names; none of them printed until asked.
    pub(crate) files: Vec<String>,
    /// It came encrypted: what's outside of its pages (the printer's queue) doesn't say its subject.
    pub(crate) encrypted: bool,
}

/// What a document of several messages was made from: them, the language it's written in, and how
/// their bodies are printed (their text alone, their links' addresses).
pub(crate) type MemosOf = (Vec<MessageKey>, &'static str, (bool, bool));

/// What's printed.
#[derive(Clone)]
pub(crate) enum What {
    /// Mail: the message read, those selected (when there are several), or the list.
    Mail { open: Option<Memo>, selected: Vec<MessageKey>, table: bool, only_selected: bool },
    /// The calendar's days, `YYYY-MM-DD`, in a style.
    Calendar { from: String, to: String, style: CalStyle },
    /// People listed, or the one picked alone.
    People { listed: Vec<String>, picked: Option<String>, only_picked: bool },
    /// A task list (its id, its search, the completed ones too), or the task picked alone.
    Tasks { list: (String, String, bool), picked: Option<String>, only_picked: bool },
    /// What an open form holds: the print command, with the fields its Save would send.
    Form { name: String, id: &'static str, params: serde_json::Value },
}

impl What {
    /// The print style its page setup goes by.
    pub(crate) fn style(&self) -> &'static str {
        match self {
            What::Mail { table: true, .. } => "table",
            What::Mail { .. } | What::Form { .. } => "memo",
            What::Calendar { style, .. } => style.code(),
            What::People { only_picked, .. } | What::Tasks { only_picked, .. } => {
                if *only_picked {
                    "memo"
                } else {
                    "table"
                }
            }
        }
    }

    /// The message whose attachments can be printed too: the one read, printed alone.
    pub(crate) fn with_files(&self) -> Option<&Memo> {
        match self {
            What::Mail { open: Some(m), table: false, selected, .. } if selected.len() < 2 => Some(m).filter(|m| !m.files.is_empty()),
            _ => None,
        }
    }
}

/// What the page asks the app to do, once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ask {
    /// Send it to the printer chosen.
    Print,
    /// Give up the one being sent.
    Stop,
    /// The system's own print window.
    Window,
    /// Save the pages as a PDF; open them in the PDF viewer.
    Save,
    View,
    /// Look for the printers again.
    Printers,
}

/// The print page open.
pub(crate) struct PrintPage {
    pub(crate) at: Place,
    pub(crate) what: What,
    /// Something of `what` changed: the document is made again.
    pub(crate) changed: bool,
    /// It's being made: what the preview has meanwhile is the one before.
    pub(crate) making: bool,
    /// The printers, what the one chosen can do, and which it is.
    pub(crate) printers: Printers,
    pub(crate) printer: Option<String>,
    /// That one was picked here, by hand.
    pub(crate) chosen: bool,
    pub(crate) abilities: Option<Abilities>,
    /// The system has a print window of its own; files are handed over as downloads.
    pub(crate) window: bool,
    pub(crate) downloads: bool,
    pub(crate) copies: u16,
    /// The pages typed (`1-3, 5`), when not all of them are printed.
    pub(crate) some: bool,
    pub(crate) ranges: String,
    pub(crate) sides: Sides,
    /// The attachments printed too, and how that went with each.
    pub(crate) files: bool,
    pub(crate) attached: attached::Attached,
    /// How the style's pages are set up now, and the paper they're on when it names none.
    pub(crate) setup: PageSetup,
    pub(crate) paper: Paper,
    /// The language its words are in: another chosen meanwhile, it's made again.
    pub(crate) language: &'static str,
    pub(crate) preview: Preview,
    /// The page setup's choices are shown.
    more: bool,
    /// The keyboard goes to Print, once it can be pressed; and it was there while it last could.
    keyboard_to_print: bool,
    keyboard_on_print: bool,
    pub(crate) ask: Option<Ask>,
    pub(crate) sending: bool,
    /// Why the last sending failed, until the next; and why there are no pages to show.
    pub(crate) error: Option<String>,
    pub(crate) broken: Option<String>,
    /// Said beside the document: messages left out of it, and that it ends before what it was made
    /// of (more pages than one has).
    pub(crate) left_out: usize,
    pub(crate) cut: bool,
    /// A message of it is there as its text alone: too much work to lay out.
    pub(crate) alone: bool,
    /// The messages the document shown was read from, and in which language: read once, not at
    /// each change of the page setup.
    pub(crate) memos: Option<MemosOf>,
    pub(crate) closing: bool,
}

impl PrintPage {
    pub(crate) fn new(at: Place, what: What) -> PrintPage {
        let setup = PageSetup::first(what.style());
        PrintPage {
            at,
            what,
            changed: true,
            making: false,
            printers: Printers::Asking,
            printer: None,
            chosen: false,
            abilities: None,
            window: false,
            downloads: false,
            copies: 1,
            some: false,
            ranges: String::new(),
            sides: Sides::One,
            files: false,
            attached: Default::default(),
            setup,
            paper: Paper::A4,
            language: "",
            preview: Preview::default(),
            more: false,
            keyboard_to_print: true,
            keyboard_on_print: false,
            ask: None,
            sending: false,
            error: None,
            broken: None,
            left_out: 0,
            cut: false,
            alone: false,
            memos: None,
            closing: false,
        }
    }

    /// Show the page setup's every choice, or the first ones.
    pub(crate) fn show_every_choice(&mut self, more: bool) {
        self.more = more;
    }

    /// The paper the pages are on: the one chosen for the style; else the system's, or the
    /// printer's own when it doesn't take that one.
    pub(crate) fn paper_used(&self) -> Paper {
        if let Some(p) = self.setup.paper.and_then(Paper::named) {
            return p;
        }
        match &self.abilities {
            Some(a) if !a.papers.is_empty() && !self.paper.code().is_some_and(|c| a.papers.contains(&c)) => {
                a.paper.or(a.papers.first().copied()).and_then(Paper::named).unwrap_or(self.paper)
            }
            _ => self.paper,
        }
    }

    /// The printer picked by hand: the one offered again next time.
    pub(crate) fn choose(&mut self, printer: &str) {
        (self.printer, self.chosen, self.abilities) = (Some(printer.to_string()), true, None);
    }

    /// Whether there's a printer to print on: one of the list, chosen or the system's default one.
    pub(crate) fn has_printer(&self) -> bool {
        matches!(self.printers, Printers::Found(_)) && self.printer.is_some()
    }

    /// Whether what the preview shows is what's asked for: nothing changed since, no page still
    /// being laid out, no attachment still being made ready. Only that is ever sent.
    pub(crate) fn up_to_date(&self) -> bool {
        let files = !self.files || self.what.with_files().is_none() || matches!(self.attached, attached::Attached::Made(_));
        self.preview.shown.is_some() && !self.changed && !self.making && files
    }

    /// The pages asked for; what's wrong with what was typed.
    pub(crate) fn picked(&self) -> Result<Picked, &'static str> {
        let pages = self.preview.pages();
        let ranges = if self.some { page_ranges(&self.ranges).ok_or("Type the pages as in 1-3, 5")? } else { Vec::new() };
        if self.some && (ranges.is_empty() || pages.is_some_and(|n| ranges.iter().all(|(from, _)| *from as usize > n))) {
            return Err("There's no such page");
        }
        let picked = Picked { ranges, ..Default::default() };
        if pages.is_some_and(|n| !picked.fits(n)) {
            return Err("That's more pages than one document holds: ask for fewer pages, or fewer copies");
        }
        Ok(picked)
    }

    /// How many pages will print.
    fn count(&self) -> Option<usize> {
        let (n, picked) = (self.preview.pages()?, self.picked().ok()?);
        if picked.ranges.is_empty() {
            return Some(n);
        }
        Some(picked.ranges.iter().map(|(from, to)| (*to as usize).min(n).saturating_sub(*from as usize - 1)).sum())
    }
}

/// The page, in the room its window gives it.
pub(crate) fn show(ui: &mut Ui, s: &Session, page: &mut PrintPage, t: &Tokens, acts: &mut Vec<Action>) {
    let room = ui.available_rect_before_wrap();
    if room.width() >= BESIDE {
        let side = if crate::i18n::current().rtl() { egui::Panel::right("print-options") } else { egui::Panel::left("print-options") };
        side.resizable(false)
            .exact_size(OPTIONS_W)
            .frame(egui::Frame::new().fill(t.bg).inner_margin(Margin { left: 18, right: 14, top: 18, bottom: 0 }))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink(false).id_salt("print-options").show(ui, |ui| {
                    options::show(ui, s, page, t, acts);
                    ui.add_space(18.0);
                });
            });
        egui::CentralPanel::default().frame(egui::Frame::new().fill(desk(t))).show(ui, |ui| preview::show(ui, page, t));
    } else {
        // One over the other: the choices, then the pages in what's a window's height.
        egui::CentralPanel::default().frame(egui::Frame::new().fill(t.bg)).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).id_salt("print-narrow").show(ui, |ui| {
                egui::Frame::new()
                    .inner_margin(Margin { left: 16, right: 16, top: 14, bottom: 14 })
                    .show(ui, |ui| options::show(ui, s, page, t, acts));
                let size = vec2(ui.available_width(), (room.height() - 40.0).max(260.0));
                let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                ui.painter().rect_filled(rect, 0.0, desk(t));
                let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt("print-narrow-pages"));
                preview::show(&mut inside, page, t);
            });
        });
    }
}

/// What the paper lies on.
fn desk(t: &Tokens) -> egui::Color32 {
    if t.dark { t.chrome } else { egui::Color32::from_gray(0xE2) }
}

/// The page's name over its choices.
fn title(ui: &mut Ui, t: &Tokens) {
    ui.label(RichText::new(tl!("Print")).font(theme::bold(22.0)).color(t.text));
    ui.add_space(8.0);
}

/// A small line in a colour, wrapped.
fn line(ui: &mut Ui, text: &str, color: egui::Color32) {
    ui.add(egui::Label::new(RichText::new(text).color(color).size(12.0)).wrap());
}

/// A link that asks something of the app.
fn link(ui: &mut Ui, t: &Tokens, icon: Icon, label: &str) -> bool {
    widgets::tool_button(ui, icon, label, t, true).clicked()
}
