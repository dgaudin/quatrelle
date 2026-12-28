// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Moving appointments (the calendar's drag and drop): the whole event, or one occurrence of a
//! recurring one, which becomes an instance of its own (`RECURRENCE-ID`, RFC 5545 §3.8.4.4);
//! and how the guests of a meeting the user organizes hear of a change.
//!
//! Who tells the guests depends on where the calendar lives. Exchange sends meeting updates
//! itself when asked to (EWS `SendToAllAndSaveCopy`, as Outlook's "Send update"; Microsoft 365
//! always does on a change), so for those accounts the change is marked `notify` and the next
//! sync carries it — mailing a `REQUEST` from here as well would invite everyone twice. Anywhere
//! else (CalDAV, a calendar kept on this computer) the `REQUEST` goes by mail, with its
//! `SEQUENCE` raised, as it always has.

use super::super::invite::Mine;
use super::*;

impl Session {
    /// Whether the user organizes this event, from any of their accounts, and it has guests to
    /// tell ([`Session::organizes_in`] for one account's copy).
    pub fn organizes(&self, e: &CalEvent) -> bool {
        self.has_guests(e) && e.organizer.as_ref().is_some_and(|o| self.is_my_address(&o.email))
    }

    /// Whether `account`'s copy of this event is the user's to organize, with guests to tell: not
    /// that of an account invited by another of theirs, which is a guest's.
    pub fn organizes_in(&self, account: &str, e: &CalEvent) -> bool {
        self.has_guests(e) && self.is_organizer_in(account, e)
    }

    /// Whether `account`'s copy of this event is the user's to organize, guests or not.
    pub fn is_organizer_in(&self, account: &str, e: &CalEvent) -> bool {
        self.mine(account).organizes(e)
    }

    /// Whether `account` has a copy of a meeting someone else organizes, another of the user's
    /// accounts too when this one is invited. `SEQUENCE` is the organizer's
    /// revision number (RFC 5545 §3.8.7.4): the user's changes to such a copy leave it as sent,
    /// else the organizer's next update would be judged older and ignored.
    pub(crate) fn organized_by_other(&self, account: &str, e: &CalEvent) -> bool {
        e.organizer.as_ref().is_some_and(|o| !o.email.trim().is_empty()) && !self.mine(account).organizes(e)
    }

    /// The user's meeting moved from `old` to `e` (its start, end, all day or repetition): its
    /// guests are asked to answer again, in the copy and so in the update sent; the user's own
    /// place never changes. A guest's copy of someone else's meeting asks no one.
    pub(super) fn guests_answer_again(mine: &Mine, old: &CalEvent, e: &mut CalEvent) {
        if mine.organizes(e) && ical::moved_for_guests(old, e) {
            ical::ask_guests_again(e, mine.of(e).to_vec().as_slice());
        }
    }

    /// Whether an event has someone to tell: an attendee with an address that isn't its
    /// organizer's. Exchange lists the organizer among the attendees, so an appointment the user
    /// made alone can come back with the user as its one attendee: nobody's meeting to announce
    /// (asked to send it, the server refuses for want of recipients). Another of the user's
    /// accounts is a guest like any other: left out, a meeting with no one else was saved and its
    /// invitation never sent.
    pub fn has_guests(&self, e: &CalEvent) -> bool {
        self.guests_to_tell(e).next().is_some()
    }

