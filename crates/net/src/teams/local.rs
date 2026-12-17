// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The settings of Teams conversations that Graph doesn't keep (a favourite, the notifications, a
//! mute, archived, a message's reminder), kept on this computer only: a data file of their own,
//! apart from the copy (`Teams.quatrelle`), one per Teams identity, `TeamsLocal-<8 hex>.quatrelle`
//! (the hex a hash of the identity, never the identity itself). Its keys:
//!
//! * `identity.json`: whose settings they are, written with the first of them;
//! * `chats/<hash>.json`: a conversation's ([`LocalChat`]), under the copy's hash of its id
//!   ([`chat_hash`]); a conversation with nothing set has none.
//!
//! The file is hostile when read back, as the copy is: every record carries the id it's for (one
//! under another's key is passed over), sizes, counts, ids and times are held to their bounds, and
//! a file that doesn't say it's this identity's is set aside (`.damaged`), never fatal. Another
//! identity's file is never read. The log says counts, never a conversation or a reminder.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use quatrelle_model::pim::teams::{
    ChatSetting, Event, LOCAL_NOT_KEPT, LOCAL_NOT_OPEN, LOCAL_TOO_MANY_CHATS, LOCAL_TOO_MANY_REMINDERS, LOCAL_UNWRITTEN, LocalChat, MAX_AHEAD,
    MAX_LOCAL_CHATS, MAX_LOCAL_REMINDERS, SetReminder, TEAMS_LOCAL_PREFIX, chat_reminder_kept, check_ahead, reminder_message_ok,
};
use quatrelle_store::{DATA_FILE_EXTENSION, Result, Store, StoreError};

use super::store::{Identity, MAX_DIR_ENTRIES, chat_hash, damaged_copies, hash32, id_ok};
use super::worker::Worker;
use crate::worker::connect::fenced;

#[cfg(test)]
mod tests;

/// The longest `identity.json` read (two ids): a longer one is damaged.
const MAX_IDENTITY: usize = 64 << 10;
/// The most bytes of a record read back: above the most [`MAX_LOCAL_REMINDERS`] reminders of
/// ids at their longest take.
const MAX_RECORD: usize = 4 << 20;
/// The most bytes read back in all, over every record: past it the rest is passed over.
const MAX_READ: usize = 32 << 20;
const IDENTITY: &str = "identity.json";

/// Why a setting kept on this computer was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalLimit {
    /// [`MAX_LOCAL_CHATS`] conversations have settings already.
    TooManyChats,
    /// [`MAX_LOCAL_REMINDERS`] reminders are kept already.
    TooManyReminders,
    /// Not a setting kept on this computer, or an id that can't be kept.
    NotLocal,
    /// The file couldn't be written: nothing changed.
    Unwritten,
}

impl LocalLimit {
    /// Why, in English, as [`Event::LocalRefused`] says it.
    pub fn why(self) -> &'static str {
        match self {
            LocalLimit::TooManyChats => LOCAL_TOO_MANY_CHATS,
            LocalLimit::TooManyReminders => LOCAL_TOO_MANY_REMINDERS,
            LocalLimit::NotLocal => LOCAL_NOT_KEPT,
            LocalLimit::Unwritten => LOCAL_UNWRITTEN,
        }
    }
}

/// The conversation isn't in the copy (a left one is).
const GONE: &str = "This conversation is gone";

/// The store's pseudo-account of `who`'s settings: [`TEAMS_LOCAL_PREFIX`] and the first 8 hex
/// digits of a hash of the identity, in any case (two ids that differ only by it are one).
pub(crate) fn account_of(who: &Identity) -> String {
    let h = hash32(format!("{}/{}", who.tenant_id.to_ascii_lowercase(), who.object_id.to_ascii_lowercase()).as_bytes());
    format!("{TEAMS_LOCAL_PREFIX}{}", h.get(..8).unwrap_or(&h))
}

fn record_key(chat: &str) -> String {
    format!("chats/{}.json", chat_hash(chat))
}

