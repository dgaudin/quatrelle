// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The window "Create a poll" of a Talk conversation (`talk.createPoll`), and the question asked
//! before one is ended (`talk.closePoll`).
//!
//! The window checks what is typed as the engine does ([`NewPoll::check`]) before "Create" can be
//! clicked. It waits for the server's answer (`Polls::making`) and closes once the poll is made;
//! refused, or its answer lost, it says why and keeps all that was typed. Nothing is sent again on
//! its own: a poll whose answer was lost may be there.
//!
//! What is hostile here: the question shown before a poll is ended is a stranger's: on one line,
//! without bidi characters, cut to the window. What the server says of a refusal is never drawn,
//! only the sentences `why_text` knows.

use egui::{RichText, Ui, vec2};
use quatrelle_engine::model::pim::talk::{
    NewPoll, POLL_ANSWER, POLL_ENDED, POLL_OPTIONS_MAX, POLL_OPTIONS_MIN, POLL_QUESTION, PollProblem, TalkPoll, poll_number,
};
use quatrelle_engine::model::pim::teams::short_line;
use quatrelle_engine::{PollMaking, Session};
use serde_json::json;

use crate::dialogs::{buttons, danger_buttons, title};
use crate::icons::Icon;
use crate::theme::{self, Tokens};
use crate::{Action, Dialog, widgets};

/// The window is written: "Create a poll…" is offered beside "Attach a file" where the server and
/// the conversation let one be made, and the cards ask for their polls. The engine has the last
/// word on each.
const WRITTEN: bool = true;

/// The widest the two are laid out: a dialog's own width, so what they hold ends where its buttons do.
const WIDEST: f32 = 560.0;
/// The most characters of the question shown before a poll is ended.
const QUESTION_SHOWN: usize = 200;

/// What the window holds.
#[derive(Clone, Debug, Default)]
pub struct PollForm {
    /// The conversation it is for (a row id): the one open as it was asked for, never another.
    pub(crate) chat: String,
    pub(crate) poll: NewPoll,
    pub(crate) error: Option<String>,
    /// "Create" was clicked and how it went isn't known.
    pub(crate) making: bool,
    /// The answer that takes the keyboard at the next frame (one just added).
    pub(crate) go_to: Option<usize>,
}

