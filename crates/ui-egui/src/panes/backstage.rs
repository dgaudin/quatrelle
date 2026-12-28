// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The File page: everything about accounts and the app that isn't about one message. It
//! replaces the ribbon and panes until the user goes back: Info (the account's settings, its
//! automatic replies, the space it uses and its rules), Open & Export (Outlook data files),
//! Print (`panes/print.rs`), Options and About.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use egui::{Margin, RichText, Sense, Ui, vec2};
use quatrelle_engine::{AccountState, Module, ReadingPane, Session, VacationState};
use serde_json::json;

use crate::icons::{self, Icon};
use crate::theme::{self, Tokens};
use crate::{Action, Dialog, UiState, widgets};

mod about;
mod info;
mod nextcloud;
mod open;
mod options;
mod pgp;
mod sections;
mod security;
mod watch;

use about::about;
use info::info;
use open::open;
use options::options;
pub(crate) use options::silent_until;
pub(crate) use options::{forget_sign_out as forget_teams_sign_out, sign_out_asked as teams_sign_out_asked};
pub(crate) use options::{forget_webex as forget_webex_question, webex_asked as webex_question_asked};
pub use pgp::PgpAsk;

/// Quatrelle's repository: its source code, issues and guides.
pub(crate) const REPOSITORY: &str = "https://github.com/dgaudin/quatrelle";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Info,
    Open,
    /// What's printed, as it prints (`panes/print.rs`).
    Print,
    Options,
    About,
}

#[derive(Clone, Debug)]
pub struct Backstage {
    pub page: Page,
    /// The account Info shows (the first one until another is picked).
    pub account: Option<String>,
    /// Accounts whose automatic replies were asked for since the page opened.
    asked: HashSet<String>,
    /// Bytes cached per account, measured once per visit.
    cached: HashMap<String, u64>,
    /// The section of Info and of Options last seen (`sections.rs`): kept while the app runs.
    info_section: Option<String>,
    options_section: Option<String>,
    /// The section changed: the page starts at its top again.
    to_top: bool,
}

impl Backstage {
    pub fn new(page: Page) -> Backstage {
        Backstage { page, account: None, asked: HashSet::new(), cached: HashMap::new(), info_section: None, options_section: None, to_top: false }
    }

    /// The page at one of its sections (an identifier `sections()` knows: any other leaves the
    /// first shown).
    pub fn at(page: Page, section: &str) -> Backstage {
        let mut b = Backstage::new(page);
        b.choose(section);
        b
    }

    /// Show a section of the page, when it has them.
    fn choose(&mut self, section: &str) {
        let kept = match self.page {
            Page::Info => &mut self.info_section,
            Page::Options => &mut self.options_section,
            _ => return,
        };
        *kept = Some(section.to_string());
    }

    /// Whether File › Options › Notifications is what's shown.
    pub(crate) fn shows_notifications(&self) -> bool {
        self.page == Page::Options && self.options_section.as_deref() == Some("notifications")
    }

    /// The section kept for the page.
    fn kept(&self) -> Option<&str> {
        match self.page {
            Page::Info => self.info_section.as_deref(),
            Page::Options => self.options_section.as_deref(),
            _ => None,
        }
    }
}

/// What kind of account it is, for the picker.
fn kind(a: &AccountState) -> &'static str {
    if a.config.role == Some(quatrelle_engine::model::AccountRole::Archives) {
        "Archived mail"
    } else if a.is_data_file() {
        "Outlook data file"
    } else if a.is_local() {
        "Sample mailbox"
    } else if a.config.graph.is_some() {
        "Exchange (Microsoft Graph)"
    } else if a.config.ews.is_some() {
        "Exchange server (EWS)"
    } else if a.config.jmap.is_some() {
        "JMAP"
    } else if a.config.pop.is_some() {
        "POP and SMTP"
    } else {
        match a.config.oauth.as_deref() {
            Some("google") => "Google (IMAP)",
            Some("microsoft") => "Microsoft 365 (IMAP)",
            _ => "IMAP and SMTP",
        }
    }
}

