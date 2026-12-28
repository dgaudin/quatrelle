// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The messages, one under the other ([`messages`]): by day, one sender's in a row, what goes out
//! after them, in an area scrolled to the newest at first, or to the message the chat was opened
//! at, tinted a moment; at the top of it the page before is asked for, and what's on screen stays
//! where it is when that page comes in above. Only the messages in view are laid out
//! (`heights.rs`); a message itself is drawn by `chat.rs`. Where it is all scrolled to is the
//! [`Reading`](crate::conversations::Reading)'s being drawn.

use egui::{Align, RichText, Sense, Ui, vec2};
use quatrelle_engine::Session;
use quatrelle_engine::model::dates;
use quatrelle_engine::model::pim::teams::ChatMessage;

use super::super::Scrolled;
use super::super::threads::{beginning, taller};
use super::heights::Plan;
use super::{ConversationsUi, Pane, Service, message, outgoing, quote, secs, sender_key, text};
use crate::theme;
use crate::{Action, widgets};

/// How near the top (in points) the chat is scrolled for the page before to be asked for.
const TOP: f32 = 40.0;
/// How near the bottom (in points) the last message counts as on screen: less than the shortest is tall.
const END: f32 = 24.0;
/// How long the message a search found stays tinted once it's scrolled to, in seconds.
const FOUND_TINT: f64 = 2.0;

