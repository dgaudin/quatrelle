// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The questions a conversation's menu asks before it acts, drawn over the window as the
//! message deletion's is. Leaving, deleting and clearing the history say which conversation (its
//! name between quotes, on one line) and for whom, and their button carries the verb, never "OK";
//! Esc, Cancel and a click outside let it be. Renaming and describing take their text in a small
//! box, the characters counted against the limit and said before anything goes. What is asked is
//! dropped when the conversation is gone or the module is no longer shown.

use egui::{RichText, Ui};
use quatrelle_engine::model::dates;
use quatrelle_engine::model::pim::teams::check_ahead;
use quatrelle_engine::{ChatActionId, ChatService, Module, Session};
use serde_json::Value;

use super::{Pick, is_public};
use crate::Action;
use crate::panes::conversations::ConversationsUi;
use crate::theme::{self, Tokens};

/// The most characters of a conversation's name (the server takes no more).
const NAME_CHARS: usize = 255;
/// The most characters of a description.
const DESCRIPTION_CHARS: usize = 2_000;

/// A question over the window.
#[derive(Clone, Debug)]
pub(crate) enum Ask {
    /// Leave, delete or clear the history of the conversation called `name` (already on one line).
    Confirm { pick: Pick, name: String },
    /// A name or a description to type, `text` as it stands, and what is wrong with it.
    Name { pick: Pick, text: String, error: Option<String> },
    /// A date and time to type for a reminder, `text` as it stands, and what is wrong with it.
    When { pick: Pick, text: String, error: Option<String> },
}

impl Ask {
    fn pick(&self) -> &Pick {
        match self {
            Ask::Confirm { pick, .. } | Ask::Name { pick, .. } | Ask::When { pick, .. } => pick,
        }
    }
}

/// The command a pick runs now, with `params`.
fn run_of(s: &Session, pick: &Pick, params: Value) -> Option<Action> {
    let list = match &pick.message {
        Some(m) => s.message_actions(pick.service, &pick.chat, m),
        None => s.chat_actions(pick.service, Some(&pick.chat)),
    };
    let a = list.into_iter().find(|a| a.id == pick.id && a.possible)?;
    a.command.map(|cmd| Action::Run(cmd, params))
}

/// The text copied is put on the clipboard; the question asked, if any, is drawn and answered.
pub(crate) fn draw_asks(ui: &mut Ui, c: &mut ConversationsUi, s: &Session, t: &Tokens, acts: &mut Vec<Action>) {
    if let Some(link) = c.to_copy.take() {
        ui.ctx().copy_text(link);
    }
    let Some(ask) = c.asking.take() else { return };
    let (service, chat) = (ask.pick().service, ask.pick().chat.clone());
    let (module, row) = match service {
        ChatService::Talk => (Module::Talk, s.talk_chats.row(&chat)),
        ChatService::Teams => (Module::Conversations, s.teams.row(&chat)),
    };
    // The module drawn is the one it was asked in, and its conversation is still there.
    if s.module != module || row.is_none() {
        return;
    }
    c.asking = match ask {
        Ask::Confirm { pick, name } => confirm(ui, s, t, pick, name, acts),
        Ask::Name { pick, text, error } => name_box(ui, t, pick, text, error, s, acts),
        Ask::When { pick, text, error } => when_box(ui, t, pick, text, error, s, acts),
    };
}

/// The question about leaving, deleting or clearing: kept while it isn't answered.
fn confirm(ui: &mut Ui, s: &Session, t: &Tokens, pick: Pick, name: String, acts: &mut Vec<Action>) -> Option<Ask> {
    let public = is_public(s, pick.service, &pick.chat);
    let (title, body, verb) = match pick.id {
        ChatActionId::Leave => (
            tf!("Leave “{name}”?", name = name),
            if public {
                tl!("You will no longer receive its messages. To come back, you will have to be invited again, or use its link.")
            } else {
                tl!("You will no longer receive its messages. To come back, you will have to be invited again.")
            },
            tl!("Leave"),
        ),
        ChatActionId::DeleteConversation => (
            tf!("Delete “{name}”?", name = name),
            tl!("It will be deleted for all its participants: its messages will be lost for everyone."),
            tl!("Delete"),
        ),
        _ => (tf!("Clear the history of “{name}”?", name = name), tl!("Its messages will be deleted for all its participants."), tl!("Clear")),
    };
    let mut answer = None;
    let modal = egui::Modal::new(egui::Id::unique("chat-menu-confirm")).frame(crate::dialogs::dialog_frame(t)).show(ui.ctx(), |ui| {
        ui.set_width(380.0);
        ui.label(RichText::new(title).font(theme::bold(18.0)).color(t.text));
        ui.add_space(4.0);
        ui.label(RichText::new(body).color(t.text));
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if ui.button(verb).clicked() {
                answer = Some(true);
            }
            if ui.button(tl!("Cancel")).clicked() {
                answer = Some(false);
            }
        });
    });
    match answer {
        Some(true) => {
            acts.extend(run_of(s, &pick, pick.params.clone()));
            None
        }
        Some(false) => None,
        None if modal.should_close() => None,
        None => Some(Ask::Confirm { pick, name }),
    }
}

