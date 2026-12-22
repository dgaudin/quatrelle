// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Who is there, as Talk draws it: the dot of a status (the colours of Teams' presence), its word,
//! the line under the name of a one-to-one conversation (the word, then the status message with
//! its icon), and the participants' menu of the bar (a dot, a name and a message for each, then
//! what manages them: `members.rs`).
//!
//! What is hostile here: a status and a name came from a server (the engine bounded them, they are
//! put on one line again and cut to the room there is). A guest is always marked beside their
//! name and never has a dot; a user of another server has the server after their name (a name too
//! long is cut, never the mark after it); a message whose time is past isn't drawn.

use egui::{Color32, Painter, Pos2, RichText, Sense, Ui, vec2};
use quatrelle_engine::model::pim::talk::{StatusKind, TalkPerson, TalkStatus};
use quatrelle_engine::model::pim::teams::{Presence, Sender, one_line, short_line};

use super::members::Foot;
use crate::icons::Icon;
use crate::panes::conversations::presence_color;
use crate::theme::{self, Tokens};
use crate::{i18n, widgets};

/// How wide the participants' menu is.
const MENU_W: f32 = 320.0;
/// How many participants a menu draws.
const MENU_ROWS: usize = quatrelle_engine::model::pim::talk::MAX_PEOPLE;

/// The dot of a status at `at`: the colours of Teams' presence, a bar across it for "Do not
/// disturb".
pub(crate) fn dot(p: &Painter, t: &Tokens, at: Pos2, kind: StatusKind) {
    let Some(color) = presence_color(kind.presence(), t) else { return };
    p.circle_filled(at, 6.0, t.surface);
    p.circle_filled(at, 4.5, color);
    if kind.presence() == Presence::DoNotDisturb {
        p.line_segment([at - vec2(2.5, 0.0), at + vec2(2.5, 0.0)], egui::Stroke::new(1.5, Color32::WHITE));
    }
}

/// What a status is called to others: "Invisible" reads "Offline" (they can't tell it apart).
pub(crate) fn word(kind: StatusKind) -> &'static str {
    let word = match kind {
        StatusKind::Online => "Available",
        StatusKind::Away => "Away",
        StatusKind::Dnd => "Do not disturb",
        StatusKind::Busy => "Busy",
        StatusKind::Invisible | StatusKind::Offline => "Offline",
    };
    i18n::tc("presence", word)
}

/// A status's message with its icon on one line, when it has one at time `now`.
pub(crate) fn message_of(status: &TalkStatus, now: i64) -> Option<String> {
    let (icon, text) = status.shown_message(now)?;
    let text = one_line(text);
    let line = if icon.is_empty() { text } else { format!("{icon} {text}") };
    (!line.is_empty()).then_some(line)
}

/// The status line: the dot, the word, then the message on the same line.
pub(crate) fn status_line(ui: &mut Ui, t: &Tokens, status: &TalkStatus, now: i64) {
    ui.horizontal(|ui| {
        let (at, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
        dot(ui.painter(), t, at.center(), status.kind);
        ui.label(RichText::new(word(status.kind)).size(12.5).color(t.dim));
        if let Some(line) = message_of(status, now) {
            let g = widgets::one_line(ui, &line, theme::regular(12.5), t.dim, ui.available_width());
            ui.label(g);
        }
    });
}

/// How long the name of a guest, or of someone of another server, may be in the menu, in
/// characters: the first that fits whole. What marks them comes after it, and must be read.
const MARKED: [usize; 5] = [80, 40, 24, 14, 8];
/// And that server's: cut no shorter than this.
const SERVER: usize = 24;

/// A participant's name as it's shown, `marked` characters of it where a mark follows: a guest
/// marked as one, a user of another server followed by the server.
fn name_of(who: &Sender, marked: usize) -> String {
    match who {
        Sender::User { name, .. } | Sender::App { name, .. } => one_line(name),
        Sender::Guest { name, .. } => {
            let name = short_line(name, marked);
            if name.is_empty() { tl!("Guest").to_string() } else { tf!("{name} (guest)", name = name) }
        }
        Sender::Federated { name, server, .. } => format!("{} ({})", short_line(name, marked), short_line(server, marked.max(SERVER))),
        Sender::Deleted | Sender::Nobody => String::new(),
    }
}

/// "Participants: n" (`count`, more than `people` in a crowd), and on a click their list, each with
/// a dot and, beside their name, the message of their status; under it, what manages them
/// (`foot`), given back once clicked.
pub(crate) fn participants(ui: &mut Ui, t: &Tokens, people: &[TalkPerson], count: u32, now: i64, foot: Option<Foot>) -> Option<Foot> {
    let mut picked = None;
    ui.menu_button(tf!("Participants: {n}", n = count), |ui| {
        ui.set_width(MENU_W);
        let shown = people.get(..MENU_ROWS.min(people.len())).unwrap_or_default();
        egui::ScrollArea::vertical().max_height(320.0).show_rows(ui, 24.0, shown.len(), |ui, range| {
            for p in shown.get(range).unwrap_or_default() {
                person(ui, t, p, now);
            }
        });
        let Some(foot) = foot else { return };
        ui.separator();
        let label = match foot {
            Foot::Manage => tl!("Manage people…"),
            Foot::NewGroup => tl!("Add people…"),
        };
        if ui.button((widgets::menu_icon(Some(Icon::People)), label)).clicked() {
            picked = Some(foot);
            ui.close();
        }
        if foot == Foot::NewGroup {
            ui.label(RichText::new(tl!("A new group is made; this conversation stays as it is")).size(12.0).color(t.dim));
        }
    });
    picked
}

/// One participant: the dot of their status (a guest has none), their name, their message.
fn person(ui: &mut Ui, t: &Tokens, p: &TalkPerson, now: i64) {
    ui.horizontal(|ui| {
        ui.set_height(22.0);
        let (at, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
        let status = p.status.as_ref().filter(|_| matches!(p.who, Sender::User { .. }));
        if let Some(status) = status {
            dot(ui.painter(), t, at.center(), status.kind);
        }
        let room = (ui.available_width() - 90.0).max(60.0);
        let cut = |marked: usize| widgets::one_line(ui, &name_of(&p.who, marked), theme::regular(13.0), t.text, room);
        let [whole, shorter @ ..] = MARKED;
        let mut g = cut(whole);
        if !matches!(p.who, Sender::User { .. } | Sender::App { .. }) {
            for marked in shorter {
                if g.elided {
                    g = cut(marked);
                }
            }
        }
        ui.label(g);
        let says = match status {
            Some(status) => message_of(status, now),
            None if matches!(p.who, Sender::User { .. }) => Some(tl!("No status").to_string()),
            None => None,
        };
        if let Some(says) = says {
            let g = widgets::one_line(ui, &says, theme::regular(12.0), t.dim, ui.available_width());
            ui.label(g);
        }
    });
}
