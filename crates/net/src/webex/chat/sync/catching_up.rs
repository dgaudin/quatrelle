// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What moved while nobody looked: which space is read next, then the holes in the copy, the members of a
//! space someone joined, the messages asked for one by one, the members of the rows on screen; and the first
//! copy.
//!
//! **What is supposed of `lastActivity`** is in [`next_to_read`] alone. Webex doesn't say what moves it.
//! If it moves with every message, the list says each time which spaces to read. If it doesn't always, a
//! message it kept quiet about is found all the same: every space is read again in turn, those active
//! lately four times as often as the others, one every [`QUIET_EVERY`], and one every [`DISTRUST_EVERY`]
//! once the list was caught missing a message ([`super::listing`]). All of it stays under
//! [`super::CALM`] requests a minute. One that moved and whose messages don't show it yet is read again in
//! that minute ([`super::lagging`]).

use quatrelle_model::pim::webex::FIRST_SPACES;
use quatrelle_model::pim::webex::assumed::ACTIVITY_FOLLOWS;

use super::super::read;
use super::super::store::pages::{quote_of, quotes_unknown};
use super::*;

/// Between two readings of a space nothing says moved: while nothing says the list misses any, and once
/// something did.
const QUIET_EVERY: Duration = Duration::from_secs(30);
const DISTRUST_EVERY: Duration = Duration::from_secs(5);
/// How long the list isn't trusted once it missed a message.
pub(super) const DISTRUSTED: Duration = Duration::from_secs(86_400);
/// How much more often a space active lately is read, when nothing says it moved.
const LATELY: i64 = 4;

/// What is known of a space when the next one to read is chosen.
#[derive(Clone, Copy, Debug)]
pub(in crate::webex::chat) struct Look<'a> {
    pub(in crate::webex::chat) id: &'a str,
    /// Its `lastActivity`, and the one its messages are read up to.
    pub(in crate::webex::chat) activity: i64,
    pub(in crate::webex::chat) seen: i64,
    /// When they were last read, in Unix seconds (0: never).
    pub(in crate::webex::chat) read_at: i64,
    /// It is one of those active lately.
    pub(in crate::webex::chat) lately: bool,
    /// It was read since it moved, and nothing in it said so.
    pub(in crate::webex::chat) again: bool,
}

/// Which space is read next, at `unix` (seconds): the one that moved last, by the list, those read already
/// after the others; else, when it is time to look past what the list says (`sweep`), the one left the
/// longest. See the module's notes.
pub(in crate::webex::chat) fn next_to_read<'a>(spaces: &[Look<'a>], unix: i64, sweep: bool) -> Option<&'a str> {
    let moved = spaces.iter().filter(|s| s.activity > s.seen).max_by_key(|s| (!s.again, s.activity, s.id));
    let left = |s: &Look| unix.saturating_sub(s.read_at).saturating_mul(if s.lately { LATELY } else { 1 });
    let quiet = || spaces.iter().filter(|_| sweep).max_by_key(|s| (left(s), s.activity, s.id));
    moved.or_else(quiet).map(|s| s.id)
}

/// One thing to ask, that nobody asked for.
enum Next {
    /// The newest messages of a space; `true`: nothing says it moved.
    Read(String, bool),
    /// Those before a moment, which its copy hasn't.
    Fill(String, i64),
    Members(String),
    /// A message that should have been in a page of its space.
    Doubt(String, String),
    /// A message quoted in the open space.
    Parent(String, String),
}

/// What moved, if there is a request to spare.
pub(super) fn turn(w: &mut Worker) -> Turn {
    let now = w.now();
    let sweep = !copying(w) && w.sync.sweep_due <= now;
    let Some(next) = next(w, now, sweep) else {
        let some = !w.sync.spaces.is_empty() && !copying(w);
        let quiet = Some(w.sync.sweep_due.saturating_sub(now)).filter(|wait| some && !wait.is_zero());
        return Turn::Idle(sooner(quiet, lagging::next(w, now)));
    };
    if let Some(wait) = spare(w) {
        return Turn::Idle(Some(wait));
    }
    spent(w);
    match next {
        Next::Read(chat, quiet) => {
            if quiet {
                let every = if !ACTIVITY_FOLLOWS || w.sync.distrusted_until > now { DISTRUST_EVERY } else { QUIET_EVERY };
                w.sync.sweep_due = now.saturating_add(w.slowed(every));
            }
            read_page(w, &chat, None);
        }
        Next::Fill(chat, before) => read_page(w, &chat, Some(before)),
        Next::Members(chat) => members::ask(w, &chat),
        Next::Doubt(chat, id) => doubt(w, &chat, &id),
        Next::Parent(chat, id) => parent(w, &chat, &id),
    }
    Turn::Worked
}

/// A page of `chat` read, or that space left alone for a while.
fn read_page(w: &mut Worker, chat: &str, before: Option<i64>) {
    let read = w.ask(|api| api.messages(chat, before)).and_then(|rows| taking::take(w, chat, rows, before));
    if let Err(e) = &read {
        failed(w, chat, e);
    }
}

