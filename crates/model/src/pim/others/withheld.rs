// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a colleague marked private in their calendar, contacts or tasks, opened here: withheld from
//! the user, as Outlook withholds it. An Exchange server hands a private appointment over whole to
//! anyone who may read the calendar, and leaves it to the program to hide it. So nothing of it but
//! when it is is ever kept, in memory or on disk: what isn't here can't be shown, searched, printed,
//! exported, copied or handed to an agent.
//!
//! Someone their owner lets see the private items (a delegate, a mailbox opened in full) sees them:
//! the server says so ([`CalendarInfo::sees_private`]), and not saying so is a no.

use super::super::{CalendarInfo, DavSync, Pim, StoredEvent};
use super::{shared_book_owner, shared_calendar_id, shared_calendar_owner, shared_tasks_owner};
use crate::ical::CalEvent;

/// Whether what's private in `calendar` is withheld from the user, whose account has `calendars`:
/// it's a colleague's, opened by their address or listed by the server among the account's own,
/// and the server didn't say the user sees its private items. A public folder has no owner to
/// keep something from it, and a calendar subscribed to by its link is what its author publishes.
pub fn withholds_private(calendars: &[CalendarInfo], calendar: &str) -> bool {
    let listed = calendars.iter().find(|c| c.id == calendar);
    let theirs = shared_calendar_owner(calendar).is_some() || listed.is_some_and(|c| c.not_own);
    theirs && !listed.is_some_and(|c| c.sees_private)
}

/// `e` with nothing but when it is, how it takes its owner's time, and that it's private. (Named
/// one by one: what an event comes to hold later is withheld too.)
fn times_alone(e: &CalEvent) -> CalEvent {
    CalEvent {
        uid: e.uid.clone(),
        start: e.start,
        end: e.end,
        all_day: e.all_day,
        tzid: e.tzid.clone(),
        vtimezone: e.vtimezone.clone(),
        rrule: e.rrule.clone(),
        exdates: e.exdates.clone(),
        rdates: e.rdates.clone(),
        recurrence_id: e.recurrence_id,
        status: e.status.clone(),
        sequence: e.sequence,
        dtstamp: e.dtstamp,
        show_as: e.show_as,
        private: true,
        private_kind: e.private_kind,
        ..Default::default()
    }
}

/// Take out of `events` what is withheld in `calendars`. How many held something of it.
pub fn withhold_events(events: &mut [StoredEvent], calendars: &[CalendarInfo]) -> usize {
    let mut n = 0;
    let mut last: Option<(String, bool)> = None;
    // (One made here and not sent yet is the user's writing: it goes whole.)
    for e in events.iter_mut().filter(|e| e.event.private && !e.href.is_empty()) {
        // Many of a calendar follow each other: looked up once.
        if last.as_ref().is_none_or(|(id, _)| *id != e.calendar) {
            last = Some((e.calendar.clone(), withholds_private(calendars, &e.calendar)));
        }
        if !last.as_ref().is_some_and(|(_, withheld)| *withheld) {
            continue;
        }
        let bare = times_alone(&e.event);
        if bare == e.event && e.was.is_none() {
            continue;
        }
        // A change made here to one that shouldn't have been seen doesn't go: it would write an
        // appointment without its title over its owner's.
        *e = StoredEvent {
            calendar: std::mem::take(&mut e.calendar),
            href: std::mem::take(&mut e.href),
            etag: std::mem::take(&mut e.etag),
            event: bare,
            ..Default::default()
        };
        n += 1;
    }
    n
}

/// Whether the private items of `owner`'s mailbox are seen: said of their calendar, for all of it.
fn sees_private_of(calendars: &[CalendarInfo], owner: &str) -> bool {
    let id = shared_calendar_id(owner);
    calendars.iter().any(|c| c.id == id && c.sees_private)
}

impl Pim {
    /// Whether nothing of `e` but when it is is known here: private, in a colleague's calendar.
    pub fn withheld(&self, e: &StoredEvent) -> bool {
        e.event.private && !e.href.is_empty() && withholds_private(&self.calendars, &e.calendar)
    }

