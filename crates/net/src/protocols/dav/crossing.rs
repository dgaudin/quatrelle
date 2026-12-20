// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A meeting refused for having changed on the server since it was read (412) while a guest's
//! answer crossed it there: some servers write each guest's answer in the organizer's copy, and
//! in every other guest's, without a new version of the meeting. The server's copy is read again
//! and stored once more, with the answers of both, when that loses nothing changed here; else the
//! refusal stands, said as before.
//!
//! The server's copy is hostile: only the same meeting is merged (its UID, the same version), and
//! the work is bounded (events and guests per copy).

use std::collections::HashMap;

use quatrelle_model::ical::{self, CalEvent, ShowAs};
use quatrelle_model::pim::{Pim, StoredEvent};
use quatrelle_model::zone::Zone;

use super::scheduling::{Me, Role, unanswered};
use super::{Dav, Kind};
use crate::{NetError, Result};

/// The most events (a series and its changed occurrences) a copy merged may hold, on either side.
const MOST_EVENTS: usize = 500;

/// After a 412 on a meeting (`parts`, its master first or not) stored before: its copy on the
/// server read again and, when the answers crossing there and here can go together, stored with
/// them, once, over that very version. Whether it was stored.
pub(super) fn store_again(dav: &Dav, me: Me<'_>, pim: &Pim, parts: &[&StoredEvent], role: Role, now: i64, local: Zone) -> Result<bool> {
    let Some(master) = parts.iter().find(|e| e.event.recurrence_id.is_none()).or_else(|| parts.first()) else { return Ok(false) };
    if master.href.is_empty() {
        return Ok(false);
    }
    let Some((tag, theirs)) = server_item(dav, &master.calendar, &master.href, local)? else { return Ok(false) };
    // No version to store over: never stored blind.
    if tag.is_empty() {
        return Ok(false);
    }
    let Some(merged) = merged(me, pim, parts, &theirs) else { return Ok(false) };
    let merged: Vec<CalEvent> = merged.iter().map(|e| role.prepare(e)).collect();
    // Once: refused again (changed again meanwhile), the refusal stands.
    Ok(dav.put_unless_changed(&master.href, "text/calendar; charset=utf-8", &ical::write_for_server(&merged, now), Some(tag.as_str()))?.is_some())
}

/// The server's copy of an item: its etag and events. Not read (gone, refused, unreadable):
/// none, and the refusal stands; the account's own problems stop the sync as anywhere.
fn server_item(dav: &Dav, calendar: &str, href: &str, local: Zone) -> Result<Option<(String, Vec<CalEvent>)>> {
    match dav.multiget(Kind::Calendars, calendar, &[href.to_string()]) {
        Ok(got) => Ok(got.into_iter().find(|(h, _, _)| h == href).map(|(_, etag, data)| (etag, ical::parse_in(&data, local).events))),
        Err(e @ (NetError::Auth(_) | NetError::Untrusted { .. })) => Err(e),
        Err(_) => Ok(None),
    }
}

/// What to store over the server's copy `theirs`, the same version as the user's `parts`:
///
/// - the user's own meeting: the server's, with the guests' answers taken in here where the
///   server's has none (one it has is as new as the user's copy's, or newer: a guest who changed
///   it there since it was read isn't put back);
/// - someone else's: the server's, with the user's answer given here (its message waiting,
///   [`Pim::notices`]) and the time shown as the user's copy shows it. One only kept from before
///   (the server asking again after a move) leaves the server's copy alone.
///
/// None when that would lose something changed here (a title, a time…), or for another version.
fn merged(me: Me<'_>, pim: &Pim, parts: &[&StoredEvent], theirs: &[CalEvent]) -> Option<Vec<CalEvent>> {
    let master = parts.iter().find(|e| e.event.recurrence_id.is_none()).or_else(|| parts.first())?;
    if theirs.is_empty() || theirs.len() > MOST_EVENTS || parts.len() > MOST_EVENTS {
        return None;
    }
    // The same meeting, and only it.
    let uid = ical::stored_uid(&master.event.uid);
    if theirs.iter().any(|t| ical::stored_uid(&t.uid) != uid) {
        return None;
    }
    // The same version on both sides: a newer one is a change of the meeting, not an answer.
    let newest = theirs.iter().map(|e| e.sequence).max()?;
    if !parts.iter().all(|p| p.event.sequence == newest) {
        return None;
    }
    let same = |t: &CalEvent| parts.iter().find(|p| p.event.recurrence_id == t.recurrence_id);
    let organizer = master.event.organizer.as_ref().is_some_and(|o| me.is(&o.email));
    // The user's answer given here as a guest, its message waiting.
    let given = if organizer {
        None
    } else {
        let given =
            pim.notices.iter().rev().find(|n| n.uid == master.event.uid && n.method.eq_ignore_ascii_case("REPLY")).map(|n| n.answer.trim())?;
        let asked = theirs.iter().any(|t| t.attendees.iter().any(|a| me.is(&a.email) && !a.partstat.trim().eq_ignore_ascii_case(given)));
        if unanswered(given) || !asked {
            return None;
        }
        Some(given)
    };
    let merged: Vec<CalEvent> = match given {
        None if !parts.iter().any(|p| fills_in(&p.event, theirs)) => return None,
        None => theirs.iter().map(|t| same(t).map_or_else(|| t.clone(), |p| with_our_answers(t, &p.event))).collect(),
        Some(given) => theirs.iter().map(|t| with_my_answer(me, t, given, same(t).map(|p| p.event.show_as))).collect(),
    };
    // Nothing changed here is lost: each part of the user's copy, with the answers the server's
    // has (and the user's own given), is in what is stored.
    let kept = parts.iter().all(|p| {
        let newer = with_newer_answers(&p.event, theirs);
        let mine = match given {
            Some(given) => with_my_answer(me, &newer, given, Some(p.event.show_as)),
            None => newer,
        };
        merged.iter().find(|m| m.recurrence_id == p.event.recurrence_id).is_some_and(|m| has_all_of(m, &mine))
    });
    kept.then_some(merged)
}