fn refused(what: &str) -> StoreError {
    StoreError::Io { path: TEAMS_LOCAL_PREFIX.to_string(), source: std::io::Error::new(std::io::ErrorKind::InvalidInput, what.to_string()) }
}

/// What failed, without the path a store error names (it holds the identity's hash).
fn kind(e: &StoreError) -> String {
    match e {
        StoreError::Io { source, .. } | StoreError::NamesUnreadable { source, .. } => format!("{:?}", source.kind()),
        StoreError::Json { .. } | StoreError::Damaged { .. } => "damaged".to_string(),
    }
}

/// One identity's settings kept on this computer: the file, and what it holds in memory.
pub(crate) struct Local {
    store: Store,
    pub(crate) account: String,
    who: Identity,
    /// By the conversation's id: none plain ([`LocalChat::is_plain`]).
    chats: BTreeMap<String, LocalChat>,
    /// `identity.json` is in the file.
    claimed: bool,
}

impl Local {
    /// `who`'s settings in `store`. A file that doesn't say it's theirs (damaged, another
    /// identity's under the same name, or one with records but no identity) is set aside as
    /// `TeamsLocal-<8 hex>.quatrelle.damaged` (deleted in a cache that keeps no data files), and
    /// none is read. An error only when nothing can be told (the file can't be read).
    pub(crate) fn open(store: &Store, who: &Identity) -> Result<Local> {
        Local::open_at(store, who, crate::oauth::now_unix())
    }

    /// [`Local::open`] at `now` (seconds since 1970): a mute over by then is lifted, a time
    /// further than [`MAX_AHEAD`] from it is passed over.
    pub(crate) fn open_at(store: &Store, who: &Identity, now: i64) -> Result<Local> {
        if !id_ok(&who.tenant_id) || !id_ok(&who.object_id) {
            return Err(refused("no identity to keep the settings for"));
        }
        let account = account_of(who);
        let mut local = Local { store: store.clone(), account, who: who.clone(), chats: BTreeMap::new(), claimed: false };
        let kept = match store.account_file_within(&local.account, IDENTITY, MAX_IDENTITY) {
            Err(e) if e.too_large() => Some(Vec::new()),
            kept => kept?,
        };
        let damaged = match &kept {
            Some(bytes) => !serde_json::from_slice::<Identity>(bytes).is_ok_and(|id| id.same(who)),
            None => !store.account_files_at_most(&local.account, "chats", 1)?.is_empty(),
        };
        if damaged {
            set_aside(store, &local.account)?;
            return Ok(local);
        }
        local.claimed = kept.is_some();
        local.read_all(now)?;
        if !local.chats.is_empty() {
            let reminders: usize = local.chats.values().map(|c| c.reminders.len()).sum();
            log::info!("Teams local settings: {} conversations, {reminders} reminders", local.chats.len());
        }
        Ok(local)
    }

