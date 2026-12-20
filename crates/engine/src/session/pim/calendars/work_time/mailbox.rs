// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The work time an Exchange or Microsoft 365 mailbox keeps (the one Outlook set, which
//! colleagues see), kept in step with Quatrelle's.
//!
//! What wins when they differ: the first time a mailbox's is read, Quatrelle's once the work time
//! was set here (it's written to the mailbox, as it is to one that has none: Outlook never set
//! one); till then the mailbox's (Outlook set it, and colleagues see it), taken when it's the
//! first mailbox met, else each left as it is. After that each side is compared with what it was
//! when the two last agreed (`calendarLook.mailboxWork`): changed in Outlook alone, the mailbox's
//! is taken; changed here (or in both places), Quatrelle's is written. A change of clocks in one
//! zone alone moves one against the other and is a change of neither: nothing is taken nor
//! written.
//!
//! There's one work time for all of them: a change made here goes to every mailbox, but one
//! taken from a mailbox doesn't go to the others (their Outlook hours were never set here, and
//! may be another job's).
//!
//! What's written is written only over what was read (`seen`): a mailbox changed in Outlook
//! meanwhile isn't written, and its change, the newer, is taken; the other mailboxes, which may
//! have been given the change made here meanwhile, are read again and given the one taken, once.
//! What the server keeps after a write is agreed on as the work time it was given, however it
//! reads, so a server that stores hours its own way isn't written again and again. An answer to an
//! ask that's no longer the account's latest is let go.
//!
//! Each side keeps its hours in a time zone of its own (Outlook's are the mailbox's). The
//! mailbox's are moved into the work time's (this computer's, unless one was kept:
//! `work_time/zone.rs`), and Quatrelle's into the mailbox's to be written; where that takes them
//! past midnight, they're kept in their own zone instead: a mailbox's taken with its zone, which
//! the work time then keeps, and Quatrelle's written with the work time's (the mailbox's document
//! made again in it). A mailbox keeps one set of hours for all its days: days with hours of their
//! own give it [`Session::work_summary`].
//!
//! Nothing is written for a plain read: only a change made here, compared with what was agreed,
//! writes. A server that keeps none Quatrelle can read is said once per account and run, and the
//! work time set here stays.

use std::collections::{HashMap, HashSet};

use quatrelle_model::pim::work_hours::{WORK_TIME_UNREACHED, WorkHours, WorkPeriod, WorkZone};

use super::*;
use crate::AgreedWork;

/// How often a mailbox's work time is read again (with its calendar), to see what Outlook changed.
const READ_EVERY: i64 = 3600;

