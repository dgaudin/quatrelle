// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Threads as the conversations' screen shows them, whatever the service: under the first message of
//! one, how many answered it and the way in (`threads/line.rs`); over the messages, those with
//! something new (`threads/band.rs`); beside them, one open (`threads/pane.rs`: its first message,
//! its replies and a box of its own, drawn by the conversation's own parts), or their list
//! (`threads/list.rs`); over the box, the title of one being begun (`threads/title.rs`). What is
//! drawn is what a [`ChatView`] has of them, and asks for by the service's commands (`openThread`…):
//! a service that has none, as Teams' chats, draws nothing of it.
//!
//! The thread open is drawn with a [`Reading`] of its own, put in the conversation's place meanwhile:
//! its place ([`place`]) names its scroll, its box and its draft ([`draft_key`]), so neither takes the
//! other's.
//!
//! What is hostile here: a title is a stranger's, and may read like a person's name or the program's:
//! it is on one line, cut, always after the threads' icon, beside who wrote. There may be 200 of them,
//! all with something new: the band is two lines high at most, the list draws those in view.

use std::borrow::Cow;

use quatrelle_engine::model::dates;
use quatrelle_engine::model::pim::teams::{ChatMessage, THREAD_NAME, ThreadSummary, short_line};

use super::Reading;
use super::view::ChatView;
use crate::i18n;

use crate::theme::{self, Tokens};
use crate::widgets;

mod band;
mod line;
mod list;
mod pane;
pub(super) mod title;

pub(super) use band::band;
pub(super) use line::{line, titled};
pub(crate) use list::{ROW, list, row};
pub(super) use pane::beginning;
pub(crate) use pane::{pane, widths};
pub(crate) use title::begin;

/// What the window keeps of the threads.
#[derive(Clone, Debug, Default)]
pub(crate) struct ThreadsUi {
    /// What the open thread keeps between frames, as its conversation does.
    pub(crate) reading: Reading,
    /// The conversation whose threads are listed beside it (its id); one open takes the list's place.
    pub(crate) listed: Option<String>,
}

/// Where the thread `root` is drawn ([`Reading::place`]): no other has it in a frame.
pub(crate) fn place(root: &str) -> String {
    format!("thread {root}")
}

/// The key of the draft of the thread `root` of `chat` ([`Reading::key`]).
pub(crate) fn draft_key(chat: &str, root: &str) -> String {
    Reading { place: place(root), ..Reading::default() }.key(chat)
}

/// The thread of `chat` whose draft's key is `key`; none for the conversation's own, or another's.
pub(super) fn root_of<'a>(chat: &str, key: &'a str) -> Option<&'a str> {
    key.strip_prefix(&draft_key(chat, ""))
}

/// How many replies: "4 replies".
pub(super) fn replies(n: u32) -> String {
    if n == 1 { tl!("1 reply").to_string() } else { tf!("{n} replies", n = n) }
}

/// When something last came in a thread, as the list of conversations says it; empty when it isn't
/// known.
fn when(at: i64, clock: &dates::Clock) -> String {
    if at <= 0 { String::new() } else { i18n::date(&dates::list_time(at.div_euclid(1000), clock)) }
}

/// How many answered `thread`, and when last: "4 replies · last at 09:40", the day in place of those
/// words when it isn't today's ("4 replies · Monday 09:40").
fn answered(thread: &ThreadSummary, clock: &dates::Clock) -> String {
    let (n, time) = (thread.replies, when(thread.last_at, clock));
    let today = clock.local_day(thread.last_at.div_euclid(1000)) == clock.local_day(clock.now);
    match n {
        0 => tl!("Reply in the thread").to_string(),
        _ if time.is_empty() => replies(n),
        _ if !today => format!("{} · {time}", replies(n)),
        1 => tf!("1 reply · last at {time}", time = time),
        _ => tf!("{n} replies · last at {time}", n = n, time = time),
    }
}