pub fn show(s: &Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let Some(mut b) = st.backstage.take() else { return };
    // The sections seen the last time the page was open, unless this opening asked for one.
    b.info_section = b.info_section.take().or_else(|| st.kept_sections.0.clone());
    b.options_section = b.options_section.take().or_else(|| st.kept_sections.1.clone());
    let mut close = false;
    // Print keeps its room for the pages in a narrow window: the rail's icons alone.
    let rail = match ui.available_width() {
        w if b.page == Page::Print && w < NARROW => RAIL_ICONS,
        // Room for every language's longest entry, where there's some to spare.
        w if w >= WIDE => 262.0,
        _ => 200.0,
    };
    egui::Panel::left("backstage-rail").exact_size(rail).frame(egui::Frame::new().fill(t.chrome).inner_margin(Margin::symmetric(0, 10))).show(
        ui,
        |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let r = rail_item(ui, &t, Icon::Back, "Back", false);
            if r.clicked() {
                close = true;
            }
            ui.add_space(8.0);
            for (page, icon, label) in [(Page::Info, Icon::Info, "Info"), (Page::Open, Icon::Folder, "Open & Export")] {
                if rail_item(ui, &t, icon, label, b.page == page).clicked() {
                    b.page = page;
                }
            }
            // The open message, as Outlook's File › Save As, Save Attachments, Print, and the
            // headers its Properties show.
            ui.add_space(8.0);
            let open = s.reading.as_ref().and_then(|r| r.parsed.as_ref());
            let attachments = open.is_some_and(|p| !p.attachments.is_empty());
            // Print: the message read or the list; in Calendar, People and Tasks what they show.
            let printed = match s.module {
                Module::Mail => open.is_some() || !s.list.is_empty(),
                Module::Calendar | Module::People | Module::Tasks => true,
                _ => false,
            };
            let printing = b.page == Page::Print;
            for (icon, label, on, action) in [
                (Icon::File, "Save As", open.is_some(), Action::SaveMessage),
                (Icon::File, "Save as Outlook message (.msg)…", open.is_some(), Action::SaveMessageAsMsg),
                (Icon::Attach, "Save Attachments", attachments, Action::SaveAll),
                (Icon::Print, "Print", printed, Action::Print),
                (Icon::Info, "Message headers", open.is_some(), Action::Run("message.headers", json!({}))),
            ] {
                // (The browser saves emails alone.)
                if s.jmap_only && matches!(action, Action::SaveMessageAsMsg) {
                    continue;
                }
                let here = printing && matches!(action, Action::Print);
                let r = ui.add_enabled_ui(on || here, |ui| rail_item(ui, &t, icon, label, here)).inner;
                if on && !here && r.clicked() {
                    acts.push(action);
                    close = true;
                }
            }
            ui.add_space(8.0);
            for (page, icon, label) in [(Page::Options, Icon::Gear, "Options"), (Page::About, Icon::Star, "About")] {
                if rail_item(ui, &t, icon, label, b.page == page).clicked() {
                    b.page = page;
                }
            }
            // Close Quatrelle (the desktop app; a browser tab is closed by the browser).
            if st.has_files && rail_item(ui, &t, Icon::Close, "Exit", false).clicked() {
                acts.push(Action::Quit);
                close = true;
            }
        },
    );
    if b.page == Page::Print {
        if let Some(page) = st.print_page.as_mut() {
            crate::panes::print::show(ui, s, page, &t, acts);
        }
        if !close {
            st.backstage = Some(b);
        }
        return;
    }
    // Info and Options: the names of their sections beside the rail, one page's cards at a time.
    let list = match b.page {
        Page::Info => info::sections(s, &b),
        Page::Options => options::sections(),
        _ => Vec::new(),
    };
    if !list.is_empty() {
        let at = sections::resolve(&list, b.kept());
        let mut clicked = None;
        egui::Panel::left("backstage-sections")
            .exact_size(190.0)
            .frame(egui::Frame::new().fill(t.bg).inner_margin(Margin::symmetric(0, 24)))
            .show(ui, |ui| clicked = sections::column(ui, &t, &list, at));
        if let Some(id) = clicked {
            b.choose(id);
            b.to_top = true;
        }
    }
    let at = sections::resolve(&list, b.kept()).unwrap_or_default();
    egui::CentralPanel::default().frame(egui::Frame::new().fill(t.bg)).show(ui, |ui| {
        let mut scroll = egui::ScrollArea::vertical().auto_shrink(false).id_salt("backstage");
        if std::mem::take(&mut b.to_top) {
            scroll = scroll.vertical_scroll_offset(0.0);
        }
        scroll.show(ui, |ui| {
            egui::Frame::new().inner_margin(Margin { left: 36, right: 36, top: 24, bottom: 32 }).show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(820.0));
                match b.page {
                    Page::Info => info(s, &t, (st.has_files, &st.agents), ui, &mut b, at, acts),
                    Page::Open => open(s, st, &t, ui, acts),
                    Page::Options => options(s, st, ui, at, acts),
                    Page::About => about(s, &t, (&st.update, st.update_failed.as_deref(), st.updates_itself), ui, acts),
                    // Drawn above, on the whole page.
                    Page::Print => {}
                }
            });
        });
    });
    st.kept_sections = (b.info_section.clone(), b.options_section.clone());
    if !close {
        st.backstage = Some(b);
    }
}