/// The messages, scrolled to the newest at first, or, opened at a search's hit, to its message
/// once the window holds it (the scroll is the user's after), that message tinted
/// [`FOUND_TINT`] seconds; scrolled to the top, the page before is asked for (once a page), and
/// when it comes in above the view stays where it was.
pub(super) fn messages(p: &Pane, c: &mut ConversationsUi, ui: &mut Ui, chat: &str, acts: &mut Vec<Action>) {
    let window = p.view.window;
    let now = ui.input(|i| i.time);
    let teams = p.view.service == Service::Teams;
    let (go_to, opening) = if teams { (p.s.teams.go_to.clone(), p.s.teams.go_to_opening) } else { quote::target(p, c) };
    let go_to = go_to.as_deref();
    if go_to.is_none() {
        c.reading.went_to = None;
    }
    // When this opening was gone to, if it was.
    let gone = c.reading.went_to.filter(|(n, _)| *n == opening).map(|(_, at)| at);
    // The hit's message to scroll to now: once for each opening at it, as soon as the window that
    // opening loaded holds it (a click draws the window it leaves first).
    let scroll = go_to.filter(|g| gone.is_none() && window.iter().any(|m| m.id == *g));
    let tint = go_to.filter(|_| scroll.is_some() || gone.is_some_and(|at| now - at < FOUND_TINT));
    // Messages came in or went above what was being read: the place in the window, now, of the message
    // that was in the middle of the view. Not when the view goes to the hit, nor at the newest, where it stays.
    let up = c.reading.scrolled_up.as_deref() == Some(chat);
    let moved_to = c.reading.chat_view.as_ref().filter(|v| up && scroll.is_none() && v.chat == chat).and_then(|v| {
        let there = window.get(v.place).is_some_and(|m| m.id == v.message);
        if there { None } else { window.iter().position(|m| m.id == v.message) }
    });
    let mut area = egui::ScrollArea::vertical().id_salt(("teams-chat", &c.reading.place, chat)).stick_to_bottom(true).auto_shrink([false, false]);
    if let Some(y) = c.reading.chat_scroll_to.take().filter(|_| scroll.is_none()) {
        area = area.vertical_scroll_offset(y);
    }
    // Where that message ends now; and, for the next frame, the one in the middle of the view, its
    // place and where it ends.
    let (mut moved_ends, mut read) = (None, None);
    let first_pass = ui.ctx().current_pass_index() == 0;
    let out = area.show(ui, |ui| {
        let start = ui.cursor().top();
        egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            c.reading.heights.begin(ui.available_width(), first_pass);
            let (view_top, middle) = (ui.clip_rect().top(), ui.clip_rect().center().y);
            let mut day = None;
            let mut group: Option<Option<String>> = None;
            // A thread begins with its first message, under its day, and how many answered it.
            if let Some(thread) = &p.view.thread {
                if let Some(head) = thread.head {
                    let d = p.s.clock.local_day(secs(head.created));
                    day = Some(d);
                    day_heading(p, ui, d);
                    placed(p, c, ui, head, true, false, view_top, acts);
                }
                beginning(p, ui, thread);
            }
            for (n, m) in window.iter().enumerate() {
                let d = p.s.clock.local_day(secs(m.created));
                if day != Some(d) {
                    day = Some(d);
                    group = None;
                    day_heading(p, ui, d);
                }
                let top = ui.cursor().top();
                let key = sender_key(p.view.service, m);
                let first = group.as_ref() != Some(&key);
                group = Some(key.clone());
                // The hit's message: its tint painted behind it once its place is known.
                let behind = (tint == Some(m.id.as_str())).then(|| (ui.painter().add(egui::Shape::Noop), ui.cursor().top()));
                if key.is_none() {
                    system(p, ui, m);
                    group = None;
                } else {
                    // The message gone to is laid out wherever it is: it's scrolled to.
                    placed(p, c, ui, m, first, tint == Some(m.id.as_str()), view_top, acts);
                }
                let ends = ui.cursor().top() - start;
                if read.is_none() || top <= middle {
                    read = Some((n, ends));
                }
                if moved_to == Some(n) {
                    moved_ends = Some(ends);
                }
                if let Some((at, from)) = behind {
                    let r = egui::Rect::from_x_y_ranges(ui.max_rect().x_range(), from..=ui.min_rect().bottom()).expand2(vec2(8.0, 3.0));
                    ui.painter().set(at, egui::Shape::rect_filled(r, 6.0, p.t.hover_row));
                    if scroll == Some(m.id.as_str()) {
                        ui.scroll_to_rect_animation(r, Some(Align::Center), egui::style::ScrollAnimation::none());
                    }
                }
            }
            if p.view.newer_left_out {
                newest_link(p, ui, chat, acts);
            }
            outgoing::outgoing(p, c, ui, chat, acts);
            ui.add_space(8.0);
        });
    });
    // Gone to once the heights around it are known: until then it's scrolled to again.
    if scroll.is_some() {
        if c.reading.heights.settled() {
            c.reading.went_to = Some((opening, now));
        } else {
            ui.ctx().request_repaint();
        }
    } else {
        c.reading.heights.idle();
    }
    // The tint goes once its time is up.
    if let Some((_, at)) = &c.reading.went_to {
        let left = FOUND_TINT - (now - *at);
        if left > 0.0
            && let Ok(wait) = std::time::Duration::try_from_secs_f64(left)
        {
            ui.ctx().request_repaint_after(wait);
        }
    }
    let (height, offset, view) = (out.content_size.y, out.state.clamped_offset().y, out.inner_rect.height());
    let grew = c.reading.heights.above();
    c.reading.heights.end(window.iter());
    if let Some((ends, was)) = moved_ends.zip(c.reading.chat_view.as_ref()) {
        // By how far that message went, not by how much taller the chat is: once the window is full,
        // as many messages go at its other end.
        c.reading.chat_scroll_to = Some((was.offset + ends - was.ends).max(0.0));
        ui.ctx().request_discard("messages came in or went above");
    } else if grew != 0.0 && scroll.is_none() {
        // Heights above the view became known: what's on screen stays where it is (at the
        // newest, the scroll stays there by itself), and the frame is laid out again before it's
        // drawn.
        if height - view - offset > 1.0 {
            c.reading.chat_scroll_to = Some(offset + grew);
        }
        ui.ctx().request_discard("heights above the view became known");
    } else if c.reading.chat_view.as_ref().is_some_and(|v| v.chat == chat)
        && height > view + 1.0
        && offset <= TOP
        && let Some(first) = window.front()
        && c.reading.older_asked != Some(first.created)
    {
        c.reading.older_asked = Some(first.created);
        acts.extend(p.view.ask_older(chat));
    }
    // What is under the view isn't read: the engine is told so at the next wake.
    let below = scroll.is_some() || p.view.newer_left_out || height - view - offset > END;
    if below != (c.reading.scrolled_up.as_deref() == Some(chat)) {
        c.reading.scrolled_up = below.then(|| chat.to_string());
        ui.ctx().request_repaint();
    }
    c.reading.chat_view = read.and_then(|(place, ends)| {
        let message = window.get(place)?.id.clone();
        Some(Scrolled { chat: chat.to_string(), message, place, ends, offset })
    });
    // Messages out of view still guessed at: a next frame measures more of them.
    if c.reading.heights.guessed() {
        ui.ctx().request_repaint();
    }
}

