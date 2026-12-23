// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Who voted for what in a poll, where its server says it: on the card, a line of names under each
//! answer, as many as it has room for and the others counted ([`line`]); and the window "Who voted"
//! ([`draw`]), each answer with how many chose it, then a line for each person, with their
//! initials (Talk gives no photo of them). The user is first, as "You". The window only reads: it
//! shows the poll as the engine has it now, and asks for nothing.
//!
//! What is hostile here: the names, the answers and how many there are of each are strangers'. A
//! text is on one line, without bidi or control characters, cut to its row; a guest is always
//! marked as one, and a name that looks like another's is told by the id in its row's tip. The
//! worker gives at most [`POLL_NAMES`](quatrelle_engine::model::pim::talk::POLL_NAMES) names: the
//! card lays out [`LINE_NAMES`] of them for an answer, the window the rows in sight.

use std::sync::Arc;

use egui::{Galley, Key, Modifiers, Rect, RichText, Role, Sense, Stroke, StrokeKind, Ui, vec2};
use quatrelle_engine::model::pim::talk::{POLL_GONE, TalkPoll};
use quatrelle_engine::model::pim::teams::{NAME_CHARS, Sender, one_line, short_line};
use quatrelle_engine::{ChatMembers, Session};

use super::super::{initials, name_of};
use super::{Service, laid, plain, rtl, split, split_end, start_of};
use crate::dialogs::{close_row, title};
use crate::theme::{self, Tokens};
use crate::{Action, Dialog, widgets};

/// The most names laid out for an answer of the card: more than its line has room for.
pub(super) const LINE_NAMES: usize = 8;
/// How wide the window is, inside: as wide as a dialog gets by itself, or what the app's window has
/// room for.
const WIDTH: f32 = 556.0;
/// A row's height, and how many the window has room for, at least and at most.
const ROW_H: f32 = 32.0;
const ROWS: std::ops::RangeInclusive<usize> = 3..=13;
/// What the window has above and under its rows.
const AROUND: f32 = 210.0;
/// The most characters of the question over them.
const QUESTION_SHOWN: usize = 200;
/// The room of someone's initials before their name.
const FACE: f32 = 34.0;

/// Who chose an answer.
#[derive(Clone, Default)]
pub(super) struct Chose<'a> {
    /// The user did, and as the server names them.
    me: bool,
    own: Option<&'a Sender>,
    /// The others the server names, in its order, as far as they were asked for.
    others: Vec<&'a Sender>,
    /// How many did, those who aren't named among them.
    total: usize,
}

/// Who chose each of `poll`'s answers, at most `most` of the others named; `me` is the user's id on
/// the server. Empty where the server names nobody.
pub(super) fn chose<'a>(poll: &'a TalkPoll, me: &str, most: usize) -> Vec<Chose<'a>> {
    if poll.details.is_empty() {
        return Vec::new();
    }
    let mut all = vec![Chose::default(); poll.options.len()];
    for (n, who) in &poll.details {
        let Some(c) = usize::try_from(*n).ok().and_then(|n| all.get_mut(n)) else { continue };
        if matches!(who, Sender::User { id, .. } if !me.is_empty() && id.eq_ignore_ascii_case(me)) {
            (c.me, c.own) = (true, Some(who));
            continue;
        }
        c.total += 1;
        if c.others.len() < most {
            c.others.push(who);
        }
    }
    for (n, c) in all.iter_mut().enumerate() {
        c.me |= poll.mine.iter().any(|m| usize::try_from(*m).is_ok_and(|m| m == n));
        let votes = poll.votes_of(n).and_then(|v| usize::try_from(v).ok()).unwrap_or(0);
        c.total = (c.total + usize::from(c.me)).max(votes);
    }
    all
}

/// Somebody's name; empty for one the server gave none.
fn name(who: &Sender) -> String {
    widgets::shorten(&plain(&name_of(Service::Talk, &ChatMembers::default(), who)), NAME_CHARS)
}

/// Their name, a guest marked as one.
fn named(who: &Sender) -> String {
    let name = name(who);
    match who {
        // One without a name is "Guest" already.
        Sender::Guest { name: given, .. } if !one_line(given).is_empty() => tf!("{name} (guest)", name = name),
        _ => name,
    }
}

