// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The list of the spaces: the most recently active ones, as many pages as it takes to meet what the last
//! reading had; and, less often, all of them, which is how a space left is known. The first one is whole.
//!
//! It says that a space moved, never that something in it is unread: its messages do
//! ([`super::catching_up`]).

use std::collections::HashSet;

use quatrelle_model::pim::teams::Status;
use quatrelle_model::pim::webex::assumed::{CHAT_SCOPES, LAG_MS};
use quatrelle_model::pim::webex::{FIRST_SPACES, MAX_SPACES, Space};
use serde_json::Value;

use super::super::api::ApiError;
use super::super::api::reading::{LIST_PAGES, listing};
use super::super::read;
use super::super::store::spaces::SpaceRecord;
use super::super::worker::{Turn, Worker};
use super::catching_up::DISTRUSTED;
use super::*;
use crate::webex::Pages;

/// A reading of the list under way.
pub(super) struct Listing {
    pages: Pages,
    whole: bool,
    /// How many of its pages were read.
    pub(super) read: usize,
    /// The spaces they had.
    pub(super) seen: HashSet<String>,
    /// Every row said which space it is.
    sound: bool,
    /// When the first page came, by Webex's time, and the latest activity of all.
    pub(super) started: i64,
    upto: i64,
}

/// The list, when it is due, a page at a time.
pub(super) fn turn(w: &mut Worker) -> Turn {
    let now = w.now();
    let mut l = match w.sync.listing.take() {
        Some(l) => {
            if let Some(wait) = spare(w) {
                w.sync.listing = Some(l);
                return Turn::Idle(Some(wait));
            }
            spent(w);
            l
        }
        None => {
            // While the first copy goes, the list it was made from waits for its end.
            let due = if copying(w) && w.sync.listed { w.sync.whole_due } else { w.sync.list_due.min(w.sync.whole_due) };
            if due > now {
                return Turn::Idle(Some(due.saturating_sub(now)));
            }
            let whole = w.sync.whole_due <= now;
            w.sync.list_due = now.saturating_add(w.slowed(w.d.timing.list));
            if whole {
                w.sync.whole_due = now.saturating_add(w.slowed(w.d.timing.whole));
            }
            Listing { pages: listing(whole), whole, read: 0, seen: HashSet::new(), sound: true, started: 0, upto: 0 }
        }
    };
    match w.ask(|api| api.spaces(&mut l.pages)) {
        Err(e) => list_failed(w, l.whole, &e),
        Ok(rows) => taken(w, l, &rows),
    }
    Turn::Worked
}

/// The list couldn't be read: again in a while, or as soon as Webex can be asked at all.
fn list_failed(w: &mut Worker, whole: bool, e: &ApiError) {
    let now = w.now();
    if *e == ApiError::Forbidden {
        let later = now.saturating_add(w.slowed(w.d.timing.whole));
        (w.sync.list_due, w.sync.whole_due) = (later, later);
        let scope = CHAT_SCOPES.first().map(|s| s.to_string()).unwrap_or_default();
        w.set_status(Status::PermissionMissing { scope }, None);
    } else if w.blocked().is_some() {
        w.sync.list_due = now;
        if whole {
            w.sync.whole_due = now;
        }
    } else if whole {
        // The short one meanwhile.
        w.sync.whole_due = now.saturating_add(w.slowed(w.d.timing.list.saturating_mul(4)));
    }
}

/// A page of the list.
fn taken(w: &mut Worker, mut l: Listing, rows: &[Value]) {
    let now = server_ms(w);
    if l.read == 0 {
        l.started = now;
    }
    l.read = l.read.saturating_add(1);
    let mut spaces = Vec::with_capacity(rows.len());
    for row in rows {
        match read::space_of(row) {
            None => l.sound = false,
            Some(s) => {
                let s = read::within(s, now);
                if l.seen.insert(s.id.clone()) {
                    spaces.push(s);
                }
            }
        }
    }
    l.upto = spaces.iter().map(|s| s.activity).max().unwrap_or(0).max(l.upto);
    let earliest = spaces.iter().map(|s| s.activity).filter(|at| *at > 0).min();
    let met = earliest.is_some_and(|at| at <= w.sync.list.upto);
    distrust(w, &spaces, now);
    put(w, spaces, l.started);
    if l.pages.more() && l.read < LIST_PAGES && (l.whole || !met) {
        w.sync.listing = Some(l);
    } else {
        over(w, l);
    }
}

/// `lastActivity` is behind a message it had a minute to follow: from now on, for a day, it is trusted
/// less ([`super::catching_up::next_to_read`]).
fn distrust(w: &mut Worker, spaces: &[Space], now: i64) {
    let late = |s: &&Space| {
        let newest = w.sync.spaces.get(&s.id).map_or(0, |r| r.newest.at);
        s.activity > 0 && newest > s.activity.saturating_add(1_000) && newest < now.saturating_sub(LAG_MS)
    };
    let n = spaces.iter().filter(late).count();
    if n > 0 {
        if w.sync.distrusted_until <= w.now() {
            log::info!("webex: the activity of {n} spaces doesn't follow their messages: more are read again");
        }
        w.sync.distrusted_until = w.now().saturating_add(DISTRUSTED);
    }
}

