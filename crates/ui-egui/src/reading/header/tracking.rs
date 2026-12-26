// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Above a message sent from here that asked for votes or receipts: how many answered what, how
//! many had it and read it, and on demand each recipient with their answer and its date. What
//! can't be vouched for (an answer from someone it wasn't sent to) is listed apart, and isn't in
//! any count.

use quatrelle_engine::mime::Report;
use quatrelle_engine::{Aside, AsideWhat, Tracked, Tracking};

use super::*;

/// The height of the recipients' list, at most: it scrolls.
const LIST_H: f32 = 260.0;
/// What isn't counted, shown at most; the rest is a number.
const ASIDE_SHOWN: usize = 5;

/// What became of the sent message `key`, once it's known.
pub(in crate::reading) fn card(s: &Session, t: &Tokens, ui: &mut Ui, key: &MessageKey) {
    let Some(k) = s.tracking(key) else {
        if s.tracking_waits(key) {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(14.0).color(t.faint));
                ui.label(RichText::new(tl!("Looking for the answers and the receipts…")).color(t.dim));
            });
            ui.add_space(8.0);
        }
        return;
    };
    egui::Frame::new().fill(t.accent_soft).corner_radius(6).inner_margin(Margin::symmetric(10, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        summary(t, ui, k);
        let id = egui::Id::unique("tracking-unfolded").with(key.to_id());
        let mut unfolded = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
        if !k.people.is_empty() {
            let (label, icon) = if unfolded { ("Hide the recipients", Icon::ChevronUp) } else { ("Show each recipient", Icon::ChevronDown) };
            let b = egui::Button::new((widgets::menu_icon(Some(icon)), RichText::new(tl!(label)).color(t.text))).frame(false);
            if ui.add(b).clicked() {
                unfolded = !unfolded;
                ui.data_mut(|d| d.insert_temp(id, unfolded));
            }
        }
        if unfolded {
            people(s, t, ui, key, k);
        }
        apart(s, t, ui, k);
        for (said, icon) in notes(k) {
            about::line(ui, icon, t.dim, &said, t.dim);
        }
    });
    ui.add_space(8.0);
}

/// The counts: each choice and how many made it, then what the receipts say.
fn summary(t: &Tokens, ui: &mut Ui, k: &Tracking) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
        if !k.choices.is_empty() {
            for (choice, n) in k.tally() {
                chip(ui, t, Icon::Vote, t.accent, &tf!("{choice}: {n}", choice = choice, n = n));
            }
            chip(ui, t, Icon::Clock, t.dim, &tf!("No answer: {n}", n = k.unanswered()));
        }
        for (icon, tint, said, n) in counts(t, k) {
            if n > 0 {
                chip(ui, t, icon, tint, &said);
            }
        }
        if (k.asked_delivery || k.asked_reading) && k.people.iter().all(|p| p.delivery.is_none() && p.reading.is_none()) {
            chip(ui, t, Icon::Clock, t.dim, tl!("No receipt yet"));
        }
        if k.choices.is_empty() && !k.asked_delivery && !k.asked_reading && k.people.iter().all(|p| p.delivery.is_none() && p.reading.is_none()) {
            ui.label(RichText::new(tl!("This message asked for no vote and no receipt, and nothing was reported about it.")).color(t.text));
        }
    });
}

fn counts(t: &Tokens, k: &Tracking) -> [(Icon, Color32, String, usize); 5] {
    let delivery = |r: Report| k.count(|p| p.delivery.as_ref().is_some_and(|d| d.what == r));
    let reading = |r: Report| k.count(|p| p.reading.as_ref().is_some_and(|d| d.what == r));
    let (failed, delayed, delivered) = (delivery(Report::Failed), delivery(Report::Delayed), delivery(Report::Delivered));
    let (read, deleted) = (reading(Report::Displayed), reading(Report::Deleted));
    [
        (Icon::NotDelivered, t.danger, tf!("Not delivered: {n}", n = failed), failed),
        (Icon::Delayed, t.warn, tf!("Delayed: {n}", n = delayed), delayed),
        (Icon::Delivered, t.dim, tf!("Delivered: {n}", n = delivered), delivered),
        (Icon::Read, t.dim, tf!("Read: {n}", n = read), read),
        (Icon::Delete, t.dim, tf!("Deleted unread: {n}", n = deleted), deleted),
    ]
}