/// An attendee's answer in an event (upper case), by address (`mailto:` and case aside).
fn answers(e: &CalEvent) -> HashMap<String, String> {
    e.attendees.iter().map(|a| (address(&a.email), a.partstat.trim().to_ascii_uppercase())).collect()
}

fn address(email: &str) -> String {
    let a = email.trim();
    let a = a.get(..7).filter(|p| p.eq_ignore_ascii_case("mailto:")).map_or(a, |_| a.get(7..).unwrap_or(""));
    a.trim().to_ascii_lowercase()
}

/// Whether the user's copy of an event has an answer where the server's copy has none (a
/// guest's, taken in here).
fn fills_in(mine: &CalEvent, server: &[CalEvent]) -> bool {
    let Some(s) = server.iter().find(|s| s.recurrence_id == mine.recurrence_id) else { return false };
    let theirs = answers(s);
    mine.attendees.iter().any(|a| !unanswered(&a.partstat) && theirs.get(&address(&a.email)).is_none_or(|x| unanswered(x)))
}

/// The server's copy of an event with the answers the user's copy has where the server's has
/// none.
fn with_our_answers(server: &CalEvent, mine: &CalEvent) -> CalEvent {
    let mut e = server.clone();
    for a in mine.attendees.iter().filter(|a| !unanswered(&a.partstat)) {
        let at = address(&a.email);
        match e.attendees.iter().position(|x| address(&x.email) == at) {
            Some(i) => {
                if let Some(x) = e.attendees.get_mut(i).filter(|x| unanswered(&x.partstat)) {
                    x.partstat = a.partstat.clone();
                }
            }
            None if e.attendees.len() < 500 => e.attendees.push(a.clone()),
            None => {}
        }
    }
    e
}

/// The user's copy with every answer the server's copy has in place of its own.
fn with_newer_answers(mine: &CalEvent, server: &[CalEvent]) -> CalEvent {
    let mut e = mine.clone();
    if let Some(s) = server.iter().find(|s| s.recurrence_id == mine.recurrence_id) {
        let theirs = answers(s);
        for a in e.attendees.iter_mut() {
            if let Some(x) = theirs.get(&address(&a.email)).filter(|x| !unanswered(x)) {
                a.partstat = x.clone();
            }
        }
    }
    e
}

/// An event with the user's own answer `given`, and the time shown as `shown` (none: as the
/// answer shows it).
fn with_my_answer(me: Me<'_>, e: &CalEvent, given: &str, shown: Option<ShowAs>) -> CalEvent {
    let mut e = e.clone();
    for a in e.attendees.iter_mut().filter(|a| me.is(&a.email)) {
        a.partstat = given.to_ascii_uppercase();
        a.rsvp = false;
    }
    match shown {
        Some(s) => e.show_as = s,
        None => ical::show_as_answered(&mut e, given),
    }
    e
}

/// Whether the server's copy of an event (or of one occurrence) has everything the user's copy
/// says: what can be changed here (title, place, notes, times, repeats, status, categories,
/// privacy, Show As, reminder) and each guest's answer.
fn has_all_of(server: &CalEvent, mine: &CalEvent) -> bool {
    let what = |e: &CalEvent| {
        let mut exdates = e.exdates.clone();
        exdates.sort_unstable();
        let mut categories: Vec<String> = e.categories.iter().map(|c| c.to_lowercase()).collect();
        categories.sort();
        (
            (e.summary.trim().to_string(), e.location.trim().to_string(), e.description.trim_end().to_string()),
            (e.start, e.end, e.all_day, e.rrule.clone(), exdates),
            (e.status.to_ascii_uppercase(), categories, e.private, e.show_as, ical::reminder_minutes(e)),
        )
    };
    let theirs = answers(server);
    ical::stored_uid(&server.uid) == ical::stored_uid(&mine.uid)
        && server.recurrence_id == mine.recurrence_id
        && what(server) == what(mine)
        && mine.attendees.iter().all(|a| theirs.get(&address(&a.email)) == Some(&a.partstat.trim().to_ascii_uppercase()))
}
