// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A poll in a Talk conversation, as a card: its question, its answers to choose from (one, or
//! several), and once the user has voted, or it has ended, the counts its server gives, with who
//! voted for what where it says so. The poll is asked of the engine (`talk.poll`) once its message
//! is on screen; until it comes the card says "Loading…", and one no longer on the server is its
//! question alone. A vote, its change and its taking back go out as `talk.vote`; "End poll" asks
//! first (`panes/talk/poll.rs`). What the user is choosing is theirs ([`Card`]): a poll read again,
//! somebody having voted, doesn't touch it, nor does a refusal, said on the card.
//!
//! What is hostile here: the question, the answers, the counts and the names of those who voted are
//! strangers': each text on one line without bidi or control characters, cut to a few rows of the
//! card (whole on hover), at most [`MOST`] polls a message and [`NAMES_MAX`] names a hover. A poll
//! cut by the worker takes no vote: it would replace a choice that isn't shown. A vote names only
//! answers the poll has now ([`TalkPoll::choice_ok`]), whatever was chosen before it changed.

use egui::text::{LayoutJob, TextWrapping};
use egui::{Align, Color32, Layout, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use quatrelle_engine::model::pim::talk::{POLL_CUT, POLL_QUESTION, TalkPoll, poll_number, share_of};
use quatrelle_engine::model::pim::teams::{Attachment, ChatMessage, NAME_CHARS, Sender, Status, short_line};
use serde_json::json;

use super::{ConversationsUi, Pane, Service};
use crate::icons::{self, Icon};
use crate::theme::{self, Tokens};
use crate::{Action, Dialog, widgets};

/// The most polls of a message drawn.
const MOST: usize = 20;
/// The most names a hover lists of who chose an answer.
const NAMES_MAX: usize = 20;
/// The widest a card is, and the narrowest what it holds is laid out.
const WIDEST: f32 = 340.0;
const NARROWEST: f32 = 40.0;
/// The most rows of the question and of an answer: past them, cut (whole on hover).
const QUESTION_ROWS: usize = 4;
const ANSWER_ROWS: usize = 3;
/// The room a round or square mark takes before an answer, and a small icon beside one.
const MARK: f32 = 24.0;
const SMALL_ICON: f32 = 18.0;
/// How long before a poll the engine forgot (its conversation opened again) is asked for again,
/// and one it refused to ask for, in seconds.
const AGAIN: f64 = 3.0;
const AGAIN_REFUSED: f64 = 30.0;

/// What the user is doing with a poll: kept by conversation and poll, apart from the poll itself.
#[derive(Clone, Debug, Default, PartialEq)]
struct Card {
    /// The answers chosen and not sent; none: as the server has them.
    choice: Option<Vec<u32>>,
    /// They have voted and change it.
    changing: bool,
    /// The vote last sent: once the server has it, the card shows the results.
    sent: Option<Vec<u32>>,
    /// When the poll was last asked for (the window's time), and whether the engine took it.
    asked_at: Option<f64>,
    taken: bool,
}

/// The message's polls, each a card.
pub(super) fn cards(p: &Pane, c: &ConversationsUi, ui: &mut Ui, m: &ChatMessage, width: f32, acts: &mut Vec<Action>) {
    let polls = m.attachments.iter().filter_map(|a| if let Attachment::Poll { id, question } = a { Some((id, question)) } else { None });
    for (id, question) in polls.take(MOST) {
        ui.add_space(4.0);
        let t = &p.t;
        egui::Frame::new().fill(t.surface).stroke(Stroke::new(1.0, t.border)).corner_radius(6).inner_margin(10).show(ui, |ui| {
            ui.set_width((width.min(WIDEST) - 20.0).max(NARROWEST));
            // As the language reads, on the user's own side too (whose messages hug the right).
            let start = if rtl() { Align::Max } else { Align::Min };
            ui.with_layout(Layout::top_down(start), |ui| card(p, c, ui, id, question, acts));
        });
    }
}

fn rtl() -> bool {
    crate::i18n::current().rtl()
}

/// One poll: as the engine has it, else the question its message says.
fn card(p: &Pane, c: &ConversationsUi, ui: &mut Ui, id: &str, question: &str, acts: &mut Vec<Action>) {
    let talk = &p.s.talk_chats;
    let chat = p.view.open.filter(|_| p.view.service == Service::Talk);
    let (Some(chat), Some(number)) = (chat, poll_number(id)) else { return heading(p, ui, question) };
    let key = egui::Id::unique(("talk-poll", chat, number));
    let was: Card = ui.data(|d| d.get_temp(key)).unwrap_or_default();
    let mut state = was.clone();
    match talk.polls.known.get(&number) {
        Some(poll) => {
            state.taken = true;
            heading(p, ui, &poll.question);
            Drawn { p, chat, id, number, poll }.show(ui, &mut state, acts);
        }
        None => {
            let top = ui.cursor().top();
            heading(p, ui, question);
            if !talk.polls.gone.contains(&number) && ask(p, c, ui, (chat, id, number), top, &mut state, acts) {
                ui.label(small(tl!("Loading…"), p.t.dim));
            }
        }
    }
    if state != was {
        ui.data_mut(|d| d.insert_temp(key, state));
    }
}

/// The poll `(chat, id, number)`, not known, asked for when its card, which starts at `top`, is on
/// screen and the chat settled; whether it is waited for. Not again while the engine waits for it.
fn ask(p: &Pane, c: &ConversationsUi, ui: &Ui, poll: (&str, &str, i64), top: f32, state: &mut Card, acts: &mut Vec<Action>) -> bool {
    let (chat, id, number) = poll;
    if p.s.talk_chats.polls.asked.contains(&number) {
        state.taken = true;
        return true;
    }
    if !crate::panes::talk::poll::readable(p.s) {
        return false;
    }
    let settled = c.chat_view.as_ref().is_some_and(|v| v.0 == chat);
    let place = Rect::from_x_y_ranges(ui.max_rect().x_range(), top..=ui.min_rect().bottom());
    if !ui.is_rect_visible(place) || *p.view.status == Status::Offline {
        return true;
    }
    if !settled {
        // The chat's first frame, before it is scrolled to its newest: the next one asks.
        ui.ctx().request_repaint();
        return true;
    }
    let now = ui.input(|i| i.time);
    let wait = if state.taken { AGAIN } else { AGAIN_REFUSED };
    let left = state.asked_at.map_or(0.0, |at| wait - (now - at));
    if left > 0.0 {
        if let Ok(left) = std::time::Duration::try_from_secs_f64(left) {
            ui.ctx().request_repaint_after(left);
        }
        return true;
    }
    (state.asked_at, state.taken) = (Some(now), false);
    acts.extend(p.view.service.act("poll", json!({"chat": chat, "poll": id})));
    true
}

/// A stranger's `text` as it is drawn: on one line, without control or bidi characters, as long as
/// a question can be.
fn plain(text: &str) -> String {
    short_line(text, POLL_QUESTION)
}

fn small(text: impl Into<String>, color: Color32) -> RichText {
    RichText::new(text).size(11.5).color(color)
}

/// `text` laid out at most `width` wide and `rows` high, cut with "…"; its rows start where the
/// language does.
fn laid(ui: &Ui, text: &str, font: egui::FontId, color: Color32, width: f32, rows: usize) -> std::sync::Arc<egui::Galley> {
    let mut job = LayoutJob::simple(text.to_string(), font, color, width.max(1.0));
    job.wrap = TextWrapping { max_width: width.max(1.0), max_rows: rows, break_anywhere: false, overflow_character: Some('…') };
    if rtl() {
        job.halign = Align::Max;
    }
    ui.painter().layout_job(job)
}

/// Where a galley goes for its text to start at the start of `room`, `top` its top.
fn start_of(g: &egui::Galley, room: egui::Rangef, top: f32) -> egui::Pos2 {
    pos2(if rtl() { room.max - g.rect.right() } else { room.min - g.rect.left() }, top - g.rect.top())
}

/// `room` cut in two, `w` at its start (the right in a right-to-left language) and the rest.
fn split(room: egui::Rangef, w: f32) -> (egui::Rangef, egui::Rangef) {
    if rtl() {
        (egui::Rangef::new(room.max - w, room.max), egui::Rangef::new(room.min, room.max - w))
    } else {
        (egui::Rangef::new(room.min, room.min + w), egui::Rangef::new(room.min + w, room.max))
    }
}

/// `room` cut in two, the rest and `w` at its end.
fn split_end(room: egui::Rangef, w: f32) -> (egui::Rangef, egui::Rangef) {
    split(room, (room.span() - w).max(0.0))
}

/// The question beside a poll's icon.
fn heading(p: &Pane, ui: &mut Ui, question: &str) {
    let t = &p.t;
    let line = plain(question);
    let g = laid(ui, &line, theme::bold(13.0), t.text, ui.available_width() - MARK, QUESTION_ROWS);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y.max(20.0)), Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &line));
    let (mark, text) = split(rect.x_range(), MARK);
    // On the first row's middle, whatever comes under it.
    let row = g.rows.first().map_or(20.0, |r| r.rect().height());
    let top = rect.top() + ((20.0 - row) / 2.0).max(0.0);
    let icon = if rtl() { mark.max - 9.0 } else { mark.min + 9.0 };
    icons::paint(ui.painter(), Rect::from_center_size(pos2(icon, rect.top() + 10.0), vec2(18.0, 18.0)), Icon::Poll, t.accent);
    let cut = g.elided;
    ui.painter().galley(start_of(&g, text, top), g, t.text);
    if cut {
        resp.on_hover_text(line);
    }
}

