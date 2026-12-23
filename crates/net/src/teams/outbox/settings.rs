// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A chat's settings that Teams keeps for the user (read, unread, read up to a time, its name,
//! hidden, a message pinned), on their way to Graph; leaving a chat; and its pinned messages read.
//!
//! * Read up to a message (a notification's "Mark as read") goes no further than it, and never
//!   back: its time is that of the message among those the copy has unread. One that isn't there
//!   was read since, and nothing is asked; nor while the whole chat waits to be marked read. Graph
//!   has no such mark, only that of what is unread from a time on, and the copy may not know yet
//!   what was read on another device: how far the chat is read is asked just before ([`read_to`]),
//!   and what is read further than the message is left so.
//! * A setting is the last value wanted per chat and setting ([`ChatSetting::key`]): one value,
//!   not a history (renamed twice, only the second name goes). What waits is kept in the copy
//!   (`pending-settings.json`), shown as wanted in every row the worker tells ([`overlay`]), and
//!   sent when its turn comes, one request a step on the chat's send route ([`Route::Send`]):
//!   at once when Teams can be asked, else once it can again (working offline, or the network
//!   away). An answer that says nothing of it (the network, Graph busy or failing, the sign-in
//!   renewed) leaves it waiting; any other ends its wait and is said once: done (written in the
//!   copy), refused (the row back to what the copy has, Graph's), gone (404). A value Teams
//!   can't take (a name past [`TOPIC_MAX`](crate::teams::graph::TOPIC_MAX) characters or with a
//!   `:`, a setting Teams doesn't keep, a chat the copy doesn't have, a name for a chat that
//!   isn't a group) is refused before any request, nothing kept.
//! * Leaving is never kept to go later: the confirmation was for now. Working offline or signed
//!   out, nothing is asked and it is said so ([`Outcome::Offline`]); the network away when its
//!   turn comes, the same. The user's membership is read when leaving and never kept, then
//!   removed. That wants a permission of its own ([`TEAMS_LEAVE_SCOPE`]): when the sign-in says
//!   it wasn't granted, or Graph refuses the removal while it doesn't say it was, the status says
//!   it is missing, the leave is refused (403) and none is asked again until the copy is opened
//!   again (a new sign-in). A chat left stays listed, read-only.
//! * The pinned messages of a chat are read when asked (its opening), at most
//!   [`MAX_PINNED`](quatrelle_model::pim::teams::MAX_PINNED), and after a pin or an unpin made.
//!
//! What is hostile here: the record read back from the copy (one under another chat's or
//! setting's key, of a value that isn't sound, or that can't be read, is passed over; at most
//! [`MAX_PENDING`] are read), and Graph's answers. The log says kinds, counts, keyed hashes and
//! HTTP statuses: never a name, an id or a text.

use std::collections::{BTreeMap, VecDeque};

use quatrelle_model::pim::teams::{ChatKind, ChatRow, ChatSetting, MAX_PENDING, Outcome, Removal, Status, TEAMS_ACCOUNT};
use quatrelle_store::StoreError;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::*;
use crate::oauth::TEAMS_LEAVE_SCOPE;
use crate::teams::graph::{own_segment, topic_ok};
use crate::teams::store::ChatRecord;

/// The record of the copy that keeps the settings waiting.
const KEY: &str = "pending-settings.json";
/// The most chats waiting to be left, or for their pins to be read: past it, the oldest is let go.
const ASKS_MAX: usize = 100;
/// The latest time a date can hold, in milliseconds.
const MAX_MS: i64 = 253_402_300_799_999;

/// What the worker holds of the settings, leaves and pins, in memory: the settings waiting are
/// the copy's too.
#[derive(Default)]
pub(crate) struct Settings {
    /// The last value wanted of each chat's settings, by chat and key.
    waiting: BTreeMap<(String, String), ChatSetting>,
    /// The chats to leave, now: never kept.
    leaving: VecDeque<String>,
    /// The chats whose pinned messages are to be read.
    pins: VecDeque<String>,
    /// Leaving was found to want its permission: not asked again until the copy opens again.
    no_leave: bool,
}

/// A setting waiting, as the copy keeps it: under `<chat>/<key>`, with the chat it is for.
#[derive(Serialize, Deserialize)]
struct Record {
    chat: String,
    setting: ChatSetting,
}

