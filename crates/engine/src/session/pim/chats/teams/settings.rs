// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A Teams chat's settings and leaving it, asked from its menu (`teams.setRead`, `teams.hide`,
//! `teams.rename`, `teams.leave`), a message pinned or unpinned, a chat unread from a message. A
//! setting is shown at once and handed to the worker, which keeps the last value wanted and sends
//! it when Teams can be asked; Teams' word stands: a refusal puts back what the chat was before
//! the setting, said once ([`TeamsSettling`]). Leaving is never kept waiting: offline it is
//! refused, and it is said done only once Teams answered; a chat left stays listed, read-only
//! (`left`), until it is hidden.
//!
//! Leaving wants a permission of its own ([`TEAMS_LEAVE_SCOPE`]), asked for apart at a sign-in
//! the user asks it at (File › Options › Teams), never with the chats'. Found missing (the
//! worker's status says so), the engine keeps it as [`TeamsState::leave_missing`] instead of the
//! status (it is never a sign-in to make again): Leave isn't offered until a sign-in gives it
//! ([`teams::Event::Leaving`]).
//!
//! The open chat marked unread isn't marked read by being on screen until it is opened again
//! ([`TeamsState::unread_kept`]). Its pinned messages are asked for when it opens
//! ([`TeamsState::pinned`]).
//!
//! What is hostile here: the commands' params (a name is checked before any job:
//! [`check_topic`]), and what the worker read of Teams: the pinned messages (an id checked, the
//! name and the excerpt on one line and cut, at most [`MAX_PINNED`]). The name a note quotes is
//! the chat's, on one line and cut at [`NAME_SHOWN`]; the settings waiting are bounded.

use quatrelle_model::pim::teams::{
    ChatKind, ChatSetting, MAX_PENDING, MAX_PINNED, MessageKind, NAME_SHOWN, Outcome, PinnedMessage, Removal, Sender, TEAMS_LEAVE_SCOPE, check_topic,
    short_line,
};

use super::*;

/// How much of a pinned message's text the band shows.
const EXCERPT: usize = 200;
/// The note said when leaving was refused for want of its permission.
pub const TEAMS_LEAVE_NEEDS: &str = "Leaving a conversation needs a permission Teams hasn't given: see File › Options › Teams";
/// Why Leave isn't offered while its permission is missing (File › Options › Teams says it too).
pub const TEAMS_LEAVE_MISSING: &str = "leaving a conversation needs a permission Teams hasn't given";

/// A chat whose settings are on their way to Teams.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamsSettling {
    /// The chat's row as it was before them, each setting's own fields as they were before it:
    /// what a refusal puts back.
    pub before: ChatRow,
    /// How many settings wait for Teams' word: one for each kind, as the worker keeps them (a
    /// value asked again while one waits replaces it).
    pub waiting: u32,
    /// Their keys ([`ChatSetting::key`]).
    keys: Vec<String>,
}

/// Setting `s`'s own fields of `from` copied into `to`: what it shows of a chat.
fn copy_fields(to: &mut ChatRow, from: &ChatRow, s: &ChatSetting) {
    match s {
        ChatSetting::Read | ChatSetting::Unread | ChatSetting::ReadUpTo { .. } | ChatSetting::ReadTo { .. } => to.unread = from.unread,
        ChatSetting::Hidden(_) => to.hidden = from.hidden,
        ChatSetting::Name(_) => to.name.clone_from(&from.name),
        _ => {}
    }
}

/// Setting `s` shown on a chat's row, as the worker shows what waits. How many stay unread past a
/// message is the worker's to say.
fn apply(r: &mut ChatRow, s: &ChatSetting) {
    match s {
        ChatSetting::Read => r.unread = 0,
        ChatSetting::Unread | ChatSetting::ReadUpTo { .. } => r.unread = r.unread.max(1),
        ChatSetting::Hidden(on) => r.hidden = *on,
        ChatSetting::Name(name) => r.name.clone_from(name),
        _ => {}
    }
}

/// The name of the chat `r` as a note quotes it: on one line, cut.
fn shown_name(r: &ChatRow) -> String {
    let name = short_line(&r.name, NAME_SHOWN);
    if name.is_empty() { "Teams".into() } else { name }
}

impl TeamsState {
    /// A chat's row to change, by its id.
    fn row_mut(&mut self, chat: &str) -> Option<&mut ChatRow> {
        self.index.get(chat).and_then(|&i| self.rows.get_mut(i))
    }