    /// Every record, within its bounds: [`MAX_DIR_ENTRIES`] names listed at most (the first in
    /// order: a file's folder of a million names isn't read whole), [`MAX_LOCAL_CHATS`] of them
    /// read, in order, [`MAX_RECORD`] bytes each and [`MAX_READ`] in all, [`MAX_LOCAL_REMINDERS`]
    /// reminders over all.
    fn read_all(&mut self, now: i64) -> Result<()> {
        let mut names: Vec<String> = self.store.account_files_at_most(&self.account, "chats", MAX_DIR_ENTRIES)?;
        names.retain(|n| n.strip_suffix(".json").is_some_and(|h| h.len() == 32 && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))));
        names.sort();
        names.truncate(MAX_LOCAL_CHATS);
        let (mut budget, mut reminders, mut passed) = (MAX_READ, 0usize, 0usize);
        for name in &names {
            if budget == 0 {
                passed = passed.saturating_add(1);
                continue;
            }
            let cap = MAX_RECORD.min(budget);
            let bytes = match self.store.account_file_within(&self.account, &format!("chats/{name}"), cap) {
                Ok(Some(bytes)) => bytes,
                Ok(None) => continue,
                Err(e) => {
                    budget = budget.saturating_sub(if e.too_large() { cap } else { 0 });
                    passed = passed.saturating_add(1);
                    continue;
                }
            };
            budget = budget.saturating_sub(bytes.len());
            let held = serde_json::from_slice::<LocalChat>(&bytes)
                .ok()
                .filter(|c| id_ok(&c.chat) && name.strip_suffix(".json") == Some(chat_hash(&c.chat).as_str()))
                .map(|c| held(c, now, MAX_LOCAL_REMINDERS.saturating_sub(reminders)));
            match held {
                Some(c) if !c.is_plain() => {
                    reminders = reminders.saturating_add(c.reminders.len());
                    self.chats.insert(c.chat.clone(), c);
                }
                Some(_) => {}
                None => passed = passed.saturating_add(1),
            }
        }
        if passed > 0 {
            log::warn!("Teams local settings: {passed} records passed over");
        }
        Ok(())
    }

    /// Every conversation's settings, by id.
    pub(crate) fn all(&self) -> Vec<LocalChat> {
        self.chats.values().cloned().collect()
    }

    /// The reminders kept, over every conversation.
    #[cfg(test)]
    fn reminders(&self) -> usize {
        self.chats.values().map(|c| c.reminders.len()).sum()
    }

    /// The reminders that still matter at `now` ([`chat_reminder_kept`]), over every
    /// conversation: those past it take no place.
    fn reminders_kept(&self, now: i64) -> usize {
        self.chats.values().map(|c| c.reminders.iter().filter(|r| chat_reminder_kept(r.at, now)).count()).sum()
    }

    /// `chat`'s setting `s` kept, when it's one kept here: a favourite, the notifications, a mute
    /// (0 lifts it), archived, a message's reminder (at 0 or before 1970, taken off; on a message
    /// whose id holds no `|`, [`reminder_message_ok`]). Times are the caller's to check. Written
    /// before it's held: a write that fails changes nothing.
    pub(crate) fn set(&mut self, chat: &str, s: &ChatSetting) -> std::result::Result<(), LocalLimit> {
        self.set_at(chat, s, crate::oauth::now_unix())
    }

    /// [`Local::set`] at `now` (seconds since 1970): the chat's reminders past their time in the
    /// Reminders window ([`chat_reminder_kept`]) go with the change, and none of them counts.
    pub(crate) fn set_at(&mut self, chat: &str, s: &ChatSetting, now: i64) -> std::result::Result<(), LocalLimit> {
        if !id_ok(chat) {
            return Err(LocalLimit::NotLocal);
        }
        let before = self.chats.get(chat);
        let mut c = before.cloned().unwrap_or_else(|| LocalChat { chat: chat.to_string(), ..LocalChat::default() });
        c.reminders.retain(|r| chat_reminder_kept(r.at, now));
        match s {
            ChatSetting::Favorite(on) => c.favorite = *on,
            ChatSetting::Archived(on) => c.archived = *on,
            ChatSetting::Notify(level) => c.level = *level,
            ChatSetting::MuteUntil(at) => c.muted_until = (*at).max(0),
            ChatSetting::Remind { message, at } => {
                if !id_ok(message) || !reminder_message_ok(message) {
                    return Err(LocalLimit::NotLocal);
                }
                match c.reminders.iter_mut().find(|r| r.message == *message) {
                    Some(_) if *at <= 0 => c.reminders.retain(|r| r.message != *message),
                    Some(r) => r.at = *at,
                    None if *at <= 0 => {}
                    None if self.reminders_kept(now) >= MAX_LOCAL_REMINDERS => return Err(LocalLimit::TooManyReminders),
                    None => c.reminders.push(SetReminder { room: chat.to_string(), message: message.clone(), at: *at }),
                }
            }
            _ => return Err(LocalLimit::NotLocal),
        }
        if before == Some(&c) || (before.is_none() && c.is_plain()) {
            return Ok(());
        }
        if before.is_none() && self.chats.len() >= MAX_LOCAL_CHATS {
            return Err(LocalLimit::TooManyChats);
        }
        let written = if c.is_plain() { self.store.remove_account_files(&self.account, &record_key(chat)) } else { self.write(chat, &c) };
        if let Err(e) = written {
            log::warn!("Teams local settings: a setting not written: {}", kind(&e));
            return Err(LocalLimit::Unwritten);
        }
        if c.is_plain() {
            self.chats.remove(chat);
        } else {
            self.chats.insert(chat.to_string(), c);
        }
        Ok(())
    }

    /// A record written, with whose they are when the file doesn't say it yet.
    fn write(&mut self, chat: &str, c: &LocalChat) -> Result<()> {
        let json = |path: &str, r: serde_json::Result<Vec<u8>>| r.map_err(|source| StoreError::Json { path: path.into(), source });
        let mut files = vec![(record_key(chat), json("chat", serde_json::to_vec(c))?)];
        if !self.claimed {
            files.push((IDENTITY.to_string(), json(IDENTITY, serde_json::to_vec(&self.who))?));
        }
        self.store.write_account_files(&self.account, &files)?;
        self.claimed = true;
        Ok(())
    }

    /// After a whole list of the conversations, by their hashes ([`chat_hash`]): the settings of
    /// those not among `listed` forgotten. Whether any were.
    pub(crate) fn forget_absent(&mut self, listed: &HashSet<String>) -> bool {
        let gone: Vec<String> = self.chats.keys().filter(|c| !listed.contains(&chat_hash(c))).cloned().collect();
        let mut forgotten = 0usize;
        for chat in gone {
            match self.store.remove_account_files(&self.account, &record_key(&chat)) {
                Ok(()) => {
                    self.chats.remove(&chat);
                    forgotten = forgotten.saturating_add(1);
                }
                Err(e) => log::warn!("Teams local settings: a conversation's not forgotten: {}", kind(&e)),
            }
        }
        if forgotten > 0 {
            log::info!("Teams local settings: {forgotten} conversations no longer listed forgotten");
        }
        forgotten > 0
    }

    /// `who`'s settings deleted from `store`, with every copy of the file set aside as damaged.
    pub(crate) fn delete(store: &Store, who: &Identity) -> Result<()> {
        delete_account(store, &account_of(who))
    }

    /// Every identity's settings deleted from `store`, each as [`Local::delete`] does: at a
    /// sign-out whose copy can't say whose it was (its `identity.json` damaged), none may outlive
    /// it. The first failure is said once all were tried.
    pub(crate) fn delete_all(store: &Store) -> Result<()> {
        let mut failed = None;
        for account in local_accounts(store) {
            if let Err(e) = delete_account(store, &account) {
                failed.get_or_insert(e);
            }
        }
        failed.map_or(Ok(()), Err)
    }
}