/// What the engine keeps of the mailboxes' work time while it runs.
#[derive(Debug, Default)]
pub(crate) struct WorkSync {
    /// When each account's mailbox was last asked, by account id (Unix seconds).
    pub(crate) read: HashMap<String, i64>,
    /// Each account's latest ask: its number and, when it was to write, the work time here (and
    /// its zone) that was given (agreed on once the mailbox says it was written).
    pub(crate) asked: HashMap<String, (u64, Option<AgreedWork>)>,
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
        self.ask_work(account, None, None);
    }

    /// Ask an account's mailbox for its work time, first writing `set` over `seen` when given:
    /// this ask is then the account's latest, the one whose answer is taken.
    fn ask_work(&mut self, account: &str, set: Option<WorkHours>, seen: Option<WorkHours>) {
        // A write's: the work time it gives the mailbox, agreed on once written.
        let wrote = set.as_ref().map(|_| AgreedWork {
            local: self.work_summary(),
            zone: self.prefs.calendar_look.work_zone.clone(),
            mailbox: WorkHours::default(),
        });
        let sync = &mut self.work_sync;
        sync.requests = sync.requests.wrapping_add(1);
        let request = sync.requests;
        sync.asked.insert(account.to_string(), (request, wrote));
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
        let Some((_, wrote)) = self.work_sync.asked.get(account).filter(|(r, _)| *r == request).cloned() else { return };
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
        let zone = self.prefs.calendar_look.work_zone.clone();
        let set_here = self.prefs.calendar_look.work_set;
        let Some(h) = work else {
            // None set in Outlook: Quatrelle's, in its zone, once it was set here.
            if set_here && !written && !refused {
                let set = WorkHours { periods: vec![local], zone: self.work_zone_now() };
                self.ask_work(account, Some(set), None);
            }
            return;
        };
        let Some(theirs) = h.periods.first().copied() else { return };
        let agree = |s: &mut Self, local: WorkPeriod, zone: Option<WorkZone>, h: WorkHours| {
            s.prefs.calendar_look.mailbox_work.insert(account.to_string(), AgreedWork { local, zone, mailbox: h });
        };
        // Quatrelle's, as the server keeps it: agreed, however it reads, as the work time it was
        // given; one changed since (taken from another mailbox, say) is given it in turn.
        if written {
            let given = wrote.map_or((local, zone.clone()), |w| (w.local, w.zone));
            agree(self, given.0, given.1.clone(), h);
            if given != (local, zone) {
                self.read_mailbox_work(account, true);
            }
            return;
        }
        // The mailbox's in the work time's zone; `None` past midnight there.
        let here = self.moved(theirs, &h.zone, None);
        if here == Some(local) {
            agree(self, local, zone, h);
            return;
        }
        let was = self.prefs.calendar_look.mailbox_work.get(account);
        let mailbox_changed = was.is_none_or(|w| w.mailbox != h);
        let local_changed = match was {
            // Met for the first time: Quatrelle's goes once it was set here.
            None => set_here,
            Some(w) => w.local != local || w.zone != zone,
        };
        if !local_changed || refused {
            if !mailbox_changed && !refused {
                // Each as it was, though they now differ (a change of clocks in one zone alone).
                return;
            }
            // Met for the first time when another mailbox's was: each keeps its own.
            let others = self.prefs.calendar_look.mailbox_work.keys().any(|a| a != account && self.keeps_work_time(a));
            if was.is_none() && others && !refused {
                agree(self, local, zone, h);
                return;
            }
            // Changed in Outlook alone (or since a write was asked): taken, in its own zone when
            // it can't be moved into the work time's.
            let (taken, zone) = match here {
                Some(p) => (p, zone),
                None => (theirs, Some(h.zone.clone())),
            };
            self.take_mailbox_work(taken, zone.clone());
            if refused {
                // A change made here gave way to one made in Outlook: the other mailboxes, which
                // may have been given it, are read again and given the one taken.
                agree(self, taken, zone, h);
                let others: Vec<String> = self.accounts.iter().map(|a| a.config.id.clone()).filter(|a| a != account).collect();
                for other in others {
                    self.read_mailbox_work(&other, true);
                }
            } else {
                // The other mailboxes keep theirs: as agreed with the work time taken.
                for (_, w) in self.prefs.calendar_look.mailbox_work.iter_mut().filter(|(a, _)| a.as_str() != account) {
                    (w.local, w.zone) = (taken, zone.clone());
                }
                agree(self, taken, zone, h);
            }
            self.notice("Work time taken from your mailbox", false);
            return;
        }
        // Changed here: Quatrelle's, in the mailbox's zone, or in its own when it can't be moved
        // there; written over the mailbox's as read.
        let set = match self.moved(local, &self.work_zone_now(), Some(&h.zone)) {
            Some(p) => WorkHours { periods: vec![p], zone: h.zone.clone() },
            None => WorkHours { periods: vec![local], zone: self.work_zone_now() },
        };
        self.ask_work(account, Some(set), Some(h));
    }

    /// The mailbox's work time made this computer's: its days, and its hours every day's, in
    /// `zone` (`None`: this computer's).
    fn take_mailbox_work(&mut self, p: WorkPeriod, zone: Option<WorkZone>) {
        let look = &mut self.prefs.calendar_look;
        look.work_days = p.days;
        (look.work_start, look.work_end) = (p.start, p.end);
        for h in look.day_hours.values_mut() {
            *h = crate::DayHours { start: p.start, end: p.end };
        }
        look.work_zone = zone;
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

#[cfg(test)]
mod tests;