    /// `s` as Teams takes it for the chat `r`, the open chat's window and pins as they are: the
    /// read state of a chat the user is still in and can read, hidden for any, a group's name
    /// ([`check_topic`]), a message pinned of the window (a message, not deleted) or unpinned
    /// from the window or the band. Those Teams doesn't keep are refused.
    fn checked(&self, s: ChatSetting, r: &ChatRow) -> Result<ChatSetting, CmdError> {
        // What everyone in the chat would see.
        if matches!(s, ChatSetting::Name(_) | ChatSetting::Pin { .. }) {
            self.past_the_barrier(&r.id)?;
        }
        let writable = || if r.left || r.unreadable { Err(CmdError::Disabled(TEAMS_LEFT.into())) } else { Ok(()) };
        match s {
            ChatSetting::Read | ChatSetting::Unread | ChatSetting::ReadUpTo { .. } => writable().map(|()| s),
            ChatSetting::ReadTo { ref message } if message.is_empty() || message.len() > MAX_ID => {
                Err(CmdError::Params("`message` must be one of the conversation's messages".into()))
            }
            ChatSetting::ReadTo { .. } => writable().map(|()| s),
            ChatSetting::Hidden(_) => Ok(s),
            ChatSetting::Name(name) => {
                if r.kind != ChatKind::Group {
                    return Err(CmdError::Disabled("only a group conversation is renamed".into()));
                }
                writable()?;
                check_topic(&name).map(ChatSetting::Name).map_err(|e| CmdError::Params(e.into()))
            }
            ChatSetting::Pin { ref message, on } => {
                writable()?;
                let open = self.open.as_deref() == Some(r.id.as_str());
                let shown = self.window.iter().find(|m| open && m.id == *message);
                let ok = match shown {
                    Some(m) if on => m.kind == MessageKind::Message && m.deleted.is_none(),
                    Some(_) => true,
                    None => !on && open && self.pinned.as_ref().is_some_and(|(c, list)| *c == r.id && list.iter().any(|p| p.id == *message)),
                };
                if ok { Ok(s) } else { Err(CmdError::Disabled("that message can't be pinned or unpinned here".into())) }
            }
            _ => Err(CmdError::Disabled("Teams doesn't keep that setting".into())),
        }
    }
}

impl Session {
    /// Setting `s` of the listed chat `chat`: refused when Teams can't take it there (a chat left
    /// or that it doesn't let be read, a name that isn't a group's or that Teams refuses); else
    /// shown at once and handed to the worker, which sends it when Teams can be asked.
    pub fn teams_set(&mut self, chat: &str, s: ChatSetting) -> Result<(), CmdError> {
        let row = self.teams.row(chat).cloned().ok_or_else(|| CmdError::Params("that conversation isn't listed".into()))?;
        let s = self.teams.checked(s, &row)?;
        let key = s.key();
        let t = &mut self.teams;
        let waiting: usize = t.settling.values().map(|w| w.keys.len()).sum();
        match t.settling.get_mut(chat) {
            Some(w) if w.keys.contains(&key) => {}
            _ if waiting >= MAX_PENDING => return Err(CmdError::Disabled("too many changes are waiting for Teams".into())),
            Some(w) => {
                // The setting's fields before it: the row's now, Teams' word or the list's.
                copy_fields(&mut w.before, &row, &s);
                w.keys.push(key);
                w.waiting = u32::try_from(w.keys.len()).unwrap_or(u32::MAX);
            }
            None => {
                t.settling.insert(chat.to_string(), TeamsSettling { before: row, waiting: 1, keys: vec![key] });
            }
        }
        if let Some(r) = t.row_mut(chat) {
            apply(r, &s);
        }
        let open = t.open.as_deref() == Some(chat);
        match s {
            ChatSetting::Unread | ChatSetting::ReadUpTo { .. } if open => t.unread_kept = Some(chat.to_string()),
            ChatSetting::Read if t.unread_kept.as_deref() == Some(chat) => t.unread_kept = None,
            _ => {}
        }
        self.push_job(Job::Teams { job: teams::Job::Setting { chat: chat.to_string(), setting: s } });
        Ok(())
    }