/// Whether a setting can wait to go to Teams: one Graph keeps, of a value it takes. A message is
/// named by an id one segment can carry; a time is one a date can hold.
fn sound(s: &ChatSetting) -> bool {
    let message = |id: &str| id_ok(id) && own_segment(id);
    match s {
        ChatSetting::Read | ChatSetting::Unread | ChatSetting::Hidden(_) => true,
        ChatSetting::ReadUpTo { message: m, at } => message(m) && (0..=MAX_MS).contains(at),
        ChatSetting::Pin { message: m, .. } | ChatSetting::ReadTo { message: m } => message(m),
        ChatSetting::Name(n) => topic_ok(n),
        ChatSetting::Favorite(_)
        | ChatSetting::Notify(_)
        | ChatSetting::Calls(_)
        | ChatSetting::MuteUntil(_)
        | ChatSetting::Archived(_)
        | ChatSetting::Description(_)
        | ChatSetting::Remind { .. } => false,
    }
}

impl Settings {
    /// What the copy keeps, at most [`MAX_PENDING`]; what can't be is passed over.
    fn load(copy: &Copy) -> BTreeMap<(String, String), ChatSetting> {
        let mut waiting = BTreeMap::new();
        let Some(bytes) = copy.read(KEY) else { return waiting };
        let Ok(all) = serde_json::from_slice::<BTreeMap<String, Value>>(&bytes) else {
            log::warn!("teams: the settings waiting couldn't be read, none kept");
            return waiting;
        };
        let mut passed = 0usize;
        for (at, v) in all {
            let kept = serde_json::from_value::<Record>(v)
                .ok()
                .filter(|r| id_ok(&r.chat) && own_segment(&r.chat) && sound(&r.setting) && at == format!("{}/{}", r.chat, r.setting.key()));
            match kept {
                Some(r) if waiting.len() < MAX_PENDING => {
                    let key = r.setting.key();
                    waiting.insert((r.chat, key), r.setting);
                }
                _ => passed = passed.saturating_add(1),
            }
        }
        if passed > 0 {
            log::warn!("teams: {passed} settings waiting were passed over");
        }
        waiting
    }

    /// Kept in the copy, all of them (none: the record goes).
    fn save(&self, copy: &Copy) -> quatrelle_store::Result<()> {
        if self.waiting.is_empty() {
            return copy.store.remove_account_files(TEAMS_ACCOUNT, KEY);
        }
        let all: BTreeMap<String, Record> =
            self.waiting.iter().map(|((c, k), s)| (format!("{c}/{k}"), Record { chat: c.clone(), setting: s.clone() })).collect();
        let bytes = serde_json::to_vec(&all).map_err(|source| StoreError::Json { path: KEY.into(), source })?;
        copy.store.write_account_files(TEAMS_ACCOUNT, &[(KEY.to_string(), bytes)])
    }

    /// What waits for `chat`.
    fn of<'a>(&'a self, chat: &'a str) -> impl Iterator<Item = &'a ChatSetting> + 'a {
        self.waiting.range((chat.to_string(), String::new())..).take_while(move |((c, _), _)| c == chat).map(|(_, s)| s)
    }
}

/// A chat noted for a later step, once; past [`ASKS_MAX`], the oldest is let go.
fn note(list: &mut VecDeque<String>, chat: &str) {
    if list.iter().any(|c| c == chat) {
        return;
    }
    if list.len() >= ASKS_MAX {
        list.pop_front();
    }
    list.push_back(chat.to_string());
}

/// [`Job::Setting`](quatrelle_model::pim::teams::Job::Setting): kept as the last value wanted of
/// its setting, its row said as wanted at once, and sent when its turn comes. One Teams can't take
/// is answered refused at once, nothing kept.
pub(crate) fn setting(w: &mut Worker, chat: String, s: ChatSetting) {
    let record = w.copy.as_ref().and_then(|c| c.chat(&chat).filter(|_| id_ok(&chat) && own_segment(&chat)));
    let fits = match (&record, &s) {
        (None, _) => false,
        (Some(r), ChatSetting::Name(_)) => r.chat.kind == ChatKind::Group && sound(&s),
        (Some(_), _) => sound(&s),
    };
    let full = w.outbox.settings.waiting.len() >= MAX_PENDING && !w.outbox.settings.waiting.contains_key(&(chat.clone(), s.key()));
    if !fits || full {
        log::info!("teams: a setting of conversation {} was refused here", w.hashed(&chat));
        return w.say(Event::SettingDone { chat, setting: s, outcome: Outcome::Refused { code: 0 } });
    }
    // The whole chat waits to be marked read: that says more.
    let more = matches!(s, ChatSetting::ReadTo { .. })
        && w.outbox.settings.waiting.get(&(chat.clone(), s.key())).is_some_and(|had| *had == ChatSetting::Read);
    if more {
        return w.say(Event::SettingDone { chat, setting: s, outcome: Outcome::Done });
    }
    w.outbox.settings.waiting.insert((chat.clone(), s.key()), s);
    save(w);
    log::info!("teams: a setting of conversation {} waits; {} waiting", w.hashed(&chat), w.outbox.settings.waiting.len());
    dirty(w, &chat);
    flush(w);
}

