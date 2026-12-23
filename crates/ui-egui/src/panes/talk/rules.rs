// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The window of a conversation's settings, for who moderates it (`talk.configure`): what the
//! conversation has and lets be changed (`Session::talk_rules`), each on a line of its own
//! (`rules/fields.rs`), changed at a click and shown changed once the server agrees; why one wasn't
//! is said on its line ([`super::rule_text`]).
//!
//! What is hostile here: the name is the conversation's, on one line and cut; the server's words
//! about a password are the only ones drawn, cleaned by the model and between quotes. A password is
//! typed in a box that keeps no copy, and goes with its command alone.

use egui::{RichText, Ui};
use quatrelle_engine::Session;
use quatrelle_engine::model::pim::teams::one_line;

use crate::dialogs::{button_row, title};
use crate::theme::Tokens;
use crate::{Action, Dialog, widgets};

mod fields;

pub(crate) use fields::lasting;

/// How wide the window is, inside.
const WIDTH: f32 = 520.0;
/// The most characters of the name in the title.
const SAID: usize = 60;

/// What the window holds.
#[derive(Clone, Debug, Default)]
pub struct RulesForm {
    /// The conversation (a row id), and its name.
    pub(crate) chat: String,
    pub(crate) name: String,
    /// Why what was asked wasn't taken before it went to the server.
    pub(crate) error: Option<String>,
}

/// What opens the window for conversation `chat`; nothing where there is nothing to change.
pub(crate) fn open(s: &Session, chat: &str) -> Option<Action> {
    let name = one_line(&s.talk_chats.row(chat)?.name);
    let any = s.talk_rules(chat).any();
    any.then(|| Action::Dialog(Dialog::TalkRules(Box::new(RulesForm { chat: chat.to_string(), name, error: None }))))
}

/// The window; whether it stays open.
pub(crate) fn draw(ui: &mut Ui, f: &mut RulesForm, s: &Session, t: &Tokens, _acts: &mut Vec<Action>) -> bool {
    ui.set_width(ui.available_width().min(WIDTH));
    title(ui, t, &tf!("Settings of “{name}”", name = widgets::shorten(&f.name, SAID)));
    let refused = s.talk_rule_refused(&f.chat).map(|(_, why)| super::rule_text(why));
    for why in f.error.iter().chain(&refused) {
        ui.label(RichText::new(why.as_str()).color(t.danger).small());
    }
    button_row(ui, |ui| !ui.button(tl!("Close")).clicked())
}
