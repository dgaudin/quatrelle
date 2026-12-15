// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Searching the conversations, at the top of Talk's list: a box ("Search messages", at most 200
//! characters), a case "In this conversation" while one is open, and, while a search is on, its
//! results in place of the rooms, grouped by account when there are several: the conversation's
//! name (the list's, by token; else the server's title), a mark for a guest or a user of another
//! server, one line of the message and its date; a click opens the conversation at that message
//! (`talk.openHit`), and "More results" asks the next page (`talk.searchMore`).
//!
//! The search is asked [`WAIT`] after the last key (at once with Enter), never under two
//! characters; with the box emptied (or under two characters) it is closed (`talk.search` with an
//! empty query). Only the user's own keys ask: nothing is searched for by itself.
//!
//! What is hostile here: the titles and lines came from a server (the engine bounded them, they
//! are put on one line again and cut to the room there is); a guest or a user of another server
//! is marked as one whatever name the line shows; the words of a server's error are never drawn
//! except those [`super::why_text`] knows.

use egui::{Color32, Key, Sense, TextEdit, Ui, pos2, vec2};
use quatrelle_engine::Session;
use quatrelle_engine::model::dates;
use quatrelle_engine::model::pim::talk::{SEARCH_MAX, SEARCH_MIN, SEARCH_MISSING, TalkHit, row_id};
use quatrelle_engine::model::pim::teams::{Sender, one_line};
use serde_json::json;

use crate::panes::conversations::tag;
use crate::theme::{self, Tokens};
use crate::{Action, UiState, widgets};

/// How long after the last key the search is asked, in seconds.
const WAIT: f64 = 0.3;
/// A result's height, a heading's, and a line of words'.
const HIT_H: f32 = 52.0;
const HEAD_H: f32 = 26.0;
const NOTE_H: f32 = 28.0;

/// What the box holds and when it asks.
#[derive(Default)]
pub(crate) struct SearchBox {
    /// What is typed.
    pub(crate) text: String,
    /// Only the open conversation.
    pub(crate) here: bool,
    /// When the search is asked (egui's time), after a key.
    due: Option<f64>,
    /// What the engine was last asked to search: the term, and the conversation (its row) when
    /// only that one is searched, so that opening another asks again.
    sent: Option<(String, Option<String>)>,
    /// The conversation that was open at the last look.
    seen_open: Option<String>,
    /// The keyboard goes to the box at the next frame (Ctrl+E).
    pub(crate) focus: bool,
}

/// The box and its case, above the list; asks (or closes) the search when its time comes.
pub(super) fn bar(s: &Session, ui_state: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    if !s.talk_can_chat() {
        return;
    }
    let now = ui.input(|i| i.time);
    let open_row = s.talk_chats.open.clone();
    let open = open_row.is_some();
    let b = &mut ui_state.talk_search;
    let r = ui.add(TextEdit::singleline(&mut b.text).hint_text(tl!("Search messages")).char_limit(SEARCH_MAX).desired_width(f32::INFINITY));
    if std::mem::take(&mut b.focus) {
        r.request_focus();
    }
    let mut changed = r.changed();
    let mut at_once = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    if r.has_focus() && ui.input(|i| i.key_pressed(Key::Escape)) && !b.text.is_empty() {
        b.text.clear();
        (changed, at_once) = (true, true);
    }
    if open {
        changed |= ui.checkbox(&mut b.here, tl!("In this conversation")).changed();
    }
    if changed {
        b.due = Some(now + WAIT);
    }
    // Another conversation opened under "In this conversation": the results are its, so they
    // are asked again.
    if b.here && b.sent.is_some() && b.seen_open != open_row {
        b.due = Some(now);
    }
    b.seen_open.clone_from(&open_row);
    if at_once {
        b.due = Some(now);
    }
    match b.due {
        Some(due) if now >= due => {
            b.due = None;
            let term = b.text.trim();
            let target = (term.chars().count() >= SEARCH_MIN).then(|| (term.to_string(), open_row.clone().filter(|_| b.here)));
            if target != b.sent {
                match &target {
                    Some((query, here)) => acts.push(Action::Run("talk.search", json!({"query": query, "here": here.is_some()}))),
                    None => acts.push(Action::Run("talk.search", json!({"query": ""}))),
                }
                b.sent = target;
            }
        }
        Some(due) => ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64((due - now).clamp(0.02, WAIT))),
        None => {}
    }
    ui.add_space(6.0);
}

