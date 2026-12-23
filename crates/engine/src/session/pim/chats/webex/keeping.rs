// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A space's settings (a favourite, its notifications, a mute): Webex doesn't know of them, they are kept
//! on this computer, by the worker, in its copy.
//!
//! A change is checked, shown at once and handed to the worker, whose word stands: it says every space's
//! settings once its copy is open and after each change ([`webex::Event::Kept`]). What is shown is that
//! word with the changes still on their way over it. The rows carry it (favourites first, muted while
//! "Nothing" or a mute holds), and so do the announcements.
//!
//! What is hostile here: what the worker read back of a file on disk, bounded again (usable ids, at most
//! [`webex::MAX_SPACES`] spaces), and an answer that never comes: a change waits for as many answers as
//! were due when it was made, no more.

use quatrelle_model::pim::teams::{ChatSetting, LOCAL_NOT_KEPT, LocalChat, NotifyLevel};
use quatrelle_model::pim::webex::{MAX_SPACES, webex_id_ok};

use super::*;

/// What `keeping.rs` keeps.
#[derive(Default)]
pub(super) struct Keeping {
    /// The settings shown, of the spaces that have some, by space.
    pub(super) local: HashMap<String, LocalChat>,
    /// The worker's last word of them; none: it said nothing yet, and the rows are as it says them.
    said: Option<HashMap<String, LocalChat>>,
    /// The changes handed to it and not in its word yet, the last of each kind for each space.
    waiting: Vec<Waiting>,
    /// When the next mute ends: the rows say so then.
    next_unmute: Option<i64>,
}

struct Waiting {
    chat: String,
    setting: ChatSetting,
    /// How many times the worker may still speak without it.
    answers: usize,
}

/// `setting` over the settings `c` of a space; the others aren't Webex's.
fn put(c: &mut LocalChat, setting: &ChatSetting) {
    match setting {
        ChatSetting::Favorite(on) => c.favorite = *on,
        ChatSetting::Notify(level) => c.level = *level,
        ChatSetting::MuteUntil(at) => c.muted_until = (*at).max(0),
        _ => {}
    }
}

impl Keeping {
    /// What is shown made again: the worker's word, the changes on their way over it.
    fn remake(&mut self) {
        let mut local = self.said.clone().unwrap_or_default();
        for w in &self.waiting {
            put(local.entry(w.chat.clone()).or_insert_with(|| LocalChat { chat: w.chat.clone(), ..LocalChat::default() }), &w.setting);
        }
        self.local = local;
    }

    /// Space `chat` is gone, and what was kept of it.
    pub(super) fn forget(&mut self, chat: &str) {
        self.local.remove(chat);
        self.waiting.retain(|w| w.chat != chat);
        if let Some(said) = &mut self.said {
            said.remove(chat);
        }
    }

    /// The level of `chat`, and whether it is muted at `now`.
    pub(super) fn notify(&self, chat: &str, now: i64) -> (NotifyLevel, bool) {
        self.local.get(chat).map_or((NotifyLevel::Default, false), |c| (c.level, c.muted_until > now))
    }
}

impl WebexChats {
    /// The settings of `chat` kept on this computer; none: as it is at first.
    pub fn local(&self, chat: &str) -> Option<&LocalChat> {
        self.keeping.local.get(chat)
    }

    /// Every row as the settings kept say it at `now`, and the list in its order.
    pub(super) fn arrange(&mut self, now: i64) {
        let k = &mut self.keeping;
        for r in &mut self.rows {
            match k.local.get(&r.id) {
                Some(c) => (r.favorite, r.muted) = (c.favorite, c.level == NotifyLevel::Never || c.muted_until > now),
                None if k.said.is_some() => (r.favorite, r.muted) = (false, false),
                None => {}
            }
        }
        k.next_unmute = k.local.values().map(|c| c.muted_until).filter(|&at| at > now).min();
        self.rows.sort_by(|a, b| place_in_list(a).cmp(&place_in_list(b)));
    }

    /// A mute over by `now`: its row says so.
    pub(super) fn unmute_due(&mut self, now: i64) {
        if self.keeping.next_unmute.is_some_and(|at| now >= at) {
            self.arrange(now);
        }
    }
}

/// A row's place in the list: favourites first, then the most recently active, then by id.
fn place_in_list(r: &ChatRow) -> (bool, std::cmp::Reverse<i64>, &str) {
    (!r.favorite, std::cmp::Reverse(r.at.unwrap_or(i64::MIN)), r.id.as_str())
}

impl Session {
    /// A setting of `chat` (a listed space) kept on this computer: a favourite, its notifications, a mute
    /// until a time (0 lifts it). Shown at once.
    pub(crate) fn webex_keep(&mut self, chat: &str, setting: ChatSetting) -> Result<(), CmdError> {
        self.webex_listed_one(chat)?;
        if !matches!(setting, ChatSetting::Favorite(_) | ChatSetting::Notify(_) | ChatSetting::MuteUntil(_)) {
            return Err(CmdError::Disabled(LOCAL_NOT_KEPT.into()));
        }
        let now = self.clock.now;
        let c = &mut self.webex_chats;
        // Silenced: what waited to be announced of it isn't.
        if matches!(setting, ChatSetting::Notify(NotifyLevel::Never) | ChatSetting::MuteUntil(1..)) {
            c.announcer.forget(chat);
        }
        let k = &mut c.keeping;
        let answers = k.waiting.iter().map(|w| w.answers).max().unwrap_or(0).saturating_add(1);
        k.waiting.retain(|w| w.chat != chat || w.setting.key() != setting.key());
        k.waiting.push(Waiting { chat: chat.to_string(), setting: setting.clone(), answers });
        k.remake();
        c.arrange(now);
        self.push_job(Job::WebexChat { job: webex::Job::Keep { chat: chat.to_string(), setting } });
        Ok(())
    }

    /// The worker's word on the settings kept.
    pub(super) fn webex_kept(&mut self, chats: Vec<LocalChat>) {
        let now = self.clock.now;
        let mut said = HashMap::new();
        for c in chats.into_iter().filter(|c| webex_id_ok(&c.chat)) {
            // None is archived, nor has reminders: only what is Webex's here is taken.
            let c = LocalChat { archived: false, reminders: Vec::new(), muted_until: c.muted_until.max(0), ..c };
            if said.len() < MAX_SPACES && !c.is_plain() {
                said.insert(c.chat.clone(), c);
            }
        }
        let k = &mut self.webex_chats.keeping;
        k.waiting.retain_mut(|w| {
            let before = said.get(&w.chat).cloned().unwrap_or_default();
            let mut after = before.clone();
            put(&mut after, &w.setting);
            w.answers = w.answers.saturating_sub(1);
            after != before && w.answers > 0
        });
        k.said = Some(said);
        k.remake();
        self.webex_chats.arrange(now);
    }
}
