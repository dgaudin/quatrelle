// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Finding a meeting by the account that holds it, as forwarding it or proposing a new time for
//! it needs (issue #469): two of the user's accounts may each hold a copy, the organizer's and a
//! guest's, and what's "own" goes by one account's addresses alone. Their pieces are shared by
//! both gestures.

use super::*;
use crate::session::pim::own_calendar;

impl Session {
    /// The addresses of the account `account` (lower case): its own and its user name when that
    /// is one too, with none empty and none twice. Nothing for an account not known.
    #[cfg_attr(not(test), expect(dead_code, reason = "used by forwarding and proposing, next in the plan"))]
    pub(crate) fn addresses_in(&self, account: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let Some(a) = self.account(account) else { return out };
        for e in [a.config.email.as_str(), a.config.username.as_str()] {
            let e = e.trim().to_ascii_lowercase();
            if e.contains('@') && !out.contains(&e) {
                out.push(e);
            }
        }
        out
    }

    /// The account whose calendar holds the meeting `uid` (its master copy, an Exchange
    /// `UID#start` kept for the same meeting too), the account of the message on view first.
    #[cfg_attr(not(test), expect(dead_code, reason = "used by forwarding and proposing, next in the plan"))]
    pub(crate) fn event_account(&self, uid: &str) -> Option<String> {
        let reading = self.reading.as_ref().map(|r| r.key.account.clone());
        self.pim_in_order(reading.as_deref()).into_iter().find_map(|(a, p)| {
            let held = p.events.iter().any(|e| e.event.recurrence_id.is_none() && same_meeting(&e.event.uid, uid) && own_calendar(&e.calendar));
            held.then(|| a.to_string())
        })
    }

    /// The master copy of the meeting `uid` in `account`'s own calendars alone (another account's
    /// copy is its own: the organizer's, a guest's).
    #[cfg_attr(not(test), expect(dead_code, reason = "used by forwarding and proposing, next in the plan"))]
    pub(crate) fn newest_meeting_in(&self, account: &str, uid: &str) -> Option<CalEvent> {
        let p = self.pim.get(account)?;
        let masters = || p.events.iter().filter(|e| e.event.recurrence_id.is_none() && own_calendar(&e.calendar));
        masters().find(|e| e.event.uid == uid).or_else(|| masters().find(|e| same_meeting(&e.event.uid, uid))).map(|e| e.event.clone())
    }

    /// The occurrence of the meeting `uid` at `at`, in `account`: its own part when one is kept
    /// (a changed occurrence), else made from the series (start and end moved, no rule), as
    /// Outlook forwards one. `None`: the series has no occurrence then (or it's taken out of it),
    /// or no such meeting.
    #[cfg_attr(not(test), expect(dead_code, reason = "used by forwarding and proposing, next in the plan"))]
    pub(crate) fn occurrence_event_in(&self, account: &str, uid: &str, at: i64) -> Option<CalEvent> {
        let p = self.pim.get(account)?;
        let own = p.events.iter().find(|e| e.event.uid == uid && e.event.recurrence_id == Some(at) && own_calendar(&e.calendar));
        if let Some(e) = own {
            return Some(e.event.clone());
        }
        let master = self.newest_meeting_in(account, uid)?;
        // The rule's own bound on how many occurrences it makes (`ical::starts`).
        let in_series = !master.exdates.contains(&at) && ical::starts(&master, at.saturating_add(1)).contains(&at);
        in_series.then(|| {
            let len = master.end.saturating_sub(master.start);
            CalEvent {
                recurrence_id: Some(at),
                start: at,
                end: at.saturating_add(len),
                rrule: None,
                rdates: Vec::new(),
                exdates: Vec::new(),
                ..master
            }
        })
    }
}
