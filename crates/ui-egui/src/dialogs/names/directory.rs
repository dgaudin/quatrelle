// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The organisation's address book as its window lists it: name, job title, department, office
//! and phone, a page asked of the server as it's scrolled to; what the server can't do, and what
//! comes from this computer instead, said over the list.
//!
//! What's drawn is what the window holds, however many people there are; the rows come from the
//! session ([`Session::directory_view`]), which knows what to ask.

use quatrelle_engine::model::addr::directory::{Colleague, DirectoryNo};
use quatrelle_engine::{CopyState, DirectoryView, VIEW_ROWS};

use super::*;

/// A row's height.
const ROW: f32 = 24.0;
/// Rows asked for before the list was drawn once.
const FIRST: usize = 40;

/// The address book listed.
#[derive(Clone, Debug, Default)]
pub struct Listing {
    pub account: String,
    pub view: DirectoryView,
    pub copy: CopyState,
    /// The days the copy was taken and the people seen, here.
    copied_on: String,
    seen_on: String,
    /// The row [`DirectoryView::rows`] begin at, and the rows the window holds.
    from: usize,
    rows: usize,
    /// How wide the rows were last drawn.
    across: f32,
    /// The one clicked: they stay picked while the list goes on, wherever they are in it.
    pub picked: Option<EmailAddress>,
}

impl Listing {
    /// The rows the window holds, from what the session knows, for the account's address book.
    pub(super) fn refresh(&mut self, s: &mut Session, account: &str, query: &str) {
        if self.account != account {
            *self = Listing { account: account.to_string(), ..Default::default() };
            s.directory_again(account);
        }
        let rows = if self.rows == 0 { FIRST } else { self.rows };
        self.view = s.directory_view(account, query, self.from, rows);
        self.copy = s.directory_copy(account);
        self.copied_on = self.copy.kept.map(|(_, at)| day(s, at)).unwrap_or_default();
        self.seen_on = self.view.seen.map(|at| day(s, at)).unwrap_or_default();
    }

    /// Back at the top, no one picked: the search changed.
    pub(super) fn restart(&mut self, s: &mut Session) {
        s.directory_again(&self.account);
        (self.from, self.picked) = (0, None);
    }

    fn row(&self, i: usize) -> Option<&Colleague> {
        self.view.rows.get(i.checked_sub(self.from)?)?.as_ref()
    }
}

/// The columns' titles and their share of the width; the last ones go first in a narrow window.
const COLUMNS: [(&str, f32); 5] = [("Name", 0.27), ("Job title", 0.24), ("Department", 0.21), ("Office", 0.11), ("Phone", 0.17)];

fn columns(width: f32) -> &'static [(&'static str, f32)] {
    let shown = if width < 380.0 {
        2
    } else if width < 520.0 {
        3
    } else {
        COLUMNS.len()
    };
    COLUMNS.get(..shown).unwrap_or(&COLUMNS)
}

/// The columns' places across `rect`, the first where reading starts.
fn places(rect: Rect) -> Vec<(&'static str, Rect)> {
    let columns = columns(rect.width());
    let all: f32 = columns.iter().map(|(_, w)| w).sum();
    let rtl = crate::i18n::current().rtl();
    let mut from = 0.0;
    let mut out = Vec::new();
    for (name, share) in columns {
        let w = rect.width() * share / all.max(0.1);
        let x = if rtl { rect.max.x - from - w } else { rect.min.x + from };
        out.push((*name, Rect::from_min_size(egui::pos2(x, rect.min.y), vec2(w, rect.height())).shrink2(vec2(6.0, 0.0))));
        from += w;
    }
    out
}

/// `text` in its column, a long one cut short with "…": whether it was.
fn cell(ui: &Ui, place: Rect, text: &str, font: egui::FontId, colour: egui::Color32) -> bool {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, colour);
    job.wrap = egui::text::TextWrapping { max_width: place.width(), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    let g = ui.fonts_mut(|f| f.layout_job(job));
    let cut = g.elided;
    let x = if crate::i18n::current().rtl() { place.max.x - g.size().x } else { place.min.x };
    ui.painter().with_clip_rect(place.expand2(vec2(2.0, 0.0)).intersect(ui.clip_rect())).galley(
        egui::pos2(x, place.center().y - g.size().y / 2.0),
        g,
        colour,
    );
    cut
}

