// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What an appointment says, as a number ([`EventForm::was`]): Save compares the one its window
//! opened with to the one the calendar gives then, so an appointment changed or deleted elsewhere
//! meanwhile (a sync, another window, the organizer's update) isn't put back as it was. Worked out
//! as the window opens and as Save is pressed, from the calendar's copy (nothing of it is kept).
//!
//! Only what the window shows and Save writes counts: its title, place and notes (their line ends
//! and trailing blanks aside), times, how it repeats, its reminder, categories, Show As and
//! Private, who's invited and how (their addresses, required or optional, the rooms) and what
//! they're asked, its organizer, whether it's cancelled, its Webex and Teams meetings and where
//! it's joined, and its calendar. Of a series, which the window holds whole, the occurrence it was
//! opened at as well: changed or moved on its own, or deleted. What doesn't: another occurrence
//! changed on its own (the window neither shows it nor puts it back), the guests' answers (the
//! organizer's copy brings them, and Save keeps them), the server's own version numbers and
//! address, and the files kept with it (Save leaves them as they are).
//!
//! What's hostile here: the copy comes from a server or another program. It's only hashed, as
//! long as the calendar keeps it.

use std::hash::{Hash, Hasher};

use quatrelle_engine::model::ical::CalEvent;

use super::*;

impl EventForm {
    /// What the event `uid`, its `copy` (the one its window opened), opened at `occurrence`,
    /// says now: `None` once it's deleted.
    pub(crate) fn stamp_of(s: &Session, copy: &EventCopy, uid: &str, occurrence: Option<i64>) -> Option<u64> {
        let (account, stored) = s.find_event_copy(&copy.account, &copy.calendar, uid)?;
        let e = &stored.event;
        let mut h = std::hash::DefaultHasher::new();
        stored.calendar.hash(&mut h);
        shown(e, &mut h);
        if let Some(at) = occurrence {
            e.exdates.contains(&at).hash(&mut h);
            let own = s
                .pim
                .get(account)
                .and_then(|p| p.events.iter().find(|x| x.calendar == stored.calendar && x.event.uid == e.uid && x.event.recurrence_id == Some(at)));
            own.is_some().hash(&mut h);
            if let Some(x) = own {
                shown(&x.event, &mut h);
            }
        }
        Some(h.finish())
    }
}

/// What the window shows of `e`, and its Save writes.
fn shown(e: &CalEvent, h: &mut impl Hasher) {
    (e.summary.trim(), e.location.trim()).hash(h);
    for line in e.description.trim_end().lines() {
        line.trim_end().hash(h);
    }
    (e.start, e.end, e.all_day, e.rrule.as_deref(), e.reminder).hash(h);
    let mut categories: Vec<String> = e.categories.iter().map(|c| c.trim().to_lowercase()).collect();
    categories.sort();
    categories.hash(h);
    (e.show_as, e.private, e.no_responses, e.no_new_times).hash(h);
    e.status.trim().eq_ignore_ascii_case("CANCELLED").hash(h);
    e.organizer.as_ref().map(|o| address(&o.email)).hash(h);
    let mut invited: Vec<(String, bool, bool)> = e.attendees.iter().map(|a| (address(&a.email), a.is_resource(), a.is_optional())).collect();
    invited.sort();
    invited.hash(h);
    (e.webex_id.as_deref(), e.teams_meeting_id.as_deref(), e.teams_online, e.conference.as_ref().map(|c| c.url.as_str())).hash(h);
    e.talk_link.as_deref().hash(h);
}

/// An address as calendars write it in more than one way: in lower case, without `mailto:`.
fn address(email: &str) -> String {
    let e = email.trim();
    let e = match e.get(..7) {
        Some(scheme) if scheme.eq_ignore_ascii_case("mailto:") => e.get(7..).unwrap_or_default(),
        _ => e,
    };
    e.to_ascii_lowercase()
}
