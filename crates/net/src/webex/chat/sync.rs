// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is read of the spaces as time goes: the list, the open space, what moved while nobody looked,
//! the first copy.
//!
//! * [`listing`]: the list by activity every `Timing::list`, and whole every
//!   `Timing::whole`.
//! * [`opened`]: the space on screen, its older messages.
//! * [`members`]: the members of a space: when they are read, and what is known by them.
//! * [`catching_up`]: which space is read next ([`catching_up::next_to_read`], the one place that trusts
//!   `lastActivity`, and as far as it does), and the first copy.
//! * [`vanished`]: what is gone, and when a page or a list says so.
//! * [`taking`]: a page of messages put in the copy, and what is told of it.
//! * [`lagging`]: Webex's listings behind one another: what isn't in one yet is neither read nor gone.
//! * [`telling`]: rows, messages and members as the engine is given them, by the names people have.
//!
//! What the person asked for goes at once. The rest is counted: with the list and the open space, never
//! more than [`CALM`] requests a minute, but for the first copy, spread at [`FIRST_EVERY`].
//!
//! Each turn makes a request at most, and puts off what it asked before it asks it: an answer that is a
//! failure is never asked again at once. A space that fails on its own is left longer each time
//! ([`Syncing::retry`]) and holds none of the others back.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::time::Duration;

use quatrelle_model::pim::teams::{ChatMessage, ChatRow, ChatSetting, Member, WINDOW_MAX};
use quatrelle_model::pim::webex::{Mark, MayWrite, webex_id_ok};

use super::api::ApiError;
use super::people;
use super::store::pages::key_of;
use super::store::short;
use super::store::spaces::{Key, ListRecord, SpaceRecord};
use super::worker::{Turn, Worker};

mod catching_up;
mod lagging;
mod listing;
mod members;
mod opened;
mod taking;
mod telling;
mod vanished;

pub(super) use members::shown;
pub(super) use opened::{known_soon, older, open_turn, opened};
pub(super) use telling::named;

/// `m` with the names people have, `members` being its space's: what is shown of it.
#[cfg(test)]
pub(super) fn dressed(w: &Worker, members: &[Member], m: ChatMessage) -> ChatMessage {
    telling::Names::of(w, members).dressed(m)
}

/// The most requests a minute, of those nobody asked for: the list and the open space's among them.
const CALM: usize = 21;
/// How many of them the list takes, and the open space.
const LISTS: usize = 4;
const POLLS: usize = 12;
const MINUTE: Duration = Duration::from_secs(60);
/// Between two requests of the first copy.
const FIRST_EVERY: Duration = Duration::from_secs(2);
/// How long a space whose messages Webex refuses is left alone, in seconds.
const REFUSED_FOR: i64 = 86_400;
/// How long a space that fails is left alone, at first and at most.
const RETRY: Duration = Duration::from_secs(30);
const RETRY_MAX: Duration = Duration::from_secs(3_600);