/// A count, with its icon. Its width is known before it's placed, so it goes to the next line
/// when there's no room left on this one.
fn chip(ui: &mut Ui, t: &Tokens, icon: Icon, tint: Color32, text: &str) {
    const PAD: f32 = 8.0;
    const ICON: f32 = 14.0;
    const GAP: f32 = 5.0;
    let font = egui::TextStyle::Body.resolve(ui.style());
    let most = (ui.max_rect().width() - 2.0 * PAD - ICON - GAP).max(20.0);
    let galley = widgets::one_line(ui, text, font, t.text, most);
    let size = vec2(galley.size().x + 2.0 * PAD + ICON + GAP, galley.size().y.max(ICON) + 6.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 10.0, t.surface);
    icons::paint(p, Rect::from_center_size(egui::pos2(rect.left() + PAD + ICON / 2.0, rect.center().y), vec2(ICON, ICON)), icon, tint);
    p.galley(egui::pos2(rect.left() + PAD + ICON + GAP, rect.center().y - galley.size().y / 2.0), galley, t.text);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
}

/// Each recipient: who, then a line for each thing followed. Only the rows in sight are laid out.
fn people(s: &Session, t: &Tokens, ui: &mut Ui, key: &MessageKey, k: &Tracking) {
    let delivery = k.asked_delivery || k.people.iter().any(|p| p.delivery.is_some());
    let reading = k.asked_reading || k.people.iter().any(|p| p.reading.is_some());
    let facts = [!k.choices.is_empty(), delivery, reading];
    let line_h = ui.text_style_height(&egui::TextStyle::Body).max(16.0) + 2.0;
    let lines = facts.iter().filter(|f| **f).count().saturating_add(1);
    let row_h = line_h * lines as f32 + 6.0;
    ui.spacing_mut().item_spacing.y = 0.0;
    egui::ScrollArea::vertical().id_salt(("tracking", key.to_id())).max_height(LIST_H).auto_shrink([false, true]).show_rows(
        ui,
        row_h,
        k.people.len(),
        |ui, rows| {
            for p in k.people.get(rows).unwrap_or_default() {
                ui.allocate_ui(vec2(ui.available_width(), row_h), |ui| {
                    ui.set_min_height(row_h);
                    one(ui, line_h, None, &named(p), t.text);
                    for (icon, tint, said) in facts_of(s, t, p, facts) {
                        one(ui, line_h, Some((icon, tint)), &said, t.dim);
                    }
                });
            }
        },
    );
    ui.spacing_mut().item_spacing.y = 4.0;
    if k.more_people > 0 {
        ui.label(RichText::new(tf!("And {n} other recipients.", n = k.more_people)).color(t.dim).small());
    }
}

/// One line of the list, cut at the width there is (whole when pointed at).
fn one(ui: &mut Ui, h: f32, icon: Option<(Icon, Color32)>, text: &str, color: Color32) {
    ui.allocate_ui_with_layout(vec2(ui.available_width(), h), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if let Some((icon, tint)) = icon {
            ui.add_space(12.0);
            let (ir, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
            icons::paint(ui.painter(), ir, icon, tint);
        }
        let text = if icon.is_none() {
            RichText::new(text).color(color).font(theme::bold(egui::TextStyle::Body.resolve(ui.style()).size))
        } else {
            RichText::new(text).color(color)
        };
        ui.add(egui::Label::new(text).truncate());
    });
}

fn named(p: &Tracked) -> String {
    let name = p.who.name.trim();
    if name.is_empty() || name.eq_ignore_ascii_case(&p.who.email) { p.who.email.clone() } else { format!("{name} <{}>", p.who.email) }
}

