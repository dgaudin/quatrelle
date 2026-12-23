// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! How far the others have read a Talk conversation: the ticks beside the user's own messages
//! ([`ticks`]: one, sent; two, read), and, under the last of them that was read, by whom
//! ([`read_by`]): the other person's picture in a conversation of two, "Read by everyone" in a
//! group. It stands under one message only, and goes down as they read on.
//!
//! What isn't known isn't said. Talk gives one mark for a whole room, the least of those who
//! share how far they read, never who they are: someone who keeps it to themselves isn't counted,
//! and with nobody else counted the mark is the user's own reading. So nobody is named before the
//! server's answers prove that someone else is counted (`TalkRoom::others_counted`), and once they
//! prove that nobody is, the ticks go too (`ChatView::read_mark`).

use egui::{RichText, Sense, Ui, vec2};
use quatrelle_engine::model::pim::teams::{ChatMessage, MessageKind, one_line};

use super::RowPicture;
use super::chat::{Pane, Service};
use super::list::picture_of;
use super::view::ReadBy;
use crate::theme::{self, Tokens};
use crate::widgets;

/// How big the picture of who read is, in points.
const SIDE: f32 = 16.0;

/// Whether the others have read the user's own Talk message `m`: none when the room says nothing of
/// it (the server can't, the message isn't the user's own, or it isn't a message shown).
pub(super) fn tick_state(p: &Pane, m: &ChatMessage) -> Option<bool> {
    let mark = p.view.read_mark?;
    if p.view.service != Service::Talk || !p.is_own(m) || m.kind != MessageKind::Message || m.deleted.is_some() || m.unshowable {
        return None;
    }
    let id = number(m)?;
    Some(id <= mark)
}

fn number(m: &ChatMessage) -> Option<i64> {
    m.id.parse::<i64>().ok().filter(|id| *id > 0)
}

/// One tick (sent) or two (read), drawn as lines, with "Sent" or "Read" on hover.
pub(super) fn ticks(ui: &mut Ui, t: &Tokens, read: bool) {
    let (rect, response) = ui.allocate_exact_size(vec2(if read { 17.0 } else { 11.0 }, 11.0), Sense::hover());
    let stroke = egui::Stroke::new(1.5, if read { t.accent } else { t.dim });
    let at = rect.left_center();
    for dx in if read { vec![0.0, 6.0] } else { vec![0.0] } {
        ui.painter().add(egui::Shape::line(
            vec![egui::pos2(at.x + dx + 1.0, at.y), egui::pos2(at.x + dx + 4.0, at.y + 3.5), egui::pos2(at.x + dx + 10.0, at.y - 3.5)],
            stroke,
        ));
    }
    response.on_hover_text(crate::i18n::tc("tick", if read { "Read" } else { "Sent" }));
}

/// The last of the user's own messages the others have read, when it can be said who they are. In
/// a window that stops before the newest messages, only when it is sure to be the last: the mark
/// falls inside the window.
pub(super) fn read_up_to<'a>(p: &Pane<'a>) -> Option<&'a str> {
    p.view.read_by.as_ref()?;
    let mark = p.view.read_mark?;
    let window = p.view.window;
    if p.view.newer_left_out && window.iter().rev().find_map(number).is_none_or(|last| last <= mark) {
        return None;
    }
    window.iter().rev().find(|m| tick_state(p, m) == Some(true)).map(|m| m.id.as_str())
}

/// Who read the message above, under it: the other person's picture, or "Read by everyone".
pub(super) fn read_by(p: &Pane, ui: &mut Ui) {
    let t = &p.t;
    match &p.view.read_by {
        Some(ReadBy::Person(row)) => {
            let said = tf!("Read by {name}", name = one_line(&row.name));
            ui.add_space(2.0);
            let (rect, response) = ui.allocate_exact_size(vec2(SIDE, SIDE), Sense::hover());
            // The picture the list has for the conversation.
            if let RowPicture::Person { initials, .. } | RowPicture::Initials(initials) = picture_of(row) {
                widgets::avatar(ui, rect.center(), SIDE / 2.0, &initials, theme::avatar_color(&row.id, t.dark));
            }
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &said));
            response.on_hover_text(said);
        }
        Some(ReadBy::Everyone) => {
            ui.label(RichText::new(tl!("Read by everyone")).size(11.0).color(t.dim))
                .on_hover_text(tl!("Those who keep to themselves how far they have read aren't counted"));
        }
        None => {}
    }
}