/// What `sync` keeps between turns.
#[derive(Default)]
pub(super) struct Syncing {
    /// The copy's spaces, by their ids: every change to one is written as it is made.
    pub(super) spaces: HashMap<String, SpaceRecord>,
    list: ListRecord,
    /// The copy was read.
    loaded: bool,
    /// The list was read since the worker started.
    listed: bool,
    list_due: Duration,
    whole_due: Duration,
    listing: Option<listing::Listing>,
    /// Spaces the last whole list didn't have, to be missing from the next too before they are gone.
    missing: HashSet<String>,
    /// The space last shown.
    shown: Option<String>,
    /// The open space's next reading; and that it was just opened: read whatever the window's focus.
    open_due: Duration,
    opening: bool,
    /// The older messages asked for: the space, and before when.
    older: Option<(String, i64)>,
    /// The spaces the first copy still has to read.
    first: VecDeque<String>,
    first_due: Duration,
    /// When a space that says nothing new is read all the same.
    sweep_due: Duration,
    /// `lastActivity` missed a message: not trusted until then.
    distrusted_until: Duration,
    /// The spaces whose last page had nothing so recent as what the list says of them.
    behind: HashMap<String, lagging::Behind>,
    /// When a space new to the copy was first heard of, by Webex's time in milliseconds.
    met: HashMap<String, i64>,
    /// The spaces whose members are to be read again: someone wrote who isn't one.
    members_wanted: BTreeSet<String>,
    /// Those who wrote in a space and weren't of its members when they were read since.
    strangers: HashMap<String, HashSet<String>>,
    /// The spaces whose members couldn't be read: how many times in a row, and until when they aren't asked
    /// for.
    members_failed: HashMap<String, (u32, Duration)>,
    /// The rows of the list on screen, as they are there.
    rows_shown: Vec<String>,
    /// Messages a page should have had, asked for one by one: the space's id, and theirs.
    doubts: VecDeque<(String, String)>,
    doubted: HashSet<String>,
    /// The messages quoted by the open space's and that the copy hasn't, asked for once.
    parents: VecDeque<(String, String)>,
    parents_asked: HashSet<String>,
    /// How many times in a row a space failed, and until when it is left alone.
    retry: HashMap<String, (u32, Duration)>,
    /// How many pages the hole in a space's copy was filled with so far.
    filled: HashMap<String, usize>,
    /// When requests nobody asked for were made, besides the list and the open space's page.
    extras: VecDeque<Duration>,
    /// A page last read for the outbox had a row that doesn't say which message it is, or that wasn't in its
    /// place.
    unsound: bool,
    /// When a mute ends next, in Unix seconds.
    mute_ends: Option<i64>,
    /// The rows as they were last told.
    told: HashMap<String, ChatRow>,
    /// The open space's members and whether it can be written in, as they were last told.
    told_open: Option<(String, Vec<Member>, MayWrite)>,
}

impl Syncing {
    /// When the list was last read, by Webex's time in milliseconds.
    #[cfg(test)]
    pub(super) fn list_at(&self) -> i64 {
        self.list.at
    }

    /// How long until a request nobody asked for may be made at `now`; none: now. `polling`: the open
    /// space is read as it comes round.
    fn spare(&self, now: Duration, polling: bool) -> Option<Duration> {
        let most = CALM.saturating_sub(LISTS).saturating_sub(if polling { POLLS } else { 0 });
        let recent = || self.extras.iter().filter(|at| at.saturating_add(MINUTE) > now);
        let over = recent().count().checked_sub(most)?;
        recent().nth(over).map(|at| at.saturating_add(MINUTE).saturating_sub(now))
    }

    fn spent(&mut self, now: Duration) {
        while self.extras.front().is_some_and(|at| at.saturating_add(MINUTE) <= now) {
            self.extras.pop_front();
        }
        self.extras.push_back(now);
    }

    /// Whether `chat` is left alone at `now` after it failed.
    fn left_alone(&self, chat: &str, now: Duration) -> bool {
        self.retry.get(chat).is_some_and(|(_, until)| *until > now)
    }
}

/// Webex's time, in milliseconds: as its last answer said it, else this computer's.
fn server_ms(w: &Worker) -> i64 {
    w.api.client.date().unwrap_or_else(|| w.unix()).saturating_mul(1_000)
}

/// Whether the open space is read as it comes round: the window has the focus.
fn polling(w: &Worker) -> bool {
    w.focused && w.open.is_some()
}

/// How long until a request nobody asked for may be made; none: now, and it is counted by [`spent`].
pub(super) fn spare(w: &Worker) -> Option<Duration> {
    w.sync.spare(w.now(), polling(w))
}

/// A request besides the list's and the open space's is made now.
pub(super) fn spent(w: &mut Worker) {
    let now = w.now();
    w.sync.spent(now);
}

/// Whether the first copy is still going.
pub(super) fn copying(w: &Worker) -> bool {
    !w.sync.first.is_empty()
}

/// The sooner of two waits, when there are some.
fn sooner(a: Option<Duration>, b: Option<Duration>) -> Option<Duration> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// What an error of the copy leaves: said, and gone on without.
fn written(done: quatrelle_store::Result<()>) {
    if let Err(e) = done {
        log::warn!("webex: the copy couldn't be written: {}", short(&e));
    }
}

