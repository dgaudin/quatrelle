// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A room's settings and removals, asked from its menu (`talk.setFavorite`, `talk.leave`…). A
//! setting (read, favourite, notifications, calls, archive, name, description, a message pinned
//! or a reminder on it: `pins.rs`) is shown at once and handed to the worker, which keeps the last value wanted per setting and sends it when the
//! network is there; the server's word stands: a refusal puts back what the room was before the
//! setting, and it is said once. A removal (leaving, deleting, clearing the history) is never kept
//! waiting: offline it is refused, and it is said done only once the server answered; a room left
//! or deleted goes from the list, its thread closed, what waited for it dropped.
//!
//! The open room marked unread isn't marked read by being on screen until it is opened again
//! ([`TalkChats::unread_kept`]).
//!
//! What is hostile here: the rights and capabilities the server announces are hints that refuse
//! early, never a permission (the server's refusal decides); a name or a description is checked
//! before any job ([`check_name`], [`check_description`]); the name a note quotes is the room's,
//! on one line and cut at [`NAME_SHOWN`]; the settings waiting are bounded.

use quatrelle_model::NextcloudCaps;
use quatrelle_model::pim::teams::{
    ChatSetting, MAX_PENDING, NAME_SHOWN, NotifyLevel, Outcome, Removal, check_ahead, check_description, check_name, short_line,
};

use super::*;

mod members;
mod rules;

pub use members::TalkMembers;
pub(super) use members::{Changing, same_people};
pub(super) use rules::Rulings;

/// The longest message id a setting names (Talk's ids are numbers).
const MAX_MESSAGE_ID: usize = 20;

/// A room whose settings are on their way to the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settling {
    /// The room as it was before them, each setting's own fields as they were before it: what a
    /// refusal puts back.
    pub before: TalkRoom,
    /// How many settings wait for the server's word: one for each setting, as the worker keeps
    /// them (a value asked again while one waits replaces it).
    pub waiting: u32,
    /// Their keys ([`ChatSetting::key`]).
    keys: Vec<String>,
}

/// Setting `s`'s own fields of `from` copied into `to`: what it shows of a room.
fn copy_fields(to: &mut TalkRoom, from: &TalkRoom, s: &ChatSetting) {
    match s {
        ChatSetting::Read | ChatSetting::Unread | ChatSetting::ReadUpTo { .. } => {
            to.unread = from.unread;
            to.mentioned = from.mentioned;
            to.last_read = from.last_read;
        }
        ChatSetting::Favorite(_) => to.favorite = from.favorite,
        ChatSetting::Notify(_) => to.notification_level = from.notification_level,
        ChatSetting::Calls(_) => to.notify_calls = from.notify_calls,
        ChatSetting::MuteUntil(_) => to.muted_until = from.muted_until,
        ChatSetting::Archived(_) => to.archived = from.archived,
        ChatSetting::Name(_) => to.name.clone_from(&from.name),
        ChatSetting::Description(_) => to.description.clone_from(&from.description),
        ChatSetting::ReadTo { .. } | ChatSetting::Hidden(_) | ChatSetting::Pin { .. } | ChatSetting::Remind { .. } => {}
    }
}

/// `s` as Talk can take it for `room`, on a server with `caps`: its capability announced, the
/// user's rights for a name, a description or a pin, a name and a description checked as the
/// user's, a message's number, a reminder's time after `now` and at most a year ahead.
fn checked(s: ChatSetting, room: &TalkRoom, caps: Option<&NextcloudCaps>, now: i64) -> Result<ChatSetting, CmdError> {
    let has = |f: fn(&NextcloudCaps) -> bool| caps.is_some_and(f);
    let need = |ok: bool| if ok { Ok(()) } else { Err(CmdError::Disabled(NOT_THERE.into())) };
    let manages = || {
        if room.moderates() && room.kind != ChatKind::OneOnOne && !room.federated {
            Ok(())
        } else {
            Err(CmdError::Disabled("only a moderator can change this conversation's name or description".into()))
        }
    };
    let number = |message: &str| {
        if message.len() <= MAX_MESSAGE_ID && message.parse::<i64>().is_ok_and(|n| n > 0) {
            Ok(())
        } else {
            Err(CmdError::Params("`message` must be one of the conversation's messages".into()))
        }
    };
    match s {
        ChatSetting::Read => Ok(s),
        ChatSetting::Unread => need(has(|c| c.chat_unread)).map(|()| s),
        ChatSetting::ReadUpTo { ref message, .. } => {
            need(has(|c| c.chat_unread))?;
            number(message).map(|()| s)
        }
        ChatSetting::Pin { ref message, .. } => {
            need(has(|c| c.pinned_messages))?;
            if !room.moderates() {
                return Err(CmdError::Disabled("only a moderator can pin or unpin a message".into()));
            }
            number(message).map(|()| s)
        }
        ChatSetting::Remind { ref message, at } => {
            need(has(|c| c.remind_me_later))?;
            number(message)?;
            if at != 0 {
                check_ahead(at, now).map_err(|e| CmdError::Params(e.into()))?;
            }
            Ok(s)
        }
        ChatSetting::Favorite(_) => need(has(|c| c.favorites)).map(|()| s),
        ChatSetting::Notify(NotifyLevel::Default) => Err(CmdError::Params("`level` is all, mentions or never".into())),
        ChatSetting::Notify(_) => need(has(|c| c.notification_levels)).map(|()| s),
        ChatSetting::Calls(_) => need(has(|c| c.notification_calls)).map(|()| s),
        ChatSetting::Archived(_) => need(has(|c| c.archived)).map(|()| s),
        ChatSetting::Name(name) => {
            manages()?;
            check_name(&name).map(ChatSetting::Name).map_err(|e| CmdError::Params(e.into()))
        }
        ChatSetting::Description(text) => {
            need(has(|c| c.room_description))?;
            manages()?;
            check_description(&text).map(ChatSetting::Description).map_err(|e| CmdError::Params(e.into()))
        }
        // Talk's mute is in no published version (C4); hiding is Teams'.
        ChatSetting::MuteUntil(_) => Err(CmdError::Disabled("Talk can't mute a conversation for a while".into())),
        // Asked of the worker by its own job, which never goes back ([`talk::Job::MarkRead`]).
        ChatSetting::ReadTo { .. } => Err(CmdError::Params("Talk marks read up to a message by itself".into())),
        ChatSetting::Hidden(_) => Err(CmdError::Params("a Talk conversation isn't hidden: archive it".into())),
    }
}