/// The settings' pseudo-account `account` deleted, with every copy of its file set aside as damaged.
fn delete_account(store: &Store, account: &str) -> Result<()> {
    let beside = store.data_file(account).map(|f| f.with_extension(format!("{DATA_FILE_EXTENSION}.damaged")));
    store.delete_account(account)?;
    let mut failed = None;
    for d in beside.into_iter().chain(damaged_copies(store, account)) {
        match std::fs::remove_file(&d) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => failed = Some(StoreError::Io { path: d.display().to_string(), source: e }),
            _ => {}
        }
    }
    failed.map_or(Ok(()), Err)
}

/// The pseudo-accounts of settings kept in `store`, whoever's: by the names of the data files and
/// of the cache's folders, or a memory cache's paths; at most [`MAX_DIR_ENTRIES`] names looked at
/// in each folder.
fn local_accounts(store: &Store) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    if store.is_memory() {
        for (path, _) in store.snapshot(|p| p.starts_with(TEAMS_LOCAL_PREFIX)) {
            out.extend(path.split('/').next().and_then(local_account));
        }
    }
    for dir in [store.data_files_dir(), store.data_dir()].into_iter().flatten() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        let names = entries.take(MAX_DIR_ENTRIES).filter_map(|e| e.ok()?.file_name().into_string().ok());
        out.extend(names.filter_map(|n| local_account(&n)));
    }
    out
}

