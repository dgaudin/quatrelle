// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A Teams chat's settings that Teams doesn't keep, kept on this computer only by the worker
//! (`net::teams::local`): a favourite, its notifications ("Default", "All messages", "Mentions
//! only", "Nothing") and a mute until a time, archived, a message's reminder. Teams, its
//! application and the user's other devices never see them.
//!
//! A change is checked, shown at once and handed to the worker ([`teams::Job::Local`]), which
//! answers with every chat's settings ([`teams::Event::LocalSettings`]) or a refusal with why
//! ([`teams::Event::LocalRefused`]). What is shown ([`TeamsState::local`]) is the worker's last
//! word with the changes it hasn't answered yet over it, in order: a refusal takes its change off,
//! the chat back to the worker's word, and is said once. The rows carry them (`favorite`,
//! `archived`, `muted`): favourites first, the archived out of "All" (a new message leaves them
//! there, as Talk does by default), muted while "Nothing" or a mute holds. The announcements read
//! the level and the mute; the Reminders window, the reminders (`reminders/chats.rs`).
//!
//! What is hostile here: the commands' params (an id, a level, a time after now and at most a
//! year ahead), and what the worker read back of a file on disk: bounded again as it comes in
//! (ids, [`MAX_LOCAL_CHATS`] chats, [`MAX_LOCAL_REMINDERS`] reminders, each a chat's own, on a
//! message whose id can go in its key and not past its time in the Reminders window), and a
//! refusal's why said only when it is one of [`TEAMS_LOCAL_REFUSALS`]. Only the settings said as
//! a change's answer take a change off the wait: those said unasked (the file opened,
//! conversations forgotten) answer none.

use quatrelle_model::pim::teams::{
    ChatSetting, LOCAL_NOT_KEPT, LOCAL_NOT_OPEN, LOCAL_TOO_MANY_CHATS, LOCAL_TOO_MANY_REMINDERS, LOCAL_UNWRITTEN, LocalChat, MAX_LOCAL_CHATS,
    MAX_LOCAL_REMINDERS, MAX_PENDING, NotifyLevel, SetReminder, chat_reminder_kept, check_ahead, reminder_message_ok,
};

use super::settings::sender_shown;
use super::*;

/// Why a setting kept on this computer may be refused, as the worker says it: any other why is
/// said as [`LOCAL_UNWRITTEN`].
pub const TEAMS_LOCAL_REFUSALS: [&str; 8] = [
    LOCAL_TOO_MANY_CHATS,
    LOCAL_TOO_MANY_REMINDERS,
    LOCAL_NOT_KEPT,
    LOCAL_UNWRITTEN,
    LOCAL_NOT_OPEN,
    "This conversation is gone",
    "That time has passed",
    "That time is more than a year away",
];

/// What the worker last said of the settings kept here, and the changes it hasn't answered yet.
#[derive(Default)]
pub(crate) struct LocalKept {
    /// Its last word, by chat id.
    said: HashMap<String, LocalChat>,
    /// The changes handed to it and not answered yet, oldest first, at most [`MAX_PENDING`].
    waiting: VecDeque<(String, ChatSetting)>,
    /// When the next mute ends: the rows say so then.
    next_unmute: Option<i64>,
}

/// Setting `s` over the settings `c` of a chat, as the worker keeps it: a reminder at 0 taken off.
fn apply_to(c: &mut LocalChat, s: &ChatSetting) {
    match s {
        ChatSetting::Favorite(on) => c.favorite = *on,
        ChatSetting::Archived(on) => c.archived = *on,
        ChatSetting::Notify(level) => c.level = *level,
        ChatSetting::MuteUntil(at) => c.muted_until = (*at).max(0),
        ChatSetting::Remind { message, at } => {
            c.reminders.retain(|r| r.message != *message);
            if *at > 0 {
                c.reminders.push(SetReminder { room: c.chat.clone(), message: message.clone(), at: *at });
            }
        }
        _ => {}
    }
}

/// Whether nothing of the chat is announced at `now`: "Nothing", or a mute not over.
fn silenced(c: &LocalChat, now: i64) -> bool {
    c.level == NotifyLevel::Never || c.muted_until > now
}

fn id_usable(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_ID && !id.chars().any(char::is_control)
}

impl TeamsState {
    /// The notification level and whether `chat` is muted at `now`, as kept here.
    pub(crate) fn local_notify(&self, chat: &str, now: i64) -> (NotifyLevel, bool) {
        self.local.get(chat).map_or((NotifyLevel::Default, false), |c| (c.level, c.muted_until > now))
    }

