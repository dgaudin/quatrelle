// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Which copy of an event a command naming it by its UID means. A meeting is under one UID in
//! the user's calendar and in each colleague's calendar opened here that has it, and in each of
//! the user's accounts it's in (upstream #429). The copy meant is the one of the account the
//! command names, in the calendar it names when it names one; else the account's own, then one
//! of a calendar the user may change (a colleague's who made the user an editor), and only then
//! one the user may only read, as Outlook changes the user's own copy. A colleague's read-only
//! copy taken while the user's own was there was changed here, refused by the server at every
//! sync, and never put back.

use quatrelle_model::pim::Pim;

use super::*;

/// How a calendar ranks as the place of the copy a command means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rank {
    /// The account's own, which it may change.
    Own,
    /// Someone else's that the account may change.
    Writable,
    /// One the account may only read.
    ReadOnly,
}

/// How `calendar` ranks in `p` ([`Rank`]): one not listed goes by its id alone.
fn rank_of(p: &Pim, calendar: &str) -> Rank {
    let info = p.calendars.iter().find(|c| c.id == calendar);
    let own = own_calendar(calendar) && !info.is_some_and(|c| c.not_own);
    match (own, info.is_some_and(|c| c.read_only)) {
        (_, true) => Rank::ReadOnly,
        (true, false) => Rank::Own,
        (false, false) => Rank::Writable,
    }
}

/// Whether `calendar` is the one `named` (by its id, or its name in any case), or none is named.
fn named_is(p: &Pim, calendar: &str, named: Option<&str>) -> bool {
    named.is_none_or(|n| calendar == n || p.calendars.iter().any(|c| c.id == calendar && c.name.eq_ignore_ascii_case(n.trim())))
}

impl Session {
    /// The event (master, not an instance) with a uid, and its account: the copy of the account
    /// the command running names (its `account`), when two of the user's accounts each have one,
    /// in the calendar it names (its `calendar`), else the one [`Session::find_event_index_in`]
    /// takes.
    pub fn find_event(&self, uid: &str) -> Option<(&str, &StoredEvent)> {
        let (account, at) = self.find_event_index_in(self.event_account.as_deref(), uid)?;
        Some((account, self.pim.get(account)?.events.get(at)?))
    }

    /// The event with a uid in `account` alone when it names one of the user's accounts, else
    /// the first account's that has it, in the accounts' order: a meeting one of the user's
    /// accounts organizes and another is invited to is in both accounts' calendars, each copy
    /// its own (upstream #429).
    pub fn find_event_in(&self, account: Option<&str>, uid: &str) -> Option<(&str, &StoredEvent)> {
        let (a, at) = self.find_event_index_in(account, uid)?;
        Some((a, self.pim.get(a)?.events.get(at)?))
    }

    /// Each account's calendars and address books, `first`'s first, then in the accounts' order
    /// (the map's own order changes from run to run), then any left, by name.
    pub(crate) fn pim_in_order(&self, first: Option<&str>) -> Vec<(&str, &Pim)> {
        let mut out: Vec<(&str, &Pim)> = Vec::with_capacity(self.pim.len());
        let ids = first.into_iter().chain(self.accounts.iter().map(|a| a.config.id.as_str()));
        for id in ids {
            if let Some((a, p)) = self.pim.get_key_value(id)
                && !out.iter().any(|(x, _)| *x == a.as_str())
            {
                out.push((a.as_str(), p));
            }
        }
        let mut rest: Vec<(&str, &Pim)> = self.pim.iter().map(|(a, p)| (a.as_str(), p)).filter(|(a, _)| !out.iter().any(|(x, _)| x == a)).collect();
        rest.sort_by(|x, y| x.0.cmp(y.0));
        out.extend(rest);
        out
    }

    /// Where the event a dialog names is: its account and its place in that account's list.
    ///
    /// An appointment read from Exchange carries its start after a `#` in its UID (several items
    /// can share a series' UID), and that start changes when the appointment moves. A dialog
    /// opened before a sync therefore still names the old one, and asking for it by that name
    /// gave "no event `…`" while the appointment was there all along: the name without its start
    /// finds it again, as long as only one appointment answers to it.
    ///
    /// A meeting is under one UID in the user's calendar and in each colleague's shared calendar
    /// that has it: the user's own copy is the one meant, then one the user may change, then one
    /// the user may only read ([`Rank`]); the calendar the command names, when it names one.
    /// When two of the user's accounts each have a copy, the one of `account` is the one meant
    /// (upstream #429): `find_event_in`.
    pub(in crate::session) fn find_event_index(&self, uid: &str) -> Option<(&str, usize)> {
        self.find_event_index_in(self.event_account.as_deref(), uid)
    }