/// The pseudo-account a name begins with ([`account_of`]): [`TEAMS_LOCAL_PREFIX`] and 8 hex
/// digits, then anything (a data file's extension, a number given when the name was taken, a
/// damaged copy's `.damaged`).
fn local_account(name: &str) -> Option<String> {
    let hex = name.strip_prefix(TEAMS_LOCAL_PREFIX)?.get(..8)?;
    hex.bytes().all(|b| b.is_ascii_hexdigit()).then(|| format!("{TEAMS_LOCAL_PREFIX}{}", hex.to_ascii_lowercase()))
}

/// A record read back held to its bounds at `now`: a mute over or too far lifted; the reminders
/// of other conversations, of ids that can't be kept or can't go in a reminder's key, of no time,
/// too far or past their time in the Reminders window, and of a message already reminded of,
/// passed over; `room` reminders at most.
fn held(mut c: LocalChat, now: i64, room: usize) -> LocalChat {
    let far = now.saturating_add(MAX_AHEAD);
    if c.muted_until <= now || c.muted_until > far {
        c.muted_until = 0;
    }
    let mut seen = HashSet::new();
    let chat = c.chat.clone();
    c.reminders.retain(|r| {
        r.room == chat
            && id_ok(&r.message)
            && reminder_message_ok(&r.message)
            && r.at > 0
            && r.at <= far
            && chat_reminder_kept(r.at, now)
            && seen.insert(r.message.clone())
    });
    c.reminders.truncate(room);
    c
}

/// The file at `account` set aside as damaged (deleted in a cache that keeps no data files).
fn set_aside(store: &Store, account: &str) -> Result<()> {
    match store.set_aside_data_file(account, &format!("{account}.{DATA_FILE_EXTENSION}.damaged"))? {
        Some(_) => log::warn!("Teams local settings: the file didn't say it was this account's; set aside"),
        None => {
            store.delete_account(account)?;
            log::warn!("Teams local settings: the file didn't say it was this account's; deleted");
        }
    }
    Ok(())
}

/// The worker's file of settings, and the one that couldn't be opened (not tried again until the
/// identity changes or Teams starts again).
#[derive(Default)]
pub(crate) struct Held {
    pub(crate) file: Option<Local>,
    failed: Option<String>,
}

/// The file follows the copy: closed with it, opened for the identity signed in once the copy is
/// (a panic reading it sets the file aside, and a new one is begun), and said, answering no
/// change; one that can't be opened is said empty, and not tried again until the identity changes
/// or Teams starts again.
pub(crate) fn follow(w: &mut Worker) {
    if w.copy.is_none() {
        w.local = Held::default();
        return;
    }
    let who = Identity { tenant_id: w.settings.tenant_id.clone(), object_id: w.settings.object_id.clone() };
    let account = account_of(&who);
    if w.local.file.as_ref().is_some_and(|f| f.account == account) || w.local.failed.as_deref() == Some(account.as_str()) {
        return;
    }
    let store = w.store.clone();
    let opened = match fenced(|| Local::open(&store, &who)) {
        Some(opened) => opened,
        None => {
            log::error!("Teams local settings: internal error reading them; the file set aside");
            fenced(|| set_aside(&store, &account).and_then(|()| Local::open(&store, &who))).unwrap_or_else(|| Err(refused("internal error")))
        }
    };
    match opened {
        Ok(local) => {
            w.local = Held { file: Some(local), failed: None };
            say(w, false);
        }
        Err(e) => {
            // None said: the screen never keeps another identity's.
            log::warn!("Teams local settings: not opened: {}", kind(&e));
            w.local = Held { file: None, failed: Some(account) };
            w.say(Event::LocalSettings { chats: Vec::new(), answered: false });
        }
    }
}