/// What the list says of `spaces`, in the copy and on screen. `started`: when it was read.
fn put(w: &mut Worker, spaces: Vec<Space>, started: i64) {
    let before = w.sync.list.at;
    let (mut changed, mut added) = (Vec::new(), 0usize);
    for s in spaces {
        let r = match w.sync.spaces.get(&s.id) {
            Some(known) => {
                let mut r = known.clone();
                r.space = said_again(&known.space, s);
                if r == *known {
                    continue;
                }
                r
            }
            None => {
                // All of a first list is read; a space that comes later is from when the list was last
                // read, which it may have been in already, unseen.
                let from = if before > 0 { lagging::new_since(before) } else { started };
                let mut r = SpaceRecord::new(s, from);
                if before == 0 || r.space.activity <= from {
                    r.seen = r.space.activity;
                }
                lagging::met(w, &r.space.id, started);
                added = added.saturating_add(1);
                r
            }
        };
        changed.push(r);
    }
    if added > 0 {
        make_room(w, &mut changed);
    }
    written(w.copy.put_spaces(&changed));
    let ids: Vec<String> = changed.iter().map(|r| r.space.id.clone()).collect();
    w.sync.spaces.extend(changed.into_iter().map(|r| (r.space.id.clone(), r)));
    telling::rows(w, ids.iter().map(String::as_str));
    telling::open_space(w);
}

/// `now`, with what `before` said and it doesn't.
fn said_again(before: &Space, now: Space) -> Space {
    let kind = if now.broken { before.kind.clone() } else { now.kind.clone() };
    let or = |now: i64, before: i64| if now > 0 { now } else { before };
    Space {
        title: now.title.clone().or_else(|| before.title.clone()),
        kind,
        activity: or(now.activity, before.activity),
        created: or(now.created, before.created),
        ..now
    }
}

/// At most [`MAX_SPACES`] once `changed` is put in: the new ones that were active the longest ago aren't
/// taken, or those the copy has go. The open one stays, and the favourites.
fn make_room(w: &mut Worker, changed: &mut Vec<SpaceRecord>) {
    let new: Vec<(i64, String)> =
        changed.iter().filter(|r| !w.sync.spaces.contains_key(&r.space.id)).map(|r| (r.space.activity, r.space.id.clone())).collect();
    let over = w.sync.spaces.len().saturating_add(new.len()).saturating_sub(MAX_SPACES);
    if over == 0 {
        return;
    }
    let stays = |r: &&SpaceRecord| !r.favorite && w.open.as_deref() != Some(r.space.id.as_str());
    let mut all: Vec<(i64, String)> = w.sync.spaces.values().filter(stays).map(|r| (r.space.activity, r.space.id.clone())).collect();
    all.extend(new);
    all.sort();
    let out: HashSet<String> = all.into_iter().take(over).map(|(_, id)| id).collect();
    changed.retain(|r| !out.contains(&r.space.id));
    for id in out.iter().filter(|id| w.sync.spaces.contains_key(*id)).cloned().collect::<Vec<_>>() {
        vanished::forget(w, &id);
    }
}

/// The list was read as far as it is.
fn over(w: &mut Worker, l: Listing) {
    if l.whole && l.sound && !l.pages.more() && l.pages.odd.is_none() {
        vanished::spaces(w, &l);
    }
    // An empty list, before any other, says nothing: the next one is the first.
    if !w.sync.spaces.is_empty() {
        let upto = l.upto.min(l.started).max(w.sync.list.upto);
        let keep = l.whole || upto != w.sync.list.upto;
        (w.sync.list.at, w.sync.list.upto) = (l.started, upto);
        if !w.sync.list.copied && w.sync.first.is_empty() {
            begin_first_copy(w);
        }
        if keep {
            written(w.copy.put_list(&w.sync.list));
        }
    }
    w.sync.listed = true;
    w.set_status(Status::UpToDate, None);
}

/// The most recently active spaces, those the copy hasn't yet.
fn begin_first_copy(w: &mut Worker) {
    let mut all: Vec<&SpaceRecord> = w.sync.spaces.values().collect();
    all.sort_by_key(|r| (std::cmp::Reverse(r.space.activity), r.space.id.clone()));
    let missing = |r: &&&SpaceRecord| r.read_at == 0 || members::lacks(w, r);
    let first = all.iter().take(FIRST_SPACES).filter(missing).map(|r| r.space.id.clone()).collect();
    w.sync.first = first;
    w.sync.list.copied = w.sync.first.is_empty();
}
