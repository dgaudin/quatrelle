// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Other people's calendars set aside while the calendar isn't shown, as Outlook reads a shared
//! calendar from its offline file only to show it: their appointments (25,000 of them in a
//! large organisation, two thirds of the app's data) were held in memory all day, and written
//! again with every save of the calendar and contacts.
//!
//! Set aside, they're in a document of their own ([`PARKED_DOC`]) until the calendar is shown
//! again. One changed here and not yet on the server stays (its sync sends it), and so do the
//! account's own calendars (reminders, invitations and the day's agenda read them).

use std::collections::HashSet;

use quatrelle_model::pim::withhold_events;

use super::*;

/// Away from the calendar this long, other people's appointments are set aside (coming back to
/// it a moment later doesn't read them again).
pub(super) const PARK_AFTER: i64 = 5 * 60;

/// The appointments set aside, an account's (the worker reads them too: a calendar read by its
/// changes goes on from what's kept of it).
pub use quatrelle_model::pim::PARKED_DOC;

/// Whether an appointment is set aside away from the calendar: another person's, not waiting to
/// go to the server. By where its calendar is kept, not whose it is: a colleague's that Microsoft
/// 365 lists among the account's own is read with them at every sync, and stays with them.
fn parks(e: &StoredEvent) -> bool {
    !kept_with_own(&e.calendar) && !e.dirty && !e.notify && e.respond.is_none()
}

impl Session {
    /// Set aside or brought back as the calendar is left or shown (looked at for every frame).
    pub(crate) fn park_calendars(&mut self) {
        let Some(store) = self.store.clone() else { return };
        if self.module == crate::Module::Calendar {
            self.away_from_calendar = None;
            let parked: Vec<String> = self.parked.iter().cloned().collect();
            for a in parked {
                self.unpark(&store, &a);
            }
            return;
        }
        let since = *self.away_from_calendar.get_or_insert(self.clock.now);
        if self.clock.now.saturating_sub(since) < PARK_AFTER {
            return;
        }
        let accounts: Vec<String> = self.pim.keys().filter(|a| !self.parked.contains(*a)).cloned().collect();
        for a in accounts {
            self.park(&store, &a);
        }
    }

    /// Other people's appointments out of memory, into their document (with those already set
    /// aside of calendars not among them), then the calendar saved without them: stopped
    /// between the two, both have them, and nothing is lost.
    fn park(&mut self, store: &Store, account: &str) {
        // A calendar that couldn't be read isn't saved, so nothing goes out of memory.
        if self.pim_unread.contains(account) {
            return;
        }
        // Brought back and not saved since: what's in memory is all there is (the document holds
        // a copy of it).
        let copy_on_disk = self.aside_on_disk.remove(account);
        let Some(p) = self.pim.get_mut(account) else { return };
        if !p.events.iter().any(parks) {
            if copy_on_disk && let Err(e) = store.save_account_doc(account, PARKED_DOC, &Vec::<StoredEvent>::new()) {
                log::warn!("{account}: the appointments set aside stay on disk: {e}");
            }
            self.parked.insert(account.to_string());
            return;
        }
        let (aside, kept): (Vec<StoredEvent>, Vec<StoredEvent>) = std::mem::take(&mut p.events).into_iter().partition(parks);
        p.events = kept;
        let here: HashSet<String> = aside.iter().map(|e| e.calendar.clone()).collect();
        let mut doc: Vec<StoredEvent> = if copy_on_disk { Vec::new() } else { store.load_account_doc(account, PARKED_DOC).unwrap_or_default() };
        doc.retain(|e| !here.contains(&e.calendar));
        doc.extend(aside);
        if let Err(e) = store.save_account_doc(account, PARKED_DOC, &doc) {
            // Kept in memory, as before.
            log::warn!("{account}: other people's appointments couldn't be set aside: {e}");
            if let Some(p) = self.pim.get_mut(account) {
                p.events.extend(doc.into_iter().filter(|e| here.contains(&e.calendar)));
            }
            return;
        }
        if let Some(p) = self.pim.get(account)
            && let Err(e) = store.save_account_doc(account, PIM_DOC, p)
        {
            log::warn!("{account}: the calendar couldn't be saved without other people's appointments: {e}");
        }
        log::info!("{account}: {} of other people's appointments set aside while the calendar isn't shown", doc.len());
        self.parked.insert(account.to_string());
        self.pim_revision = self.pim_revision.wrapping_add(1);
    }