/// A poll the engine has, in the open conversation `chat`.
struct Drawn<'a> {
    p: &'a Pane<'a>,
    chat: &'a str,
    /// Its number as its message says it.
    id: &'a str,
    number: i64,
    poll: &'a TalkPoll,
}

impl Drawn<'_> {
    fn show(&self, ui: &mut Ui, state: &mut Card, acts: &mut Vec<Action>) {
        let (poll, polls) = (self.poll, &self.p.s.talk_chats.polls);
        let going = polls.changing.contains_key(&self.number);
        // The vote sent is the server's: the results, until it is changed again.
        if !going && state.sent.as_ref() == Some(&poll.mine) {
            (state.sent, state.choice, state.changing) = (None, None, false);
        }
        let can_vote = poll.votable() && self.p.writable && !self.p.view.read_only;
        let voting = can_vote && (poll.mine.is_empty() || state.changing);
        ui.add_space(2.0);
        ui.spacing_mut().item_spacing.y = 4.0;
        if voting {
            self.choices(ui, state, going);
        } else {
            self.results(ui);
        }
        self.about(ui, voting);
        if let Some(why) = polls.refused.get(&self.number).filter(|_| !going) {
            ui.label(small(crate::panes::talk::why_text(why), self.p.t.danger));
        }
        self.buttons(ui, state, (can_vote, voting, going), acts);
    }

    /// What is chosen now: what the user picked, as far as the poll still has it, else their vote.
    fn chosen(&self, state: &Card) -> Vec<u32> {
        let mut chosen = state.choice.clone().unwrap_or_else(|| self.poll.mine.clone());
        chosen.sort_unstable();
        chosen.dedup();
        chosen.retain(|n| usize::try_from(*n).is_ok_and(|n| n < self.poll.options.len()));
        if self.poll.choice_ok(&chosen) { chosen } else { Vec::new() }
    }

    /// The answers to choose from: one (round marks), or several (square ones).
    fn choices(&self, ui: &mut Ui, state: &mut Card, going: bool) {
        let mut chosen = self.chosen(state);
        let one = self.poll.max_votes == 1;
        // No more than it lets be chosen: the others wait for one to be let go.
        let full = self.poll.max_votes > 1 && usize::try_from(self.poll.max_votes).is_ok_and(|most| chosen.len() >= most);
        for (n, answer) in (0u32..).zip(&self.poll.options) {
            let on = chosen.contains(&n);
            let enabled = !going && (on || !full);
            if self.choice(ui, n, &plain(answer), (on, one, enabled)).clicked() {
                if one {
                    chosen = vec![n];
                } else if on {
                    chosen.retain(|m| *m != n);
                } else {
                    chosen.push(n);
                    chosen.sort_unstable();
                }
                state.choice = Some(chosen.clone());
            }
        }
    }

    /// An answer to choose: its mark, its text, and its count when the server already gives it.
    fn choice(&self, ui: &mut Ui, n: u32, answer: &str, (on, one, enabled): (bool, bool, bool)) -> egui::Response {
        let t = &self.p.t;
        let end = self.count(ui, n);
        let color = if enabled { t.text } else { t.dim };
        let width = ui.available_width();
        let g = laid(ui, answer, theme::regular(13.0), color, width - MARK - end.width(), ANSWER_ROWS);
        let (rect, resp) = widgets::allocate_pressable(ui, vec2(width, (g.size().y + 6.0).max(24.0)), enabled);
        let role = if one { egui::Role::RadioButton } else { egui::Role::CheckBox };
        let said = end.said(answer);
        resp.widget_info(|| egui::WidgetInfo::selected(role, enabled, on, &said));
        if enabled && resp.hovered() {
            ui.painter().rect_filled(rect, 4.0, t.hover_row);
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if resp.has_focus() {
            ui.painter().rect_stroke(rect, 4.0, Stroke::new(1.0, t.accent), StrokeKind::Inside);
        }
        let (mark, text) = split(rect.x_range(), MARK);
        let row = g.rows.first().map_or(16.0, |r| r.rect().height());
        let middle = rect.top() + 3.0 + row / 2.0;
        paint_mark(ui, t, pos2(mark.center() - if rtl() { -1.0 } else { 1.0 }, middle), on, one, enabled);
        let (text, numbers) = split_end(text, end.width());
        end.paint(ui, t, numbers, middle);
        let cut = g.elided;
        ui.painter().galley(start_of(&g, text, rect.top() + 3.0), g, color);
        if cut { resp.on_hover_text(answer) } else { resp }
    }

    /// The answers with their counts, as far as the server gives them; the user's own ticked.
    fn results(&self, ui: &mut Ui) {
        let t = &self.p.t;
        let named = !self.poll.details.is_empty();
        for (n, answer) in (0u32..).zip(&self.poll.options) {
            let answer = plain(answer);
            let mine = self.poll.mine.contains(&n);
            let end = self.count(ui, n);
            let tick = if mine { SMALL_ICON } else { 0.0 };
            let info = if named { SMALL_ICON } else { 0.0 };
            let width = ui.available_width();
            let font = if mine { theme::bold(13.0) } else { theme::regular(13.0) };
            let g = laid(ui, &answer, font, t.text, width - end.width() - tick - info, ANSWER_ROWS);
            let bar = if end.count.is_some() { 9.0 } else { 0.0 };
            let (rect, resp) = ui.allocate_exact_size(vec2(width, g.size().y + bar + 4.0), Sense::hover());
            let said = if mine { format!("{}, {}", end.said(&answer), tl!("Your vote")) } else { end.said(&answer) };
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &said));
            let row = g.rows.first().map_or(16.0, |r| r.rect().height());
            let middle = rect.top() + 2.0 + row / 2.0;
            let (rest, info) = split_end(rect.x_range(), info);
            let (text, numbers) = split_end(rest, end.width());
            end.paint(ui, t, numbers, middle);
            if named {
                self.who(ui, n, Rect::from_center_size(pos2(info.center(), middle), vec2(SMALL_ICON, SMALL_ICON)), &answer);
            }
            let (cut, wide) = (g.elided, g.size().x);
            ui.painter().galley(start_of(&g, text, rect.top() + 2.0), g, t.text);
            if mine {
                let (_, after) = split(text, wide + 3.0);
                let (at, _) = split(after, 14.0);
                icons::paint(ui.painter(), Rect::from_center_size(pos2(at.center(), middle), vec2(14.0, 14.0)), Icon::Done, t.accent);
            }
            if end.count.is_some() {
                let track = Rect::from_x_y_ranges(rect.x_range(), (rect.bottom() - 7.0)..=(rect.bottom() - 2.0));
                ui.painter().rect_filled(track, 2.5, t.border);
                let share = f32::from(end.share.unwrap_or(0)) / 100.0;
                if share > 0.0 {
                    let (filled, _) = split(track.x_range(), (track.width() * share).max(5.0));
                    let color = if mine { t.accent } else { t.accent.lerp_to_gamma(t.surface, 0.4) };
                    ui.painter().rect_filled(Rect::from_x_y_ranges(filled, track.y_range()), 2.5, color);
                }
            }
            if cut {
                resp.on_hover_text(answer);
            }
        }
    }

    /// How many chose answer `n`, and their share of the voters, as far as the server says.
    fn count(&self, ui: &Ui, n: u32) -> End {
        let count = usize::try_from(n).ok().and_then(|n| self.poll.votes_of(n));
        let share = count.zip(self.poll.voters).and_then(|(votes, voters)| share_of(votes, voters));
        let g = |text: String, color| ui.painter().layout_no_wrap(text, theme::regular(12.0), color);
        let t = &self.p.t;
        // The share's column is as wide for each: the counts are one under the other.
        let column = share.map_or(0.0, |_| g(percent(100), t.dim).size().x + 6.0);
        End { count: count.map(|c| g(c.to_string(), t.text)), share, percent: share.map(|s| g(percent(s), t.dim)), column }
    }

    /// Who chose answer `n`, where the server says so: an icon that names them on hover.
    fn who(&self, ui: &mut Ui, n: u32, at: Rect, answer: &str) {
        let of = || self.poll.details.iter().filter(|(m, _)| *m == n).map(|(_, who)| who);
        let mut names: Vec<String> = of().map(|w| self.name(w)).filter(|w| !w.is_empty()).take(NAMES_MAX).collect();
        if names.is_empty() {
            return;
        }
        if of().nth(NAMES_MAX).is_some() {
            names.push("…".into());
        }
        let names = names.join(", ");
        let resp = ui.interact(at, ui.scope_id().with(("talk-poll-who", self.number, n)), Sense::hover());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{answer}: {names}")));
        let t = &self.p.t;
        icons::paint(ui.painter(), icons::centered(at, 13.0), Icon::Info, if resp.hovered() { t.text } else { t.dim });
        resp.on_hover_text(names);
    }

    /// Somebody who voted, a guest marked as one.
    fn name(&self, who: &Sender) -> String {
        let name = widgets::shorten(&plain(&self.p.sender_name(who)), NAME_CHARS);
        if matches!(who, Sender::Guest { .. }) && !name.is_empty() { tf!("{name} (guest)", name = name) } else { name }
    }

    /// Under the answers: whether it ended, how many voted, how one votes; and what isn't shown.
    fn about(&self, ui: &mut Ui, voting: bool) {
        let (poll, t) = (self.poll, &self.p.t);
        let mut said: Vec<String> = Vec::new();
        if poll.closed {
            said.push(tl!("Poll ended").to_string());
        }
        match poll.voters {
            Some(1) => said.push(tl!("1 voter").to_string()),
            Some(n) => said.push(tf!("{n} voters", n = n)),
            None => {}
        }
        if poll.anonymous {
            said.push(tl!("Anonymous").to_string());
        }
        if voting {
            said.push(match poll.max_votes {
                0 => tl!("Several answers allowed").to_string(),
                1 => tl!("One answer").to_string(),
                n => tf!("At most {n} answers", n = n),
            });
        }
        if !said.is_empty() {
            let r = ui.label(small(said.join(" · "), t.dim));
            if poll.anonymous {
                r.on_hover_text(tl!("Nobody sees who voted for what"));
            }
        }
        // An anonymous one's counts wait for its end; the others', for the user's vote.
        if poll.votes.is_none() && !poll.closed && poll.anonymous {
            ui.label(small(tl!("Results are shown when the poll ends"), t.dim));
        }
        if poll.cut && !poll.closed {
            ui.label(small(tl!(POLL_CUT), t.dim));
        }
    }

    fn buttons(&self, ui: &mut Ui, state: &mut Card, (can_vote, voting, going): (bool, bool, bool), acts: &mut Vec<Action>) {
        let (poll, t) = (self.poll, &self.p.t);
        let can_end = !poll.closed && !state.changing && crate::panes::talk::poll::can_end(self.p.s, self.chat, poll);
        if !can_vote && !can_end {
            return;
        }
        if going {
            ui.label(small(tl!("Sending…"), t.dim));
        }
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        if state.changing && voting {
            // Up to three, on as many rows as they take.
            ui.horizontal_wrapped(|ui| {
                self.vote_button(ui, state, going, acts);
                if ui.add_enabled(!going, egui::Button::new(tl!("Take my vote back"))).clicked() {
                    acts.extend(self.vote(&[]));
                    state.sent = Some(Vec::new());
                }
                if ui.add_enabled(!going, egui::Button::new(tl!("Cancel"))).clicked() {
                    (state.changing, state.choice, state.sent) = (false, None, None);
                }
            });
            return;
        }
        let main = |ui: &mut Ui, state: &mut Card, acts: &mut Vec<Action>| {
            if voting {
                self.vote_button(ui, state, going, acts);
            } else if can_vote && ui.add_enabled(!going, egui::Button::new(tl!("Change my vote"))).clicked() {
                (state.changing, state.choice, state.sent) = (true, None, None);
            }
        };
        let end = |ui: &mut Ui, acts: &mut Vec<Action>| {
            if can_end && ui.add_enabled(!going, egui::Button::new(tl!("End poll"))).clicked() {
                acts.push(Action::Dialog(Dialog::TalkEndPoll { chat: self.chat.to_string(), poll: self.id.to_string() }));
            }
        };
        let first = if voting { widgets::primary_button_w(ui, "Vote") } else { widgets::plain_button_w(ui, "Change my vote") };
        if first + widgets::plain_button_w(ui, "End poll") + 8.0 > ui.available_width() {
            main(ui, state, acts);
            end(ui, acts);
            return;
        }
        // The vote's where the row starts, the end's at its end.
        ui.horizontal(|ui| {
            main(ui, state, acts);
            let away = if rtl() { Layout::left_to_right(Align::Center) } else { Layout::right_to_left(Align::Center) };
            ui.with_layout(away, |ui| end(ui, acts));
        });
    }

    /// The command that votes for `options`, in place of the vote before.
    fn vote(&self, options: &[u32]) -> Option<Action> {
        self.p.view.service.act("vote", json!({"chat": self.chat, "poll": self.id, "options": options}))
    }

    /// "Vote", once what is chosen isn't what the server has.
    fn vote_button(&self, ui: &mut Ui, state: &mut Card, going: bool, acts: &mut Vec<Action>) {
        let chosen = self.chosen(state);
        let ready = !going && !chosen.is_empty() && chosen != self.poll.mine;
        if widgets::primary_button(ui, "Vote", &self.p.t, ready).clicked() {
            acts.extend(self.vote(&chosen));
            state.sent = Some(chosen);
        }
    }
}