/// Who chose an answer, on one line of at most `width`: as many names as fit, then how many others
/// there are. None where nobody is named.
pub(super) fn line(ui: &Ui, t: &Tokens, c: &Chose, width: f32) -> Option<Arc<Galley>> {
    let you = c.me.then(|| tl!("You").to_string());
    let names: Vec<String> = you.into_iter().chain(c.others.iter().map(|w| named(w)).filter(|n| !n.is_empty())).take(LINE_NAMES).collect();
    let first = names.first()?;
    let font = theme::regular(11.5);
    let fits = |text: &str| ui.painter().layout_no_wrap(text.to_string(), font.clone(), t.dim).size().x <= width;
    let said = |k: usize| {
        let some: Vec<&str> = names.iter().take(k).map(String::as_str).collect();
        and_others(&some.join(", "), c.total.saturating_sub(k))
    };
    let text = (1..=names.len()).rev().map(said).find(|s| fits(s)).unwrap_or_else(|| {
        // Not even one: as much of the first as leaves the others counted.
        let cut = |chars: usize| and_others(&widgets::shorten(first, chars), c.total.saturating_sub(1));
        let (mut least, mut most) = (1, first.chars().count().max(1));
        while least < most {
            let middle = (least + most).div_ceil(2);
            if fits(&cut(middle)) { least = middle } else { most = middle - 1 }
        }
        cut(least)
    });
    Some(laid(ui, &text, font, t.dim, width, 1))
}

fn and_others(names: &str, n: usize) -> String {
    match n {
        0 => names.to_string(),
        1 => tf!("{names} and 1 other", names = names),
        n => tf!("{names} and {n} others", names = names, n = n),
    }
}

/// The poll whose voters the window shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VotersForm {
    /// The conversation (a row id) and the poll's number.
    pub(crate) chat: String,
    pub(crate) poll: i64,
}

/// What opens the window for poll `poll` of conversation `chat`.
pub(super) fn open(chat: &str, poll: i64) -> Action {
    Action::Dialog(Dialog::TalkVoters(VotersForm { chat: chat.to_string(), poll }))
}

/// A row of the window.
enum Row<'a> {
    Answer(&'a str, usize),
    /// Someone; whether it is the user.
    Person(Option<&'a Sender>, bool),
    /// So many the server doesn't name.
    Others(usize),
}

fn rows<'a>(poll: &'a TalkPoll, me: &str) -> Vec<Row<'a>> {
    let mut rows = Vec::with_capacity(poll.details.len() + 2 * poll.options.len());
    for (answer, c) in poll.options.iter().zip(chose(poll, me, usize::MAX)) {
        rows.push(Row::Answer(answer, c.total));
        if c.me {
            rows.push(Row::Person(c.own, true));
        }
        let left = c.total.saturating_sub(c.others.len() + usize::from(c.me));
        rows.extend(c.others.into_iter().map(|who| Row::Person(Some(who), false)));
        if left > 0 {
            rows.push(Row::Others(left));
        }
    }
    rows
}

/// The window; whether it stays open. Only the open conversation's polls are kept: another's of the
/// same number is another poll.
pub(crate) fn draw(ui: &mut Ui, f: &VotersForm, s: &Session, t: &Tokens) -> bool {
    ui.set_width(ui.available_width().min(WIDTH));
    title(ui, t, "Who voted");
    let talk = &s.talk_chats;
    let poll = talk.polls.known.get(&f.poll).filter(|_| talk.open.as_deref() == Some(f.chat.as_str()));
    let Some(poll) = poll else {
        ui.label(RichText::new(tl!(POLL_GONE)).color(t.text));
        return close_row(ui);
    };
    crate::bidi::label(ui, &short_line(&poll.question, QUESTION_SHOWN), theme::bold(13.0), t.text);
    ui.add_space(4.0);
    let me = talk.account_of(&f.chat).and_then(|a| s.talk_user(a)).unwrap_or_default();
    let rows = rows(poll, me);
    let most = ((ui.ctx().content_rect().height() - AROUND) / ROW_H).max(0.0) as usize;
    let tall = rows.len().clamp(*ROWS.start(), most.clamp(*ROWS.start(), *ROWS.end())) as f32 * ROW_H;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let area = egui::ScrollArea::vertical().id_salt("talk-voters").max_height(tall).min_scrolled_height(tall).auto_shrink([false, false]);
        area.show_rows(ui, ROW_H, rows.len(), |ui, range| {
            keys(ui, tall, rows.len());
            let first = range.start;
            for (n, row) in rows.get(range).unwrap_or_default().iter().enumerate() {
                draw_row(ui, t, row, first + n);
            }
        });
    });
    close_row(ui)
}