    /// Other people's appointments brought back for `calendar.events` and `calendar.search`, as
    /// showing the calendar does: with no calendar on screen (the CLI's, an assistant's), every
    /// colleague's calendar opened read as empty. Not set aside again until the calendar has been left
    /// [`PARK_AFTER`] more.
    pub(crate) fn bring_back_aside(&mut self) {
        let Some(store) = self.store.clone() else { return };
        if self.module != crate::Module::Calendar {
            self.away_from_calendar = Some(self.clock.now);
        }
        let parked: Vec<String> = self.parked.iter().cloned().collect();
        for a in parked {
            self.unpark(&store, &a);
        }
    }

    /// Other people's appointments brought back, as [`Session::bring_back_aside`] does, for a
    /// command about an event (`event.…`, `invite.…`) whose `uid` isn't in memory. Away from the
    /// calendar (each run of the CLI, the app on its mail), a meeting only in a colleague's
    /// calendar, or in the calendar the command names, was set aside: the command said "no
    /// event" of a meeting that's there, and one in a read-only calendar wasn't refused as such.
    /// One in memory brings nothing back.
    pub(crate) fn bring_back_named(&mut self, id: &str, params: &serde_json::Value) {
        if self.parked.is_empty() || !(id.starts_with("event.") || id.starts_with("invite.")) {
            return;
        }
        let Some(uid) = params.get("uid").and_then(serde_json::Value::as_str) else { return };
        if self.find_event_index(uid).is_none() {
            self.bring_back_aside();
        }
    }

    /// An account's appointments set aside now (none when they're in memory): read, not
    /// brought back.
    pub(crate) fn set_aside(&self, account: &str) -> Vec<StoredEvent> {
        match &self.store {
            Some(store) if self.parked.contains(account) => store.load_account_doc(account, PARKED_DOC).unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    /// The calendars a sync read again while theirs were set aside: what it read wins.
    pub(super) fn read_while_parked(&mut self, account: &str, sync: &quatrelle_model::pim::DavSync) {
        if self.parked.contains(account) {
            self.read_aside.entry(account.to_string()).or_default().extend(sync.synced_calendars.iter().filter(|c| !kept_with_own(c)).cloned());
        }
    }

    /// Other people's appointments back in memory (a calendar read since keeps what was read; one
    /// kept in memory isn't doubled; one of a calendar no longer listed stays out). The calendar's
    /// document takes them at its next save; until then, every one of them brought back, they stay
    /// in their document too, where the worker reads them (a calendar read by its changes goes on
    /// from what's kept of it), and it's emptied with that save. Some left out, it's emptied at
    /// once: lost meanwhile, they're only a copy of the server's, read whole again.
    pub(super) fn unpark(&mut self, store: &Store, account: &str) {
        self.parked.remove(account);
        let read = self.read_aside.remove(account).unwrap_or_default();
        let mut doc: Vec<StoredEvent> = store.load_account_doc(account, PARKED_DOC).unwrap_or_default();
        if doc.is_empty() {
            return;
        }
        doc.iter_mut().for_each(|e| e.event.adopt_kept_conference());
        let p = self.pim_mut(account);
        withhold_events(&mut doc, &p.calendars);
        let kept: HashSet<(String, String, Option<i64>)> =
            p.events.iter().map(|e| (e.calendar.clone(), e.event.uid.clone(), e.event.recurrence_id)).collect();
        let listed: HashSet<String> = p.calendars.iter().map(|c| c.id.clone()).collect();
        let n = doc.len();
        let before = p.events.len();
        p.events.extend(doc.into_iter().filter(|e| {
            listed.contains(&e.calendar)
                && !read.contains(&e.calendar)
                && !kept.contains(&(e.calendar.clone(), e.event.uid.clone(), e.event.recurrence_id))
        }));
        let all = p.events.len() - before == n;
        self.pim_revision = self.pim_revision.wrapping_add(1);
        if all {
            self.aside_on_disk.insert(account.to_string());
        } else if let Err(e) = store.save_account_doc(account, PARKED_DOC, &Vec::<StoredEvent>::new()) {
            log::warn!("{account}: the appointments set aside stay on disk too: {e}");
        }
        log::info!("{account}: {n} of other people's appointments read back for the calendar");
    }
}
