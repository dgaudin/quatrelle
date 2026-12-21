// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The work time an Exchange or Microsoft 365 mailbox keeps (the one Outlook set, which
//! colleagues see), kept in step with Quatrelle's; and a CalDAV server's (RFC 7953's
//! `calendar-availability` on the user's inbox, which Nextcloud's settings set and its free/busy
//! times follow), alike.
//!
//! What wins when they differ: the first time a mailbox's is read, always the mailbox's (Outlook
//! set it, and colleagues see it), taken when it's the first mailbox met, else each left as it is;
//! Quatrelle's is written only to a mailbox that keeps none. After that each side is compared with what it was
//! //! when the two last agreed (`calendarLook.mailboxWork`): changed in Outlook alone, the mailbox's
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
//! own give it [`Session::work_summary`], and are compared as that; one taken from a mailbox keeps
//! them within its hours (`work_time/days.rs`). A calendar server keeps each day's own
//! ([`Session::work_periods`]): given and taken as they are, and compared by
//! [`WorkHours::same`] (its zone's changes of clocks are worked out for the year it's read in, so
//! a read on 31 December is the one on 1 January). Hours given to a calendar server that has
//! none are in this computer's zone by its IANA name. One it keeps that Quatrelle can't hold as a
//! work week (a holiday in it) is left as it is (`net`'s `dav/availability.rs`).
//!
//! Nothing is written for a plain read: only a change made here, compared with what was agreed,
//! writes. A server that keeps none Quatrelle can read (refuses it, keeps one that can't be read,
//! or takes one written and reads back none) is said once, the first time, and the work time set
//! here stays: kept with the account's calendars (`Pim::work_time_unkept`), it's let be for a
//! week, whatever asks, then asked again, or at once when the account's settings change, saying
//! nothing. One not reached, or failing for a while, is asked again with the next sync. A
//! calendar server that doesn't schedule (Radicale: it says no `calendar-auto-schedule`) has no
//! inbox to keep one on, and is never asked.
//!
//! Reading what a server keeps and writing over it are two requests, not one: a change made
//! there (in Outlook, in Nextcloud's settings) in the moment between them is written over. None
//! of the three protocols writes on a condition for this (EWS's configuration item is written
//! without its change key, Graph's mailbox settings take no `If-Match`, a `PROPPATCH` none), the
//! moment is a fraction of a second against changes made by hand, and what's there is read again
//! after every write: what's lost is that one change, never a document Quatrelle can't read,
//! which is never written over.

use std::collections::{HashMap, HashSet};

use quatrelle_model::pim::work_hours::{WORK_TIME_UNREACHED, WorkHours, WorkPeriod, WorkZone};

use super::*;
use crate::AgreedWork;

/// How often a mailbox's work time is read again (with its calendar), to see what Outlook changed.
const READ_EVERY: i64 = 3600;
/// How long a server found to keep no work time Quatrelle can read is let be.
const ASK_UNKEPT_EVERY: i64 = 7 * 86_400;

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
    /// The accounts whose server was said to keep no work time Quatrelle can read, this run
    /// (for one whose calendars can't be saved, where that's kept).
    pub(crate) said: HashSet<String>,
}

impl Session {
    /// Whether an account's server keeps a work time Quatrelle keeps in step: Exchange's, through
    /// EWS; Microsoft 365's, through Graph; a CalDAV server's that schedules, on the user's inbox
    /// (one that has none is said once, and the work time set here stays).
    pub(crate) fn keeps_work_time(&self, account: &str) -> bool {
        self.server_schedules(account) || (self.dav_lists_rooms(account) && self.pim.get(account).is_some_and(|p| p.auto_schedule))
    }

    /// When the account's server was found to keep no work time Quatrelle can read, if it was.
    fn work_unkept(&self, account: &str) -> Option<i64> {
        self.pim.get(account).and_then(|p| p.work_time_unkept)
    }

    /// Keep with the account's calendars when its server was found to keep no work time
    /// Quatrelle can read (`None`: it keeps one, or answered as one that can).
    fn set_work_unkept(&mut self, account: &str, at: Option<i64>) {
        if self.work_unkept(account) == at {
            return;
        }
        self.pim_mut(account).work_time_unkept = at;
        self.write_pim(account);
    }

    /// The account's settings changed: a server found to keep no work time is asked again with
    /// the next sync (it may be another server now), saying nothing.
    pub(crate) fn work_settings_changed(&mut self, account: &str) {
        self.work_sync.read.remove(account);
        if self.work_unkept(account).is_some() {
            self.set_work_unkept(account, Some(0));
        }
    }

