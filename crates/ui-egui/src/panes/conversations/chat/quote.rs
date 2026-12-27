// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A reply's quote, above its words (Talk, Webex): the author's name (a guest marked as one, someone
//! outside the organisation too, before it), then the quoted message's first line, on one line each, cut
//! to the bubble, "This message was deleted" when it was, "An older message" when Webex gives nothing of
//! it. A click goes to the quoted message: scrolled to when the window holds it
//! (`Reading::quote_target`, tinted a moment as a search's hit is), else asked of the
//! engine (`talk.openAt`), which reads the messages around it, when the server can
//! (`chat-get-context`); without that the quote is only read.
//!
//! What is hostile here: the quote's name and line are another person's, in a message the server
//! sent: drawn on one line ([`short_line`]: at most [`LINE_CHARS`] characters, no bidi mark or
//! break), cut to the bubble's width, and the click asks only for the id the message carries (the
//! engine takes it only as a number, of the open room).

use egui::{Sense, Ui, vec2};
use quatrelle_engine::ChatMembers;
use quatrelle_engine::model::pim::teams::{ChatMessage, Quote, Sender, one_line, short_line};
use serde_json::json;

use super::{ConversationsUi, Pane, Service, previews};
use crate::theme;
use crate::{Action, widgets};

/// The most characters of a quote's line drawn.
const LINE_CHARS: usize = 200;

/// A message's sender's name, as the chat's members have it when they're one. In Talk a guest
/// without a name is "Guest", a user of another server has theirs after the name ("name
/// (server)"), and a user whose account is gone is "Deleted user".
pub(in crate::panes::conversations) fn name_of(service: Service, members: &ChatMembers, sender: &Sender) -> String {
    // A guest, a user of another server, an account that is gone: said where the service has them.
    let guests = service.has_guests();
    match sender {
        Sender::User { id, name, .. } => {
            let member = service.member(members, id).map(|m| one_line(&m.name)).filter(|n| !n.is_empty());
            member.unwrap_or_else(|| one_line(name))
        }
        Sender::Guest { name, .. } if guests => {
            let name = one_line(name);
            if name.is_empty() { tl!("Guest").to_string() } else { name }
        }
        Sender::Federated { name, server, .. } if guests => {
            let (name, server) = (one_line(name), one_line(server));
            match (name.is_empty(), server.is_empty()) {
                (_, true) => name,
                (true, false) => server,
                (false, false) => tf!("{name} ({server})", name = name, server = server),
            }
        }
        Sender::Deleted if guests => tl!("Deleted user").to_string(),
        Sender::App { name, .. } | Sender::Guest { name, .. } | Sender::Federated { name, .. } => one_line(name),
        Sender::Nobody | Sender::Deleted => String::new(),
    }
}

/// The message to go to: the quote clicked while the window held it, else the one the engine
/// opened the room at; and which going-to it is (each is scrolled to once).
pub(super) fn target(p: &Pane, c: &mut ConversationsUi) -> (Option<String>, u64) {
    let opened_at = || match &p.view.thread {
        Some(t) => t.focus.map(str::to_string),
        None => match p.view.service {
            Service::Talk => p.s.talk_chats.focus.clone(),
            // Its hits are gone to by the messages themselves (`scroll.rs`).
            Service::Teams => None,
            // Nothing opens a space at one of its messages yet.
            Service::Webex => None,
        },
    };
    let go = c.reading.quote_target.clone().or_else(opened_at);
    if c.reading.opening_for != go {
        c.reading.opening_for = go.clone();
        c.reading.opening = c.reading.opening.saturating_add(1);
    }
    (go, c.reading.opening)
}