/// Every conversation's settings said: `answered`, as a change's answer (the engine takes the
/// change off its wait), else unasked.
fn say(w: &Worker, answered: bool) {
    if let Some(f) = &w.local.file {
        w.say(Event::LocalSettings { chats: f.all(), answered });
    }
}

/// [`Job::Local`](quatrelle_model::pim::teams::Job::Local): `chat`'s setting kept at once, with no
/// network, then every conversation's said as its answer (one answer each: the settings said as
/// the file opens first answer nothing); refused, with why, when it isn't one kept here, the
/// conversation isn't in the copy (a left one is), a time is past or more than a year away, a
/// bound is reached or the file can't be written.
pub(crate) fn change(w: &mut Worker, chat: String, setting: ChatSetting) {
    follow(w);
    let refuse = |w: &Worker, chat: String, why: &str| {
        log::info!("Teams local settings: a setting refused ({})", setting_kind(&setting));
        w.say(Event::LocalRefused { chat, why: why.to_string() });
    };
    let at = match &setting {
        ChatSetting::MuteUntil(at) | ChatSetting::Remind { at, .. } => *at,
        _ => 0,
    };
    if at != 0
        && let Err(why) = check_ahead(at, crate::oauth::now_unix())
    {
        return refuse(w, chat, why);
    }
    if w.local.file.is_none() {
        return refuse(w, chat, LOCAL_NOT_OPEN);
    }
    if !id_ok(&chat) || w.copy.as_ref().is_none_or(|c| c.chat(&chat).is_none()) {
        let why = if id_ok(&chat) { GONE } else { LOCAL_NOT_KEPT };
        return refuse(w, chat, why);
    }
    let done = match w.local.file.as_mut() {
        Some(f) => f.set(&chat, &setting),
        None => Err(LocalLimit::Unwritten),
    };
    match done {
        Ok(()) => say(w, true),
        Err(limit) => refuse(w, chat, limit.why()),
    }
}

/// What a setting is, for the log: never its message or time.
fn setting_kind(s: &ChatSetting) -> &'static str {
    match s {
        ChatSetting::Favorite(_) => "favourite",
        ChatSetting::Archived(_) => "archive",
        ChatSetting::Notify(_) => "notification",
        ChatSetting::MuteUntil(_) => "mute",
        ChatSetting::Remind { .. } => "reminder",
        _ => "other",
    }
}

/// After the whole list ([`super::sync`]), by the chats' hashes: the settings of the conversations
/// in neither it nor the copy (one left stays in the copy, its settings with it) forgotten, and
/// said (answering no change) when any were. The copy's chats that can't be listed forget
/// nothing: none would be taken for none left.
pub(crate) fn forget(w: &mut Worker, listed: &HashSet<String>) {
    follow(w);
    let Some(copy) = &w.copy else { return };
    let mut keep = match copy.hashes() {
        Ok(keep) => keep,
        Err(e) => {
            log::warn!("Teams local settings: the copy's chats not listed ({}): none forgotten", kind(&e));
            return;
        }
    };
    keep.extend(listed.iter().cloned());
    if w.local.file.as_mut().is_some_and(|f| f.forget_absent(&keep)) {
        say(w, false);
    }
}