/// The narrowest window the rail keeps its words in beside Print, and its width without them.
pub(crate) const NARROW: f32 = 900.0;
pub(crate) const RAIL_ICONS: f32 = 52.0;
const WIDE: f32 = 1200.0;

/// An entry of the File page's rail (a message window's File page has the same); its icon alone,
/// its words under the pointer, where the rail is narrow.
pub(crate) fn rail_item(ui: &mut Ui, t: &Tokens, icon: Icon, label: &str, on: bool) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
    crate::widgets::named(ui, &resp, tl!(label), true, Some(on));
    if on || resp.hovered() {
        ui.painter().rect_filled(r, 0.0, if on { t.accent_soft } else { t.hover_row });
    }
    if on {
        ui.painter().rect_filled(egui::Rect::from_min_size(r.min, vec2(3.0, r.height())), 0.0, t.accent);
    }
    let ir = egui::Rect::from_center_size(r.left_center() + vec2(26.0, 0.0), vec2(18.0, 18.0));
    let enabled = ui.is_enabled();
    icons::paint(
        ui.painter(),
        ir,
        icon,
        if on {
            t.accent
        } else if enabled {
            t.dim
        } else {
            t.faint
        },
    );
    if r.width() < 100.0 {
        return resp.on_hover_text(tl!(label));
    }
    // One longer than its room ends with an ellipsis, whole when pointed at.
    let font = if on { theme::bold(14.0) } else { theme::regular(14.0) };
    let mut job = egui::text::LayoutJob::simple_singleline(tl!(label).to_string(), font, if enabled { t.text } else { t.faint });
    job.wrap = egui::text::TextWrapping::truncate_at_width((r.width() - 54.0).max(0.0));
    let words = ui.painter().layout_job(job);
    let cut = words.elided;
    ui.painter().galley(r.left_center() + vec2(46.0, -words.size().y / 2.0), words, t.text);
    if cut { resp.on_hover_text(tl!(label)) } else { resp }
}

fn heading(ui: &mut Ui, t: &Tokens, text: &str) {
    ui.label(RichText::new(tl!(text)).font(theme::bold(22.0)).color(t.text));
    ui.add_space(14.0);
}

/// A big square button with an icon, and its title, description and anything else beside it
/// (the fork's look for the File page's entries, as Outlook's Backstage).
fn tile(ui: &mut Ui, t: &Tokens, icon: Icon, label: &str, title: &str, about: &str, extra: impl FnOnce(&mut Ui)) -> egui::Response {
    let mut out = None;
    ui.horizontal_top(|ui| {
        let (r, resp) = ui.allocate_exact_size(vec2(104.0, 92.0), Sense::click());
        crate::widgets::named(ui, &resp, tl!(label), true, None);
        let fill = if resp.hovered() { t.hover } else { t.surface };
        ui.painter().rect(r, 6.0, fill, egui::Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
        // The icon over its label, the two centred in the tile together (a label in two lines,
        // as some languages need, moves the icon up), each line of the label centred.
        let mut job = egui::text::LayoutJob::simple(tl!(label).to_string(), theme::regular(12.5), t.text, 100.0);
        job.halign = egui::Align::Center;
        let galley = ui.painter().layout_job(job);
        let block = 28.0 + 8.0 + galley.size().y;
        let top = r.center().y - block / 2.0;
        icons::paint(ui.painter(), egui::Rect::from_center_size(egui::pos2(r.center().x, top + 14.0), vec2(28.0, 28.0)), icon, t.accent);
        ui.painter().galley(egui::pos2(r.center().x, top + 36.0), galley, t.text);
        ui.add_space(14.0);
        ui.vertical(|ui| {
            ui.label(RichText::new(tl!(title)).font(theme::bold(16.0)).color(t.text));
            ui.label(RichText::new(tl!(about)).color(t.dim));
            ui.add_space(4.0);
            extra(ui);
        });
        out = Some(resp);
    });
    ui.add_space(18.0);
    out.unwrap_or_else(|| ui.label(""))
}

/// A card on a File page: its title and a line about it, then its rows.
fn card(ui: &mut Ui, t: &Tokens, title: &str, about: Option<&str>, body: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(t.surface)
        .stroke(egui::Stroke::new(1.0, t.border))
        .corner_radius(10)
        .inner_margin(Margin { left: 20, right: 20, top: 16, bottom: 10 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).font(theme::bold(15.0)).color(t.text));
            if let Some(about) = about {
                ui.add_space(2.0);
                ui.label(RichText::new(about).color(t.dim).size(12.5));
            }
            ui.add_space(6.0);
            body(ui);
        });
    ui.add_space(14.0);
}