/// [`Job::Remove`](quatrelle_model::pim::teams::Job::Remove): leaving a chat, at the next step,
/// or said not done at once (working offline or signed out: `Offline`; a chat the copy doesn't
/// have, or not a group: refused; its permission missing: refused 403). Teams can't delete a chat
/// or clear its history: refused.
pub(crate) fn remove(w: &mut Worker, chat: String, what: Removal) {
    let group = w.copy.as_ref().and_then(|c| c.chat(&chat)).is_some_and(|r| r.chat.kind == ChatKind::Group && !r.chat.left);
    let outcome = match () {
        _ if what != Removal::Leave || !id_ok(&chat) || !own_segment(&chat) => Some(Outcome::Refused { code: 0 }),
        _ if w.offline() || !w.polling() || w.copy.is_none() => Some(Outcome::Offline),
        _ if !group => Some(Outcome::Refused { code: 0 }),
        _ if w.outbox.settings.no_leave || leave_refused(w) => return no_leave(w, chat),
        _ => None,
    };
    match outcome {
        Some(outcome) => {
            log::info!("teams: conversation {} wasn't left: {outcome:?}", w.hashed(&chat));
            w.say(Event::RemovalDone { chat, what, outcome });
        }
        None => note(&mut w.outbox.settings.leaving, &chat),
    }
}

/// [`Job::Pinned`](quatrelle_model::pim::teams::Job::Pinned): a chat's pinned messages read at the
/// next step Teams can be asked.
pub(crate) fn pinned(w: &mut Worker, chat: String) {
    if !id_ok(&chat) || !own_segment(&chat) || w.copy.as_ref().and_then(|c| c.chat(&chat)).is_none() {
        return log::info!("teams: the pins of a conversation the copy doesn't have weren't read");
    }
    note(&mut w.outbox.settings.pins, &chat);
}

/// "Work offline" switched on: the chats still to be left are not (the confirmation was for now),
/// and it is said so.
pub(super) fn offline_changed(w: &mut Worker) {
    if !w.offline() {
        return;
    }
    for chat in std::mem::take(&mut w.outbox.settings.leaving) {
        log::info!("teams: conversation {} wasn't left: working offline", w.hashed(&chat));
        w.say(Event::RemovalDone { chat, what: Removal::Leave, outcome: Outcome::Offline });
    }
}

/// Whether the sign-in says what it granted without the permission to leave.
fn leave_refused(w: &Worker) -> bool {
    w.tokens.as_ref().is_some_and(|t| !t.granted.trim().is_empty() && !granted(&t.granted, TEAMS_LEAVE_SCOPE))
}

/// Whether `granted` holds `scope`, by its address or its short name, in any case.
fn granted(granted: &str, scope: &str) -> bool {
    let short = scope.rsplit('/').next().unwrap_or(scope);
    granted.split_whitespace().any(|g| g.eq_ignore_ascii_case(scope) || g.eq_ignore_ascii_case(short))
}

/// Leaving wants a permission the sign-in doesn't have: said, the leave refused (403), and none
/// asked again until the copy opens again.
fn no_leave(w: &mut Worker, chat: String) {
    w.outbox.settings.no_leave = true;
    log::warn!("teams: leaving a conversation wants a permission the sign-in doesn't have");
    w.status(Status::PermissionMissing { scope: TEAMS_LEAVE_SCOPE.to_string() });
    w.say(Event::RemovalDone { chat, what: Removal::Leave, outcome: Outcome::Refused { code: 403 } });
}

/// The copy opened: the settings waiting read back from it, and said; what waited in memory let
/// go (the outbox is begun again).
pub(crate) fn opened(w: &mut Worker) {
    let Some(copy) = &w.copy else { return };
    let waiting = Settings::load(copy);
    if !waiting.is_empty() {
        log::info!("teams: {} settings wait to be sent", waiting.len());
    }
    let chats: Vec<String> = waiting.keys().map(|(c, _)| c.clone()).collect();
    w.outbox.settings = Settings { waiting, ..Settings::default() };
    for chat in chats {
        dirty(w, &chat);
    }
}

