// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The first delta round of a folder that keeps every message (upstream issue #499), with no
//! date to filter by: the whole folder, half an hour of pages for tens of thousands of messages.
//! Its newest are listed first, the pages go into its list as they come, and a round that stops
//! on the way goes on from there at the next sync of the same run.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;

use quatrelle_jmap::{LinkOf, Round};

use super::delta::{Next, Page, Walk, keep_link, page, refused, url_of};
use super::*;

/// The newest listed first, when the folder holds more: it shows in seconds.
const FIRST: usize = 1_000;
/// Messages held before they go into the list, at most: each time, the whole list is written.
const HELD: usize = 10_000;
/// Bytes of pages held before their messages go into the list, at most.
const HELD_BYTES: usize = 64 << 20;
/// Messages such a round says, at most: as many as a folder holds on Exchange Online.
const WHOLE_MAX: usize = 1_000_000;
/// Pages of such a round, at most (Graph's own are of 10 messages).
const WHOLE_PAGES: usize = 100_000;

/// The folder a round brings in: its account, its path and its id on the server.
#[derive(Clone, Copy)]
pub(super) struct Place<'a> {
    pub account: &'a str,
    pub folder: &'a str,
    pub id: &'a str,
}

/// The folder brought in whole, those received in the time kept, and its link kept. `None`: the
/// server won't say it so, and it's to be listed. `report`: what came in, till then too. `on_the_way`
/// is told each time the list took more, and says whether to go on.
pub(super) fn sync(
    c: &Client,
    st: &mut State,
    store: &Store,
    at: Place,
    opts: &SyncOptions,
    report: &mut SyncReport,
    on_the_way: &mut OnTheWay,
) -> Result<Option<()>> {
    let since = opts.since(now());
    (report.total, report.unread) = c.counts(at.id)?;
    let total = usize::try_from(report.total).unwrap_or(usize::MAX);
    if total > WHOLE_MAX {
        return Ok(None);
    }
    let begun = go_on_from(st, store, at)?;
    let mut resumed = begun.is_some();
    // Asked by the shorter `$expand` once the longer was refused (as a listing is).
    let mut plainer = false;
    let mut round = match begun {
        Some(round) => round,
        None => {
            // Graph says a round in no order of its own. Listed before the round begins, so that
            // it says them too: what it doesn't say leaves the list at its end.
            if total > FIRST {
                let (newest, _) = c.newest(at.id, FIRST, since, None)?;
                take_in(st, store, at, newest, since, report)?;
                if !on_the_way(st) {
                    return Err(stopped());
                }
            }
            Round { next: url_of(c, at.id, c.plain_expand.load(Ordering::Relaxed)), ..Default::default() }
        }
    };
    // What the round said since the list last took it in.
    let mut fresh: HashMap<String, Value> = HashMap::new();
    let mut held = 0usize;
    for _ in 0..WHOLE_PAGES {
        let (items, next) = match page(c, &round.next) {
            Ok(Page::Said(items, next, size)) => {
                held = held.saturating_add(size);
                (items, next)
            }
            // Its place is no longer known there: begun again, once.
            Ok(Page::Stop(_)) if resumed => {
                resumed = false;
                fresh.clear();
                round = Round { next: url_of(c, at.id, c.plain_expand.load(Ordering::Relaxed)), ..Default::default() };
                continue;
            }
            Ok(Page::Stop(Walk::Refused(_))) if !plainer && round.said.is_empty() && !c.plain_expand.load(Ordering::Relaxed) => {
                plainer = true;
                round.next = url_of(c, at.id, true);
                continue;
            }
            Ok(Page::Stop(stop)) => {
                if let Walk::Refused(why) = stop {
                    refused(st, at.account, &why);
                }
                st.drop_round(at.id);
                return Ok(None);
            }
            // The connection lost, a token that ran out: what came is kept, and gone on with.
            Err(e) => {
                take_in(st, store, at, fresh.into_values().collect(), since, report)?;
                st.keep_round(at.id, round);
                return Err(e);
            }
        };
        if plainer && !c.plain_expand.swap(true, Ordering::Relaxed) {
            log::warn!("Graph refused asking what messages are in a delta query; not asked again in this session");
        }
        for m in items {
            let Some(id) = m.get("id").and_then(Value::as_str).map(str::to_string) else { continue };
            // (A later page wins.)
            if m.get("@removed").is_some() || !of_time(&m, since) {
                fresh.remove(&id);
                if let Some(n) = st.known(&id) {
                    round.said.remove(&n);
                }
            } else {
                round.said.insert(st.number(&id)?);
                fresh.insert(id, m);
            }
        }
        if round.said.len() > WHOLE_MAX {
            st.drop_round(at.id);
            return Ok(None);
        }
        let link = match next {
            Next::Page(url) => {
                round.next = url;
                None
            }
            Next::Link(link) => Some(link),
        };
        // The more it holds, the more at once.
        if link.is_some() || fresh.len() >= (round.said.len() / 4).clamp(FIRST, HELD) || held >= HELD_BYTES {
            held = 0;
            take_in(st, store, at, std::mem::take(&mut fresh).into_values().collect(), since, report)?;
        } else {
            continue;
        }
        if let Some(link) = link {
            // (The last page is asked again if this fails: it's in the list already.)
            let mut fs = match finish(c, st, store, at, &round.said, report) {
                Ok(fs) => fs,
                Err(e) => {
                    st.keep_round(at.id, round);
                    return Err(e);
                }
            };
            st.drop_round(at.id);
            keep_link(st, at.id, link, opts.since_days, Some(LinkOf::Whole));
            // The link kept first: a download that fails doesn't have the folder said again.
            report.fetched = prefetch(c, st, store, at.account, at.folder, &mut fs, opts)?;
            return Ok(Some(()));
        }
        if !on_the_way(st) {
            st.keep_round(at.id, round);
            return Err(stopped());
        }
    }
    st.drop_round(at.id);
    Ok(None)
}