    /// Whether a reminder on message `message` of `chat` is kept here.
    pub(crate) fn local_reminded(&self, chat: &str, message: &str) -> bool {
        self.local.get(chat).is_some_and(|c| c.reminders.iter().any(|r| r.message == message))
    }

    /// Who wrote message `message` of `chat`, as the open chat's window shows it (on one line and
    /// cut), and whether a guest; empty when it isn't there.
    pub(crate) fn writer_of(&self, chat: &str, message: &str) -> (String, bool) {
        if self.open.as_deref() != Some(chat) {
            return (String::new(), false);
        }
        match self.window.iter().find(|m| m.id == message) {
            Some(m) => (sender_shown(&m.sender), matches!(m.sender, teams::Sender::Guest { .. })),
            None => (String::new(), false),
        }
    }

    /// The flags of rows come from the worker, as the settings kept here say them at `now`.
    pub(super) fn local_over(&self, rows: &mut [ChatRow], now: i64) {
        for r in rows {
            let c = self.local.get(&r.id);
            r.favorite = c.is_some_and(|c| c.favorite);
            r.archived = c.is_some_and(|c| c.archived);
            r.muted = c.is_some_and(|c| silenced(c, now));
        }
    }

    /// What is shown made again: the worker's word with the changes waiting over it, less the
    /// reminders past their time in the Reminders window (the worker drops them too); the rows'
    /// flags with it, the list in order again when a favourite changed.
    fn local_shown(&mut self, now: i64) {
        let mut shown = self.local_kept.said.clone();
        for (chat, s) in &self.local_kept.waiting {
            let c = shown.entry(chat.clone()).or_insert_with(|| LocalChat { chat: chat.clone(), ..LocalChat::default() });
            apply_to(c, s);
        }
        for c in shown.values_mut() {
            c.reminders.retain(|r| chat_reminder_kept(r.at, now));
        }
        shown.retain(|_, c| !c.is_plain());
        self.local = shown;
        self.local_rows(now);
    }

    /// Every row's flags as the settings kept here say them at `now`.
    fn local_rows(&mut self, now: i64) {
        let TeamsState { rows, local, .. } = self;
        let mut moved = false;
        for r in rows.iter_mut() {
            let c = local.get(&r.id);
            let favorite = c.is_some_and(|c| c.favorite);
            moved |= r.favorite != favorite;
            r.favorite = favorite;
            r.archived = c.is_some_and(|c| c.archived);
            r.muted = c.is_some_and(|c| silenced(c, now));
        }
        if moved {
            self.reorder();
        }
        self.local_kept.next_unmute = self.local.values().map(|c| c.muted_until).filter(|&t| t > now).min();
    }

    /// A mute over by `now`: the rows say so.
    pub(super) fn local_unmuted(&mut self, now: i64) {
        if self.local_kept.next_unmute.is_some_and(|t| now >= t) {
            self.local_rows(now);
        }
    }
}

impl Session {
    /// A setting kept on this computer only, of the listed chat `chat`: a favourite, a level, a
    /// mute until a time (0 lifts it), archived, a message's reminder at a time (0 takes the one
    /// known off). Checked, shown at once and handed to the worker.
    pub(crate) fn teams_set_local(&mut self, chat: &str, setting: ChatSetting) -> Result<(), CmdError> {
        let now = self.clock.now;
        if !self.teams.has_chat(chat) {
            return Err(CmdError::Params("that conversation isn't listed".into()));
        }
        let at = match &setting {
            ChatSetting::Favorite(_) | ChatSetting::Archived(_) | ChatSetting::Notify(_) => 0,
            ChatSetting::MuteUntil(at) => *at,
            ChatSetting::Remind { message, at } => {
                if !id_usable(message) {
                    return Err(CmdError::Params(format!("`message` (an id, at most {MAX_ID} bytes) is required")));
                }
                // Its key (`teams|<chat>|<message>|<time>`) is taken apart at its `|` from the end.
                if !reminder_message_ok(message) {
                    return Err(CmdError::Params("a reminder can't be set on that message".into()));
                }
                let known = self.teams.local_reminded(chat, message);
                if *at == 0 && !known {
                    return Err(CmdError::Disabled("no reminder on that message is known".into()));
                }
                // Those past their time in the Reminders window take no place.
                let set: usize = self.teams.local.values().map(|c| c.reminders.iter().filter(|r| chat_reminder_kept(r.at, now)).count()).sum();
                if *at != 0 && !known && set >= MAX_LOCAL_REMINDERS {
                    return Err(CmdError::Disabled("too many reminders are set: take some off first".into()));
                }
                *at
            }
            _ => return Err(CmdError::Disabled(LOCAL_NOT_KEPT.into())),
        };
        if at != 0 {
            check_ahead(at, now).map_err(|why| CmdError::Params(why.into()))?;
        }
        let t = &self.teams;
        if !t.local.contains_key(chat) && t.local.len() >= MAX_LOCAL_CHATS {
            return Err(CmdError::Disabled(LOCAL_TOO_MANY_CHATS.into()));
        }
        if t.local_kept.waiting.len() >= MAX_PENDING {
            return Err(CmdError::Disabled("too many changes are waiting for Teams".into()));
        }
        // Silenced: what waited to be announced of it isn't.
        if matches!(setting, ChatSetting::Notify(NotifyLevel::Never) | ChatSetting::MuteUntil(1..)) {
            self.teams.announcer.forget(chat);
        }
        self.teams_local_job(chat, setting);
        Ok(())
    }