/// The worker starts, or starts again: the rows and what is open are told from the copy.
pub(super) fn begin(w: &mut Worker) {
    if !w.sync.loaded {
        w.sync.loaded = true;
        w.sync.list = w.copy.list();
        w.sync.spaces = w.copy.spaces().into_iter().map(|r| (r.space.id.clone(), r)).collect();
        people::begin(w);
    }
    w.sync.told.clear();
    w.sync.told_open = None;
    if w.sync.list.at > 0 || !w.sync.spaces.is_empty() {
        telling::all_rows(w);
        telling::kept(w);
    }
    if w.open.is_some() {
        opened(w);
    }
}

/// What is due is due now: the computer woke, or the person signed in again.
pub(super) fn ask_at_once(w: &mut Worker) {
    let s = &mut w.sync;
    (s.list_due, s.whole_due, s.open_due, s.first_due) = Default::default();
    s.listing = None;
    s.retry.clear();
    s.behind.clear();
    s.members_failed.clear();
}

/// How far `chat` is read.
pub(super) fn mark(w: &mut Worker, chat: &str, mark: Mark) {
    let Some(r) = w.sync.spaces.get(chat) else { return };
    let to = match mark {
        Mark::All => w.copy.last_pages(r, 1).last().map(key_of).max(Some(r.mark.clone())),
        Mark::UpTo(id) => w.copy.message(r, &id).map(|m| key_of(&m)).filter(|k| *k > r.mark),
        Mark::Unread => {
            let me = &w.me.id;
            let theirs = |m: &&ChatMessage| m.deleted.is_none() && !telling::is_from(m, me);
            let last = w.copy.last_pages(r, WINDOW_MAX).iter().rfind(theirs).map(key_of);
            // Just before it: no id is empty.
            last.map(|k| if r.mark < k { r.mark.clone() } else { Key { at: k.at.saturating_sub(1), id: "~".into() } })
        }
    };
    if let Some(to) = to {
        change(w, chat, |r| r.mark = to);
    }
    // Answered whatever it came to.
    w.sync.told.remove(chat);
    telling::rows(w, [chat]);
}

/// A setting of `chat` kept on this computer.
pub(super) fn keep(w: &mut Worker, chat: &str, setting: &ChatSetting) {
    match setting {
        ChatSetting::Favorite(on) => change(w, chat, |r| r.favorite = *on),
        ChatSetting::Notify(level) => change(w, chat, |r| r.level = *level),
        ChatSetting::MuteUntil(at) => change(w, chat, |r| r.muted_until = (*at).max(0)),
        // The others aren't this computer's to keep.
        _ => {}
    }
    w.sync.told.remove(chat);
    telling::rows(w, [chat]);
    telling::kept(w);
    telling::next_mute(w);
}

/// `chat`'s record changed, what the list shows of it reckoned again, and written when it is otherwise.
fn change(w: &mut Worker, chat: &str, how: impl FnOnce(&mut SpaceRecord)) {
    let Some(before) = w.sync.spaces.get(chat) else { return };
    let mut r = before.clone();
    how(&mut r);
    telling::reckon(w, &mut r, None);
    if w.sync.spaces.get(chat) != Some(&r) {
        written(w.copy.put_space(&r));
        w.sync.spaces.insert(chat.to_string(), r);
    }
}

/// `chat` failed by `e`: what is that space's own trouble has it left alone, longer each time.
fn failed(w: &mut Worker, chat: &str, e: &ApiError) {
    match e {
        // Not its trouble: nothing is asked for a while.
        ApiError::SignIn | ApiError::Busy { .. } => return,
        ApiError::Forbidden => {
            let until = w.unix().saturating_add(REFUSED_FOR);
            change(w, chat, |r| r.refused_until = until);
            telling::rows(w, [chat]);
            telling::open_space(w);
        }
        // The list says whether the user is still in it.
        ApiError::Gone => w.sync.whole_due = w.sync.whole_due.min(w.now()),
        _ => {}
    }
    let now = w.now();
    let (fails, until) = w.sync.retry.entry(chat.to_string()).or_default();
    *until = now.saturating_add(RETRY.saturating_mul(1 << (*fails).min(10)).min(RETRY_MAX));
    *fails = fails.saturating_add(1);
}

