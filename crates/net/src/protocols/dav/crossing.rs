// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A meeting refused for having changed on the server since it was read (412) while a guest's
//! answer crossed it there: some servers write each guest's answer in the organizer's copy, and
//! in every other guest's, without a new version of the meeting. The server's copy is read again
//! and stored once more, with the answers of both, when that loses nothing changed here; else the
//! server's copy wins, and the change made here is set aside (`storing`). A meeting never stored
//! here refused as new is the store before it, its answer lost, when the server's copy is it.
//!
//! The server's copy is hostile: only the same meeting is merged (its UID, the same version), and
//! the work is bounded (events and guests per copy).

use std::collections::HashMap;

use quatrelle_model::ical::{self, CalEvent, ShowAs};
use quatrelle_model::pim::{Pim, StoredEvent};
use quatrelle_model::zone::Zone;

use super::scheduling::{Me, Role, kept_quiet, unanswered};
use super::{Dav, Kind, Stored};
use crate::{NetError, Result};

/// The most events (a series and its changed occurrences) a copy merged may hold, on either side.
pub(super) const MOST_EVENTS: usize = 500;

/// What became of an item refused for having changed on the server since it was read (412).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Again {
    /// Stored once more, with the answers of both sides.
    Merged,
    /// Never stored here, and there already as it was sent (the answer to an earlier store
    /// lost), or stored over that copy of it: its version.
    There(String),
    /// Gone from the server meanwhile: the server wins, the change made here goes.
    Gone,
    /// The server's copy wins: what changed there can't go with what changed here, or the
    /// server refused the item once more. Never left to come back at every sync.
    ServerWins,
    /// Not settled this time (the server's copy couldn't be read): tried again next time, said.
    Later(String),
}

/// After a 412 on a meeting (`parts`, its master first or not) stored at `url`: its copy on the
/// server read again. Stored before: when the answers crossing there and here can go together,
/// stored with them, once, over that very version; else the server's wins. Never stored here:
/// the server's copy is the one stored before, its answer lost, when it's the same meeting.
#[allow(clippy::too_many_arguments)]
pub(super) fn store_again(dav: &Dav, me: Me<'_>, pim: &Pim, parts: &[&StoredEvent], url: &str, role: Role, now: i64, local: Zone) -> Result<Again> {
    let Some(master) = parts.iter().find(|e| e.event.recurrence_id.is_none()).or_else(|| parts.first()) else {
        return Ok(Again::Later("changed on the server meanwhile".into()));
    };
    if master.href.is_empty() {
        return found_there(dav, parts, &master.calendar, url, role, now, local);
    }
    let theirs = match server_item(dav, &master.calendar, &master.href, local) {
        Ok(Some(x)) => x,
        Ok(None) => return Ok(Again::Gone),
        Err(e @ (NetError::Auth(_) | NetError::Untrusted { .. })) => return Err(e),
        Err(e) => return Ok(Again::Later(format!("changed on the server meanwhile, and it couldn't be read again: {e}"))),
    };
    let (tag, theirs) = theirs;
    // No version to store over: never stored blind.
    if tag.is_empty() {
        return Ok(Again::ServerWins);
    }
    let Some(merged) = merged(me, pim, parts, &theirs) else { return Ok(Again::ServerWins) };
    let merged: Vec<CalEvent> = merged.iter().map(|e| role.prepare(e)).collect();
    // Once: refused again (changed again meanwhile), the server's copy wins.
    match dav.store_as(&master.href, "text/calendar; charset=utf-8", &ical::write_for_server(&merged, now), Some(tag.as_str()), kept_quiet(parts))? {
        Stored::Yes(_) => Ok(Again::Merged),
        Stored::Changed | Stored::Refused(_) => Ok(Again::ServerWins),
    }
}

