// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A thread in its conversation: its title over the words of its first message ([`titled`]), and under
//! that message the way in it ([`line`]): how many answered and when last, a bell when the user follows
//! it, and "New replies" after a dot when there are some, on a line of its own where there is no room.
//! It is one control, for the pointer, the keyboard and a screen reader alike.

use egui::{Rect, Sense, Stroke, Ui, pos2, vec2};
use quatrelle_engine::model::pim::teams::ChatMessage;
use serde_json::json;

use super::super::Pane;
use super::{DOT, ICON, answered, begun, dot, focus_ring, heading, said, start};
use crate::icons::{self, Icon};
use crate::{Action, i18n, theme, widgets};

/// A line of it, and the gap between its two parts.
const LINE: f32 = 20.0;
const GAP: f32 = 12.0;
/// How much taller a message is for the thread it begins, while it isn't laid out yet: its title, and
/// the way in.
pub(super) const TALLER: f32 = 48.0;

/// The title of the thread `m` begins, over its words, `width` wide at most.
pub(in super::super) fn titled(p: &Pane, ui: &mut Ui, m: &ChatMessage, width: f32) {
    let Some(thread) = begun(&p.view, m).filter(|t| t.title.is_some()) else { return };
    heading(ui, &p.t, &thread, 13.5, width);
}

/// Under the first message of a thread: how many answered it, and a click that opens it.
pub(in super::super) fn line(p: &Pane, ui: &mut Ui, m: &ChatMessage, acts: &mut Vec<Action>) {
    let (Some(thread), Some(chat)) = (begun(&p.view, m), p.view.open) else { return };
    let (t, room) = (&p.t, ui.available_width().max(80.0));
    let bell = if thread.followed { ICON } else { 0.0 };
    let words = widgets::one_line(ui, &answered(&thread, &p.session().clock), theme::regular(12.5), t.accent, room - 14.0 - bell);
    let way = words.size().x + 14.0;
    let new = thread.fresh.any().then(|| widgets::one_line(ui, tl!("New replies"), theme::bold(12.5), t.accent, room - DOT));
    let news = new.as_ref().map_or(0.0, |g| DOT + g.size().x);
    let beside = way + bell + GAP + news <= room;
    let size = match (&new, beside) {
        (None, _) => vec2(way + bell, LINE),
        (Some(_), true) => vec2(way + bell + GAP + news, LINE),
        (Some(_), false) => vec2((way + bell).max(news), 2.0 * LINE),
    };
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    widgets::named(ui, &resp, &said(&thread, &[]), true, None);
    if ui.is_rect_visible(rect) {
        let (painter, first) = (ui.painter(), rect.top() + LINE / 2.0);
        let at = pos2(start(rect, 0.0, words.size().x), first - words.size().y / 2.0);
        if resp.hovered() || resp.has_focus() {
            painter.hline(at.x..=at.x + words.size().x, at.y + words.size().y, Stroke::new(1.0, t.accent));
        }
        painter.galley(at, words, t.accent);
        let on = if i18n::current().rtl() { Icon::ChevronLeft } else { Icon::ChevronRight };
        icons::paint(painter, Rect::from_min_size(pos2(start(rect, way - 12.0, 12.0), first - 6.0), vec2(12.0, 12.0)), on, t.accent);
        if thread.followed {
            let at = pos2(start(rect, way + 4.0, 14.0), first - 7.0);
            icons::paint(painter, Rect::from_min_size(at, vec2(14.0, 14.0)), Icon::Reminder, t.dim);
        }
        if let Some(g) = new {
            let (from, y) = if beside { (way + bell + GAP, first) } else { (0.0, first + LINE) };
            dot(painter, t, start(rect, from, 8.0), y);
            painter.galley(pos2(start(rect, from + DOT, g.size().x), y - g.size().y / 2.0), g, t.accent);
        }
    }
    focus_ring(ui, t, &resp, rect);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if resp.clicked() {
        acts.extend(p.view.service.act("openThread", json!({"chat": chat, "thread": thread.root})));
    }
    if thread.followed {
        resp.on_hover_text(tl!("You follow this thread"));
    }
}