/// The list goes with the keyboard: a page up or down, its start, its end.
fn keys(ui: &mut Ui, tall: f32, rows: usize) {
    let (page, all) = (tall - ROW_H, rows as f32 * ROW_H);
    for (key, by) in [(Key::PageUp, page), (Key::PageDown, -page), (Key::Home, all), (Key::End, -all)] {
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, key)) {
            ui.scroll_with_delta_animation(vec2(0.0, by), egui::style::ScrollAnimation::none());
        }
    }
}

/// Row `n` of the window.
fn draw_row(ui: &mut Ui, t: &Tokens, row: &Row, n: usize) {
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), ROW_H));
    // Tab goes from row to row, for a screen reader to say each; the next is always drawn.
    let resp = ui.interact(rect, egui::Id::unique(("talk-voter", n)), Sense::focusable_noninteractive() | Sense::HOVER);
    if resp.gained_focus() {
        ui.scroll_to_rect_animation(rect.expand2(vec2(0.0, ROW_H)), None, egui::style::ScrollAnimation::none());
    }
    if resp.has_focus() {
        ui.painter().rect_stroke(rect.shrink(1.0), 4.0, Stroke::new(1.0, t.accent), StrokeKind::Inside);
    }
    // Clear of the scroll bar.
    let room = rect.shrink2(vec2(8.0, 0.0)).x_range();
    let mid = rect.center().y;
    let paint = |ui: &Ui, g: Arc<Galley>, room: egui::Rangef| {
        let at = start_of(&g, room, mid - g.size().y / 2.0);
        ui.painter().galley(at, g, t.text);
    };
    let (role, said, tip) = match row {
        Row::Answer(answer, votes) => {
            let (answer, votes) = (plain(answer), if *votes == 1 { tl!("1 vote").to_string() } else { tf!("{n} votes", n = votes) });
            if n > 0 {
                ui.painter().hline(rect.x_range(), rect.top() + 0.5, Stroke::new(1.0, t.border));
            }
            let count = laid(ui, &votes, theme::regular(12.0), t.dim, room.span(), 1);
            let (name, end) = split_end(room, count.size().x);
            let g = laid(ui, &answer, theme::bold(13.5), t.text, name.span() - 10.0, 1);
            let tip = g.elided.then(|| answer.clone());
            paint(ui, g, name);
            paint(ui, count, end);
            (Role::Heading, format!("{answer}, {votes}"), tip)
        }
        Row::Person(who, me) => {
            let id = match who {
                Some(Sender::User { id, .. } | Sender::App { id, .. } | Sender::Federated { id, .. }) => one_line(id),
                _ => String::new(),
            };
            // Without a name, their id.
            let or_id = |name: String| if name.is_empty() { widgets::shorten(&id, NAME_CHARS) } else { name };
            let said = if *me { tl!("You").to_string() } else { or_id(who.map(named).unwrap_or_default()) };
            let own = or_id(who.map(name).unwrap_or_default());
            let (face, after) = split(room, FACE);
            let x = if rtl() { face.max - 12.0 } else { face.min + 12.0 };
            initials(ui, egui::pos2(x, mid), 12.0, if own.is_empty() { &said } else { &own }, who.unwrap_or(&Sender::Nobody), t.dark);
            let g = laid(ui, &said, theme::regular(13.5), t.text, after.span(), 1);
            let tip = if id.is_empty() || id == said { g.elided.then(|| said.clone()) } else { Some(format!("{said}, {id}")) };
            paint(ui, g, after);
            (Role::Label, said, tip)
        }
        Row::Others(n) => {
            let said = if *n == 1 { tl!("1 other").to_string() } else { tf!("{n} others", n = n) };
            let (_, after) = split(room, FACE);
            paint(ui, laid(ui, &said, theme::regular(13.0), t.dim, after.span(), 1), after);
            (Role::Label, said, None)
        }
    };
    resp.widget_info(|| egui::WidgetInfo::labeled(role, true, &said));
    if let Some(tip) = tip {
        resp.on_hover_text(tip);
    }
}

/// Where the names go in an answer's place on the card: under what `rect` holds of it.
pub(super) fn paint_line(ui: &Ui, t: &Tokens, g: Arc<Galley>, rect: Rect) {
    let at = start_of(&g, rect.x_range(), rect.bottom() - 2.0 - g.size().y);
    ui.painter().galley(at, g, t.dim);
}