/// The list, its columns' titles over it. `true`: someone was double-clicked.
pub(super) fn list(ui: &mut Ui, id: egui::Id, f: &mut Listing, query: &str, t: &Tokens) -> bool {
    said(ui, f, query, t);
    let (mut head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
    // Over the rows as they were last drawn: the scroll bar takes some of their room, when it's there.
    if f.across > 0.0 {
        head.max.x = head.max.x.min(head.min.x + f.across);
    }
    for (name, place) in places(head) {
        cell(ui, place, tl!(name), theme::regular(12.0), t.dim);
    }
    ui.separator();
    let mut chosen = false;
    let mut seen = f.from..f.from;
    ui.spacing_mut().item_spacing.y = 0.0;
    let area = egui::ScrollArea::vertical().id_salt(id.with(("directory", &f.account, query))).max_height(230.0).auto_shrink([false, false]);
    area.show_rows(ui, ROW, f.view.total, |ui, range| {
        seen = range.clone();
        for i in range {
            let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
            f.across = rect.width();
            let Some(c) = f.row(i) else {
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ListItem, false, tl!("Loading…")));
                cell(ui, rect.shrink2(vec2(6.0, 0.0)), "…", theme::regular(13.5), t.faint);
                continue;
            };
            let who = c.who().email();
            let on = !c.address.is_empty() && f.picked.as_ref().is_some_and(|p| p.email.eq_ignore_ascii_case(&c.address));
            let mut words = vec![c.display()];
            words.extend([c.title.as_str(), c.department.as_str(), c.office.as_str(), c.phone.as_str()].into_iter().filter(|x| !x.is_empty()));
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, !c.address.is_empty(), on, words.join(", ")));
            if on || r.hovered() || r.has_focus() {
                ui.painter().rect_filled(rect, 3.0, if on { t.accent_soft } else { t.hover_row });
            }
            let phone = if c.phone.is_empty() { &c.mobile } else { &c.phone };
            let texts = [c.display(), &c.title, &c.department, &c.office, phone];
            for (k, (text, (_, place))) in texts.into_iter().zip(places(rect)).enumerate() {
                cell(ui, place, text, theme::regular(13.5), if k == 0 { t.text } else { t.dim });
            }
            if c.address.is_empty() {
                r.on_hover_text(tl!("No email address"));
                continue;
            }
            let r = r.on_hover_text(format!("{}\n{}", words.join("\n"), c.address));
            chosen |= r.double_clicked();
            if r.clicked() || r.double_clicked() {
                f.picked = Some(who);
            }
        }
    });
    // What the window holds, asked for at the next frame, with a few rows past each end.
    let from = seen.start.saturating_sub(10);
    let rows = seen.len().saturating_add(20).clamp(FIRST, VIEW_ROWS);
    // One letter is searched after a moment, with nothing else to draw a frame for.
    if f.view.searching {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
    }
    if (from, rows) != (f.from, f.rows) {
        (f.from, f.rows) = (from, rows);
        ui.ctx().request_repaint();
    }
    chosen
}

/// What's to know of the list: why it's not all there, and where it comes from.
fn said(ui: &mut Ui, f: &Listing, query: &str, t: &Tokens) {
    let v = &f.view;
    let line = match &v.no {
        Some(DirectoryNo::NotPermitted) => Some(
            tl!("What you allowed Quatrelle in Microsoft 365 covers your mail, calendar and contacts, not your organisation's address book.")
                .to_string(),
        ),
        Some(DirectoryNo::NotBrowsable | DirectoryNo::NoCopy) => {
            Some(tl!("This server doesn't list its address book: type a name to search it.").to_string())
        }
        Some(DirectoryNo::Failed { why }) => Some(tf!("The address book couldn't be reached: {error}", error = crate::i18n::error(why))),
        None if v.searching && v.total == 0 => Some(tl!("Searching the directory…").to_string()),
        None if v.total == 0 && !f.account.is_empty() => Some(tl!("No one found.").to_string()),
        None if v.more => Some(tl!("More people match: type more of the name.").to_string()),
        None if v.total == 1 && query.trim().is_empty() => Some(tl!("1 person").to_string()),
        None if v.total > 0 && query.trim().is_empty() => Some(tf!("{n} people", n = widgets::count_text(v.total as u64))),
        None => None,
    };
    let seen = v.seen.map(|_| tf!("People seen before, up to {date}, kept on this computer", date = f.seen_on));
    // A copy with nothing newer to come.
    let old = (v.copy.is_some() && f.copy.no == Some(DirectoryNo::NoCopy))
        .then(|| tf!("The server no longer offers a copy: this one, of {date}, won't be renewed.", date = f.copied_on));
    egui::Frame::new().inner_margin(Margin { left: 6, right: 6, top: 4, bottom: 0 }).show(ui, |ui| {
        for line in [line, seen, old].into_iter().flatten() {
            ui.add(egui::Label::new(RichText::new(line).color(t.dim).small()).wrap());
        }
    });
}

/// The day of an instant, as it's written in a line.
pub(super) fn day(s: &Session, at: i64) -> String {
    crate::i18n::date(&quatrelle_engine::model::dates::day_label(s.clock.local_day(at)))
}

/// Under the address book's own window: the copy kept on this computer, taken or removed.
pub(super) fn copy(ui: &mut Ui, f: &Listing, t: &Tokens, acts: &mut Vec<Action>) {
    if matches!(f.view.no, Some(DirectoryNo::NotPermitted)) {
        return;
    }
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        let small = |text: String| RichText::new(text).color(t.dim).small();
        if let Some((n, _)) = f.copy.kept {
            ui.label(small(tf!("Copy of {date} on this computer ({n})", n = widgets::count_text(n as u64), date = f.copied_on)));
        }
        if f.copy.taking {
            ui.label(small(tl!("Taking a copy…").to_string()));
            return;
        }
        match &f.copy.no {
            Some(DirectoryNo::Failed { why }) => {
                ui.label(small(tf!("The copy couldn't be taken: {error}", error = crate::i18n::error(why))));
            }
            Some(_) if f.copy.kept.is_none() => {
                ui.label(small(tl!("This server offers no copy of its address book. The people you see are kept instead.").to_string()));
                return;
            }
            _ => {}
        }
        let run = |id: &'static str| Action::Run(id, json!({"account": f.account}));
        let tip = tl!("To look someone up without the server, and as you type a name. Compared with the server's once a day.");
        let label = if f.copy.kept.is_some() { "Take it again" } else { "Keep a copy on this computer" };
        if ui.link(RichText::new(tl!(label)).small()).on_hover_text(tip).clicked() {
            acts.push(run("directory.download"));
        }
        if f.copy.kept.is_some() && ui.link(RichText::new(tl!("Remove the copy")).small()).clicked() {
            acts.push(run("directory.forget"));
        }
    });
}