fn percent(n: u8) -> String {
    tf!("{percent}%", percent = n)
}

/// An answer's numbers, at the end of its row: its count, then its share.
struct End {
    count: Option<std::sync::Arc<egui::Galley>>,
    share: Option<u8>,
    percent: Option<std::sync::Arc<egui::Galley>>,
    /// The share's column.
    column: f32,
}

impl End {
    fn width(&self) -> f32 {
        self.count.as_ref().map_or(0.0, |g| g.size().x + 8.0) + self.column
    }

    /// `answer` and its numbers, for a screen reader.
    fn said(&self, answer: &str) -> String {
        let numbers = self.count.iter().chain(&self.percent).map(|g| g.text().to_string());
        std::iter::once(answer.to_string()).chain(numbers).collect::<Vec<_>>().join(", ")
    }

    /// The numbers in `room`, each against its column's end, `middle` their middle.
    fn paint(&self, ui: &Ui, t: &Tokens, room: egui::Rangef, middle: f32) {
        let (count, share) = split_end(room, self.column);
        for (g, room) in [(&self.count, count), (&self.percent, share)] {
            let Some(g) = g else { continue };
            let x = if rtl() { room.min } else { room.max - g.size().x };
            ui.painter().galley(pos2(x, middle - g.size().y / 2.0), g.clone(), t.text);
        }
    }
}

/// The mark of an answer to choose: round for `one`, else square; filled when it is chosen (`on`).
fn paint_mark(ui: &Ui, t: &Tokens, at: egui::Pos2, on: bool, one: bool, enabled: bool) {
    let accent = if enabled { t.accent } else { t.faint };
    let edge = Stroke::new(1.2, if on { accent } else { t.faint });
    let painter = ui.painter();
    if one {
        painter.circle(at, 7.0, t.surface, edge);
        if on {
            painter.circle_filled(at, 3.8, accent);
        }
        return;
    }
    let r = Rect::from_center_size(at, vec2(14.0, 14.0));
    painter.rect(r, 3.0, if on { accent } else { t.surface }, edge, StrokeKind::Inside);
    if on {
        icons::paint(painter, r.shrink(1.5), Icon::Done, t.on_accent);
    }
}