/// A hostile file of settings (the `teams_local` fuzz target): a memory store filled from `data`,
/// opened for `t-1`/`u-1` at a fixed time, its settings within their bounds; a conversation's
/// settings changed, read back the same by a second opening; forgotten, and not read back; then
/// the file deleted. `data` is a conversation's id, then pairs of a key under the file and its
/// bytes, split at NUL bytes; a `=` in a key is the conversation's hash (`chats/=.json`). `Err`
/// names a bound that what was read back breaks.
#[doc(hidden)]
pub fn fuzz_teams_local(data: &[u8]) -> std::result::Result<(), String> {
    const NOW: i64 = 1_800_000_000;
    let who = Identity { tenant_id: "t-1".into(), object_id: "u-1".into() };
    let account = account_of(&who);
    let mut parts = data.split(|b| *b == 0);
    let chat = String::from_utf8_lossy(parts.next().unwrap_or_default()).into_owned();
    let hash = chat_hash(&chat);
    let rest: Vec<&[u8]> = parts.collect();
    let files = rest
        .chunks(2)
        .filter_map(|kv| Some((format!("{account}/{}", String::from_utf8_lossy(kv.first()?).replace('=', &hash)), kv.get(1)?.to_vec())))
        .collect();
    let store = Store::memory_from(files);
    let Ok(mut local) = Local::open_at(&store, &who, NOW) else { return Ok(()) };
    within(&local.all(), NOW, "read back")?;
    let settings = [
        ChatSetting::Favorite(true),
        ChatSetting::Archived(true),
        ChatSetting::Notify(quatrelle_model::pim::teams::NotifyLevel::Mentions),
        ChatSetting::MuteUntil(NOW + 3_600),
        ChatSetting::Remind { message: "m-1".into(), at: NOW + 60 },
        ChatSetting::Remind { message: "m-2".into(), at: NOW + 120 },
        ChatSetting::Remind { message: "m-1".into(), at: 0 },
        ChatSetting::Favorite(false),
        ChatSetting::Name("not kept here".into()),
    ];
    for s in &settings {
        let _ = local.set_at(&chat, s, NOW);
    }
    within(&local.all(), NOW, "changed")?;
    let again = Local::open_at(&store, &who, NOW).map_err(|e| format!("a second opening: {e}"))?;
    within(&again.all(), NOW, "read back again")?;
    if again.chats.get(&chat) != local.chats.get(&chat) {
        return Err("a second opening reads the conversation's settings otherwise".into());
    }
    let mut keep = HashSet::new();
    keep.insert(hash);
    local.forget_absent(&keep);
    if local.chats.keys().any(|c| *c != chat) {
        return Err("a conversation not listed kept its settings".into());
    }
    local.forget_absent(&HashSet::new());
    let again = Local::open_at(&store, &who, NOW).map_err(|e| format!("a third opening: {e}"))?;
    if !local.chats.is_empty() || again.chats.contains_key(&chat) {
        return Err("settings forgotten are read back".into());
    }
    Local::delete(&store, &who).map_err(|e| format!("deleted: {e}"))?;
    let gone = Local::open_at(&store, &who, NOW).map_err(|e| format!("opened once deleted: {e}"))?;
    if !gone.chats.is_empty() {
        return Err("settings deleted are read back".into());
    }
    Ok(())
}

/// Whether settings read back keep to their bounds at `now`.
fn within(chats: &[LocalChat], now: i64, what: &str) -> std::result::Result<(), String> {
    let far = now.saturating_add(MAX_AHEAD);
    let reminders: usize = chats.iter().map(|c| c.reminders.len()).sum();
    if chats.len() > MAX_LOCAL_CHATS || reminders > MAX_LOCAL_REMINDERS {
        return Err(format!("{what}: {} conversations, {reminders} reminders", chats.len()));
    }
    for c in chats {
        let mut seen = HashSet::new();
        let ok = id_ok(&c.chat)
            && !c.is_plain()
            && (c.muted_until == 0 || (c.muted_until > now && c.muted_until <= far))
            && c.reminders.iter().all(|r| {
                r.room == c.chat
                    && id_ok(&r.message)
                    && reminder_message_ok(&r.message)
                    && r.at > 0
                    && r.at <= far
                    && chat_reminder_kept(r.at, now)
                    && seen.insert(&r.message)
            });
        if !ok {
            return Err(format!("{what}: a conversation's settings past their bounds"));
        }
    }
    Ok(())
}