/// The results, in place of the rooms.
pub(super) fn results(s: &Session, ui_state: &UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let Some(search) = s.talk_chats.search.as_ref() else { return };
    let t = ui_state.tokens;
    let several = search.groups.len() > 1;
    let busy = search.groups.iter().any(|g| g.busy);
    let more = search.groups.iter().any(|g| g.more);
    let found = search.groups.iter().any(|g| !g.hits.is_empty());
    let missing = search.groups.iter().any(|g| g.error.as_deref() == Some(SEARCH_MISSING));
    let others: Vec<String> = search.groups.iter().filter_map(|g| g.error.as_deref().filter(|e| *e != SEARCH_MISSING)).map(super::why_text).collect();
    widgets::solid_scroll_bars(ui);
    ui.spacing_mut().item_spacing.y = 0.0;
    egui::ScrollArea::vertical().id_salt("talk-search").auto_shrink([false, false]).show(ui, |ui| {
        for g in &search.groups {
            if several && !g.hits.is_empty() {
                let who = s.account(&g.account).map(|a| widgets::shorten(&one_line(&a.config.email), 40)).unwrap_or_default();
                heading(ui, &t, &who);
            }
            for h in &g.hits {
                if hit(s, ui, &t, &g.account, h).clicked() {
                    acts.push(Action::Run("talk.openHit", json!({"chat": row_id(&g.account, &h.token), "message": h.message.to_string()})));
                }
            }
        }
        for why in &others {
            note(ui, why, t.danger);
        }
        if missing {
            note(ui, tl!("Search isn't available on this server"), t.dim);
        }
        if busy {
            note(ui, tl!("Searching…"), t.dim);
        } else if !found && !missing && others.is_empty() {
            note(ui, tl!("No messages found"), t.dim);
        }
        if more && ui.add_sized([ui.available_width(), 28.0], egui::Button::new(tl!("More results"))).clicked() {
            acts.push(Action::Run("talk.searchMore", json!({})));
        }
    });
}

/// An account's name above its results.
fn heading(ui: &mut Ui, t: &Tokens, who: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEAD_H), Sense::hover());
    if ui.is_rect_visible(rect) {
        let g = widgets::one_line(ui, who, theme::bold(12.0), t.dim, rect.width() - 16.0);
        ui.painter().galley(pos2(rect.left() + 8.0, rect.center().y - g.size().y / 2.0), g, t.dim);
    }
}

/// A line of words under the results.
fn note(ui: &mut Ui, text: &str, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), NOTE_H), Sense::hover());
    if ui.is_rect_visible(rect) {
        let g = widgets::one_line(ui, text, theme::regular(12.5), color, rect.width() - 16.0);
        ui.painter().galley(pos2(rect.left() + 8.0, rect.center().y - g.size().y / 2.0), g, color);
    }
}

/// One result: the conversation's name and the date, then the marks and the line.
fn hit(s: &Session, ui: &mut Ui, t: &Tokens, account: &str, h: &TalkHit) -> egui::Response {
    // A result whose conversation isn't in the list can't be opened: it is shown dimmed, says so,
    // and a click does nothing.
    let room = s.talk_chats.room(&row_id(account, &h.token));
    let openable = room.is_some();
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), HIT_H), if openable { Sense::click() } else { Sense::hover() });
    let listed = room.map(|r| one_line(&r.name)).filter(|n| !n.is_empty());
    let name = listed.unwrap_or_else(|| one_line(&h.title));
    let (strong, soft) = if openable { (t.text, t.dim) } else { (t.dim, t.dim.gamma_multiply(0.8)) };
    let line = one_line(&h.line);
    let date = (h.at > 0).then(|| crate::i18n::date(&dates::list_time(h.at, &s.clock)));
    let mut said = vec![name.clone()];
    if ui.is_rect_visible(rect) {
        let p = ui.painter_at(rect);
        if openable && resp.hovered() {
            p.rect_filled(rect.shrink2(vec2(2.0, 1.0)), 6.0, t.hover_row);
        }
        let (left, right) = (rect.left() + 10.0, rect.right() - 8.0);
        let (line1, line2) = (rect.top() + 8.0, rect.top() + 29.0);
        let mut end = right;
        if let Some(time) = date {
            let g = p.layout_no_wrap(time.clone(), theme::regular(12.0), t.dim);
            end -= g.size().x;
            p.galley(pos2(end, line1 + 1.0), g, t.dim);
            end -= 8.0;
            said.push(time);
        }
        let g = widgets::one_line(ui, &name, theme::bold(13.5), strong, end - left);
        p.galley(pos2(left, line1), g, strong);
        let mut x = left;
        let mut mark = |text: &str, said: &mut Vec<String>| {
            let (w, _) = tag(&p, t, text, x, line2);
            x += w + 6.0;
            said.push(text.to_string());
        };
        if !openable {
            mark(tl!("Not in your list"), &mut said);
        }
        match h.actor {
            Some(Sender::Guest { .. }) => mark(tl!("Guest"), &mut said),
            Some(Sender::Federated { .. }) => mark(tl!("From another server"), &mut said),
            _ => {}
        }
        if !line.is_empty() {
            let g = widgets::one_line(ui, &line, theme::regular(12.5), soft, (right - x).max(10.0));
            p.galley(pos2(x, line2 + 1.0), g, soft);
            said.push(line);
        }
    }
    widgets::named(ui, &resp, &said.join(", "), openable, None);
    resp
}
