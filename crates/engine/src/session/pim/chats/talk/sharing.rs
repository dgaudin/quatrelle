// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message passed on: forwarded to another room of the same account, answered privately in the
//! conversation of two with its author, its link copied. Neither forwarding nor a private reply
//! sends anything by itself: each opens the room with a text prepared for its box
//! ([`Session::take_talk_prepared`]), and the user sends it. A private reply to someone no
//! conversation of two is listed with waits as [`TalkChats::private_reply`]: that conversation is
//! made on the server only with the reply, when the user sends it (`talk.sendPrivately`, which
//! asks an agent), online only.
//!
//! What is hostile here: the quoted text and its author's name came from a server: the name on
//! one line and cut, the text without control or direction characters, the whole cut at the
//! server's limit; a link is made of the account's own server, the room's checked token and the
//! message's number, never of a text of the server; the worker's answers about private replies
//! are taken only for one sent from here, its room's token checked.

use quatrelle_model::dates::{Clock, civil};
use quatrelle_model::pim::talk::valid_token;
use quatrelle_model::pim::teams::{MessageKind, NAME_SHOWN, Outcome, Sender, is_bidi, short_line};

use super::*;

/// The most private replies waiting for their worker's answer.
const PRIVATE_SENDS_MAX: usize = 16;
/// The longest user id a private reply goes to.
const USER_MAX: usize = 255;

/// A private reply prepared for someone no conversation of two is listed with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrivateReply {
    /// The account of the room and of the reply.
    pub account: String,
    /// The room the message is in (a row id), and the message.
    pub chat: String,
    pub message: String,
    /// Its author: their id on the server, and their name on one line.
    pub user: String,
    pub name: String,
    /// The quote prepared for the box.
    pub text: String,
    /// The reply handed to the worker and not answered: its local id.
    pub sending: Option<String>,
}

/// What a private reply to a message goes to, and the quote for the box.
pub(crate) struct Privately {
    /// The conversation of two with the author, opened, when it is listed.
    pub chat: Option<String>,
    pub user: String,
    pub name: String,
    pub text: String,
}

/// The name `sender` shows, on one line and cut at [`NAME_SHOWN`]; empty when there is none.
pub(super) fn sender_name(sender: &Sender) -> String {
    match sender {
        Sender::User { name, .. } | Sender::App { name, .. } | Sender::Guest { name, .. } | Sender::Federated { name, .. } => {
            short_line(name, NAME_SHOWN)
        }
        Sender::Deleted | Sender::Nobody => String::new(),
    }
}