/// Signing out: the settings waiting forgotten, in the copy too.
pub(crate) fn signed_out(w: &mut Worker) {
    w.outbox.settings = Settings::default();
    let removed = match &w.copy {
        Some(copy) => copy.store.remove_account_files(TEAMS_ACCOUNT, KEY),
        None => w.store.remove_account_files(TEAMS_ACCOUNT, KEY),
    };
    if let Err(e) = removed {
        log::error!("teams: the settings waiting couldn't be forgotten: {}", kind(&NetError::Store(e)));
    }
}

/// A row as wanted: what waits for its chat, over what the copy has.
pub(crate) fn overlay(w: &Worker, row: &mut ChatRow) {
    for s in w.outbox.settings.of(&row.id) {
        match s {
            ChatSetting::Read => row.unread = 0,
            ChatSetting::ReadTo { message } => {
                let left = w.copy.as_ref().and_then(|c| c.chat(&row.id)).and_then(|r| Some(after(&r, unread_at(&r, message)?)));
                row.unread = left.map_or(row.unread, |n| row.unread.min(n));
            }
            ChatSetting::Unread | ChatSetting::ReadUpTo { .. } => row.unread = row.unread.max(1),
            ChatSetting::Hidden(on) => row.hidden = *on,
            ChatSetting::Name(n) => row.name.clone_from(n),
            _ => {}
        }
    }
}

/// When the message `message` was made, among those the copy has unread in the chat.
fn unread_at(r: &ChatRecord, message: &str) -> Option<i64> {
    r.unread.iter().find(|(id, _)| id == message).map(|(_, at)| *at)
}

/// How many of the chat's unread messages were made after `at`.
fn after(r: &ChatRecord, at: i64) -> u32 {
    u32::try_from(r.unread.iter().filter(|(_, t)| *t > at).count()).unwrap_or(u32::MAX)
}

/// When the next setting, leave or pins' read may go, by the limiter.
pub(crate) fn due(w: &Worker, now: Instant) -> Option<Instant> {
    let s = &w.outbox.settings;
    let at = |route: Route| now.checked_add(w.limiter.wait(route, now));
    let sends = s.waiting.keys().map(|(c, _)| c).chain(s.leaving.iter()).filter_map(|c| at(Route::Send(w.key_of(c))));
    let reads = s.pins.iter().filter_map(|c| at(Route::Messages(w.key_of(c))));
    sends.chain(reads).min()
}

/// One step, a request or two at most: a chat to leave, else the first setting whose chat may be
/// asked, else a chat's pins to read. Whether a request went.
pub(crate) fn step(w: &mut Worker, now: Instant) -> bool {
    let leave = (0..w.outbox.settings.leaving.len())
        .find(|i| w.outbox.settings.leaving.get(*i).is_some_and(|c| w.limiter.wait(Route::Send(w.key_of(c)), now).is_zero()));
    if let Some(chat) = leave.and_then(|i| w.outbox.settings.leaving.remove(i)) {
        leave_now(w, chat, now);
        return true;
    }
    let ready = |w: &Worker, chat: &str| w.limiter.wait(Route::Send(w.key_of(chat)), now).is_zero();
    let first = w.outbox.settings.waiting.iter().find(|((c, _), _)| ready(w, c)).map(|((c, _), s)| (c.clone(), s.clone()));
    if let Some((chat, s)) = first {
        send(w, chat, s, now);
        return true;
    }
    let read = (0..w.outbox.settings.pins.len())
        .find(|i| w.outbox.settings.pins.get(*i).is_some_and(|c| w.limiter.wait(Route::Messages(w.key_of(c)), now).is_zero()));
    if let Some(chat) = read.and_then(|i| w.outbox.settings.pins.remove(i)) {
        read_pins(w, chat, now);
        return true;
    }
    // What the limiter holds back wakes the loop by `due`.
    false
}

/// An answer that says nothing of the request: the network, Graph busy or failing, the sign-in.
fn passing(e: &NetError) -> bool {
    !matches!(e, NetError::Refused(_)) && http_code(e).is_none()
}

