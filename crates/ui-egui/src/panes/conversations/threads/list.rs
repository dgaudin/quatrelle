// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The threads listed beside a conversation, the most recently active first: each its title and when
//! something last came, who wrote last and what, how many answered, a bell when the user follows it and
//! the dot of new replies; a click opens it. Without any, the way to begin one. Among those of several
//! conversations (`panes/talk/threads/followed.rs`), a thread says its own in place of its last words.

use egui::{Color32, Rect, RichText, Sense, Ui, pos2, vec2};
use quatrelle_engine::ChatMembers;
use quatrelle_engine::model::dates::Clock;
use quatrelle_engine::model::pim::teams::{ThreadSummary, one_line};
use serde_json::json;

use super::super::chat::name_of;
use super::super::view::Service;
use super::{DOT, ICON, called, dot, focus_ring, replies, said, start, when};
use crate::icons::{self, Icon};
use crate::theme::Tokens;
use crate::{Action, theme, widgets};

/// How tall a thread is in it, and its margin.
pub(crate) const ROW: f32 = 66.0;
const MARGIN: f32 = 8.0;
/// The most characters of the name of who wrote last.
const NAME: usize = 40;

/// `threads` of conversation `chat` of `service`; `write`: one can be begun there. Whether that is what
/// was asked ([`begin`](super::begin)).
pub(crate) fn list(
    ui: &mut Ui,
    t: &Tokens,
    clock: &Clock,
    service: Service,
    chat: &str,
    threads: &[ThreadSummary],
    write: bool,
    acts: &mut Vec<Action>,
) -> bool {
    if threads.is_empty() {
        ui.add_space(6.0);
        ui.label(RichText::new(tl!("No thread in this conversation")).color(t.dim));
        ui.add_space(6.0);
        return write && ui.button(tl!("Start a thread…")).clicked();
    }
    egui::ScrollArea::vertical().id_salt(("threads", chat)).auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        for thread in threads {
            if row(ui, t, clock, service, thread, None, false).clicked() {
                acts.extend(service.act("openThread", json!({"chat": chat, "thread": thread.root})));
            }
        }
    });
    false
}

/// Who wrote last in `thread` and what, on one line: "Bob: It left yesterday"; empty without a reply.
fn last(service: Service, thread: &ThreadSummary) -> String {
    let name = widgets::shorten(&name_of(service, &ChatMembers::default(), &thread.last_from), NAME);
    let line = one_line(&thread.last_line);
    match (name.is_empty(), line.is_empty()) {
        (false, false) => tf!("{what}: {value}", what = name, value = line),
        (true, _) => line,
        (false, true) => name,
    }
}

/// One thread, drawn when it is in view; `of`: its conversation, where that isn't known already; `open`:
/// it is the one open there.
pub(crate) fn row(ui: &mut Ui, t: &Tokens, clock: &Clock, service: Service, thread: &ThreadSummary, of: Option<&str>, open: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    let words = of.map_or_else(|| last(service, thread), one_line);
    let place = of.map(|_| tf!("in {conversation}", conversation = words));
    widgets::named(ui, &resp, &said(thread, &[place.as_deref().unwrap_or(&words), &when(thread.last_at, clock)]), true, of.map(|_| open));
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let (new, painter) = (thread.fresh.any(), ui.painter_at(rect));
    let fill = if open {
        t.accent_soft
    } else if resp.hovered() {
        t.hover_row
    } else {
        Color32::TRANSPARENT
    };
    painter.rect_filled(rect, 6.0, fill);
    focus_ring(ui, t, &resp, rect.shrink(1.0));
    let inside = rect.shrink2(vec2(MARGIN, 7.0));
    let (first, second, third) = (inside.top(), inside.top() + 19.0, inside.top() + 36.0);
    // Its title and when something last came.
    let font = |size| if new { theme::bold(size) } else { theme::regular(size) };
    let time = painter.layout_no_wrap(when(thread.last_at, clock), font(12.0), if new { t.accent } else { t.dim });
    let time_at = start(inside, inside.width() - time.size().x, time.size().x);
    let icon = Rect::from_min_size(pos2(start(inside, 0.0, 16.0), first + 1.0), vec2(16.0, 16.0));
    icons::paint(&painter, icon, Icon::Threads, if new { t.accent } else { t.dim });
    let title = widgets::one_line(ui, &called(thread), font(13.5), t.text, (inside.width() - ICON - time.size().x - 8.0).max(40.0));
    painter.galley(pos2(start(inside, ICON, title.size().x), first), title, t.text);
    painter.galley(pos2(time_at, first + 1.0), time, t.dim);
    // Who wrote last, and what; or its conversation.
    let words = widgets::one_line(ui, &words, theme::regular(12.5), t.dim, inside.width() - ICON);
    painter.galley(pos2(start(inside, ICON, words.size().x), second), words, t.dim);
    // How many answered, the bell, what is new.
    let count = painter.layout_no_wrap(replies(thread.replies), theme::regular(12.0), t.dim);
    let (mut from, middle) = (ICON + count.size().x + 8.0, third + count.size().y / 2.0);
    painter.galley(pos2(start(inside, ICON, count.size().x), third), count, t.dim);
    if thread.followed && of.is_none() {
        icons::paint(&painter, Rect::from_min_size(pos2(start(inside, from, 14.0), middle - 7.0), vec2(14.0, 14.0)), Icon::Reminder, t.dim);
        from += ICON;
    }
    if new {
        dot(&painter, t, start(inside, from, 8.0), middle);
        let g = widgets::one_line(ui, tl!("New replies"), theme::bold(12.0), t.accent, (inside.width() - from - DOT).max(20.0));
        painter.galley(pos2(start(inside, from + DOT, g.size().x), middle - g.size().y / 2.0), g, t.accent);
    }
    resp
}