/// `m`'s quote, above its words, when it has one. A quote of an image shows a small preview of it
/// left of the name (`previews.rs`), its slot held while it comes.
pub(super) fn quote(p: &Pane, c: &mut ConversationsUi, ui: &mut Ui, m: &ChatMessage, width: f32, acts: &mut Vec<Action>) {
    let Some(q) = &m.quoted else { return };
    // In a thread, every answer to its first message is one: what is over them all isn't quoted.
    if p.view.thread.as_ref().is_some_and(|t| t.root == q.id) {
        return;
    }
    let t = &p.t;
    let (name, line) = words(p, q);
    let image = q.image.as_ref().filter(|_| !q.deleted).map(|i| i.file.as_str()).filter(|file| previews::has_slot(p, file));
    let lead = if image.is_some() { previews::SMALL + 6.0 } else { 0.0 };
    let room = (width - 14.0 - lead).max(40.0);
    let name_g = widgets::one_line(ui, &name, theme::bold(11.5), t.text, room);
    let guest = matches!(q.sender, Sender::Guest { .. }) && p.view.service.has_guests();
    let mark = guest.then(|| widgets::one_line(ui, tl!("Guest"), theme::regular(11.0), t.dim, 80.0));
    // "External" is before the name, and never cut: the name gives way. Without one, of no one.
    let outside = (!name.is_empty() && outsider(p, q)).then(|| ui.painter().layout_no_wrap(tl!("External").to_string(), theme::regular(11.0), t.dim));
    let outside_w = outside.as_ref().map_or(0.0, |g| g.size().x + 6.0);
    let name_g = if outside.is_some() { widgets::one_line(ui, &name, theme::bold(11.5), t.text, (room - outside_w).max(20.0)) } else { name_g };
    let line_g = widgets::one_line(ui, &line, theme::regular(12.5), t.dim, room);
    let head = outside_w + name_g.size().x + mark.as_ref().map_or(0.0, |g| g.size().x + 6.0);
    // Webex may give neither who wrote it nor what: one line says so.
    let name_h = if name.is_empty() && p.view.service == Service::Webex { 0.0 } else { name_g.size().y + 1.0 };
    let words_h = name_h + line_g.size().y + 5.0;
    let size = vec2(lead + head.max(line_g.size().x) + 14.0, if image.is_some() { words_h.max(previews::SMALL + 6.0) } else { words_h });
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    // All it shows, who wrote it and whether they're outside included, not its words alone.
    let said = [outside.as_ref().map_or("", |_| tl!("External")), name.as_str(), mark.as_ref().map_or("", |_| tl!("Guest")), line.as_str()];
    let said: Vec<&str> = said.into_iter().filter(|x| !x.is_empty()).collect();
    widgets::named(ui, &resp, &said.join(", "), true, None);
    let painter = ui.painter();
    painter.vline(rect.left() + 1.5, rect.y_range(), egui::Stroke::new(3.0, t.accent));
    let at = rect.left_top() + vec2(10.0 + lead, 2.0);
    if let Some(g) = outside {
        painter.galley(at + vec2(0.0, 1.0), g, t.dim);
    }
    painter.galley(at + vec2(outside_w, 0.0), name_g.clone(), t.text);
    if let Some(g) = mark {
        painter.galley(at + vec2(name_g.size().x + 6.0, 1.0), g, t.dim);
    }
    painter.galley(at + vec2(0.0, name_h), line_g, t.dim);
    if let Some(file) = image {
        let slot = egui::Rect::from_min_size(rect.left_top() + vec2(10.0, 3.0), vec2(previews::SMALL, previews::SMALL));
        previews::small(p, c, ui, file, slot, acts);
    }
    ui.add_space(3.0);
    if resp.hovered() && leads(p, q) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if resp.clicked() {
        go_to(p, c, q, acts);
    }
}

/// A quote's name and its line, each on one line.
fn words(p: &Pane, q: &Quote) -> (String, String) {
    let name = p.sender_name(&q.sender);
    let line = if q.deleted { tl!("This message was deleted").to_string() } else { short_line(&q.line, LINE_CHARS) };
    let line = match p.view.service {
        Service::Teams | Service::Talk => line,
        // Neither the copy nor Webex has it any more; else someone's that has no words: a file.
        Service::Webex if line.is_empty() && name.is_empty() => tl!("An older message").to_string(),
        Service::Webex if line.is_empty() => tl!("File").to_string(),
        Service::Webex => line,
    };
    (name, line)
}

/// Whether who wrote the message quoted is known to be outside the user's organisation, where a service's
/// quotes say it (Webex: `webex_outsider`, of whoever wrote a message).
fn outsider(p: &Pane, q: &Quote) -> bool {
    match p.view.service {
        Service::Teams | Service::Talk => false,
        Service::Webex => p.s.webex_outsider(&ChatMessage { sender: q.sender.clone(), ..Default::default() }) == Some(true),
    }
}

/// Whether a click on a quote goes somewhere, as the pointer says over it.
fn leads(p: &Pane, q: &Quote) -> bool {
    match p.view.service {
        Service::Teams | Service::Talk => true,
        Service::Webex => p.view.message(&q.id).is_some(),
    }
}

/// A click on a quote: the message in the window is scrolled to; else the engine is asked for the
/// messages around it, when the server can.
fn go_to(p: &Pane, c: &mut ConversationsUi, q: &Quote, acts: &mut Vec<Action>) {
    if q.id.is_empty() {
        return;
    }
    if p.view.window.iter().any(|m| m.id == q.id) {
        c.reading.quote_target = Some(q.id.clone());
        // Again, when it's the same one.
        c.reading.opening_for = None;
    } else if p.view.can.context
        && let Some(chat) = p.view.open
    {
        c.reading.quote_target = None;
        acts.extend(p.view.service.act("openAt", json!({"chat": chat, "message": q.id})));
    }
}