/// The box for a name or a description: Save sends it, Cancel, Esc or a click outside let it be.
fn name_box(ui: &mut Ui, t: &Tokens, pick: Pick, mut text: String, mut error: Option<String>, s: &Session, acts: &mut Vec<Action>) -> Option<Ask> {
    let rename = pick.id == ChatActionId::Rename;
    let limit = if rename { NAME_CHARS } else { DESCRIPTION_CHARS };
    let mut answer = None;
    let modal = egui::Modal::new(egui::Id::unique("chat-menu-name")).frame(crate::dialogs::dialog_frame(t)).show(ui.ctx(), |ui| {
        ui.set_width(380.0);
        let title = if rename { tl!("Rename the conversation") } else { tl!("Edit the description") };
        ui.label(RichText::new(title).font(theme::bold(18.0)).color(t.text));
        ui.add_space(6.0);
        let edit = if rename { egui::TextEdit::singleline(&mut text) } else { egui::TextEdit::multiline(&mut text).desired_rows(5) };
        let resp = ui.add(edit.char_limit(limit).desired_width(f32::INFINITY));
        resp.request_focus();
        let entered = rename && resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        ui.label(RichText::new(tf!("Characters: {n} of {max}", n = text.chars().count(), max = limit)).color(t.dim).size(12.0));
        if let Some(e) = &error {
            ui.label(RichText::new(e.as_str()).color(t.danger));
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button(tl!("Save")).clicked() || entered {
                answer = Some(true);
            }
            if ui.button(tl!("Cancel")).clicked() {
                answer = Some(false);
            }
        });
    });
    match answer {
        Some(true) if rename && (text.trim().is_empty() || text.chars().any(char::is_control)) => {
            error = Some(tl!("A name is needed").to_string());
            Some(Ask::Name { pick, text, error })
        }
        Some(true) => {
            let mut params = pick.params.clone();
            if let Some(o) = params.as_object_mut() {
                let key = if rename { "name" } else { "text" };
                o.insert(key.into(), Value::String(if rename { text.trim().to_string() } else { text }));
            }
            acts.extend(run_of(s, &pick, params));
            None
        }
        Some(false) => None,
        None if modal.should_close() => None,
        None => Some(Ask::Name { pick, text, error }),
    }
}

/// The time typed as `YYYY-MM-DD HH:MM`, local, as seconds since 1970; none when it isn't one
/// (a date that doesn't exist, a trailing word).
fn parse_when(text: &str, clock: &dates::Clock) -> Option<i64> {
    let (date, time) = text.trim().split_once(' ')?;
    let num = |part: Option<&str>| part?.trim().parse::<u32>().ok();
    let mut d = date.split('-');
    let (year, month, day) = (i64::from(num(d.next())?), num(d.next())?, num(d.next())?);
    let mut h = time.split(':');
    let (hour, minute) = (num(h.next())?, num(h.next())?);
    if d.next().is_some() || h.next().is_some() || hour > 23 || minute > 59 || !(1970..=9999).contains(&year) {
        return None;
    }
    let days = dates::days_from_civil(year, month, day);
    // A day that doesn't exist (the 31st of June) comes out as another date.
    if dates::civil_from_days(days) != (year, month, day) {
        return None;
    }
    Some(clock.utc(days.saturating_mul(86_400).saturating_add(i64::from(hour) * 3_600 + i64::from(minute) * 60)))
}

/// The box for a reminder's date and time: Save asks for it when it is after now and at most a
/// year away (said here, before anything goes); Cancel, Esc or a click outside let it be.
fn when_box(ui: &mut Ui, t: &Tokens, pick: Pick, mut text: String, mut error: Option<String>, s: &Session, acts: &mut Vec<Action>) -> Option<Ask> {
    let mut answer = None;
    let modal = egui::Modal::new(egui::Id::unique("chat-menu-when")).frame(crate::dialogs::dialog_frame(t)).show(ui.ctx(), |ui| {
        ui.set_width(380.0);
        ui.label(RichText::new(tl!("Remind me")).font(theme::bold(18.0)).color(t.text));
        ui.add_space(6.0);
        let resp = ui.add(egui::TextEdit::singleline(&mut text).char_limit(16).hint_text("2026-12-31 09:00").desired_width(f32::INFINITY));
        resp.request_focus();
        let entered = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if let Some(e) = &error {
            ui.label(RichText::new(e.as_str()).color(t.danger));
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button(tl!("Save")).clicked() || entered {
                answer = Some(true);
            }
            if ui.button(tl!("Cancel")).clicked() {
                answer = Some(false);
            }
        });
    });
    match answer {
        Some(true) => {
            let now = s.clock.now;
            let at = match parse_when(&text, &s.clock) {
                None => Err(tl!("Write the date and time as 2026-12-31 09:00")),
                Some(at) => check_ahead(at, now).map_err(|why| match why {
                    "That time has passed" => tl!("That time has passed"),
                    _ => tl!("That time is more than a year away"),
                }),
            };
            match at {
                Ok(at) => {
                    let mut params = pick.params.clone();
                    if let Some(o) = params.as_object_mut() {
                        o.insert("at".into(), Value::from(at));
                    }
                    acts.extend(run_of(s, &pick, params));
                    None
                }
                Err(said) => {
                    error = Some(said.to_string());
                    Some(Ask::When { pick, text, error })
                }
            }
        }
        Some(false) => None,
        None if modal.should_close() => None,
        None => Some(Ask::When { pick, text, error }),
    }
}