/// `m` where the cursor is, laid out when it is in view or `forced`, else its place left
/// (`heights.rs`); `first` of a row of its sender's.
#[allow(clippy::too_many_arguments)]
fn placed(p: &Pane, c: &mut ConversationsUi, ui: &mut Ui, m: &ChatMessage, first: bool, forced: bool, view_top: f32, acts: &mut Vec<Action>) {
    match c.reading.heights.plan(ui, m, first, forced, || taller(&p.view, m)) {
        Plan::Skip(h) => {
            ui.add_space(h);
            // The ids after it stay those they have when it's drawn.
            ui.skip_ahead_auto_ids(1);
        }
        plan => {
            let top = ui.cursor().top();
            ui.push_id(&m.id, |ui| {
                if plan == Plan::Measure {
                    ui.set_invisible();
                }
                message(p, c, ui, m, first, acts);
            });
            c.reading.heights.laid(m, first, top, ui.cursor().top() - top, view_top);
        }
    }
}

/// Newer messages left out (opened at an older one): the way to them, under the last message
/// received, which opens the chat again at its newest.
fn newest_link(p: &Pane, ui: &mut Ui, chat: &str, acts: &mut Vec<Action>) {
    ui.add_space(12.0);
    ui.vertical_centered(|ui| {
        // In the accent: the window's text colour would make it read as a line of the chat.
        if ui.link(RichText::new(tl!("Go to the newest messages")).size(13.0).color(p.t.accent)).clicked() {
            acts.extend(p.view.ask_newest(chat));
        }
    });
}

/// A day's heading, centred between two lines.
fn day_heading(p: &Pane, ui: &mut Ui, day: i64) {
    let t = &p.t;
    ui.add_space(12.0);
    let label = day_label(p.s, day);
    let g = ui.painter().layout_no_wrap(label, theme::bold(12.0), t.dim);
    let (r, said) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y + 4.0), Sense::hover());
    said.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, g.text()));
    let (mid, w) = (r.center(), g.size().x);
    let stroke = egui::Stroke::new(1.0, t.border);
    ui.painter().hline(r.left()..=(mid.x - w / 2.0 - 10.0), mid.y, stroke);
    ui.painter().hline((mid.x + w / 2.0 + 10.0)..=r.right(), mid.y, stroke);
    ui.painter().galley(mid - g.size() / 2.0, g, t.dim);
    ui.add_space(4.0);
}

/// A system line (someone added, the chat renamed): one centred dim line; none when it says
/// nothing.
fn system(p: &Pane, ui: &mut Ui, m: &ChatMessage) {
    let line = text::system_line(&m.body.plain());
    if line.is_empty() {
        return;
    }
    ui.add_space(6.0);
    ui.vertical_centered(|ui| {
        let g = widgets::one_line(ui, &line, theme::regular(12.0), p.t.dim, ui.available_width());
        ui.label(g);
    });
}

/// A day's heading: "Today", "Yesterday", else the date.
fn day_label(s: &Session, day: i64) -> String {
    match dates::today(&s.clock) - day {
        0 => tl!("Today").to_string(),
        1 => tl!("Yesterday").to_string(),
        _ => crate::i18n::date(&dates::day_label(day)),
    }
}