fn next(w: &Worker, now: Duration, sweep: bool) -> Option<Next> {
    let unix = w.unix();
    let open = w.open.as_deref().filter(|_| polling(w));
    let s = &w.sync;
    let reads = |r: &&SpaceRecord| r.refused_until <= unix && !s.left_alone(&r.space.id, now) && open != Some(r.space.id.as_str());
    let at = |r: &SpaceRecord| r.space.activity.max(r.newest.at);
    let mut lately: Vec<i64> = if sweep { s.spaces.values().map(at).collect() } else { Vec::new() };
    lately.sort_unstable_by(|a, b| b.cmp(a));
    let lately = lately.get(FIRST_SPACES.saturating_sub(1)).copied().unwrap_or(0);
    let looks: Vec<Look> = s
        .spaces
        .values()
        .filter(reads)
        .filter(|r| s.first.is_empty() || !s.first.contains(&r.space.id))
        .map(|r| {
            let (seen, again) = lagging::held(w, r, now);
            Look { id: &r.space.id, activity: r.space.activity, seen, read_at: r.read_at, lately: at(r) >= lately, again }
        })
        .collect();
    let read = |sweep: bool| {
        let id = next_to_read(&looks, unix, sweep)?;
        // Who writes there is known first: what is announced says their name.
        let known = s.spaces.get(id).is_some_and(|r| !members::lacks(w, r));
        Some(if known { Next::Read(id.to_string(), sweep) } else { Next::Members(id.to_string()) })
    };
    if let Some(next) = read(false) {
        return Some(next);
    }
    if let Some((chat, id)) = s.parents.front() {
        return Some(Next::Parent(chat.clone(), id.clone()));
    }
    let holes = s.spaces.values().filter(|r| r.refused_until <= unix && !s.left_alone(&r.space.id, now));
    if let Some((_, chat, before)) = holes.filter_map(|r| Some((r.space.activity, &r.space.id, r.gap.as_ref()?.above.at))).max() {
        return Some(Next::Fill(chat.clone(), before.saturating_add(1)));
    }
    if let Some((chat, id)) = s.doubts.front() {
        return Some(Next::Doubt(chat.clone(), id.clone()));
    }
    if let Some(chat) = members::next(w) {
        return Some(Next::Members(chat));
    }
    read(sweep)
}

/// A message its space's last page hadn't: gone, or as it is now.
fn doubt(w: &mut Worker, chat: &str, id: &str) {
    match w.ask(|api| api.message(id)) {
        Err(ApiError::Gone) => taking::deleted(w, chat, &[id.to_string()]),
        Err(_) if w.blocked().is_some() => return,
        Err(_) => {}
        Ok(v) => {
            let (page, _) = read::page_of(&[v], chat, server_ms(w));
            taking::put(w, chat, page.into_iter().filter(|m| m.id == id).collect());
        }
    }
    w.sync.doubts.retain(|(_, other)| other != id);
}

/// A message the open space's messages quote: they say what it said, which is kept with them.
fn parent(w: &mut Worker, chat: &str, id: &str) {
    let asked = w.ask(|api| api.message(id));
    if asked.is_err() && w.blocked().is_some() {
        return;
    }
    w.sync.parents.retain(|(_, other)| other != id);
    let Ok(v) = asked else { return };
    let (page, _) = read::page_of(&[v], chat, server_ms(w));
    let (Some(quote), Some(r)) = (page.iter().find(|m| m.id == id).map(quote_of), w.sync.spaces.get(chat)) else { return };
    let mut quoting = w.copy.last_pages(r, WINDOW_MAX);
    quoting.retain(|m| quotes_unknown(m) == Some(id));
    for m in &mut quoting {
        m.quoted = Some(quote.clone());
    }
    taking::put(w, chat, quoting);
}

/// The first copy: the last page of each space, then its members.
pub(super) fn first_turn(w: &mut Worker) -> Turn {
    let now = w.now();
    if w.sync.first.is_empty() {
        return Turn::Idle(None);
    }
    if w.sync.first_due > now {
        return Turn::Idle(Some(w.sync.first_due.saturating_sub(now)));
    }
    while let Some(chat) = w.sync.first.front().cloned() {
        let left_alone = w.sync.left_alone(&chat, now);
        let of = w.sync.spaces.get(&chat).filter(|r| r.refused_until <= w.unix() && !left_alone);
        match of.map(|r| (r.read_at == 0, members::lacks(w, r))) {
            Some((true, _)) => {
                spent(w);
                read_page(w, &chat, None);
            }
            Some((_, true)) => {
                spent(w);
                members::ask(w, &chat);
            }
            _ => {
                w.sync.first.pop_front();
                continue;
            }
        }
        w.sync.first_due = now.saturating_add(w.slowed(FIRST_EVERY));
        return Turn::Worked;
    }
    w.sync.list.copied = true;
    written(w.copy.put_list(&w.sync.list));
    (w.sync.list_due, w.sync.sweep_due) = (w.sync.list_due.min(now), now.saturating_add(QUIET_EVERY));
    // The list waited for this.
    Turn::Idle(Some(Duration::ZERO))
}