    /// Quatrelle's days and hours as `account`'s server keeps them: each day's own (CalDAV), or
    /// one set for all (Exchange's mailbox: [`Session::is_exchange`]).
    fn work_as_kept(&self, account: &str) -> Vec<WorkPeriod> {
        if self.is_exchange(account) { vec![self.work_summary()] } else { self.work_periods() }
    }

    /// The zone the work hours are written in: where they're kept; for a server that knows zones
    /// by their IANA names (CalDAV), this computer's by its own.
    fn zone_to_write(&self, account: &str) -> WorkZone {
        match &self.prefs.calendar_look.work_zone {
            None if !self.is_exchange(account) => WorkZone { name: Some(self.clock.local_zone().id()), ..self.local_work_zone() },
            _ => self.work_zone_now(),
        }
    }

    /// Read an account's work time from its mailbox, when it keeps one and it wasn't asked in the
    /// last hour (or `now`). Not while working offline, nor within a week of finding its server
    /// keeps none Quatrelle can read, whatever asks (a clock put back since lets it be asked).
    pub(crate) fn read_mailbox_work(&mut self, account: &str, now: bool) {
        if !self.keeps_work_time(account) || self.prefs.work_offline {
            return;
        }
        if self.work_unkept(account).is_some_and(|t| (0..ASK_UNKEPT_EVERY).contains(&self.clock.now.saturating_sub(t))) {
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
            each_day: self.work_as_kept(account),
            zone: self.prefs.calendar_look.work_zone.clone(),
            mailbox: WorkHours::default(),
        });
        let sync = &mut self.work_sync;
        sync.requests = sync.requests.wrapping_add(1);
        let request = sync.requests;
        sync.asked.insert(account.to_string(), (request, wrote));
        self.jobs.push(Job::WorkTime { account: account.to_string(), request, set, seen });
    }

    /// The work time changed here: it now wins over a server's met for the first time, and each
    /// server that keeps one is read, to be written over; a mailbox only when its one set of
    /// hours ([`Session::work_summary`]) changed with it.
    pub(crate) fn work_time_changed(&mut self, summary_changed: bool) {
        self.prefs.calendar_look.work_set = true;
        let ids: Vec<String> = self.accounts.iter().map(|a| a.config.id.clone()).collect();
        for id in ids {
            if summary_changed || !self.is_exchange(&id) {
                self.read_mailbox_work(&id, true);
            }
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
        // Asked to write, not written: the server's changed since it was read (in Outlook, say).
        // What it says now is the newer: taken, never written over straight away.
        let refused = wrote.is_some() && !written;
        // As the server keeps them: each day's own hours (CalDAV), or one set for all (Exchange).
        let each_day = !self.is_exchange(account);
        let (summary, local) = (self.work_summary(), self.work_as_kept(account));
        let zone = self.prefs.calendar_look.work_zone.clone();
        let set_here = self.prefs.calendar_look.work_set;
        let Some(h) = work else {
            // Written, and read back as none: a server that keeps none Quatrelle can use, not
            // written again and again.
            if written {
                self.work_unread(account, "the work time written was read back as none");
                return;
            }
            self.set_work_unkept(account, None);
            // None set there: Quatrelle's, in its zone, once it was set here.
            if set_here && !refused {
                let set = WorkHours { periods: local, zone: self.zone_to_write(account) };
                self.ask_work(account, Some(set), None);
            }
            return;
        };
        self.set_work_unkept(account, None);
        // Exchange's one set of hours (its first, should it give more); a calendar server's all.
        let theirs: Vec<WorkPeriod> = h.periods.iter().take(if each_day { h.periods.len() } else { 1 }).copied().collect();
        if theirs.is_empty() {
            return;
        }
        // Quatrelle's side as agreed: its one set of hours, and as the server keeps it.
        let agree = |s: &mut Self, (local, each_day): (WorkPeriod, Vec<WorkPeriod>), zone: Option<WorkZone>, h: WorkHours| {
            s.prefs.calendar_look.mailbox_work.insert(account.to_string(), AgreedWork { local, each_day, zone, mailbox: h });
        };
        // Quatrelle's, as the server keeps it: agreed, however it reads, as the work time it was
        // given; one changed since (taken from another server, say) is given it in turn.
        if written {
            let (given, as_kept, given_zone) = wrote.map_or_else(|| (summary, local.clone(), zone.clone()), |w| (w.local, w.each_day, w.zone));
            let since = (&as_kept, &given_zone) != (&local, &zone);
            agree(self, (given, as_kept), given_zone, h);
            if since {
                self.read_mailbox_work(account, true);
            }
            return;
        }
        // The server's in the work time's zone; `None` when any goes past midnight there.
        let here: Option<Vec<WorkPeriod>> = theirs.iter().map(|p| self.moved(*p, &h.zone, None)).collect();
        if here.as_ref() == Some(&local) {
            agree(self, (summary, local), zone, h);
            return;
        }
        let was = self.prefs.calendar_look.mailbox_work.get(account);
        // A calendar server's zone is known by its name, its changes of clocks worked out for the
        // year it was read in: the same across New Year. Exchange's are its own text, as it is.
        let mailbox_changed = was.is_none_or(|w| if each_day { !w.mailbox.same(&h) } else { w.mailbox != h });
        let local_changed = match was {
            // Met for the first time: never written over, whatever was set here before the
            // mailbox was known; the mailbox is taken, or each keeps its own.
            None => false,
            // One agreed before days had their own hours: as the one set it held.
            Some(w) => {
                (if w.each_day.is_empty() { std::slice::from_ref(&w.local) } else { w.each_day.as_slice() }) != local.as_slice() || w.zone != zone
            }
        };
        if !local_changed || refused {
            if !mailbox_changed && !refused {
                // Each as it was, though they now differ (a change of clocks in one zone alone).
                return;
            }
            // Met for the first time when another server's was: each keeps its own.
            let others = self.prefs.calendar_look.mailbox_work.keys().any(|a| a != account && self.keeps_work_time(a));
            if was.is_none() && others && !refused {
                agree(self, (summary, local), zone, h);
                return;
            }
            // Changed there alone (or since a write was asked): taken, in its own zone when it
            // can't be moved into the work time's.
            let (taken, zone) = match here {
                Some(p) => (p, zone),
                None => (theirs, Some(h.zone.clone())),
            };
            self.take_work(&taken, !each_day);
            self.prefs.calendar_look.work_zone = zone.clone();
            // As this server keeps it now (a mailbox's one set of hours: the days' own, moved).
            let kept = (self.work_summary(), self.work_as_kept(account));
            if refused {
                // A change made here gave way to one made there: the other servers, which may have
                // been given it, are read again and given the one taken.
                agree(self, kept, zone, h);
                let others: Vec<String> = self.accounts.iter().map(|a| a.config.id.clone()).filter(|a| a != account).collect();
                for other in others {
                    self.read_mailbox_work(&other, true);
                }
            } else {
                // The other servers keep theirs: as agreed with the work time taken, each as it
                // keeps it.
                let others: Vec<String> = self.prefs.calendar_look.mailbox_work.keys().filter(|a| a.as_str() != account).cloned().collect();
                for other in others {
                    let (summary, as_kept) = (self.work_summary(), self.work_as_kept(&other));
                    if let Some(w) = self.prefs.calendar_look.mailbox_work.get_mut(&other) {
                        (w.local, w.each_day, w.zone) = (summary, as_kept, zone.clone());
                    }
                }
                agree(self, kept, zone, h);
            }
            if each_day {
                self.notice("Work time taken from your calendar server", false);
            } else {
                self.notice("Work time taken from your mailbox", false);
            }
            return;
        }
        // Changed here: Quatrelle's, in the server's zone, or in its own when it can't be moved
        // there; written over the server's as read.
        let now_zone = self.work_zone_now();
        let moved: Option<Vec<WorkPeriod>> = local.iter().map(|p| self.moved(*p, &now_zone, Some(&h.zone))).collect();
        let set = match moved {
            Some(periods) => WorkHours { periods, zone: h.zone.clone() },
            None => WorkHours { periods: local, zone: self.zone_to_write(account) },
        };
        self.ask_work(account, Some(set), Some(h));
    }

    /// A mailbox's work time that couldn't be read or written. Its server not reached (offline, a
    /// connection that failed, a server failing for a while): asked again with the next sync. Else
    /// its server keeps none Quatrelle can read: kept so, said the first time only, and the work
    /// time set here stays.
    fn work_unread(&mut self, account: &str, error: &str) {
        if error.starts_with(WORK_TIME_UNREACHED) {
            log::info!("{account}: the mailbox's work time: {error}");
            self.work_sync.read.remove(account);
            return;
        }
        log::warn!("{account}: the mailbox's work time can't be kept in step: {error}");
        let known = self.work_unkept(account).is_some();
        self.set_work_unkept(account, Some(self.clock.now));
        if known || !self.work_sync.said.insert(account.to_string()) {
            return;
        }
        let email = self.account(account).map(|a| a.config.email.clone()).unwrap_or_default();
        self.notice_with("The server of {account} keeps no work time we can read: the one set here stays", &[("account", &email)], false);
    }
}

#[cfg(test)]
mod tests;