/// What Graph's answer was: a 404 the chat gone, another status a refusal with it, a refusal
/// before any request one with none.
fn outcome_of(e: &NetError) -> Outcome {
    match http_code(e) {
        Some(404) => Outcome::Gone,
        Some(code) => Outcome::Refused { code },
        None => Outcome::Refused { code: 0 },
    }
}

/// A failure that leaves things waiting: Teams not asked for a while.
fn wait_after(w: &mut Worker, e: &NetError, now: Instant) {
    if busy(e) {
        w.busy_wait(now);
    } else {
        w.pause(e, now);
    }
}

/// A setting's request; its answer ends its wait unless it says nothing of it.
fn send(w: &mut Worker, chat: String, s: ChatSetting, now: Instant) {
    let (me, tenant) = (w.settings.object_id.clone(), w.settings.tenant_id.clone());
    let route = Route::Send(w.key_of(&chat));
    let record = w.copy.as_ref().and_then(|c| c.chat(&chat));
    let made = match &s {
        ChatSetting::ReadTo { message } => match record.and_then(|r| unread_at(&r, message)) {
            Some(at) => read_to(w, &chat, at, now),
            None => Ok(()),
        },
        ChatSetting::Read => w.request(route, now, |c| c.mark_read(&chat, &me, &tenant)),
        ChatSetting::Unread => w.request(route, now, |c| c.mark_unread(&chat, &me, &tenant, None)),
        ChatSetting::ReadUpTo { at, .. } => w.request(route, now, |c| c.mark_unread(&chat, &me, &tenant, Some(*at))),
        ChatSetting::Hidden(on) => w.request(route, now, |c| c.hide(&chat, &me, &tenant, *on)),
        ChatSetting::Name(n) => w.request(route, now, |c| c.rename(&chat, n)),
        ChatSetting::Pin { message, on: true } => w.request(route, now, |c| c.pin(&chat, message)),
        ChatSetting::Pin { message, on: false } => w.request(route, now, |c| match c.pinned_id(&chat, message)? {
            Some(pin) => c.unpin(&chat, &pin),
            None => Ok(()),
        }),
        _ => Err(NetError::Refused("not a setting Teams keeps".into())),
    };
    let hash = w.hashed(&chat);
    let outcome = match &made {
        Ok(()) => Outcome::Done,
        Err(e) if passing(e) => {
            log::warn!("teams: a setting of conversation {hash} didn't go ({}); it waits", kind(e));
            return wait_after(w, e, now);
        }
        Err(e) => {
            log::info!("teams: a setting of conversation {hash} was refused ({})", kind(e));
            outcome_of(e)
        }
    };
    w.outbox.settings.waiting.remove(&(chat.clone(), s.key()));
    save(w);
    if outcome == Outcome::Done {
        log::info!("teams: a setting of conversation {hash} was made");
        went(w, &chat, &s);
    }
    w.say(Event::SettingDone { chat: chat.clone(), setting: s, outcome });
    dirty(w, &chat);
    flush(w);
}

/// The chat read up to `at` and no less: asked first how far it is, which the copy may not know yet.
/// Read that far already, nothing is marked, and the copy has it so.
fn read_to(w: &mut Worker, chat: &str, at: i64, now: Instant) -> crate::Result<()> {
    let (me, tenant) = (w.settings.object_id.clone(), w.settings.tenant_id.clone());
    let route = Route::Send(w.key_of(chat));
    let read = w.request(Route::Members, now, |c| c.read_up_to(chat))?;
    let Some(read) = read.filter(|read| *read >= at) else {
        return w.request(route, now, |c| c.mark_unread(chat, &me, &tenant, Some(at)));
    };
    if let Some(copy) = &w.copy
        && let Some(mut r) = copy.chat(chat)
    {
        r.chat.last_read = r.chat.last_read.max(Some(read));
        r.unread.retain(|(_, t)| *t > read);
        if let Err(e) = copy.put_chat(&r) {
            log::warn!("teams: a conversation's read state couldn't be kept: {}", kind(&NetError::Store(e)));
        }
    }
    Ok(())
}

/// A setting made: written in the copy (the read state as Graph's clock has it), and a pin's
/// chat's pins read again.
fn went(w: &mut Worker, chat: &str, s: &ChatSetting) {
    if *s == ChatSetting::Read {
        return marked(w, chat);
    }
    if matches!(s, ChatSetting::Pin { .. }) {
        return note(&mut w.outbox.settings.pins, chat);
    }
    let Some(copy) = &w.copy else { return };
    let Some(mut r) = copy.chat(chat) else { return };
    applied(&mut r, s);
    if let Err(e) = copy.put_chat(&r) {
        log::warn!("teams: a conversation's setting couldn't be kept: {}", kind(&NetError::Store(e)));
    }
}