/// `text` at most `max` characters, the last `…` when it is cut.
fn cut(text: String, max: usize) -> String {
    if text.chars().count() <= max {
        return text;
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// `m` quoted for another room, `body` its text: the author and the date (the local time of
/// `clock`) on a line, then each line after `> `, control and direction characters out; at most
/// `max` characters. None for a system line, a message deleted or that can't be shown, or an
/// empty text.
fn quoted(m: &ChatMessage, body: &str, max: usize, clock: &Clock) -> Option<String> {
    if m.kind != MessageKind::Message || m.deleted.is_some() || m.unshowable {
        return None;
    }
    let clean: String = body.chars().filter(|&c| (!c.is_control() || c == '\n' || c == '\t') && !is_bidi(c)).collect();
    let clean = clean.trim();
    if clean.is_empty() {
        return None;
    }
    let c = civil(m.created.div_euclid(1000), clock);
    let when = format!("{:04}-{:02}-{:02} {:02}:{:02}", c.year, c.month, c.day, c.hour, c.minute);
    let name = sender_name(&m.sender);
    let mut out = if name.is_empty() { format!("{when}:") } else { format!("{name}, {when}:") };
    for line in clean.split('\n') {
        out.push_str("\n> ");
        out.push_str(line);
    }
    Some(cut(out, max))
}

impl TalkChats {
    /// What waited for account `account`'s worker, forgotten as it stops: its reminders (and what
    /// their notifications said), its private replies, a text prepared for one of its rooms.
    pub(super) fn forget_shared(&mut self, account: &str) {
        self.reminders_said.remove(account);
        self.reminder_notes.remove(account);
        self.reminders_again();
        self.private_sends.retain(|(_, a, _, _)| a != account);
        if self.private_reply.as_ref().is_some_and(|p| p.account == account) {
            self.private_reply = None;
        }
        if self.prepared.as_ref().is_some_and(|(row, _)| talk::split_row_id(row).is_none_or(|(a, _)| a == account)) {
            self.prepared = None;
        }
    }
}

impl Session {
    /// The longest message account `account`'s server takes, in characters.
    pub(super) fn talk_longest(&self, account: &str) -> usize {
        self.talk_caps(account).map_or(MAX_TEXT, |c| usize::try_from(c.max_length).unwrap_or(MAX_TEXT).min(MAX_TEXT))
    }

    /// Message `message` of the open room `chat` of `service` as forwarded: its author, its date
    /// and its text quoted, cut at the server's limit. None for a room not open, a message the
    /// window doesn't hold, a system line, a message deleted, that can't be shown or that has
    /// files.
    pub fn forward_text(&self, service: ChatService, chat: &str, message: &str) -> Option<String> {
        let (window, max) = match service {
            ChatService::Talk => {
                if self.talk_unavailable().is_some() || self.talk_chats.open.as_deref() != Some(chat) {
                    return None;
                }
                (&self.talk_chats.window, self.talk_longest(self.talk_chats.account_of(chat)?))
            }
            ChatService::Teams => {
                if self.teams.open.as_deref() != Some(chat) {
                    return None;
                }
                (&self.teams.window, MAX_TEXT)
            }
        };
        let m = window.iter().find(|m| m.id == message)?;
        if !m.attachments.is_empty() {
            return None;
        }
        quoted(m, &m.body.plain(), max, &self.clock)
    }

    /// `m` quoted for a private reply in another service's conversation: its author, its date and
    /// its text (or its files' names) after `> `, at most `max` characters ([`quoted`]).
    pub(crate) fn chat_quote(&self, m: &ChatMessage, max: usize) -> Option<String> {
        quoted(m, &m.plain_or_files(), max, &self.clock)
    }

    /// The rooms a message of room `chat` can be forwarded to: those of its account that can be
    /// written in, in the list's order.
    pub fn talk_forward_targets(&self, chat: &str) -> Vec<&ChatRow> {
        let t = &self.talk_chats;
        let Some(account) = t.account_of(chat) else { return Vec::new() };
        t.rows.iter().filter(|r| t.account_of(&r.id) == Some(account) && t.room(&r.id).is_some_and(|room| !room.read_only)).collect()
    }

    /// The open room `chat`'s message `message` forwarded to `to`, a listed room of the same
    /// account that can be written in: `to` opens with the quote for its box. Nothing is sent.
    pub(crate) fn talk_forward(&mut self, chat: &str, message: &str, to: &str) -> Result<String, CmdError> {
        self.talk_shown(chat, message)?;
        let text =
            self.forward_text(ChatService::Talk, chat, message).ok_or_else(|| CmdError::Disabled("only a message's text can be forwarded".into()))?;
        if !self.talk_forward_targets(chat).iter().any(|r| r.id == to) {
            return Err(CmdError::Params("`to` must be a listed conversation of the same account that can be written in".into()));
        }
        self.talk_show(Some(to.to_string()));
        self.talk_chats.prepared = Some((to.to_string(), text.clone()));
        Ok(text)
    }

    /// Whether `m`, of room `chat`, is the user's own.
    pub(crate) fn talk_mine(&self, chat: &str, m: &ChatMessage) -> bool {
        let me = self.talk_chats.account_of(chat).and_then(|a| self.talk_user(a)).unwrap_or_default();
        matches!(&m.sender, Sender::User { id, .. } if !me.is_empty() && id.eq_ignore_ascii_case(me))
    }

    /// Who a private reply to `m`, of room `chat`, goes to (their id, their name): another user of
    /// this server, from a group or a public room of this server.
    pub(crate) fn talk_private_to(&self, chat: &str, m: &ChatMessage) -> Option<(String, String)> {
        let room = self.talk_chats.room(chat)?;
        if !matches!(room.kind, ChatKind::Group | ChatKind::Public) || room.federated {
            return None;
        }
        if m.kind != MessageKind::Message || m.deleted.is_some() || m.unshowable || self.talk_mine(chat, m) {
            return None;
        }
        let Sender::User { id, .. } = &m.sender else { return None };
        let usable = !id.is_empty() && id.chars().count() <= USER_MAX && !id.chars().any(|c| c.is_control() || is_bidi(c));
        usable.then(|| (id.clone(), sender_name(&m.sender)))
    }

    /// A private reply to the open room `chat`'s message `message`: the conversation of two with
    /// its author, when it is listed, opens with the quote for its box; otherwise the reply waits
    /// in [`TalkChats::private_reply`], nothing made. Nothing is sent.
    pub(crate) fn talk_reply_privately(&mut self, chat: &str, message: &str) -> Result<Privately, CmdError> {
        let (m, _) = self.talk_shown(chat, message)?;
        let (user, name) = self
            .talk_private_to(chat, m)
            .ok_or_else(|| CmdError::Disabled("only another user of this server's message, in a group, can be answered privately".into()))?;
        let account = self.talk_chats.account_of(chat).unwrap_or_default().to_string();
        let max = self.talk_longest(&account).saturating_sub(2);
        let text = quoted(m, &m.plain_or_files(), max, &self.clock).map(|q| q + "\n\n").unwrap_or_default();
        let t = &self.talk_chats;
        let listed = t
            .rows
            .iter()
            .find(|r| r.kind == ChatKind::OneOnOne && r.person.as_deref() == Some(user.as_str()) && t.account_of(&r.id) == Some(account.as_str()))
            .map(|r| r.id.clone());
        match &listed {
            Some(row) => {
                self.talk_show(Some(row.clone()));
                self.talk_chats.prepared = Some((row.clone(), text.clone()));
            }
            None => {
                let reply = PrivateReply {
                    account,
                    chat: chat.to_string(),
                    message: message.to_string(),
                    user: user.clone(),
                    name: name.clone(),
                    text: text.clone(),
                    sending: None,
                };
                self.talk_chats.private_reply = Some(reply);
            }
        }
        Ok(Privately { chat: listed, user, name, text })
    }

    /// The private reply waiting for room `chat`'s message `message` sent as `text`: one job,
    /// which makes the conversation of two on the server, then sends; online only. Its local id.
    pub(crate) fn talk_send_privately(&mut self, chat: &str, message: &str, text: &str) -> Result<String, CmdError> {
        let p = self
            .talk_chats
            .private_reply
            .as_ref()
            .filter(|p| p.chat == chat && p.message == message)
            .ok_or_else(|| CmdError::Disabled("no private reply to that message is being written".into()))?;
        if p.sending.is_some() {
            return Err(CmdError::Disabled("that private reply is being sent".into()));
        }
        let (account, user, name) = (p.account.clone(), p.user.clone(), p.name.clone());
        if text.trim().is_empty() {
            return Err(CmdError::Params("`text` is empty".into()));
        }
        let longest = self.talk_longest(&account);
        if text.chars().count() > longest {
            return Err(CmdError::Params(format!("a message is at most {longest} characters")));
        }
        if self.talk_chats.accounts.get(&account).is_some_and(|a| a.status == Status::Offline) {
            return Err(CmdError::Failed("Offline: nothing was done".into()));
        }
        let local = format!("talk-{}", self.fresh_id());
        let t = &mut self.talk_chats;
        t.keep_shown(&local, text);
        if let Some(p) = t.private_reply.as_mut() {
            p.sending = Some(local.clone());
        }
        t.private_sends.push((local.clone(), account.clone(), user.clone(), name));
        let extra = t.private_sends.len().saturating_sub(PRIVATE_SENDS_MAX);
        t.private_sends.drain(..extra);
        self.push_job(Job::Talk { job: talk::Job::SendPrivately { account, user, local: local.clone(), text: text.to_string() } });
        Ok(local)
    }

    /// [`talk::Event::PrivateDone`], for a reply sent from here: done, the conversation of two is
    /// listed (until the worker's list says it) and, when the reply was the one waiting, it opens;
    /// otherwise nothing was made nor sent, said once, and the reply can be sent again.
    pub(super) fn talk_private_done(&mut self, account: &str, local: &str, room: Option<String>, outcome: Outcome) {
        let t = &mut self.talk_chats;
        let Some(i) = t.private_sends.iter().position(|(l, a, _, _)| l == local && a == account) else { return };
        let (_, _, user, name) = t.private_sends.remove(i);
        let waiting = t.private_reply.as_ref().is_some_and(|p| p.sending.as_deref() == Some(local));
        match outcome {
            Outcome::Done => {
                if waiting {
                    t.private_reply = None;
                }
                let Some(token) = room.filter(|r| valid_token(r)) else { return };
                if let Some(a) = t.accounts.get_mut(account)
                    && !a.rooms.contains_key(&token)
                {
                    let made = TalkRoom {
                        token: token.clone(),
                        name: bounded_name(&name),
                        kind: ChatKind::OneOnOne,
                        peer: Some(user),
                        last_activity: self.clock.now,
                        ..TalkRoom::default()
                    };
                    a.rooms.insert(token.clone(), made);
                    t.remake_rows();
                }
                if waiting {
                    self.talk_show(Some(talk::row_id(account, &token)));
                }
            }
            Outcome::Offline | Outcome::Refused { .. } | Outcome::Gone => {
                if let Some(p) = t.private_reply.as_mut().filter(|_| waiting) {
                    p.sending = None;
                }
                if outcome == Outcome::Offline {
                    self.notice("Offline: nothing was done", true);
                } else {
                    self.notice("The server refused the private reply: nothing was sent", true);
                }
            }
        }
    }

    /// A link to message `message` of the listed room `chat`, open or not: the room's link
    /// ([`Session::talk_link_of`]) and the message's number; none for an id that isn't one.
    pub fn talk_message_link(&self, chat: &str, message: &str) -> Option<String> {
        let number = message_number(message).ok()?;
        Some(format!("{}#message_{number}", self.talk_link_of(chat)?))
    }

    /// The text to put in the box of the room just opened (a message forwarded, a private reply's
    /// quote): its row id and the text, taken once.
    pub fn take_talk_prepared(&mut self) -> Option<(String, String)> {
        self.talk_chats.prepared.take()
    }

    /// The private reply waiting is put away (the user closed it).
    pub fn talk_drop_private_reply(&mut self) {
        self.talk_chats.private_reply = None;
    }
}