/// Told to stop (the account's sync is over).
fn stopped() -> NetError {
    NetError::Closed("the sync was stopped".into())
}

/// Whether a message was received in the time kept (one whose time can't be read is older than
/// any, as a listing has it).
fn of_time(m: &Value, since: Option<i64>) -> bool {
    since.is_none_or(|t| received(m).is_some_and(|r| r >= t))
}

/// The round of this folder that stopped on the way, to go on with: while the list has every
/// message it said. One gone from the list since (moved here, the list cleared) wouldn't be said
/// again.
fn go_on_from(st: &mut State, store: &Store, at: Place) -> Result<Option<Round>> {
    let Some(round) = st.take_round(at.id) else { return Ok(None) };
    let fs = store.load_folder(at.account, at.folder)?;
    let have: HashSet<u32> = fs.messages.iter().map(|m| m.key.uid).collect();
    Ok(Some(round).filter(|r| fs.validity == VALIDITY && r.said.is_subset(&have)))
}

/// These messages put into the folder's list, those it has brought up to date. The list says it
/// isn't whole (no window), so that no delta link is asked for it.
fn take_in(st: &mut State, store: &Store, at: Place, items: Vec<Value>, since: Option<i64>, report: &mut SyncReport) -> Result<()> {
    let mut fs = store.load_folder(at.account, at.folder)?;
    if fs.validity != VALIDITY && (fs.validity != 0 || !fs.messages.is_empty()) {
        store.clear_folder(at.account, at.folder)?;
        fs = FolderState::default();
        report.reset = true;
    }
    (fs.validity, fs.window) = (VALIDITY, 0);
    let place: HashMap<u32, usize> = fs.messages.iter().enumerate().map(|(i, m)| (m.key.uid, i)).collect();
    for m in items.iter().filter(|m| of_time(m, since)) {
        let Some(id) = m.get("id").and_then(Value::as_str) else { continue };
        let uid = st.number(id)?;
        match place.get(&uid).and_then(|i| fs.messages.get_mut(*i)) {
            Some(here) => {
                if here.received == 0 {
                    here.received = received(m).unwrap_or(0);
                }
                report.changed += usize::from(take_flags(here, &flags(m)));
                report.changed += usize::from(take_kind(here, kind_of(m)) | super::take_votes(here, m));
            }
            None => {
                let key = MessageKey { account: at.account.to_string(), folder: at.folder.to_string(), validity: VALIDITY, uid };
                fs.messages.push(message_summary(m, key));
                report.new += 1;
            }
        }
    }
    save(store, at, &mut fs)
}

/// The round is whole: what it didn't say leaves the list, its source with it, but for what a
/// search of the server found and is there still.
fn finish(c: &Client, st: &mut State, store: &Store, at: Place, said: &HashSet<u32>, report: &mut SyncReport) -> Result<FolderState> {
    (report.total, report.unread) = c.counts(at.id)?;
    let mut fs = store.load_folder(at.account, at.folder)?;
    let found: Vec<String> =
        fs.messages.iter().map(|m| m.key.uid).filter(|n| !said.contains(n) && st.was_found(at.folder, *n)).filter_map(|n| st.id(n)).collect();
    let still: HashMap<u32, Flags> = c.still_in(at.id, &found)?.into_iter().filter_map(|(id, f)| Some((st.known(&id)?, f))).collect();
    st.keep_found(at.folder, |n| said.contains(&n) || still.contains_key(&n));
    let (kept, gone): (Vec<Summary>, Vec<Summary>) =
        std::mem::take(&mut fs.messages).into_iter().partition(|m| said.contains(&m.key.uid) || still.contains_key(&m.key.uid));
    for m in &gone {
        store.remove_body(&m.key);
    }
    report.removed += gone.len();
    fs.messages = kept;
    for m in &mut fs.messages {
        if let Some(f) = still.get(&m.key.uid) {
            report.changed += usize::from(take_flags(m, f));
        }
    }
    fs.window = usize::MAX;
    save(store, at, &mut fs)?;
    Ok(fs)
}

/// The folder's list in its order, saved.
fn save(store: &Store, at: Place, fs: &mut FolderState) -> Result<()> {
    sort_newest_first(&mut fs.messages);
    fs.uid_next = fs.messages.iter().map(|m| m.key.uid).max().unwrap_or(0).saturating_add(1);
    Ok(store.save_folder(at.account, at.folder, fs)?)
}