fn facts_of(s: &Session, t: &Tokens, p: &Tracked, shown: [bool; 3]) -> Vec<(Icon, Color32, String)> {
    let when = |at: i64| crate::i18n::date(&dates::full_time(at, &s.clock));
    let mut out = Vec::new();
    if shown[0] {
        out.push(match &p.vote {
            Some(v) => (Icon::Vote, t.accent, tf!("Answered {choice}, {when}", choice = v.what, when = when(v.at))),
            None => (Icon::Clock, t.faint, tl!("No answer yet").to_string()),
        });
    }
    if shown[1] {
        out.push(match &p.delivery {
            Some(d) => reported(t, d.what, &when(d.at)),
            None => (Icon::Clock, t.faint, tl!("Nothing said of its delivery yet").to_string()),
        });
    }
    if shown[2] {
        out.push(match &p.reading {
            Some(d) => reported(t, d.what, &when(d.at)),
            None => (Icon::Clock, t.faint, tl!("Nothing said of its reading yet").to_string()),
        });
    }
    out
}

fn reported(t: &Tokens, what: Report, when: &str) -> (Icon, Color32, String) {
    match what {
        Report::Failed => (Icon::NotDelivered, t.danger, tf!("Not delivered, {when}", when = when)),
        Report::Delayed => (Icon::Delayed, t.warn, tf!("Not delivered yet, {when}", when = when)),
        Report::Delivered => (Icon::Delivered, t.dim, tf!("Delivered, {when}", when = when)),
        Report::Displayed => (Icon::Read, t.dim, tf!("Read, {when}", when = when)),
        Report::Deleted => (Icon::Delete, t.dim, tf!("Deleted unread, {when}", when = when)),
    }
}

/// What doesn't count, and why.
fn apart(s: &Session, t: &Tokens, ui: &mut Ui, k: &Tracking) {
    if k.others.is_empty() {
        return;
    }
    ui.add_space(4.0);
    ui.label(RichText::new(tl!("Not counted:")).color(t.text));
    for a in k.others.iter().take(ASIDE_SHOWN) {
        about::line(ui, Icon::Warning, t.warn, &aside(s, a), t.text);
    }
    let more = k.others.len().saturating_sub(ASIDE_SHOWN).saturating_add(k.more_others);
    if more > 0 {
        ui.label(RichText::new(tf!("And {n} more", n = more)).color(t.dim).small());
    }
}

fn aside(s: &Session, a: &Aside) -> String {
    let when = crate::i18n::date(&dates::full_time(a.said.at, &s.clock));
    let what = match &a.said.what {
        AsideWhat::Vote(c) => tf!("Answered {choice}, {when}", choice = c, when = when),
        AsideWhat::Report(Report::Failed) => tf!("Not delivered, {when}", when = when),
        AsideWhat::Report(Report::Delayed) => tf!("Not delivered yet, {when}", when = when),
        AsideWhat::Report(Report::Delivered) => tf!("Delivered, {when}", when = when),
        AsideWhat::Report(Report::Displayed) => tf!("Read, {when}", when = when),
        AsideWhat::Report(Report::Deleted) => tf!("Deleted unread, {when}", when = when),
    };
    if a.unconfirmed {
        tf!("{who} ({what}): your server couldn't confirm who this is from.", who = a.who, what = what)
    } else {
        tf!("{who} ({what}): this message wasn't sent to this address from here.", who = a.who, what = what)
    }
}

/// What may be missing from it.
fn notes(k: &Tracking) -> Vec<(String, Icon)> {
    let mut out = Vec::new();
    if k.bcc_unsaid {
        out.push((tl!("The copy of this message kept here doesn't say who was in Bcc: they aren't in the list.").to_string(), Icon::Info));
    }
    if k.to_come > 0 {
        out.push((tf!("Answers and receipts being downloaded: {n}", n = k.to_come), Icon::Info));
    }
    if k.unread > 0 {
        out.push((
            tf!("Answers and receipts not downloaded, so not counted: {n}. Tracking, under More actions, asks for more.", n = k.unread),
            Icon::Warning,
        ));
    }
    if k.partial {
        out.push((tl!("Some replies don't say whether they are votes: the count may be incomplete.").to_string(), Icon::Info));
    }
    if k.cut {
        out.push((tl!("There was too much mail to look through: some answers or receipts may be missing.").to_string(), Icon::Info));
    }
    out
}