/// A chat's record as a setting made leaves it: hidden, named, or unread from a time (its last
/// activity's, for the last message).
fn applied(r: &mut ChatRecord, s: &ChatSetting) {
    match s {
        ChatSetting::Hidden(on) => r.chat.hidden = *on,
        ChatSetting::Name(n) => r.chat.topic = Some(n.clone()),
        ChatSetting::Unread | ChatSetting::ReadUpTo { .. } => {
            let at = match s {
                ChatSetting::ReadUpTo { at, .. } => Some(*at),
                _ => r.chat.preview.as_ref().map(|p| p.at.saturating_sub(1)).or(r.chat.last_activity.map(|t| t.saturating_sub(1))),
            };
            r.chat.last_read = at;
        }
        ChatSetting::ReadTo { message } => {
            if let Some(at) = unread_at(r, message) {
                r.chat.last_read = r.chat.last_read.max(Some(at));
                r.unread.retain(|(_, t)| *t > at);
            }
        }
        _ => {}
    }
}

/// Leaving, now: the user's membership read, then removed. The chat stays listed, read-only.
fn leave_now(w: &mut Worker, chat: String, now: Instant) {
    let (me, route) = (w.settings.object_id.clone(), Route::Send(w.key_of(&chat)));
    let hash = w.hashed(&chat);
    let membership = match w.request(Route::Members, now, |c| c.my_membership(&chat, &me)) {
        Ok(Some(m)) => m,
        Ok(None) => {
            log::info!("teams: conversation {hash} hasn't the user among its members: left already");
            return left_now(w, chat);
        }
        Err(e) => return leave_failed(w, chat, &e, now),
    };
    match w.request(route, now, |c| c.remove_member(&chat, &membership)) {
        Ok(()) => left_now(w, chat),
        Err(e) if http_code(&e) == Some(403) && !w.tokens.as_ref().is_some_and(|t| granted(&t.granted, TEAMS_LEAVE_SCOPE)) => no_leave(w, chat),
        Err(e) => leave_failed(w, chat, &e, now),
    }
}

/// Left: the copy's chat marked so (read-only), said, its outbox let go.
fn left_now(w: &mut Worker, chat: String) {
    if let Some(copy) = &w.copy
        && let Some(mut r) = copy.chat(&chat)
    {
        r.chat.left = true;
        if let Err(e) = copy.put_chat(&r) {
            log::warn!("teams: a conversation left couldn't be kept so: {}", kind(&NetError::Store(e)));
        }
    }
    log::info!("teams: conversation {} was left", w.hashed(&chat));
    w.say(Event::RemovalDone { chat: chat.clone(), what: Removal::Leave, outcome: Outcome::Done });
    w.say(Event::Removed { chat: chat.clone() });
    super::left(w, &chat);
    dirty(w, &chat);
    flush(w);
}

/// Leaving didn't go: said once, never tried again (`Offline` when the answer said nothing).
fn leave_failed(w: &mut Worker, chat: String, e: &NetError, now: Instant) {
    let outcome = if passing(e) { Outcome::Offline } else { outcome_of(e) };
    log::warn!("teams: conversation {} wasn't left ({})", w.hashed(&chat), kind(e));
    if passing(e) {
        wait_after(w, e, now);
    }
    w.say(Event::RemovalDone { chat, what: Removal::Leave, outcome });
}

/// A chat's pinned messages read and said; a failure is let go (the next opening reads them).
fn read_pins(w: &mut Worker, chat: String, now: Instant) {
    let route = Route::Messages(w.key_of(&chat));
    match w.request(route, now, |c| c.pinned(&chat)) {
        Ok(messages) => w.say(Event::Pinned { chat, messages }),
        Err(e) => {
            log::warn!("teams: the pins of conversation {} weren't read ({})", w.hashed(&chat), kind(&e));
            if passing(&e) {
                wait_after(w, &e, now);
            }
        }
    }
}

/// The settings waiting kept in the copy.
fn save(w: &Worker) {
    if let Some(copy) = &w.copy
        && let Err(e) = w.outbox.settings.save(copy)
    {
        log::warn!("teams: the settings waiting couldn't be kept: {}", kind(&NetError::Store(e)));
    }
}