/// What `thread` is called, on one line: its title, else its last words (a service whose threads need
/// no title), else how many answered.
fn called(thread: &ThreadSummary) -> String {
    let words = [thread.title.as_deref().unwrap_or_default(), &thread.last_line];
    words.into_iter().map(|w| short_line(w, THREAD_NAME)).find(|w| !w.is_empty()).unwrap_or_else(|| replies(thread.replies))
}

/// `thread` as a screen reader says it, `more` after its name: "Thread: Delivery, 4 replies, New
/// replies".
fn said(thread: &ThreadSummary, more: &[&str]) -> String {
    let (name, count) = (tf!("Thread: {title}", title = called(thread)), replies(thread.replies));
    let mut all = vec![name.as_str()];
    all.extend(more.iter().copied().filter(|m| !m.is_empty()));
    all.push(&count);
    all.extend(thread.fresh.any().then_some(tl!("New replies")));
    all.extend(thread.followed.then_some(tl!("You follow this thread")));
    all.join(", ")
}

/// How wide the dot of new replies is with the gap after it, and an icon with its own.
const DOT: f32 = 12.0;
const ICON: f32 = 20.0;

/// The dot of new replies, in the [`DOT`] points that start at `left`, `y` its middle.
pub(crate) fn dot(painter: &egui::Painter, t: &Tokens, left: f32, y: f32) {
    painter.circle_filled(egui::pos2(left + 4.0, y), 4.0, t.accent);
}

/// The left of what is `width` wide, `from` points after the start of `room`: its left, or its right in
/// a language read from there.
fn start(room: egui::Rect, from: f32, width: f32) -> f32 {
    if i18n::current().rtl() { room.right() - from - width } else { room.left() + from }
}

/// The keyboard's place, shown around `rect`.
fn focus_ring(ui: &egui::Ui, t: &Tokens, resp: &egui::Response, rect: egui::Rect) {
    if resp.has_focus() {
        ui.painter().rect_stroke(rect, 4.0, egui::Stroke::new(1.0, t.accent), egui::StrokeKind::Outside);
    }
}

/// `thread`'s name after the threads' icon, `width` wide at most, whole when the pointer is on it.
fn heading(ui: &mut egui::Ui, t: &Tokens, thread: &ThreadSummary, size: f32, width: f32) {
    let name = called(thread);
    let g = widgets::one_line(ui, &name, theme::bold(size), t.text, (width - ICON).max(40.0));
    let wide = egui::vec2(ICON + g.size().x, g.size().y.max(18.0));
    let (rect, resp) = ui.allocate_exact_size(wide, egui::Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, tf!("Thread: {title}", title = name)));
    let icon = egui::Rect::from_min_size(egui::pos2(start(rect, 0.0, 16.0), rect.center().y - 8.0), egui::vec2(16.0, 16.0));
    crate::icons::paint(ui.painter(), icon, crate::icons::Icon::Threads, t.dim);
    let at = egui::pos2(start(rect, ICON, g.size().x), rect.center().y - g.size().y / 2.0);
    let cut = g.elided;
    ui.painter().galley(at, g, t.text);
    if cut {
        resp.on_hover_text(name);
    }
}

/// How much taller `m` is for the thread it begins, before it was ever laid out.
pub(super) fn taller(view: &ChatView, m: &ChatMessage) -> f32 {
    if begun(view, m).is_some() { line::TALLER } else { 0.0 }
}

/// The thread `m` begins in the conversation `view` shows: as the service listed it, else as the
/// message says it (when it was last answered isn't known then). None for another message, in a thread, or where there are none.
pub(super) fn begun<'a>(view: &ChatView<'a>, m: &ChatMessage) -> Option<Cow<'a, ThreadSummary>> {
    if !view.can.threads || view.thread.is_some() {
        return None;
    }
    if let Some(known) = view.threads.iter().find(|t| t.root == m.id) {
        return Some(Cow::Borrowed(known));
    }
    let mark = m.begins_thread()?;
    let said = ThreadSummary { root: m.id.clone(), title: mark.title.clone(), replies: mark.replies.unwrap_or(0), ..Default::default() };
    said.bounded().map(Cow::Owned)
}