/// The list, then the spaces that moved.
pub(super) fn turn(w: &mut Worker) -> Turn {
    telling::mutes_over(w);
    match listing::turn(w) {
        Turn::Worked => Turn::Worked,
        // Nothing is concluded of a space before the list was read.
        Turn::Idle(due) if !w.sync.listed => Turn::Idle(due),
        Turn::Idle(due) => match catching_up::turn(w) {
            Turn::Worked => Turn::Worked,
            Turn::Idle(other) => Turn::Idle(sooner(due, other)),
        },
    }
}

/// The first copy of the spaces, a little at a time.
pub(super) fn first_turn(w: &mut Worker) -> Turn {
    catching_up::first_turn(w)
}

/// The newest messages of `chat`, `pages` pages of them at most, from Webex and into the copy: for the
/// outbox to look for what it sent. The oldest first. Whether they reach back to a moment without a
/// hole, [`reaches`] says.
pub(super) fn fresh_page(w: &mut Worker, chat: &str, pages: usize) -> Result<Vec<ChatMessage>, ApiError> {
    if !webex_id_ok(chat) {
        return Err(ApiError::Damaged);
    }
    w.sync.unsound = false;
    let (mut out, mut before) = (Vec::new(), None);
    for n in 0..pages.max(1) {
        if n > 0 && w.blocked().is_some() {
            return Err(ApiError::Busy { retry_after: None });
        }
        let rows = w.ask(|api| api.messages(chat, before)).inspect_err(|e| failed(w, chat, e))?;
        let more = rows.more;
        let mut page = taking::take(w, chat, rows, before).inspect_err(|e| failed(w, chat, e))?;
        let oldest = page.first().map(|m| m.created.saturating_add(1));
        page.append(&mut out);
        out = page;
        if !more || oldest.is_none() || oldest == before {
            break;
        }
        before = oldest;
    }
    let mut seen = HashSet::new();
    out.retain(|m| seen.insert(m.id.clone()));
    Ok(out)
}

/// Whether every row of the pages [`fresh_page`] last read said which message it is, in the order they were
/// made: what isn't in them isn't there.
pub(super) fn sound(w: &Worker) -> bool {
    !w.sync.unsound
}

/// Whether what the copy has of `chat` goes back to `at` (milliseconds) without a hole.
pub(super) fn reaches(w: &Worker, chat: &str, at: i64) -> bool {
    let Some(r) = w.sync.spaces.get(chat).filter(|r| r.read_at > 0) else { return false };
    let from = r.gap.as_ref().map(|g| &g.above).or(r.oldest());
    from.map_or(!r.more_before, |k| k.at <= at) || (r.gap.is_none() && !r.more_before)
}

/// `m`, the user's own, is in `chat` now, as Webex answered it when it was sent: into the copy and on
/// screen, and the space read up to it. The next page read still looks for what came before it.
pub(super) fn mine(w: &mut Worker, chat: &str, m: ChatMessage) {
    taking::put(w, chat, vec![m]);
}

/// `m`, a message of `chat` the copy has, with what was learned of it since (what its files are called):
/// into the copy and on screen.
pub(super) fn known(w: &mut Worker, chat: &str, m: ChatMessage) {
    taking::put(w, chat, vec![m]);
}

/// The user's own `message` of `chat` is deleted: in the copy and on screen.
pub(super) fn unsaid(w: &mut Worker, chat: &str, message: &str) {
    taking::deleted(w, chat, &[message.to_string()]);
}

/// Which space is read next, for its tests.
#[cfg(test)]
pub(super) mod rule {
    pub(in crate::webex::chat) use super::catching_up::{Look, next_to_read};
}