impl TalkChats {
    /// Room `row`'s history was cleared: its window, if it is open, empties (the worker reads it
    /// again).
    fn emptied(&mut self, row: &str) {
        // Its threads went with it.
        self.threads.forget_room(row);
        self.followed.forget_room(row);
        if self.open.as_deref() != Some(row) {
            return;
        }
        self.window.clear();
        self.drop_thread();
        self.threads.room_opened();
        self.shared = Default::default();
        self.newer_left_out = false;
        self.more_before = false;
        self.focus = None;
        self.around_ask = None;
        self.scrolled_back = false;
        self.asked_before = None;
        self.marked = None;
        self.forget_previews();
    }
}

impl Session {
    /// The listed room `chat` (a row id) of an account Talk runs for: (account, token, room).
    pub(super) fn talk_aimed(&self, chat: &str) -> Result<(String, String, TalkRoom), CmdError> {
        let not_listed = || CmdError::Params("that conversation isn't listed".into());
        let (account, token) = talk::split_row_id(chat).ok_or_else(not_listed)?;
        if !self.talk_chats.runs_for(account) || self.talk_chats.row(chat).is_none() {
            return Err(not_listed());
        }
        let room = self.talk_chats.room(chat).cloned().ok_or_else(not_listed)?;
        Ok((account.to_string(), token.to_string(), room))
    }

    pub(super) fn talk_caps(&self, account: &str) -> Option<&NextcloudCaps> {
        self.nextcloud.accounts.get(account)?.caps.as_ref()
    }

    /// Setting `s` of room `chat` (a listed room's row id): refused when the server can't take it
    /// (its capability not announced), when the user's rights say no, or a value out of bounds;
    /// else shown at once and handed to the worker, which sends it when the network is there.
    pub fn talk_set(&mut self, chat: &str, s: ChatSetting) -> Result<(), CmdError> {
        let (account, token, room) = self.talk_aimed(chat)?;
        let s = checked(s, &room, self.talk_caps(&account), self.clock.now)?;
        let row = talk::row_id(&account, &token);
        let key = s.key();
        let t = &mut self.talk_chats;
        match t.settling.get_mut(&row) {
            Some(w) if w.keys.contains(&key) => {}
            Some(w) => {
                if w.keys.len() >= MAX_PENDING {
                    return Err(CmdError::Disabled("too many changes are waiting for the server".into()));
                }
                // The setting's fields before it: the room's now, the server's word or the list's.
                copy_fields(&mut w.before, &room, &s);
                w.keys.push(key);
                w.waiting = u32::try_from(w.keys.len()).unwrap_or(u32::MAX);
            }
            None => {
                t.settling.insert(row.clone(), Settling { before: room, waiting: 1, keys: vec![key] });
            }
        }
        if let Some(r) = t.accounts.get_mut(&account).and_then(|a| a.rooms.get_mut(&token)) {
            r.apply(&s);
        }
        match s {
            ChatSetting::Unread | ChatSetting::ReadUpTo { .. } if t.open.as_deref() == Some(row.as_str()) => t.unread_kept = Some(row),
            ChatSetting::Read if t.unread_kept.as_deref() == Some(row.as_str()) => t.unread_kept = None,
            _ => {}
        }
        t.remake_rows();
        if s == ChatSetting::Read {
            self.talk_threads_read(chat);
        }
        self.push_job(Job::Talk { job: talk::Job::Setting { account, room: token, setting: s } });
        Ok(())
    }

