// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The work time an Exchange or Microsoft 365 mailbox keeps (the one Outlook set, which
//! colleagues see), kept in step with Quatrelle's.
//!
//! What wins when they differ: the first time a mailbox's is read, Quatrelle's once the work time
//! was set here (it's written to the mailbox, as it is to one that has none: Outlook never set
//! one); till then the mailbox's (Outlook set it, and colleagues see it), taken when no other
//! mailbox was agreed with, else left as it is. After that each is compared with what the two
//! last agreed on: changed in Outlook alone, the mailbox's is taken; changed here (or in both
//! places), Quatrelle's is written, only over what was read (`seen`): a mailbox changed in
//! Outlook meanwhile isn't written, and its change, the newer, is taken. An answer to an ask
//! that's no longer the account's latest is let go. The mailbox's hours are in its own time
//! zone: they're moved to this computer's, and back. A mailbox keeps one set of hours for all its
//! days: days with hours of their own give it [`Session::work_summary`].
//!
//! Nothing is written for a plain read: only a change made here, compared with what was agreed,
//! writes. A server that keeps none Quatrelle can read is said once per account and run, and the
//! work time set here stays.

use std::collections::{HashMap, HashSet};

use quatrelle_model::pim::work_hours::{WORK_TIME_UNREACHED, WorkHours, WorkPeriod, WorkZone};

use super::*;

/// How often a mailbox's work time is read again (with its calendar), to see what Outlook changed.
const READ_EVERY: i64 = 3600;

/// What the engine keeps of the mailboxes' work time while it runs.
#[derive(Debug, Default)]
pub(crate) struct WorkSync {
    /// When each account's mailbox was last asked, by account id (Unix seconds).
    pub(crate) read: HashMap<String, i64>,
    /// Each account's latest ask: its number and, when it was to write, the work time here that
    /// was written (agreed on once the mailbox says it was).
    pub(crate) asked: HashMap<String, (u64, Option<WorkPeriod>)>,
    /// The number of the last ask, whatever the account.
    pub(crate) requests: u64,
    /// The accounts whose server was said to keep no work time Quatrelle can read, this run.
    pub(crate) said: HashSet<String>,
}

impl Session {
    /// Whether an account's mailbox keeps a work time Quatrelle keeps in step (Exchange's, through
    /// EWS; Microsoft 365's, through Graph).
    pub(crate) fn keeps_work_time(&self, account: &str) -> bool {
        self.server_schedules(account)
    }

    /// This computer's zone as a mailbox's work time is written in.
    fn local_work_zone(&self) -> WorkZone {
        let year = quatrelle_model::dates::civil_from_days(self.clock.now.div_euclid(86_400)).0;
        WorkZone::of_zone(&self.clock.local_zone(), year)
    }

    /// The minutes to add to a time of day in `zone` for this computer's, now.
    fn zone_shift(&self, zone: &WorkZone) -> i64 {
        let now = self.clock.now;
        self.clock.offset_at(now).saturating_sub(zone.offset_at(now)).div_euclid(60)
    }

    /// A mailbox's work time in this computer's time: its days, its hours moved from its zone;
    /// `None` when that takes them past midnight (a zone far from this one).
    fn work_here(&self, h: &WorkHours) -> Option<WorkPeriod> {
        let p = h.periods.first().copied()?;
        shifted(p, self.zone_shift(&h.zone))
    }

    /// Read an account's work time from its mailbox, when it keeps one and it wasn't asked in the
    /// last hour (or `now`). Not while working offline.
    pub(crate) fn read_mailbox_work(&mut self, account: &str, now: bool) {
        if !self.keeps_work_time(account) || self.prefs.work_offline {
            return;
        }
        let last = self.work_sync.read.get(account).copied();
        if !now && last.is_some_and(|t| self.clock.now.saturating_sub(t) < READ_EVERY) {
            return;
        }
        self.work_sync.read.insert(account.to_string(), self.clock.now);
        self.ask_work(account, None, None, None);
    }

    /// Ask an account's mailbox for its work time, first writing `set` over `seen` when given
    /// (`local`: the work time here it stands for): this ask is then the account's latest, the
    /// one whose answer is taken.
    fn ask_work(&mut self, account: &str, set: Option<WorkHours>, seen: Option<WorkHours>, local: Option<WorkPeriod>) {
        let sync = &mut self.work_sync;
        sync.requests = sync.requests.wrapping_add(1);
        let request = sync.requests;
        sync.asked.insert(account.to_string(), (request, local));
        self.jobs.push(Job::WorkTime { account: account.to_string(), request, set, seen });
    }

    /// The work time changed here: it now wins over a mailbox's met for the first time, and each
    /// mailbox that keeps one is read, to be written over.
    pub(crate) fn work_time_changed(&mut self) {
        self.prefs.calendar_look.work_set = true;
        let ids: Vec<String> = self.accounts.iter().map(|a| a.config.id.clone()).collect();
        for id in ids {
            self.read_mailbox_work(&id, true);
        }
    }