    /// The listed group `chat` left: asked now or never. Refused for a chat that isn't a group
    /// the user is still in and can read, while its permission is missing, and offline (nothing
    /// moves); nothing is said done before Teams' answer. A stranger's group too, not accepted yet, though Teams
    /// tells everyone in it: going out of it is the user's to choose.
    pub fn teams_leave(&mut self, chat: &str) -> Result<(), CmdError> {
        let row = self.teams.row(chat).ok_or_else(|| CmdError::Params("that conversation isn't listed".into()))?;
        if row.kind != ChatKind::Group || row.left || row.unreadable {
            return Err(CmdError::Disabled("only a group conversation you are still in can be left".into()));
        }
        if self.teams.leave_missing {
            return Err(CmdError::Disabled(TEAMS_LEAVE_MISSING.into()));
        }
        if self.teams.status == Status::Offline {
            return Err(CmdError::Failed("Offline: nothing was done".into()));
        }
        self.push_job(Job::Teams { job: teams::Job::Remove { chat: chat.to_string(), what: Removal::Leave } });
        Ok(())
    }

    /// [`teams::Event::SettingDone`]: done, the chat stays as shown; refused or gone, the
    /// setting's fields go back to what they were before it, said once (a pin refused leaves the
    /// band, its pins read again). Offline, it still waits with the worker.
    pub(super) fn teams_setting_done(&mut self, chat: &str, s: &ChatSetting, outcome: Outcome) {
        if matches!(outcome, Outcome::Offline | Outcome::Done) {
            if outcome == Outcome::Done {
                self.teams.settled(chat, s);
            }
            return;
        }
        let before = self.teams.settled(chat, s);
        let t = &mut self.teams;
        if let Some(before) = &before
            && let Some(r) = t.row_mut(chat)
        {
            copy_fields(r, before, s);
        }
        if matches!(s, ChatSetting::Unread | ChatSetting::ReadUpTo { .. }) && t.unread_kept.as_deref() == Some(chat) {
            t.unread_kept = None;
        }
        let Some(name) = t.row(chat).map(shown_name) else { return };
        match s {
            ChatSetting::Pin { message, on } => {
                self.teams_pin_refused(chat, message, *on);
                self.notice_with("This change was refused by the server: {name}", &[("name", &name)], true);
            }
            _ if outcome == Outcome::Gone => self.notice("This conversation is gone", true),
            _ => self.notice_with("This change was refused by the server: {name}", &[("name", &name)], true),
        }
    }

    /// [`teams::Event::RemovalDone`]: a chat left stays listed, read-only (open, it stays open to
    /// read); otherwise it is said once: offline, gone, refused, or refused for want of the
    /// permission to leave ([`TEAMS_LEAVE_NEEDS`]).
    pub(super) fn teams_removal_done(&mut self, chat: &str, what: Removal, outcome: Outcome) {
        if what != Removal::Leave {
            return;
        }
        match outcome {
            Outcome::Done => self.teams.left(chat),
            Outcome::Offline => self.notice("Offline: nothing was done", true),
            Outcome::Gone => self.notice("This conversation is gone", true),
            Outcome::Refused { .. } if self.teams.leave_missing => self.notice(TEAMS_LEAVE_NEEDS, true),
            Outcome::Refused { .. } => {
                let Some(name) = self.teams.row(chat).map(shown_name) else { return };
                self.notice_with("This change was refused by the server: {name}", &[("name", &name)], true);
            }
        }
    }

    /// [`teams::Event::Leaving`]: whether leaving is allowed after a sign-in that asked for it (or
    /// no longer, a renewal refused with it). Allowed, Leave is offered again.
    pub(super) fn teams_leaving(&mut self, allowed: bool) {
        self.prefs.teams.leave = allowed;
        if allowed {
            self.teams.leave_missing = false;
        }
    }

    /// Whether `status` is the worker's word that the permission to leave is missing: kept as
    /// [`TeamsState::leave_missing`], and not as the status (the chats go on; it is never a
    /// sign-in to make again).
    pub(super) fn teams_leave_missing(&mut self, status: &Status) -> bool {
        let missing = matches!(status, Status::PermissionMissing { scope } if scope == TEAMS_LEAVE_SCOPE);
        if missing {
            log::info!("teams: leaving a conversation wants a permission not given");
            self.teams.leave_missing = true;
        }
        missing
    }