/// A meeting never stored here refused as new (412: something is at its address): the store
/// before it went, its answer lost. The same meeting there, as it was sent (the answers its
/// server has aside): stored. Changed since (here, or there to no newer version): stored over
/// it, with those answers. A newer version there wins; another item there is left alone.
fn found_there(dav: &Dav, parts: &[&StoredEvent], calendar: &str, url: &str, role: Role, now: i64, local: Zone) -> Result<Again> {
    let (tag, theirs) = match server_item(dav, calendar, url, local) {
        Ok(Some(x)) => x,
        Ok(None) => return Ok(Again::Later("its address is taken on the server".into())),
        Err(e @ (NetError::Auth(_) | NetError::Untrusted { .. })) => return Err(e),
        Err(e) => return Ok(Again::Later(format!("its address is taken on the server, and it couldn't be read: {e}"))),
    };
    let Some(master) = parts.iter().find(|e| e.event.recurrence_id.is_none()).or_else(|| parts.first()) else {
        return Ok(Again::Later("its address is taken on the server".into()));
    };
    let uid = ical::stored_uid(&master.event.uid);
    if tag.is_empty() || theirs.is_empty() || theirs.len() > MOST_EVENTS || theirs.iter().any(|t| ical::stored_uid(&t.uid) != uid) {
        return Ok(Again::Later("its address is taken on the server by another item".into()));
    }
    let ours = parts.iter().map(|p| p.event.sequence).max().unwrap_or_default();
    if theirs.iter().any(|t| t.sequence > ours) {
        return Ok(Again::ServerWins);
    }
    let mine: Vec<CalEvent> = parts.iter().map(|p| with_newer_answers(&p.event, &theirs)).collect();
    if mine.iter().all(|m| theirs.iter().any(|t| has_all_of(t, m))) && theirs.len() == parts.len() {
        return Ok(Again::There(tag));
    }
    let mine: Vec<CalEvent> = mine.iter().map(|e| role.prepare(e)).collect();
    match dav.store_as(url, "text/calendar; charset=utf-8", &ical::write_for_server(&mine, now), Some(tag.as_str()), kept_quiet(parts))? {
        Stored::Yes(new) => Ok(Again::There(new)),
        Stored::Changed | Stored::Refused(_) => Ok(Again::ServerWins),
    }
}

/// The server's copy of an item: its etag and events; none when the server has nothing there.
fn server_item(dav: &Dav, calendar: &str, href: &str, local: Zone) -> Result<Option<(String, Vec<CalEvent>)>> {
    let got = dav.multiget(Kind::Calendars, calendar, &[href.to_string()])?;
    Ok(got.into_iter().find(|(h, _, _)| h == href).map(|(_, etag, data)| (etag, ical::parse_in(&data, local).events)))
}

/// What to store over the server's copy `theirs`, the same version as the user's `parts`:
///
/// - the user's own meeting: the server's, with the guests' answers taken in here where the
///   server's has none (one it has is as new as the user's copy's, or newer: a guest who changed
///   it there since it was read isn't put back);
/// - someone else's: the server's, with the user's answer given here (its message waiting,
///   [`Pim::notices`], or none when the organizer isn't told) and the time shown as the user's
///   copy shows it. One only kept from before (the server asking again after a move) leaves the
///   server's copy alone.
///
/// None when that would lose something changed here (a title, a time…), or for another version.
pub(super) fn merged(me: Me<'_>, pim: &Pim, parts: &[&StoredEvent], theirs: &[CalEvent]) -> Option<Vec<CalEvent>> {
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
        let waiting = pim.notices.iter().rev().find(|n| n.uid == master.event.uid && n.method.eq_ignore_ascii_case("REPLY")).map(|n| n.answer.trim());
        // Or kept from the organizer, with no message waiting.
        let quiet = || parts.iter().map(|p| p.reply.answer.trim()).find(|a| !a.is_empty());
        let given = waiting.or_else(quiet)?;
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

pub(super) fn address(email: &str) -> String {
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