    /// An account gone: what was agreed with its mailbox, and its asks on their way, with it (an
    /// account added later under its id is met for the first time).
    pub(crate) fn forget_work(&mut self, account: &str) {
        self.prefs.calendar_look.mailbox_work.remove(account);
        self.work_sync.read.remove(account);
        self.work_sync.asked.remove(account);
        self.work_sync.said.remove(account);
    }

    /// What a mailbox said of its work time ([`Event::WorkTime`], to `request`; `written`: after
    /// Quatrelle's was written): taken, or written over with Quatrelle's, as the module's comment
    /// says.
    pub(crate) fn mailbox_work_read(&mut self, account: &str, request: u64, work: Option<WorkHours>, error: Option<String>, written: bool) {
        // An answer to an ask since superseded, or for an account since removed (or removed and
        // added again under its id): nothing of it is kept, nothing written.
        let Some((_, wrote)) = self.work_sync.asked.get(account).copied().filter(|(r, _)| *r == request) else { return };
        self.work_sync.asked.remove(account);
        if !self.keeps_work_time(account) {
            return;
        }
        if let Some(e) = error {
            self.work_unread(account, &e);
            return;
        }
        // Asked to write, not written: the mailbox changed since it was read (in Outlook). What
        // it says now is the newer: taken, never written over straight away.
        let refused = wrote.is_some() && !written;
        let local = self.work_summary();
        let Some(h) = work else {
            // None set in Outlook: Quatrelle's, in this computer's zone, once it was set here.
            if self.prefs.calendar_look.work_set && !written && !refused {
                let set = WorkHours { periods: vec![local], zone: self.local_work_zone() };
                self.ask_work(account, Some(set), None, Some(local));
            }
            return;
        };
        // Quatrelle's, as the server keeps it: agreed.
        if let Some(p) = wrote.filter(|_| written) {
            self.prefs.calendar_look.mailbox_work.insert(account.to_string(), p);
            return;
        }
        let Some(theirs) = self.work_here(&h) else {
            log::info!("{account}: the mailbox's work hours are in a time zone too far from this computer's to keep");
            return;
        };
        if theirs == local {
            self.prefs.calendar_look.mailbox_work.insert(account.to_string(), local);
            return;
        }
        let look = &self.prefs.calendar_look;
        let agreed = look.mailbox_work.get(account).copied();
        let taken = refused
            || match agreed {
                // Met for the first time: Quatrelle's once it was set here; till then the
                // mailbox's, or each its own when another mailbox's was agreed with.
                None if !look.work_set && look.mailbox_work.keys().any(|a| a != account && self.keeps_work_time(a)) => return,
                None => !look.work_set,
                // Changed in Outlook alone.
                Some(a) => a == local,
            };
        if taken {
            self.take_mailbox_work(theirs);
            self.prefs.calendar_look.mailbox_work.insert(account.to_string(), theirs);
            self.notice("Work time taken from your mailbox", false);
            return;
        }
        // Changed here: Quatrelle's, in the mailbox's zone, over the mailbox's as read.
        match shifted(local, self.zone_shift(&h.zone).saturating_neg()) {
            Some(p) => {
                let set = WorkHours { periods: vec![p], zone: h.zone.clone() };
                self.ask_work(account, Some(set), Some(h), Some(local));
            }
            None => log::info!("{account}: the work hours can't be kept in the mailbox's time zone, too far from this computer's"),
        }
    }

    /// The mailbox's work time made this computer's: its days, and its hours every day's.
    fn take_mailbox_work(&mut self, p: WorkPeriod) {
        let look = &mut self.prefs.calendar_look;
        look.work_days = p.days;
        (look.work_start, look.work_end) = (p.start, p.end);
        for h in look.day_hours.values_mut() {
            *h = crate::DayHours { start: p.start, end: p.end };
        }
    }

    /// A mailbox's work time that couldn't be read or written. Its server not reached (offline, a
    /// connection that failed): asked again with the next sync. Else its server keeps none
    /// Quatrelle can read: said once this run, and the work time set here stays.
    fn work_unread(&mut self, account: &str, error: &str) {
        if error.starts_with(WORK_TIME_UNREACHED) {
            log::info!("{account}: the mailbox's work time: {error}");
            self.work_sync.read.remove(account);
            return;
        }
        log::warn!("{account}: the mailbox's work time can't be kept in step: {error}");
        if !self.work_sync.said.insert(account.to_string()) {
            return;
        }
        let email = self.account(account).map(|a| a.config.email.clone()).unwrap_or_default();
        self.notice_with("The server of {account} keeps no work time we can read: the one set here stays", &[("account", &email)], false);
    }
}

/// `p`'s hours moved by `minutes`, when they stay within the day.
fn shifted(p: WorkPeriod, minutes: i64) -> Option<WorkPeriod> {
    let at = |m: u16| u16::try_from(i64::from(m).checked_add(minutes)?).ok().filter(|m| *m <= 24 * 60);
    let (start, end) = (at(p.start)?, at(p.end)?);
    (start < end).then_some(WorkPeriod { start, end, ..p })
}

#[cfg(test)]
mod tests;