    /// As [`Session::find_event_index`], in `account`'s calendars alone when it names one of
    /// the user's accounts, else the first account's that has it, in the accounts' order. The
    /// account named without the copy (deleted already, a second click, a calendar not read
    /// yet) finds nothing: another account's copy of the same meeting, the organizer's, was
    /// deleted or changed in its place, its guests told.
    pub(in crate::session) fn find_event_index_in(&self, account: Option<&str>, uid: &str) -> Option<(&str, usize)> {
        let named = self.event_calendar.as_deref();
        let exact = |e: &StoredEvent| e.event.uid == uid && e.event.recurrence_id.is_none();
        let pims: Vec<(&str, &Pim)> = match account.filter(|a| self.account(a).is_some()) {
            Some(a) => self.pim.get_key_value(a).map(|(a, p)| (a.as_str(), p)).into_iter().collect(),
            None => self.pim_in_order(None),
        };
        let ranks = [Rank::Own, Rank::Writable, Rank::ReadOnly];
        for rank in ranks {
            let hit = |p: &Pim, e: &StoredEvent| exact(e) && named_is(p, &e.calendar, named) && rank_of(p, &e.calendar) == rank;
            if let Some(found) = pims.iter().find_map(|(a, p)| p.events.iter().position(|e| hit(p, e)).map(|at| (*a, at))) {
                return Some(found);
            }
        }
        // Only a name carrying its start (`…#<start>`) stands for an appointment whose start
        // may have changed: a series' own UID named every appointment read from it, and the
        // lone occurrence of a series gone found (and deleted) a colleague's copy of one.
        let (base, _) = uid.split_once('#')?;
        for rank in ranks {
            let mut found: Option<(&str, usize)> = None;
            for &(account, p) in &pims {
                for (at, e) in p.events.iter().enumerate() {
                    if e.event.recurrence_id.is_some()
                        || e.event.uid.split('#').next() != Some(base)
                        || !named_is(p, &e.calendar, named)
                        || rank_of(p, &e.calendar) != rank
                    {
                        continue;
                    }
                    // Two of them: which one the dialog meant can't be told, so nothing is guessed.
                    if found.is_some() {
                        return None;
                    }
                    found = Some((account, at));
                }
            }
            if found.is_some() {
                return found;
            }
        }
        None
    }

    /// The calendars of `account` whose copies of a meeting (those `of` takes) an answer goes on:
    /// the one the command names, else those of the user's own that have one, else those of
    /// calendars the user may change; never one the user may only read (the server refused the
    /// answer there at every sync).
    pub(crate) fn calendars_answered(&self, account: &str, of: impl Fn(&StoredEvent) -> bool) -> Vec<String> {
        let Some(p) = self.pim.get(account) else { return Vec::new() };
        let named = self.event_calendar.as_deref();
        for rank in [Rank::Own, Rank::Writable] {
            let mut ids: Vec<String> = p
                .events
                .iter()
                .filter(|e| of(e) && named_is(p, &e.calendar, named) && rank_of(p, &e.calendar) == rank)
                .map(|e| e.calendar.clone())
                .collect();
            ids.sort_unstable();
            ids.dedup();
            if !ids.is_empty() {
                return ids;
            }
        }
        Vec::new()
    }

    /// The refusal of a change to an appointment in `calendar` of `account`, one the user may
    /// only read, saying whose it is; `None` when it may be changed. Refused before anything
    /// changes here: a change kept here that the server refuses is nothing but trouble.
    pub(crate) fn read_only_refusal(&self, account: &str, calendar: &str) -> Option<CmdError> {
        self.read_only_said(account, calendar, "this appointment can't be changed there")
    }

    /// [`Session::read_only_refusal`], saying `what` can't be done there.
    fn read_only_said(&self, account: &str, calendar: &str, what: &str) -> Option<CmdError> {
        let c = self.pim.get(account)?.calendars.iter().find(|c| c.id == calendar && c.read_only)?;
        let name = Some(c.name.trim()).filter(|n| !n.is_empty()).unwrap_or(calendar);
        Some(CmdError::Params(match quatrelle_model::pim::shared_calendar_owner(calendar) {
            Some(_) => format!("{name}'s calendar is read-only for you: {what}"),
            None => format!("{name} is read-only: {what}"),
        }))
    }

    /// The refusal of `what` for the meeting `uid` when the copy a command finds of it
    /// ([`Session::find_event_index`]) is in a calendar the user may only read; `None` when there's
    /// none, or it may be changed. What finds only the user's own copies (forwarding) says so of a
    /// meeting in a colleague's read-only calendar alone, rather than "no meeting".
    pub(crate) fn read_only_copy(&self, uid: &str, what: &str) -> Option<CmdError> {
        let (account, at) = self.find_event_index(uid)?;
        let calendar = &self.pim.get(account)?.events.get(at)?.calendar;
        self.read_only_said(account, calendar, what)
    }
}