    /// [`teams::Event::Pinned`]: the open chat's pinned messages, each with an id, the name and
    /// the excerpt on one line and cut, at most [`MAX_PINNED`]; another chat's are passed over.
    pub(super) fn teams_pinned(&mut self, chat: String, messages: Vec<PinnedMessage>) {
        if self.teams.open.as_deref() != Some(chat.as_str()) {
            return;
        }
        let list = messages
            .into_iter()
            .filter(|p| !p.id.is_empty() && p.id.len() <= MAX_ID)
            .take(MAX_PINNED)
            .map(|p| PinnedMessage { author: short_line(&p.author, NAME_SHOWN), excerpt: short_line(&p.excerpt, EXCERPT), ..p })
            .collect();
        self.teams.pinned = Some((chat, list));
    }

    /// Message `message` of the open chat `chat` pinned (`on`) or unpinned: its band shows it at
    /// once.
    pub(crate) fn teams_pin(&mut self, chat: &str, message: &str, on: bool) -> Result<(), CmdError> {
        self.teams_set(chat, ChatSetting::Pin { message: message.to_string(), on })?;
        let t = &self.teams;
        let shown = t.window.iter().find(|m| on && m.id == message).map(|m| PinnedMessage {
            id: m.id.clone(),
            author: sender_shown(&m.sender),
            excerpt: short_line(&m.plain_or_files(), EXCERPT),
            at: self.clock.now.saturating_mul(1000),
            expires: m.expires,
        });
        if let Some((open, list)) = self.teams.pinned.as_mut()
            && open == chat
        {
            list.retain(|p| p.id != message);
            if let Some(p) = shown {
                list.insert(0, p);
                list.truncate(MAX_PINNED);
            }
        }
        Ok(())
    }

    /// A pin of the message `message` of `chat` refused: a pin shown leaves the band, and the open
    /// chat's pins are read again.
    fn teams_pin_refused(&mut self, chat: &str, message: &str, on: bool) {
        let Some((open, list)) = self.teams.pinned.as_mut() else { return };
        if open != chat {
            return;
        }
        if on {
            list.retain(|p| p.id != message);
        }
        self.push_job(Job::Teams { job: teams::Job::Pinned { chat: chat.to_string() } });
    }

    /// The open chat `chat` unread from its message `message`, another's that the window shows:
    /// read up to the message before it (its time); the first of the window, up to just before
    /// it. It stays unread while on screen.
    pub(crate) fn teams_unread_from(&mut self, chat: &str, message: &str) -> Result<(), CmdError> {
        let t = &self.teams;
        let open = t.open.as_deref() == Some(chat);
        let i = t.window.iter().position(|m| open && m.id == message);
        let m = i.and_then(|i| t.window.get(i)).ok_or_else(|| CmdError::Disabled("that message isn't in the open conversation".into()))?;
        let me = self.prefs.teams.object_id.as_str();
        if m.kind != MessageKind::Message || matches!(&m.sender, Sender::User { id, .. } if !me.is_empty() && id.eq_ignore_ascii_case(me)) {
            return Err(CmdError::Disabled("only another's message is unread from".into()));
        }
        let before = i.and_then(|i| i.checked_sub(1)).and_then(|i| t.window.get(i));
        let (up_to, at) = match before {
            Some(b) => (b.id.clone(), b.created),
            None => (m.id.clone(), m.created.saturating_sub(1).max(0)),
        };
        self.teams_set(chat, ChatSetting::ReadUpTo { message: up_to, at })
    }
}

impl TeamsState {
    /// The setting `s` of `chat` answered: no longer waiting. The row as it was before it, when
    /// it waited.
    fn settled(&mut self, chat: &str, s: &ChatSetting) -> Option<ChatRow> {
        let key = s.key();
        let w = self.settling.get_mut(chat)?;
        let i = w.keys.iter().position(|k| *k == key)?;
        w.keys.remove(i);
        w.waiting = u32::try_from(w.keys.len()).unwrap_or(u32::MAX);
        let before = w.before.clone();
        if w.keys.is_empty() {
            self.settling.remove(chat);
        }
        Some(before)
    }
}

/// The name `sender` shows, on one line and cut; empty when there is none.
pub(super) fn sender_shown(sender: &Sender) -> String {
    match sender {
        Sender::User { name, .. } | Sender::App { name, .. } | Sender::Guest { name, .. } | Sender::Federated { name, .. } => {
            short_line(name, NAME_SHOWN)
        }
        Sender::Deleted | Sender::Nobody => String::new(),
    }
}