#[cfg(test)]
thread_local! {
    /// The tests' word that polls can be read, made and ended, before the engine's own.
    pub(crate) static ALLOWED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether the tests running on this thread allow it ([`ALLOWED`]).
fn allowed() -> bool {
    #[cfg(test)]
    return ALLOWED.with(std::cell::Cell::get);
    #[cfg(not(test))]
    false
}

/// Whether a poll can be made in conversation `chat`.
fn can_make(s: &Session, chat: &str) -> bool {
    s.talk_can_poll(chat) || allowed()
}

/// Whether a poll is offered in conversation `chat`.
pub(crate) fn offered(s: &Session, chat: &str) -> bool {
    WRITTEN && can_make(s, chat)
}

/// Whether polls can be read now: the engine takes `talk.poll`.
pub(crate) fn readable(s: &Session) -> bool {
    WRITTEN && (allowed() || s.registry().get("talk.poll").is_some_and(|c| (c.enabled)(s).is_none()))
}

/// Whether the user can end `poll` of conversation `chat`.
pub(crate) fn can_end(s: &Session, chat: &str, poll: &TalkPoll) -> bool {
    WRITTEN && (s.talk_can_end_poll(chat, poll) || allowed())
}

/// What opens the window for conversation `chat`, two answers to fill in.
pub(crate) fn open(chat: &str) -> Action {
    let poll = NewPoll { options: vec![String::new(); POLL_OPTIONS_MIN], ..NewPoll::default() };
    Action::Dialog(Dialog::TalkPoll(Box::new(PollForm { chat: chat.to_string(), poll, ..PollForm::default() })))
}

/// How the poll asked for goes: whether the window is done with. The engine forgets how the last
/// one went as it is asked for another, so what it says is this one's.
fn made(f: &mut PollForm, s: &Session) -> bool {
    if !f.making {
        return false;
    }
    // Refused before it went: said by the window's `set_error`.
    if f.error.is_some() {
        f.making = false;
        return false;
    }
    match &s.talk_chats.polls.making {
        Some(PollMaking::Waiting { .. }) => false,
        Some(PollMaking::Made) => true,
        Some(PollMaking::Failed { why }) => {
            f.error = Some(super::why_text(why));
            f.making = false;
            false
        }
        None => {
            f.making = false;
            false
        }
    }
}

/// The window; whether it stays open.
pub(crate) fn draw(ui: &mut Ui, f: &mut PollForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    if made(f, s) {
        return false;
    }
    ui.set_width(ui.available_width().min(WIDEST));
    title(ui, t, "Create a poll");
    ui.add_enabled_ui(!f.making, |ui| fields(ui, f, t));
    let asked = f.poll.trimmed();
    let problem = asked.check().err();
    ui.add_space(2.0);
    if let Some(e) = &f.error {
        ui.label(RichText::new(e.as_str()).color(t.danger).small());
    } else if f.making {
        ui.label(RichText::new(tl!("Sending…")).color(t.dim).small());
    } else if let Some(p) = problem.filter(|p| !matches!(p, PollProblem::NoQuestion | PollProblem::TooFewAnswers)) {
        // What isn't filled in yet shows by itself; the rest is said.
        ui.label(RichText::new(tl!(p.said())).color(t.dim).small());
    }
    let ready = problem.is_none() && !f.making && can_make(s, &f.chat);
    let (ok, cancel) = buttons(ui, t, "Create", ready);
    if ok {
        (f.error, f.making) = (None, true);
        let params =
            json!({"chat": f.chat, "question": asked.question, "options": asked.options, "anonymous": asked.anonymous, "multiple": asked.multiple});
        acts.push(Action::Run("talk.createPoll", params));
    }
    !cancel
}

/// The question, the answers and the two settings.
fn fields(ui: &mut Ui, f: &mut PollForm, t: &Tokens) {
    let wide = |ui: &Ui, text: &str| ui.painter().layout_no_wrap(text.to_string(), theme::regular(13.0), t.text).size().x;
    let numbered = |n: usize| tf!("Answer {n}", n = n);
    // One column of labels, as wide as the widest there can be: the fields stay in line.
    let column = wide(ui, tl!("Question")).max(wide(ui, &numbered(POLL_OPTIONS_MAX))).min(160.0) + 12.0;
    let row = |ui: &mut Ui, label: &str, value: &mut String, most: usize, cross: Option<bool>| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let (rect, _) = ui.allocate_exact_size(vec2(column, widgets::FIELD_ROW_H), egui::Sense::hover());
            let g = widgets::one_line(ui, label, theme::regular(13.0), t.text, column - 8.0);
            ui.painter().galley(egui::pos2(rect.left(), rect.center().y - g.size().y / 2.0), g, t.text);
            // Every row keeps the cross's room, the question's too.
            let width = (ui.available_width() - widgets::TINY_ICON_BUTTON - 6.0).max(60.0);
            let field = egui::TextEdit::singleline(value)
                .char_limit(most)
                .desired_width(width)
                .min_size(vec2(width, 28.0))
                .margin(egui::Margin::symmetric(8, 5))
                .align(egui::Align2::LEFT_CENTER);
            let r = ui.add(field);
            r.widget_info(|| {
                let mut info = egui::WidgetInfo::labeled(egui::Role::TextInput, true, label);
                info.current_text_value = Some(value.clone());
                info
            });
            ui.add_space(6.0);
            let gone = cross == Some(true) && widgets::tiny_icon_button(ui, Icon::Close, "Remove", t).clicked();
            (r, gone)
        })
        .inner
    };
    let (question, _) = row(ui, tl!("Question"), &mut f.poll.question, POLL_QUESTION, None);
    if ui.memory(|m| m.focused().is_none()) && f.go_to.is_none() {
        question.request_focus();
    }
    let spare = f.poll.options.len() > POLL_OPTIONS_MIN;
    let mut gone = None;
    for (n, answer) in f.poll.options.iter_mut().enumerate() {
        let (field, crossed) = row(ui, &numbered(n + 1), answer, POLL_ANSWER, Some(spare));
        if f.go_to == Some(n) {
            field.request_focus();
            field.scroll_to_me(None);
            f.go_to = None;
        }
        if crossed {
            gone = Some(n);
        }
    }
    if let Some(n) = gone.filter(|n| *n < f.poll.options.len()) {
        f.poll.options.remove(n);
    }
    let more = f.poll.options.len() < POLL_OPTIONS_MAX;
    ui.horizontal(|ui| {
        ui.add_space(column);
        let button = egui::Button::new((widgets::menu_icon(Some(Icon::Plus)), tl!("Add an answer"))).frame(false);
        if ui.add_enabled(more, button).on_disabled_hover_text(tl!(PollProblem::TooManyAnswers.said())).clicked() {
            f.go_to = Some(f.poll.options.len());
            f.poll.options.push(String::new());
        }
    });
    ui.add_space(6.0);
    ui.checkbox(&mut f.poll.anonymous, tl!("Anonymous poll")).on_hover_text(tl!("Nobody sees who voted for what"));
    if f.poll.anonymous {
        // What comes with it, before it is chosen for good.
        ui.horizontal(|ui| {
            ui.add_space(18.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(tl!("Nobody sees who voted for what")).color(t.dim).small());
                ui.label(RichText::new(tl!("Results are shown when the poll ends")).color(t.dim).small());
            });
        });
    }
    ui.checkbox(&mut f.poll.multiple, tl!("Several answers allowed"));
}

/// "End this poll?" for poll `poll` of conversation `chat`; whether it stays open.
pub(crate) fn draw_end(ui: &mut Ui, chat: &str, poll: &str, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(ui.available_width().min(WIDEST));
    title(ui, t, "End poll");
    let known = poll_number(poll).and_then(|n| s.talk_chats.polls.known.get(&n));
    if let Some(p) = known {
        crate::bidi::label(ui, &short_line(&p.question, QUESTION_SHOWN), theme::bold(13.0), t.text);
        ui.add_space(4.0);
    }
    // Ended by somebody else meanwhile: nothing left to ask.
    let ended = known.is_some_and(|p| p.closed);
    let said = if ended { tl!(POLL_ENDED) } else { tl!("End this poll? Nobody will be able to vote any more.") };
    ui.label(RichText::new(said).color(t.text));
    let (ok, cancel) = danger_buttons(ui, t, "End poll", known.is_some_and(|p| can_end(s, chat, p)) && !ended);
    if ok {
        acts.push(Action::Run("talk.closePoll", json!({"chat": chat, "poll": poll})));
    }
    !ok && !cancel
}