    /// `setting` of `chat` shown at once and handed to the worker.
    fn teams_local_job(&mut self, chat: &str, setting: ChatSetting) {
        let now = self.clock.now;
        let kept = &mut self.teams.local_kept;
        if kept.waiting.len() >= MAX_PENDING {
            kept.waiting.pop_front();
        }
        kept.waiting.push_back((chat.to_string(), setting.clone()));
        self.teams.local_shown(now);
        self.push_job(Job::Teams { job: teams::Job::Local { chat: chat.to_string(), setting } });
    }

    /// The reminder on message `message` of `chat` due at `at` answered in the Reminders window:
    /// taken off the file, when it is still the one kept (its key at 0 keeps it quiet meanwhile,
    /// and if the worker refuses).
    pub(crate) fn teams_reminder_answered(&mut self, chat: &str, message: &str, at: i64) {
        let kept = self.teams.local.get(chat).is_some_and(|c| c.reminders.iter().any(|r| r.message == message && r.at == at));
        if kept {
            self.teams_local_job(chat, ChatSetting::Remind { message: message.to_string(), at: 0 });
        }
    }

    /// [`teams::Event::LocalSettings`]: the worker's word, bounded again (an id usable, at most
    /// [`MAX_LOCAL_CHATS`] chats and [`MAX_LOCAL_REMINDERS`] reminders, each a chat's own with a
    /// time not past its time in the Reminders window, on a message whose id can go in its key);
    /// when `answered`, the oldest change waiting answered (said unasked, none is).
    pub(super) fn teams_local_settings(&mut self, chats: Vec<LocalChat>, answered: bool) {
        let now = self.clock.now;
        let mut said: HashMap<String, LocalChat> = HashMap::new();
        let mut reminders = 0usize;
        for mut c in chats {
            if said.len() >= MAX_LOCAL_CHATS {
                break;
            }
            if !id_usable(&c.chat) {
                continue;
            }
            let chat = c.chat.clone();
            c.reminders
                .retain(|r| r.room == chat && id_usable(&r.message) && reminder_message_ok(&r.message) && r.at > 0 && chat_reminder_kept(r.at, now));
            c.reminders.truncate(MAX_LOCAL_REMINDERS.saturating_sub(reminders));
            reminders = reminders.saturating_add(c.reminders.len());
            c.muted_until = c.muted_until.max(0);
            if !c.is_plain() {
                said.insert(chat, c);
            }
        }
        let kept = &mut self.teams.local_kept;
        kept.said = said;
        if answered {
            kept.waiting.pop_front();
        }
        self.teams.local_shown(now);
    }

    /// [`teams::Event::LocalRefused`]: the oldest change waiting for `chat` (the worker answers in
    /// order) taken off, the chat back to the worker's word; said once, with why (one of
    /// [`TEAMS_LOCAL_REFUSALS`], else [`LOCAL_UNWRITTEN`]).
    pub(super) fn teams_local_refused(&mut self, chat: &str, why: &str) {
        let now = self.clock.now;
        let kept = &mut self.teams.local_kept;
        if let Some(i) = kept.waiting.iter().position(|(c, _)| c == chat) {
            kept.waiting.remove(i);
        }
        self.teams.local_shown(now);
        log::info!("teams: a setting kept on this computer was refused");
        let why = TEAMS_LOCAL_REFUSALS.into_iter().find(|w| *w == why).unwrap_or(LOCAL_UNWRITTEN);
        self.notice(why, true);
    }
}
