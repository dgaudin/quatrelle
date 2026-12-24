// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A Teams message passed on: forwarded to another chat, answered privately in the conversation
//! of two with its author, its link or its chat's copied. Neither forwarding nor a private reply
//! sends anything by itself: each opens the chat with a text prepared for its box
//! ([`Session::take_teams_prepared`]), and the user sends it. A private reply to someone no
//! conversation of two is listed with gives the person (`newChat`) for the window to begin one
//! with: it is made only when the user sends the reply (`teams.create`, which asks an agent).
//!
//! What is hostile here: the quoted text and its author's name came from Teams (the name on one
//! line, the text without control or direction characters, the whole cut); the person answered
//! privately is who the conversation's members say they are ([`member_person`]): of the user's own
//! organisation, a guest of it, or of another organisation in their own Teams, when Graph says enough
//! of them to reach them; never an application, someone anonymous, nor anyone taken for a colleague
//! because nothing says where they are from; a link is copied or opened only when it is
//! one of Teams' own chat or message links ([`is_teams_chat_link`]), at most 2,048 bytes, as the
//! row or the message carries it, never one of another host.

use quatrelle_model::ical::is_teams_chat_link;
use quatrelle_model::pim::talk::MAX_TEXT;
use quatrelle_model::pim::teams::{ChatKind, MessageKind, Person, Sender, member_person, one_line, person_ok};

use super::*;

/// The longest link copied or opened.
const LINK_MAX: usize = 2048;

/// A link of Teams' own to a chat or a message, as short as a browser is handed.
fn teams_own(url: &str) -> bool {
    url.len() <= LINK_MAX && is_teams_chat_link(url)
}

/// Where a private reply goes: the conversation of two with the author, now open, when it is
/// listed; otherwise the person to begin one with. And the quote for the box.
pub(crate) enum TeamsPrivately {
    Chat { chat: String, text: String },
    NewChat { person: Person, text: String },
}

impl TeamsState {
    /// The link of the listed chat `chat`: its row's, else, open, the one its members came with;
    /// only one of Teams' own chat links.
    pub fn link_of(&self, chat: &str) -> Option<&str> {
        let row = self.row(chat)?.link.as_deref().filter(|u| teams_own(u));
        row.or_else(|| self.teams_link().filter(|_| self.open.as_deref() == Some(chat)))
    }

    /// The link of the open chat `chat`'s message `message`, when it is one of Teams' own.
    pub fn message_link(&self, chat: &str, message: &str) -> Option<&str> {
        let open = self.open.as_deref() == Some(chat);
        let m = self.window.iter().find(|m| open && m.id == message)?;
        m.web_url.as_deref().filter(|u| teams_own(u))
    }

    /// The chats a message can be forwarded to: those the user is still in and can write in, not a
    /// stranger's, in the list's order.
    pub fn forward_targets(&self) -> impl Iterator<Item = &ChatRow> {
        self.rows.iter().filter(|r| !r.left && !r.unreadable && !r.stranger)
    }
}

impl Session {
    /// The open chat `chat`'s message `message` forwarded to `to`, a listed chat that can be
    /// written in: `to` opens with the quote for its box. Nothing is sent.
    pub(crate) fn teams_forward(&mut self, chat: &str, message: &str, to: &str) -> Result<String, CmdError> {
        let text = self
            .forward_text(ChatService::Teams, chat, message)
            .ok_or_else(|| CmdError::Disabled("only a message's text can be forwarded".into()))?;
        if !self.teams.forward_targets().any(|r| r.id == to) {
            return Err(CmdError::Params("`to` must be a listed conversation that can be written in".into()));
        }
        self.teams_show(Some(to.to_string()));
        self.teams.prepared = Some((to.to_string(), text.clone()));
        Ok(text)
    }

    /// Who a private reply to `m`, of the chat `chat`, goes to: another member of a group or a meeting's
    /// chat, as its members say ([`member_person`]). One they don't have (it left, or they couldn't be read)
    /// is only written to when the message says they are of the user's organisation. Nobody in a stranger's
    /// chat, not accepted yet.
    pub(crate) fn teams_private_to(&self, chat: &str, m: &ChatMessage) -> Option<Person> {
        let row = self.teams.row(chat).filter(|r| !r.stranger)?;
        if !matches!(row.kind, ChatKind::Group | ChatKind::Meeting) || m.kind != MessageKind::Message || m.deleted.is_some() || m.unshowable {
            return None;
        }
        let Sender::User { id, name, identity_type, tenant_id } = &m.sender else { return None };
        let t = &self.prefs.teams;
        if !t.object_id.is_empty() && id.eq_ignore_ascii_case(&t.object_id) {
            return None;
        }
        if let Some(member) = self.teams.member(id).filter(|_| self.teams.open.as_deref() == Some(chat)) {
            return member_person(member, &t.tenant_id);
        }
        let ours = !t.tenant_id.is_empty() && tenant_id.as_deref().is_some_and(|tid| tid.eq_ignore_ascii_case(&t.tenant_id));
        let account = identity_type.as_deref().is_none_or(|k| k == "aadUser");
        let p = Person { id: id.clone(), name: one_line(name), ..Person::default() };
        (ours && account && person_ok(&p)).then_some(p)
    }

    /// A private reply to the open chat `chat`'s message `message`: the conversation of two with
    /// its author, when it is listed, opens with the quote for its box; otherwise its author is
    /// remembered as one a conversation may be made with, for the window to begin it. Nothing is
    /// sent nor made.
    pub(crate) fn teams_reply_privately(&mut self, chat: &str, message: &str) -> Result<TeamsPrivately, CmdError> {
        let open = self.teams.open.as_deref() == Some(chat);
        let m = self.teams.window.iter().find(|m| open && m.id == message);
        let m = m.ok_or_else(|| CmdError::Disabled("that message isn't in the open conversation".into()))?;
        let person = self
            .teams_private_to(chat, m)
            .ok_or_else(|| CmdError::Disabled("only the message of another who can be written to, in a group, can be answered privately".into()))?;
        let text = self.chat_quote(m, MAX_TEXT.saturating_sub(2)).map(|q| q + "\n\n").unwrap_or_default();
        if let Some(one) = self.teams.chat_with(&person.id).map(str::to_string) {
            self.teams_show(Some(one.clone()));
            self.teams.prepared = Some((one.clone(), text.clone()));
            return Ok(TeamsPrivately::Chat { chat: one, text });
        }
        self.teams.remember(&person);
        Ok(TeamsPrivately::NewChat { person, text })
    }

    /// The text to put in the box of the chat just opened (a message forwarded, a private reply's
    /// quote): its id and the text, taken once.
    pub fn take_teams_prepared(&mut self) -> Option<(String, String)> {
        self.teams.prepared.take()
    }
}
