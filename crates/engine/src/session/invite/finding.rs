// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Finding a meeting by the account that holds it, as forwarding it or proposing a new time for
//! it needs (issue #469): two of the user's accounts may each hold a copy, the organizer's and a
//! guest's, and what's "own" goes by one account's addresses alone. Their pieces are shared by
//! both gestures.

use super::*;

/// The addresses that are the user's in the copies of meetings one of their accounts has
/// ([`Session::mine`]).
pub(crate) struct Mine {
    /// The account's own, and those of all the user's accounts (lower case).
    own: Vec<String>,
    all: Vec<String>,
}

impl Mine {
    /// The user's addresses in that account's copy of `e`: the account's own when the meeting
    /// names it, its organizer or a guest. Another of the user's accounts in it is then someone
    /// else there: a guest to tell, or an organizer to answer, with a place of its own. A meeting
    /// that doesn't name the account (sent to a list, or to another account whose mail comes here)
    /// is any of theirs.
    pub(crate) fn of(&self, e: &CalEvent) -> &[String] {
        let named = |a: &Attendee| self.own.iter().any(|o| o.eq_ignore_ascii_case(without_mailto(&a.email)));
        if e.organizer.iter().chain(&e.attendees).any(named) { &self.own } else { &self.all }
    }

    /// Whether the user organizes `e`, as that account's copy has it.
    pub(crate) fn organizes(&self, e: &CalEvent) -> bool {
        e.organizer.as_ref().is_some_and(|o| self.has(e, &o.email))
    }

    /// Whether `address` is the user's in that account's copy of `e`.
    pub(crate) fn has(&self, e: &CalEvent, address: &str) -> bool {
        self.of(e).iter().any(|m| m.eq_ignore_ascii_case(without_mailto(address)))
    }
}

impl Session {
    /// Which addresses are the user's in `account`'s copies of meetings.
    pub(crate) fn mine(&self, account: &str) -> Mine {
        Mine { own: self.addresses_in(account), all: self.my_addresses() }
    }

    /// The addresses of the account `account` (lower case): its own and its user name when that
    /// is one too, with none empty and none twice. Nothing for an account not known.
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
    pub(crate) fn event_account(&self, uid: &str) -> Option<String> {
        let reading = self.reading.as_ref().map(|r| r.key.account.clone());
        self.pim_in_order(reading.as_deref()).into_iter().find_map(|(a, p)| {
            let held =
                p.events.iter().any(|e| e.event.recurrence_id.is_none() && same_meeting(&e.event.uid, uid) && owned(&p.calendars, &e.calendar));
            held.then(|| a.to_string())
        })
    }

    /// The master copy of the meeting `uid` in `account`'s own calendars alone (another account's
    /// copy is its own: the organizer's, a guest's).
    pub(crate) fn newest_meeting_in(&self, account: &str, uid: &str) -> Option<CalEvent> {
        let p = self.pim.get(account)?;
        let masters = || p.events.iter().filter(|e| e.event.recurrence_id.is_none() && owned(&p.calendars, &e.calendar));
        masters().find(|e| e.event.uid == uid).or_else(|| masters().find(|e| same_meeting(&e.event.uid, uid))).map(|e| e.event.clone())
    }

    /// The occurrence of the meeting `uid` at `at`, in `account`: its own part when one is kept
    /// (a changed occurrence), else made from the series (start and end moved, no rule), as
    /// Outlook forwards one. `None`: the series has no occurrence then (or it's taken out of it),
    /// or no such meeting.
    pub(crate) fn occurrence_event_in(&self, account: &str, uid: &str, at: i64) -> Option<CalEvent> {
        let p = self.pim.get(account)?;
        let own = p.events.iter().find(|e| e.event.uid == uid && e.event.recurrence_id == Some(at) && owned(&p.calendars, &e.calendar));
        if let Some(e) = own {
            return Some(e.event.clone());
        }
        made_occurrence(self.newest_meeting_in(account, uid)?, at)
    }
}

/// The occurrence of the series `master` at `at`, made from it (start and end moved, no rule);
/// `None` when the series has none then, or it's taken out of it.
pub(super) fn made_occurrence(master: CalEvent, at: i64) -> Option<CalEvent> {
    // The rule's own bound on how many occurrences it makes (`ical::starts`).
    let in_series = !master.exdates.contains(&at) && ical::starts(&master, at.saturating_add(1)).contains(&at);
    in_series.then(|| {
        let len = master.end.saturating_sub(master.start);
        CalEvent { recurrence_id: Some(at), start: at, end: at.saturating_add(len), rrule: None, rdates: Vec::new(), exdates: Vec::new(), ..master }
    })
}