    /// The guests of `e` to tell, as [`Session::has_guests`] counts them.
    pub(crate) fn guests_to_tell<'a>(&self, e: &'a CalEvent) -> impl Iterator<Item = &'a quatrelle_model::ical::Attendee> + use<'a> {
        let organizer = e.organizer.as_ref().map(|o| super::super::invite::without_mailto(&o.email).to_ascii_lowercase());
        let theirs = |a: &AccountState| organizer.as_ref().is_some_and(|o| self.addresses_in(&a.config.id).contains(o));
        let mut own: Vec<String> = self.accounts.iter().filter(|a| theirs(a)).flat_map(|a| self.addresses_in(&a.config.id)).collect();
        // Organized by no account here, or by no one said: none of the user's is someone to tell.
        if own.is_empty() {
            own = self.my_addresses();
        }
        e.attendees.iter().filter(move |a| {
            let email = super::super::invite::without_mailto(&a.email);
            email.contains('@') && !own.iter().any(|o| o.eq_ignore_ascii_case(email))
        })
    }

    /// Whether this address is one of the accounts'.
    pub(crate) fn is_my_address(&self, email: &str) -> bool {
        !email.trim().is_empty()
            && self.accounts.iter().any(|a| a.config.email.eq_ignore_ascii_case(email) || a.config.username.eq_ignore_ascii_case(email))
    }

    /// Whether an account's server tells the guests of a change itself (Exchange, on-premises
    /// or Microsoft 365), so that nothing is mailed from here.
    pub fn server_tells_guests(&self, account: &str) -> bool {
        self.account(account).is_some_and(|a| a.config.ews.is_some() || a.config.graph.is_some())
    }

    /// Whether an account's server cancels one occurrence of the user's own series with its
    /// guests as it deletes that occurrence, as it does a whole meeting: Microsoft 365 (Graph)
    /// as it deletes its instance; Exchange on premises and grommunio (EWS) when asked to, as
    /// it deletes the occurrence's item ([`Pim::cancel_occurrences`]). Nothing is mailed from
    /// here then.
    pub fn server_cancels_occurrences(&self, account: &str) -> bool {
        self.account(account).is_some_and(|a| a.config.graph.is_some() || a.config.ews.is_some())
    }

    /// Whether one occurrence of a recurring event in this account can be changed on its own.
    /// Every calendar can keep an instance of its own: Microsoft 365 (Graph) reads a series'
    /// changed occurrences with it and changes an occurrence's own instance, so a moved
    /// occurrence stays where it was put.
    pub fn occurrence_moves(&self, _account: &str) -> bool {
        true
    }

    /// Move an event to `start`..`end` (in the event's own times: an all-day event's are UTC
    /// midnights), or one occurrence of a recurring one (`occurrence`: the start its rule gives
    /// that occurrence). `send`: the guests of a meeting the user organizes hear of it. Undo puts
    /// it back.
    pub fn move_event(&mut self, uid: &str, occurrence: Option<i64>, start: i64, end: i64, send: bool) -> CmdResult {
        self.move_event_to(uid, occurrence, start, end, send, true)
    }

    /// Undo's half of [`Session::move_event`]: back where it was, without remembering again.
    pub(crate) fn move_event_back(&mut self, uid: &str, occurrence: Option<i64>, start: i64, end: i64, send: bool) -> CmdResult {
        self.move_event_to(uid, occurrence, start, end, send, false)
    }

    fn move_event_to(&mut self, uid: &str, occurrence: Option<i64>, start: i64, end: i64, send: bool, remember: bool) -> CmdResult {
        let (account, calendar, before) =
            self.find_event(uid).map(|(a, e)| (a.to_string(), e.calendar.clone(), e.event.clone())).ok_or_else(|| self.no_event(uid))?;
        let real = before.uid.clone();
        let guests = self.find_event(uid).is_some_and(|(a, e)| self.guests_copy(a, e));
        // Its copy in this calendar alone: a colleague's calendar opened here has its own.
        let here = |e: &StoredEvent| e.calendar == calendar && e.event.uid == real;
        // One occurrence of a series: an instance of its own. (An occurrence asked of an event
        // that doesn't recur is the event itself.)
        let was = match occurrence.filter(|_| ical::is_series(&before)) {
            Some(at) => {
                let instance = self.pim.get(&account).and_then(|p| p.events.iter().find(|e| here(e) && e.event.recurrence_id == Some(at)));
                let (old_start, old_end) = instance.map_or((at, at + (before.end - before.start)), |e| (e.event.start, e.event.end));
                self.update_occurrence(&real, at, |e| {
                    e.start = start;
                    e.end = end;
                })?;
                (Some(at), old_start, old_end)
            }
            None => {
                let delta = start - before.start;
                self.update_event(&real, |e| {
                    e.start = start;
                    e.end = end;
                    // The days taken out of the series, and those added to it, move with it.
                    for x in e.exdates.iter_mut().chain(e.rdates.iter_mut()) {
                        *x = x.saturating_add(delta);
                    }
                })?;
                // So do the occurrences changed on their own: each keeps its place in the series,
                // a new version of itself as the series is (its guests are asked again for it).
                if ical::is_series(&before) && delta != 0 {
                    let mine = self.mine(&account);
                    let others = guests || self.organized_by_other(&account, &before);
                    let series = self.find_event(&real).map_or(before.sequence, |(_, e)| e.event.sequence);
                    let p = self.pim_mut(&account);
                    let mut remote = false;
                    for e in p.events.iter_mut().filter(|e| here(e) && e.event.recurrence_id.is_some()) {
                        let old = e.event.clone();
                        e.changing();
                        e.event.recurrence_id = e.event.recurrence_id.map(|r| r.saturating_add(delta));
                        e.event.start = e.event.start.saturating_add(delta);
                        e.event.end = e.event.end.saturating_add(delta);
                        if !guests {
                            Self::guests_answer_again(&mine, &old, &mut e.event);
                        }
                        if !others {
                            e.event.sequence = e.event.sequence.saturating_add(1).max(series);
                        }
                        e.dirty |= e.calendar != LOCAL;
                        remote |= e.calendar != LOCAL;
                    }
                    self.after_pim_change(&account, remote);
                }
                // Undo comes through here as well, and the Webex, Talk and Teams meetings follow it back.
                // (Not from a guest's copy: the meeting itself hasn't moved.)
                if let Some(after) = self.find_event(&real).filter(|_| !guests).map(|(_, e)| e.event.clone()) {
                    self.webex_follow(Some(&before), &after);
                    self.talk_follow(&account, Some(&before), &after);
                    self.teams_meeting_follow(Some(&before), &after);
                }
                (None, before.start, before.end)
            }
        };
        let told = self.tell_guests(&account, &real, was.0, send, true)?;
        if remember {
            self.remember(Undo::EventMove {
                account: account.clone(),
                calendar: calendar.clone(),
                uid: real.clone(),
                occurrence: was.0,
                start: was.1,
                end: was.2,
                send,
            });
        }
        Ok(serde_json::json!({"uid": real, "occurrence": was.0, "start": start, "end": end, "allDay": before.all_day, "told": told}))
    }

    /// Change one occurrence of a recurring event (`at`: the start its rule gives it): an
    /// instance of its own, cut from the series the first time, changed in place after. Goes to
    /// the server with the series (CalDAV writes them together; Exchange is asked for the
    /// occurrence's own item).
    pub fn update_occurrence(&mut self, uid: &str, at: i64, change: impl FnOnce(&mut CalEvent)) -> CmdResult {
        let (account, master) = self.find_event(uid).map(|(a, e)| (a.to_string(), e.clone())).ok_or_else(|| self.no_event(uid))?;
        if !ical::is_series(&master.event) {
            return self.update_event(uid, change);
        }
        if let Some(refused) = self.read_only_refusal(&account, &master.calendar).or_else(|| self.withheld_refusal(&account, &master)) {
            return Err(refused);
        }
        // The occurrence must be one the rule gives (and not taken out already).
        if master.event.exdates.contains(&at) || !ical::starts(&master.event, at.saturating_add(1)).contains(&at) {
            return Err(CmdError::Params(format!("the series has no occurrence at {at}")));
        }
        let real = master.event.uid.clone();
        let guests = self.guests_copy(&account, &master);
        let others = guests || self.organized_by_other(&account, &master.event);
        let mine = self.mine(&account);
        let p = self.pim_mut(&account);
        // The instance of the series' own calendar: a colleague's calendar opened here has its own.
        let existing = p.events.iter().position(|e| e.calendar == master.calendar && e.event.uid == real && e.event.recurrence_id == Some(at));
        let mut e = match existing.and_then(|i| p.events.get(i)) {
            Some(x) => x.event.clone(),
            None => {
                let len = master.event.end - master.event.start;
                CalEvent {
                    recurrence_id: Some(at),
                    rrule: None,
                    exdates: Vec::new(),
                    rdates: Vec::new(),
                    start: at,
                    end: at + len,
                    ..master.event.clone()
                }
            }
        };
        let old = e.clone();
        change(&mut e);
        check_event(&e)?;
        e.uid = real.clone();
        e.recurrence_id = Some(at);
        e.rrule = None;
        e.exdates.clear();
        e.rdates.clear();
        e.sequence = e.sequence.max(master.event.sequence);
        // Moved, the occurrence asks its guests to answer again, as the series does.
        if !guests {
            Self::guests_answer_again(&mine, &old, &mut e);
        }
        // A new version of it only for a change that makes one (RFC 5546 §2.1.4): its title or
        // notes changed, the answers and proposals given for it still speak of it.
        if !others && ical::significant_change(&old, &e) {
            e.sequence = e.sequence.saturating_add(1);
        }
        let remote = master.calendar != LOCAL;
        match existing.and_then(|i| p.events.get_mut(i)) {
            Some(stored) => stored.change_to(e, remote),
            None => p.events.push(StoredEvent {
                calendar: master.calendar.clone(),
                href: String::new(),
                etag: String::new(),
                event: e,
                dirty: remote,
                notify: false,
                respond: None,
                changed_too: false,
                teams_meeting_taken_off: false,
                talk_link_taken_off: false,
                was: None,
                guests_wait: Default::default(),
                proposed: None,
                reply: Default::default(),
            }),
        }
        self.after_pim_change(&account, remote);
        Ok(serde_json::json!({"uid": real, "occurrence": at}))
    }

    /// Tell the guests of a meeting the user organizes of a change to it (`occurrence`: to that
    /// instance alone), the way its account does it; nothing when `send` is off, when it's
    /// nobody's meeting, or on a guest's copy of it ([`Session::guests_copy`]). Says who told
    /// them: `server`, `mail`, `later` (mailed once the calendar server that schedules has the change, `invite::notices`) or `none`.
    pub(crate) fn tell_guests(
        &mut self,
        account: &str,
        uid: &str,
        occurrence: Option<i64>,
        send: bool,
        update: bool,
    ) -> Result<&'static str, CmdError> {
        // The copy of the calendar the command means: a colleague's calendar opened here has its own.
        let calendar = self.find_event_in(Some(account), uid).map(|(_, e)| e.calendar.clone());
        let here = |e: &StoredEvent| e.event.uid == uid && e.event.recurrence_id == occurrence && calendar.as_ref().is_none_or(|c| *c == e.calendar);
        let Some(stored) = self.pim.get(account).and_then(|p| p.events.iter().find(|e| here(e))).cloned() else {
            return Ok("none");
        };
        if !self.organizes_in(account, &stored.event) || self.guests_copy(account, &stored) {
            return Ok("none");
        }
        if self.server_tells_guests(account) {
            // The next sync asks the server to send the update. Not sending this one never takes
            // back what's still to go: a meeting made private before its invitation went out is
            // still sent to its guests.
            let p = self.pim_mut(account);
            let mut changed = false;
            for e in p.events.iter_mut().filter(|e| here(e)) {
                changed |= send && !e.notify;
                e.notify |= send;
            }
            if changed {
                self.save_pim(account);
            }
            return Ok(if send { "server" } else { "none" });
        }
        if !send {
            return Ok("none");
        }
        // A change is said as an update (issue #235: it went as "Invitation:" again); on a
        // calendar server that schedules, once it has the change (`invite::notices`).
        self.mail_guests(account, &stored, if update { "UPDATE" } else { "REQUEST" })
    }
}