    /// Take out what a version before this rule kept of colleagues' private items. Whether
    /// anything was.
    pub fn withhold_private(&mut self) -> bool {
        let events = withhold_events(&mut self.events, &self.calendars);
        let (cards, tasks) = (self.cards.len(), self.tasks.len());
        let calendars = &self.calendars;
        self.cards.retain(|c| !(c.card.private && shared_book_owner(&c.book).is_some_and(|o| !sees_private_of(calendars, o))));
        self.tasks.retain(|t| !(t.task.private && shared_tasks_owner(&t.list).is_some_and(|o| !sees_private_of(calendars, o))));
        events > 0 || cards != self.cards.len() || tasks != self.tasks.len()
    }
}

impl DavSync {
    /// Take out of what a sync read what is withheld, before any of it is kept: `before`, the
    /// account's calendars as known, for those this sync doesn't list.
    pub fn withhold_private(&mut self, before: &[CalendarInfo]) {
        let listed = self.calendars.as_deref().unwrap_or_default();
        let calendars: Vec<CalendarInfo> = listed.iter().chain(before.iter().filter(|b| !listed.iter().any(|c| c.id == b.id))).cloned().collect();
        withhold_events(&mut self.events, &calendars);
        self.cards.retain(|c| !(c.card.private && shared_book_owner(&c.book).is_some_and(|o| !sees_private_of(&calendars, o))));
        for tasks in self.tasks.iter_mut().chain(&mut self.others_tasks) {
            tasks.retain(|t| !(t.task.private && shared_tasks_owner(&t.list).is_some_and(|o| !sees_private_of(&calendars, o))));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn calendar(id: &str, not_own: bool, sees_private: bool) -> CalendarInfo {
        CalendarInfo { id: id.into(), not_own, sees_private, ..Default::default() }
    }

    /// A colleague's, by its address or listed among the account's own, unless the server says
    /// they're seen; one not listed yet too. Not the user's own, a public folder's or a
    /// subscribed one's.
    #[test]
    fn whose_private_appointments_are_withheld() {
        let calendars = [
            calendar("shared:zoe@studio.example", false, false),
            calendar("shared:boss@studio.example", false, true),
            calendar("AAMkZoe=", true, false),
            calendar("AAMkBoss=", true, true),
            calendar("mine", false, false),
        ];
        let withheld = |id: &str| withholds_private(&calendars, id);
        assert!(withheld("shared:zoe@studio.example") && withheld("AAMkZoe=") && withheld("shared:unlisted@studio.example"));
        assert!(!withheld("shared:boss@studio.example") && !withheld("AAMkBoss=") && !withheld("mine"));
        assert!(!withheld("public:team") && !withheld("local"));
    }

    /// One read is bare; one not private, one of the user's making still to send, and one already
    /// bare aren't touched. A change waiting on one that shouldn't have been seen doesn't go.
    #[test]
    fn only_what_was_read_is_taken_out() {
        let zoe = "shared:zoe@studio.example";
        let event = |private: bool| CalEvent { uid: "u".into(), summary: "Xylophone".into(), start: 5, end: 9, private, ..Default::default() };
        let of = |href: &str, private: bool| StoredEvent {
            calendar: zoe.into(),
            href: href.into(),
            event: event(private),
            dirty: true,
            ..Default::default()
        };
        let mut events = vec![of("a", true), of("b", false), of("", true)];
        assert_eq!(withhold_events(&mut events, &[]), 1);
        assert_eq!((events[0].event.summary.as_str(), events[0].event.start, events[0].event.end, events[0].dirty), ("", 5, 9, false));
        assert_eq!((events[0].calendar.as_str(), events[0].href.as_str()), (zoe, "a"));
        assert_eq!((events[1].event.summary.as_str(), events[2].event.summary.as_str()), ("Xylophone", "Xylophone"));
        assert_eq!(withhold_events(&mut events, &[]), 0, "nothing left to take out");
    }
}
