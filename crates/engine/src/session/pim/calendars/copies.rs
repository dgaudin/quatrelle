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

/// How a calendar ranks as the place of the copy a command means (the first the one meant).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::session) enum Rank {
    /// The account's own, which it may change.
    Own,
    /// Someone else's that the account may change.
    Writable,
    /// One the account may only read.
    ReadOnly,
}

/// How `calendar` ranks in `p` ([`Rank`]): one not listed goes by its id alone.
fn rank_of(p: &Pim, calendar: &str) -> Rank {
    match (p.owns(calendar), p.calendars.iter().any(|c| c.id == calendar && c.read_only)) {
        (_, true) => Rank::ReadOnly,
        (true, false) => Rank::Own,
        (false, false) => Rank::Writable,
    }
}

/// Whether `calendar` is the one `named` (by its id, or its name in any case), or none is named.
fn named_is(p: &Pim, calendar: &str, named: Option<&str>) -> bool {
    named.is_none_or(|n| calendar == n || p.calendars.iter().any(|c| c.id == calendar && c.name.eq_ignore_ascii_case(n.trim())))
}

/// The ranks of the calendars a copy is looked for in, the one meant first.
const RANKS: [Rank; 3] = [Rank::Own, Rank::Writable, Rank::ReadOnly];

/// What answers to a name that isn't any event's own ([`Session::by_name_without_start`]).
enum Answering<'a> {
    /// One appointment: its account and its place in that account's list.
    One(&'a str, usize),
    /// Several different ones: which is meant can't be told.
    Several,
    /// None.
    Nobody,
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

    /// The copy of the event `uid` in `calendar` of `account` (the one clicked in a calendar's
    /// view, or opened in its window), as a command naming that account and calendar finds it:
    /// a colleague's copy of a meeting the user also has is that one, not the user's. Either
    /// left empty names none ([`Session::find_event`]).
    pub fn find_event_copy(&self, account: &str, calendar: &str, uid: &str) -> Option<(&str, &StoredEvent)> {
        let account = Some(account).filter(|a| !a.trim().is_empty()).or(self.event_account.as_deref());
        let named = Some(calendar).filter(|c| !c.trim().is_empty()).or(self.event_calendar.as_deref());
        let (a, at) = self.find_index_named(account, named, uid)?;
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

    /// The occurrence of the meeting `uid` the user was invited to without its series, in a
    /// calendar of their own, where [`Session::find_event`] would look. `None` when there are
    /// several: which one is meant isn't known.
    pub(crate) fn lone_part(&self, uid: &str) -> Option<(&str, &StoredEvent)> {
        let named = self.event_calendar.as_deref();
        let lone = |p: &Pim, e: &StoredEvent| {
            e.event.uid == uid && e.event.recurrence_id.is_some() && named_is(p, &e.calendar, named) && rank_of(p, &e.calendar) == Rank::Own
        };
        self.pims_of(self.event_account.as_deref()).into_iter().find_map(|(a, p)| {
            let mut parts = p.events.iter().filter(|e| lone(p, e));
            let one = parts.next()?;
            parts.next().is_none().then_some((a, one))
        })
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
        self.find_index_named(account, self.event_calendar.as_deref(), uid)
    }

    /// As [`Session::find_event_index_in`], in the calendar `named` when there's one.
    fn find_index_named(&self, account: Option<&str>, named: Option<&str>, uid: &str) -> Option<(&str, usize)> {
        let exact = |e: &StoredEvent| e.event.uid == uid && e.event.recurrence_id.is_none();
        let pims = self.pims_of(account);
        for rank in RANKS {
            let hit = |p: &Pim, e: &StoredEvent| exact(e) && named_is(p, &e.calendar, named) && rank_of(p, &e.calendar) == rank;
            if let Some(found) = pims.iter().find_map(|(a, p)| p.events.iter().position(|e| hit(p, e)).map(|at| (*a, at))) {
                return Some(found);
            }
        }
        match self.by_name_without_start(&pims, named, uid) {
            Answering::One(a, at) => Some((a, at)),
            Answering::Several | Answering::Nobody => None,
        }
    }

    /// The calendars and address books a copy is looked for in: `account`'s alone when it names
    /// one of the user's accounts, else every account's, in the accounts' order.
    fn pims_of(&self, account: Option<&str>) -> Vec<(&str, &Pim)> {
        match account.filter(|a| self.account(a).is_some()) {
            Some(a) => self.pim.get_key_value(a).map(|(a, p)| (a.as_str(), p)).into_iter().collect(),
            None => self.pim_in_order(None),
        }
    }

    /// What answers to `uid`, no event's own name, as an appointment read from Exchange named
    /// without the start its name carries (`…#<start>`), or with one it no longer has: the
    /// same ranks, in the calendar the command names when it names one.
    ///
    /// A name carrying a start stands for an appointment whose start may have changed. A name
    /// without one is the meeting's own UID (its GOID) as other programs give it, and
    /// `calendar.events` gave the same with the start after it: only an appointment whose name
    /// carries a start answers to it. A series' own UID is its own name, found as such: never
    /// another appointment read from it, nor, a series gone, a colleague's copy of one (it was
    /// deleted for it once).
    ///
    /// Two different appointments answering (two starts): which one was meant can't be told, so
    /// nothing is guessed ([`Session::no_event`] says to give the full name). The same one in
    /// two calendars of a rank, two colleagues' copies of a meeting, is the first, as by its full
    /// name; a name carrying a start keeps refusing that, as it did.
    fn by_name_without_start<'a>(&'a self, pims: &[(&'a str, &'a Pim)], named: Option<&str>, uid: &str) -> Answering<'a> {
        let (base, bare) = match uid.split_once('#') {
            Some((base, _)) => (base, false),
            None => (uid, true),
        };
        if base.trim().is_empty() {
            return Answering::Nobody;
        }
        // A series' own name, kept by an occurrence of it here (its series gone, or not read
        // yet): the series is meant, never an appointment whose name carries it.
        if bare && pims.iter().any(|(_, p)| p.events.iter().any(|e| e.event.uid == uid)) {
            return Answering::Nobody;
        }
        for rank in RANKS {
            let mut found: Option<(&str, usize, &str)> = None;
            for &(account, p) in pims {
                for (at, e) in p.events.iter().enumerate() {
                    let name = e.event.uid.as_str();
                    if e.event.recurrence_id.is_some()
                        || name.split('#').next() != Some(base)
                        || (bare && !name.contains('#'))
                        || !named_is(p, &e.calendar, named)
                        || rank_of(p, &e.calendar) != rank
                    {
                        continue;
                    }
                    match found {
                        Some((_, _, first)) if bare && first == name => {}
                        Some(_) => return Answering::Several,
                        None => found = Some((account, at, name)),
                    }
                }
            }
            if let Some((account, at, _)) = found {
                return Answering::One(account, at);
            }
        }
        Answering::Nobody
    }

    /// How `calendar` of `account` ranks as the place of a meeting's copy ([`Rank`]): the
    /// calendar's search lists a meeting once, its best-ranked copy.
    pub(in crate::session) fn copy_rank(&self, account: &str, calendar: &str) -> Rank {
        self.pim.get(account).map_or(Rank::ReadOnly, |p| rank_of(p, calendar))
    }

    /// The refusal of a command naming an event by `uid` that finds none: several different
    /// appointments answering to a name given without its start are told apart by their full
    /// names, as `calendar.events` gives them; else there's no such event.
    pub(crate) fn no_event(&self, uid: &str) -> CmdError {
        let pims = self.pims_of(self.event_account.as_deref());
        if !uid.contains('#') && matches!(self.by_name_without_start(&pims, self.event_calendar.as_deref(), uid), Answering::Several) {
            return CmdError::Params(format!(
                "several appointments answer to `{uid}`: name the one meant by its uid as calendar.events gives it (`{uid}#<start>`)"
            ));
        }
        CmdError::Params(format!("no event `{uid}`"))
    }

    /// The calendars of `account` whose copies of a meeting (those `of` takes) an answer goes on:
    /// the one the command names, else those of the user's own that have one. Never one the user
    /// may only read (the server refused the answer there at every sync), nor a colleague's the
    /// user may change: the meeting is that colleague's to answer
    /// ([`Session::not_ones_own_refusal`]).
    pub(crate) fn calendars_answered(&self, account: &str, of: impl Fn(&StoredEvent) -> bool) -> Vec<String> {
        let Some(p) = self.pim.get(account) else { return Vec::new() };
        let named = self.event_calendar.as_deref();
        let mut ids: Vec<String> = p
            .events
            .iter()
            .filter(|e| of(e) && named_is(p, &e.calendar, named) && rank_of(p, &e.calendar) == Rank::Own)
            .map(|e| e.calendar.clone())
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    /// Whether `calendar` of `account` is the user's own ([`Pim::owns`]).
    pub fn calendar_is_mine(&self, account: &str, calendar: &str) -> bool {
        self.pim.get(account).map_or_else(|| quatrelle_model::pim::kept_with_own(calendar), |p| p.owns(calendar))
    }

    /// Whether `e`, in one of `account`'s calendars, is a guest's copy of a meeting the user
    /// organizes: the one a colleague's calendar opened here has. Acted on, it's that copy alone
    /// that changes or goes, as Outlook acts on the item clicked: never the meeting, nor are its
    /// guests told. (A meeting made here in that calendar and not on its server yet isn't one: its
    /// guests are still to invite.)
    pub fn guests_copy(&self, account: &str, e: &StoredEvent) -> bool {
        e.event.organizer.as_ref().is_some_and(|o| self.is_my_address(super::super::invite::without_mailto(&o.email)))
            && self.pim.get(account).is_some_and(|p| p.guests_copy(e))
    }

    /// A guest's copy ([`Session::guests_copy`]) changed from `was` to `e`: its guests stay those
    /// the user's own copy has. Refused with others, rather than kept where nobody is told.
    pub(crate) fn same_guests(&self, was: &CalEvent, e: &mut CalEvent) -> Result<(), CmdError> {
        let named = |e: &CalEvent| -> std::collections::BTreeSet<String> {
            let emails = e.attendees.iter().map(|a| super::super::invite::without_mailto(&a.email).to_ascii_lowercase());
            emails.filter(|a| !self.is_my_address(a)).collect()
        };
        if named(was) != named(e) {
            return Err(CmdError::Params("this is a guest's copy of your meeting: change its guests in your own calendar".into()));
        }
        e.attendees = was.attendees.clone();
        Ok(())
    }

    /// The user's own copy of the meeting `uid` they organize, when `calendar` of `account` has a
    /// guest's ([`Session::guests_copy`]): its account and it, in any of their accounts, by its
    /// name, else (an Exchange appointment's name carries its start) the only one of the meeting.
    pub fn ones_own_copy(&self, account: &str, calendar: &str, uid: &str) -> Option<(&str, &StoredEvent)> {
        let (_, theirs) = self.find_event_copy(account, calendar, uid).filter(|(a, e)| self.guests_copy(a, e))?;
        let uid = theirs.event.uid.as_str();
        let own = |exact: bool| {
            let mut found = self.pim_in_order(Some(account)).into_iter().flat_map(|(a, p)| {
                p.events
                    .iter()
                    .filter(move |e| {
                        e.event.recurrence_id.is_none()
                            && if exact { e.event.uid == uid } else { quatrelle_model::pim::same_meeting(&e.event.uid, uid) }
                            && p.owns(&e.calendar)
                            // Not the copy of another account invited to it: a guest's too.
                            && self.is_organizer_in(a, &e.event)
                    })
                    .map(move |e| (a, e))
            });
            let first = found.next();
            if exact || found.next().is_none() { first } else { None }
        };
        own(true).or_else(|| own(false)).filter(|(a, e)| self.organizes_in(a, &e.event))
    }

    /// The refusal of an answer to a meeting in `calendar` of `account`, a colleague's the user may
    /// change: it's that colleague's to give. `None` in the user's own.
    pub(crate) fn not_ones_own_refusal(&self, account: &str, calendar: &str) -> Option<CmdError> {
        if self.calendar_is_mine(account, calendar) {
            return None;
        }
        let named = self.pim.get(account).and_then(|p| p.calendars.iter().find(|c| c.id == calendar)).map(|c| c.name.trim());
        let name = named.filter(|n| !n.is_empty()).unwrap_or(calendar);
        Some(CmdError::Params(format!("{name} isn't your calendar: a meeting there isn't yours to answer")))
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
