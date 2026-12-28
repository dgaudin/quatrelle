// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A meeting's parts put into the calendar, or taken out of it, from a message: only ever in the
//! user's own calendars (a calendar they subscribe to, or one shared with them, keeps what its
//! owner published), and in one pass over the calendar however many parts a message names, so a
//! message naming many costs no more than reading them.

use std::collections::{BTreeMap, BTreeSet};

use quatrelle_model::pim::{CalendarInfo, LOCAL, Pim, StoredEvent, Tombstone, owned};

use super::MAX_EXDATES;
use crate::session::pim;

/// Whether `e` is a part of the meeting `uid` in one of the user's own calendars, of `calendars`.
fn own_part(calendars: &[CalendarInfo], e: &StoredEvent, uid: &str) -> bool {
    e.event.uid == uid && owned(calendars, &e.calendar)
}

/// Delete these parts of an event on the server: each item once. True when the server has
/// something to learn. `quiet`: a calendar server that schedules is to tell the organizer nothing
/// of it ([`Tombstone::quiet`]).
pub(super) fn delete_items(p: &mut Pim, gone: &[StoredEvent], quiet: bool) -> bool {
    let mut remote = false;
    for g in gone {
        if g.href.is_empty() {
            // Not on the server as far as this computer knows, but a sync may be making it
            // there now: held until a result says where (see `Pim::held`).
            pim::hold_unsent(p, g, false, quiet);
            continue;
        }
        if !p.deleted.iter().any(|t| t.href == g.href) {
            p.deleted.push(Tombstone { href: g.href.clone(), etag: g.etag.clone(), calendar: g.calendar.clone(), notify: false, quiet, card: None });
        }
        remote = true;
    }
    remote
}

/// Take one occurrence out of a series (declined, or cancelled by the organizer): an exception
/// on the series, and a changed copy of it goes. On the server only that copy's own item is
/// deleted; one it shares with the rest of the series (CalDAV keeps a series in one item) is
/// written again without it. True when the server has something to learn.
pub(super) fn drop_occurrence(p: &mut Pim, uid: &str, at: i64) -> bool {
    drop_occurrences(p, uid, &BTreeSet::from([at]), false)
}

/// [`drop_occurrence`] for each of `ats`; `quiet` as for [`delete_items`].
pub(super) fn drop_occurrences(p: &mut Pim, uid: &str, ats: &BTreeSet<i64>, quiet: bool) -> bool {
    if ats.is_empty() {
        return false;
    }
    let (gone, kept): (Vec<StoredEvent>, Vec<StoredEvent>) = std::mem::take(&mut p.events)
        .into_iter()
        .partition(|e| own_part(&p.calendars, e, uid) && e.event.recurrence_id.is_some_and(|at| ats.contains(&at)));
    p.events = kept;
    // Where the rest of the meeting is kept on the server: an item it shares is written again.
    let rest: BTreeMap<String, usize> =
        p.events.iter().enumerate().filter(|(_, e)| own_part(&p.calendars, e, uid) && !e.href.is_empty()).map(|(i, e)| (e.href.clone(), i)).collect();
    let mut remote = false;
    for g in &gone {
        if g.href.is_empty() {
            pim::hold_unsent(p, g, false, quiet);
            continue;
        }
        match rest.get(&g.href).and_then(|i| p.events.get_mut(*i)) {
            Some(shared) => {
                shared.changing();
                shared.dirty = true;
            }
            None => {
                delete_items(p, std::slice::from_ref(g), quiet);
            }
        }
        remote = true;
    }
    if let Some(m) = p.events.iter_mut().find(|e| own_part(&p.calendars, e, uid) && e.event.recurrence_id.is_none()) {
        m.changing();
        for at in ats {
            if !m.event.exdates.contains(at) && m.event.exdates.len() < MAX_EXDATES {
                m.event.exdates.push(*at);
            }
        }
        let r = m.calendar != LOCAL;
        m.dirty |= r;
        remote |= r;
        if quiet {
            let calendar = m.calendar.clone();
            pim::written_quietly(p, &calendar, uid);
        }
    }
    remote
}

/// Put one changed occurrence of a series in the calendar, replacing an earlier copy of it (and
/// bringing it back if it had been taken out). True when the server has something to learn.
pub(super) fn put_occurrence(p: &mut Pim, calendar: &str, e: quatrelle_model::ical::CalEvent) -> bool {
    let uid = e.uid.clone();
    put_parts(p, calendar, &uid, vec![e])
}

/// Put a meeting's parts (those of `uid`) in the calendar `calendar`, each replacing its earlier
/// copy, which keeps its calendar and its item on the server, and an occurrence taken out of its
/// series brought back. Two parts for the same occurrence: the last one counts. True when the
/// server has something to learn.
pub(super) fn put_parts(p: &mut Pim, calendar: &str, uid: &str, parts: Vec<quatrelle_model::ical::CalEvent>) -> bool {
    let parts: BTreeMap<Option<i64>, quatrelle_model::ical::CalEvent> =
        parts.into_iter().filter(|e| e.uid == uid).map(|e| (e.recurrence_id, e)).collect();
    if parts.is_empty() {
        return false;
    }
    let mut old: BTreeMap<Option<i64>, StoredEvent> = BTreeMap::new();
    let mut kept = Vec::with_capacity(p.events.len());
    for e in std::mem::take(&mut p.events) {
        if own_part(&p.calendars, &e, uid) && parts.contains_key(&e.event.recurrence_id) {
            old.entry(e.event.recurrence_id).or_insert(e);
        } else {
            kept.push(e);
        }
    }
    p.events = kept;
    let back: BTreeSet<i64> = parts.keys().flatten().copied().collect();
    let mut remote = false;
    for (at, e) in parts {
        let was = old.remove(&at);
        let calendar = was.as_ref().map_or_else(|| calendar.to_string(), |o| o.calendar.clone());
        let r = calendar != LOCAL;
        remote |= r;
        // Its item, and how the server had it (a change before still waiting: before that one).
        let mut o = was.unwrap_or_default();
        o.changing();
        p.events.push(StoredEvent { href: o.href, etag: o.etag, was: o.was.filter(|_| r), calendar, event: e, dirty: r, ..Default::default() });
    }
    if !back.is_empty()
        && let Some(m) = p.events.iter_mut().find(|x| own_part(&p.calendars, x, uid) && x.event.recurrence_id.is_none())
        && m.event.exdates.iter().any(|x| back.contains(x))
    {
        m.changing();
        m.event.exdates.retain(|x| !back.contains(x));
        m.dirty |= m.calendar != LOCAL;
    }
    remote
}