    /// Room `chat` (a listed room's row id) left, deleted or its history cleared, as the user's
    /// rights say they may: asked now or never. The account offline, it is refused and nothing
    /// moves; nothing is said done before the server's answer.
    pub fn talk_remove(&mut self, chat: &str, what: Removal) -> Result<(), CmdError> {
        let (account, token, room) = self.talk_aimed(chat)?;
        let refused = match what {
            Removal::Leave if !room.can_leave => Some("the server doesn't let you leave this conversation"),
            Removal::Delete if !room.can_delete || room.kind == ChatKind::OneOnOne || room.federated => {
                Some("the server doesn't let you delete this conversation")
            }
            Removal::ClearHistory
                if !self.talk_caps(&account).is_some_and(|c| c.clear_history) || !room.moderates() || room.federated || room.read_only =>
            {
                Some("only a moderator can clear this conversation's history, on a server that can")
            }
            _ => None,
        };
        if let Some(why) = refused {
            return Err(CmdError::Disabled(why.into()));
        }
        if self.talk_chats.accounts.get(&account).is_some_and(|a| a.status == Status::Offline) {
            return Err(CmdError::Failed("Offline: nothing was done".into()));
        }
        self.push_job(Job::Talk { job: talk::Job::Remove { account, room: token, what } });
        Ok(())
    }

    /// [`talk::Event::SettingDone`]: done, the room stays as shown; refused, the setting's fields
    /// go back to what they were before it, said once; gone, the room goes. Without the network
    /// it still waits with the worker.
    pub(super) fn talk_setting_done(&mut self, account: &str, token: &str, s: &ChatSetting, outcome: Outcome) {
        if outcome == Outcome::Offline {
            return;
        }
        let row = talk::row_id(account, token);
        let key = s.key();
        let t = &mut self.talk_chats;
        let mut before = None;
        if let Some(w) = t.settling.get_mut(&row)
            && let Some(i) = w.keys.iter().position(|k| *k == key)
        {
            w.keys.remove(i);
            w.waiting = u32::try_from(w.keys.len()).unwrap_or(u32::MAX);
            if matches!(outcome, Outcome::Refused { .. }) {
                before = Some(w.before.clone());
            }
            if w.keys.is_empty() {
                t.settling.remove(&row);
            }
        }
        match outcome {
            // A reminder taken: those due on the message before it are answered (a snooze).
            Outcome::Done => {
                if let ChatSetting::Remind { message, at } = s
                    && *at > 0
                {
                    self.talk_reminder_taken(account, token, message, *at);
                }
            }
            Outcome::Offline => {}
            Outcome::Refused { .. } => {
                if let Some(before) = &before
                    && let Some(r) = t.accounts.get_mut(account).and_then(|a| a.rooms.get_mut(token))
                {
                    copy_fields(r, before, s);
                }
                if matches!(s, ChatSetting::Unread | ChatSetting::ReadUpTo { .. }) && t.unread_kept.as_deref() == Some(row.as_str()) {
                    t.unread_kept = None;
                }
                t.remake_rows();
                match s {
                    ChatSetting::Pin { message, on } => self.talk_pin_refused(account, token, message, *on),
                    ChatSetting::Remind { message, .. } => self.talk_remind_refused(account, token, message),
                    _ => {}
                }
                self.talk_refused(&row);
            }
            Outcome::Gone => self.talk_gone_said(account, token),
        }
    }

    /// [`talk::Event::RemovalDone`]: a room left or deleted goes (its thread closed), a history
    /// cleared empties the open window; a refusal, the network missing or the room gone already is
    /// said once.
    pub(super) fn talk_removal_done(&mut self, account: &str, token: &str, what: Removal, outcome: Outcome) {
        let row = talk::row_id(account, token);
        match outcome {
            Outcome::Done if what == Removal::ClearHistory => self.talk_chats.emptied(&row),
            Outcome::Done => self.talk_room_gone(account, token),
            Outcome::Gone => self.talk_gone_said(account, token),
            Outcome::Offline => self.notice("Offline: nothing was done", true),
            Outcome::Refused { .. } => self.talk_refused(&row),
        }
    }

    /// The server refused a change of room `row`: said with its name, on one line and cut (a room
    /// no longer known needs no word).
    fn talk_refused(&mut self, row: &str) {
        let Some(name) = self.talk_chats.room(row).map(|r| short_line(&r.name, NAME_SHOWN)) else { return };
        self.notice_with("This change was refused by the server: {name}", &[("name", &name)], true);
    }

    fn talk_gone_said(&mut self, account: &str, token: &str) {
        self.talk_room_gone(account, token);
        self.notice("This conversation is gone", true);
    }
}
