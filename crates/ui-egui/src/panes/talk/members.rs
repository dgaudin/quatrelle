// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The people of a Talk conversation (`talk.members`): who is there and with which role, people
//! added, someone taken out, a moderator made or unmade.
//!
//! What is hostile here: every name came from the server or from people on others: drawn on one
//! line, its kind before it. A right the server announces only shows an entry: its refusal decides.

use egui::Ui;
use quatrelle_engine::Session;
use quatrelle_engine::model::pim::talk::TalkPick;
use quatrelle_engine::model::pim::teams::one_line;

use crate::dialogs::{button_row, title};
use crate::panes::conversations::people_row::PeopleRow;
use crate::theme::Tokens;
use crate::{Action, Dialog};

/// The window is written: "Manage people…" is offered where the engine says the conversation has
/// people to manage. Until then no menu, ribbon or bar shows it.
const WRITTEN: bool = false;

/// What the window holds.
#[derive(Clone, Debug, Default)]
pub struct MembersForm {
    /// The conversation (a row id), and its name.
    pub(crate) chat: String,
    pub(crate) name: String,
    /// "To:", whom to add; those the server refuses stay in it.
    pub(crate) people: PeopleRow<TalkPick>,
    /// Someone asked to be taken out (their number): the question is shown in the list's place.
    pub(crate) confirming: Option<i64>,
    pub(crate) error: Option<String>,
}

/// Whether the entry is shown at all, possible or not.
pub(crate) fn offered() -> bool {
    WRITTEN
}

/// What opens the window for conversation `chat`; nothing for one not listed.
pub(crate) fn open(s: &Session, chat: &str) -> Option<Action> {
    let name = one_line(&s.talk_chats.row(chat)?.name);
    Some(Action::Dialog(Dialog::TalkMembers(Box::new(MembersForm { chat: chat.to_string(), name, ..MembersForm::default() }))))
}

/// The window; whether it stays open.
pub(crate) fn draw(ui: &mut Ui, f: &mut MembersForm, s: &Session, t: &Tokens, _acts: &mut Vec<Action>) -> bool {
    ui.set_width(460.0);
    title(ui, t, &tf!("People in “{name}”", name = f.name));
    if let Some(why) = f.error.as_ref() {
        ui.label(egui::RichText::new(why.as_str()).color(t.danger).small());
    }
    if !s.talk_manages_people(&f.chat) {
        // No one to add, nor to take out.
        (f.people, f.confirming) = (PeopleRow::default(), None);
        ui.label(egui::RichText::new(tl!("Only moderators add or remove people")).color(t.dim).small());
    }
    button_row(ui, |ui| !ui.button(tl!("Close")).clicked())
}
