// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The window "Create a poll" of a Talk conversation (`talk.createPoll`), and the question asked
//! before one is ended (`talk.closePoll`).

use egui::Ui;
use quatrelle_engine::Session;
use quatrelle_engine::model::pim::talk::NewPoll;
use serde_json::json;

use crate::dialogs::{buttons, danger_buttons, title};
use crate::theme::Tokens;
use crate::{Action, Dialog};

/// The window is written: "Create a poll…" is offered beside "Attach a file" where the server and
/// the conversation let one be made. Until then nothing says that polls can be made.
const WRITTEN: bool = false;

/// What the window holds.
#[derive(Clone, Debug, Default)]
pub struct PollForm {
    /// The conversation it is for (a row id): the one open as it was asked for, never another.
    pub(crate) chat: String,
    pub(crate) poll: NewPoll,
    pub(crate) error: Option<String>,
}

/// Whether a poll is offered in conversation `chat`.
pub(crate) fn offered(s: &Session, chat: &str) -> bool {
    WRITTEN && s.talk_can_poll(chat)
}

/// What opens the window for conversation `chat`, two answers to fill in.
pub(crate) fn open(chat: &str) -> Action {
    let poll = NewPoll { options: vec![String::new(), String::new()], ..NewPoll::default() };
    Action::Dialog(Dialog::TalkPoll(Box::new(PollForm { chat: chat.to_string(), poll, error: None })))
}

/// The window; whether it stays open.
pub(crate) fn draw(ui: &mut Ui, f: &mut PollForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(420.0);
    title(ui, t, "Create a poll");
    if let Some(e) = &f.error {
        ui.label(egui::RichText::new(e.as_str()).color(t.danger).small());
    }
    let asked = f.poll.trimmed();
    let ready = asked.check().is_ok() && s.talk_can_poll(&f.chat);
    let (ok, cancel) = buttons(ui, t, "Create", ready);
    if ok {
        f.error = None;
        let params =
            json!({"chat": f.chat, "question": asked.question, "options": asked.options, "anonymous": asked.anonymous, "multiple": asked.multiple});
        acts.push(Action::Run("talk.createPoll", params));
    }
    !cancel
}

/// "End this poll?" for poll `poll` of conversation `chat`; whether it stays open.
pub(crate) fn draw_end(ui: &mut Ui, chat: &str, poll: &str, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(360.0);
    title(ui, t, "End this poll? Nobody will be able to vote any more.");
    let (ok, cancel) = danger_buttons(ui, t, "End poll", true);
    if ok {
        acts.push(Action::Run("talk.closePoll", json!({"chat": chat, "poll": poll})));
    }
    !ok && !cancel
}