/// One row of a card: its name (and a line under it) on the left, its controls against the
/// right edge, centred on each other; a thin line above every row but the first. Controls that
/// would take more than about half the row go under the words instead, still against the right
/// edge: beside them, the data file's buttons (three in French, four for a mailbox with no
/// server) were drawn over its words and widened the card past the others.
fn setting_row(ui: &mut Ui, t: &Tokens, first: bool, label: RichText, about: Option<RichText>, control: impl FnOnce(&mut Ui)) {
    if !first {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
        ui.painter().rect_filled(r, 0.0, t.border.gamma_multiply(0.6));
    }
    ui.add_space(7.0);
    // How wide the controls were beside the words (the last frame they were), for this row.
    let id = ui.scope_id().with(("setting-row", label.text()));
    let wide: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(0.0);
    let under = wide > ui.available_width() * 0.55;
    let height = if about.is_some() { 38.0 } else { 28.0 };
    // Its controls are a group of the setting's name: one with no name of its own goes by it,
    // beside the words or under them (`a11y/names.rs`).
    let said = label.text().to_string();
    let control = |ui: &mut Ui| {
        ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
            n.set_role(egui::accesskit::Role::Group);
            n.set_label(said);
        });
        control(ui);
    };
    let words = |ui: &mut Ui, width: f32| match about {
        // One line, cut short before the controls (all of it on hover).
        None => {
            ui.scope(|ui| {
                ui.set_max_width(width);
                ui.add(egui::Label::new(label).truncate());
            });
        }
        Some(about) => {
            ui.vertical(|ui| {
                ui.set_max_width(width);
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(label);
                ui.label(about);
            });
        }
    };
    if under {
        words(ui, ui.available_width());
        ui.add_space(4.0);
        // From the top, as tall as the controls (a layout centred on the cross axis took the
        // whole page's height in a scrolled page).
        ui.allocate_ui_with_layout(vec2(ui.available_width(), 0.0), egui::Layout::right_to_left(egui::Align::Min).with_main_wrap(true), control);
        if wide <= ui.available_width() * 0.55 {
            ui.ctx().request_discard("a card's row has room for its controls beside its words again");
        }
    } else {
        let left = (ui.available_width() - 300.0).max(ui.available_width() * 0.45);
        let mut used = 0.0;
        egui::Sides::new().shrink_left().height(height).show(
            ui,
            |ui| words(ui, left.min(ui.available_width())),
            |ui| {
                control(ui);
                used = ui.min_rect().width();
            },
        );
        ui.data_mut(|d| d.insert_temp(id, used));
        if used > ui.available_width() * 0.55 {
            ui.ctx().request_discard("a card's row's controls go under its words");
        }
    }
    ui.add_space(7.0);
}

/// A row of a card that is only words: the whole width, wrapped (beside no control, a line was
/// cut short at half the card), with the thin line above it.
fn text_row(ui: &mut Ui, t: &Tokens, label: RichText) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, t.border.gamma_multiply(0.6));
    ui.add_space(7.0);
    ui.add(egui::Label::new(label).wrap());
    ui.add_space(7.0);
}

/// A row's name and the line under it, in the page's colours.
fn name(t: &Tokens, s: &str) -> RichText {
    RichText::new(s).color(t.text)
}

fn note(t: &Tokens, s: &str) -> RichText {
    RichText::new(s).color(t.faint).size(12.0)
}
