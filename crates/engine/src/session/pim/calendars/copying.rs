// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A calendar's appointments copied into another of the user's calendars, of the same account or
//! another (Outlook's Copy Calendar, into a calendar that exists: New calendar makes one first).
//! Each copy is a new appointment of the user's, sent to the server of the calendar it's in.
//!
//! What's hostile: the appointments being copied came from a server, maybe someone else's (a
//! colleague's calendar, a public folder, a calendar subscribed to by its link). What it protects:
//! a copy has no guests and no organizer, so nobody is invited or told and nobody's meeting
//! changes; it carries nothing Quatrelle keeps for itself (a Teams or Webex meeting's ids, lines
//! it doesn't read). Only into the user's own calendars, never a colleague's; at most
//! [`CALENDAR_COPY_MAX`] at once; a series goes with its rule (its changed occurrences come back
//! as the rule has them, said in the command's answer).

use quatrelle_model::ical::CalEvent;
use quatrelle_model::pim::StoredEvent;

use super::*;

/// The most appointments copied at once.
pub const CALENDAR_COPY_MAX: usize = 2000;

/// Why a calendar's appointments can't be copied into another one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyRefusal {
    /// The same calendar.
    Same,
    /// Not one of the user's own that takes new appointments: someone else's, a public folder's,
    /// one subscribed to by its link, one read-only, or one removed from the list.
    Target,
    /// The calendar copied holds no appointment to copy.
    Empty,
    /// More than [`CALENDAR_COPY_MAX`].
    TooMany,
}

impl CopyRefusal {
    /// Why, for a command that's refused.
    pub fn reason(self) -> &'static str {
        match self {
            CopyRefusal::Same => "choose another calendar to copy into",
            CopyRefusal::Target => "appointments are copied only into a calendar of your own that takes new ones",
            CopyRefusal::Empty => "this calendar has no appointment to copy",
            CopyRefusal::TooMany => "this calendar has too many appointments to copy at once",
        }
    }
}

/// An appointment as copied: the user's own, with no guests, organizer or answer, nor what
/// Quatrelle keeps with it for itself; a new uid is given as it's added.
fn copy_of(e: &CalEvent) -> CalEvent {
    CalEvent {
        uid: String::new(),
        organizer: None,
        attendees: Vec::new(),
        my_answer: String::new(),
        webex_id: None,
        talk_link: None,
        teams_meeting_id: None,
        teams_online: false,
        no_responses: false,
        no_new_times: false,
        acknowledged: None,
        extra: Vec::new(),
        sequence: 0,
        dtstamp: 0,
        ..e.clone()
    }
}

impl Session {
    /// Whether a calendar can take copies: one of the account's own, listed, not read-only (the
    /// calendar kept on this computer is one).
    pub fn calendar_takes_copies(&self, account: &str, calendar: &str) -> bool {
        self.pim.get(account).is_some_and(|p| p.calendars.iter().any(|c| c.id == calendar && !c.read_only && c.is_own()))
            && !self.calendar_removed(account, calendar)
    }

    /// The appointments of a calendar a copy takes: the series and single appointments (not the
    /// changed occurrences of a series), not cancelled ones.
    fn copied_from<'a>(&'a self, account: &str, calendar: &str) -> Vec<&'a StoredEvent> {
        self.pim
            .get(account)
            .map(|p| {
                p.events
                    .iter()
                    .filter(|e| e.calendar == calendar && e.event.recurrence_id.is_none() && !e.event.status.eq_ignore_ascii_case("CANCELLED"))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Whether `from`'s appointments (account, calendar) can be copied into `to`: another
    /// calendar of the user's own that takes new ones, and `from` has some, not too many. How
    /// many would go. Decided here alone: the dialog greys what this refuses.
    pub fn calendar_copy(&self, from: (&str, &str), to: (&str, &str)) -> Result<usize, CopyRefusal> {
        if from == to {
            return Err(CopyRefusal::Same);
        }
        if !self.calendar_takes_copies(to.0, to.1) {
            return Err(CopyRefusal::Target);
        }
        match self.copied_from(from.0, from.1).len() {
            0 => Err(CopyRefusal::Empty),
            n if n > CALENDAR_COPY_MAX => Err(CopyRefusal::TooMany),
            n => Ok(n),
        }
    }

    /// Copy `from`'s appointments into `to` ([`Session::calendar_copy`]): each a new appointment
    /// of the user's there ([`copy_of`]), sent to its server with the next sync. One that can't
    /// be an appointment (no title, ends before it starts) is left out and counted.
    pub fn copy_calendar(&mut self, from_account: &str, from_calendar: &str, to_account: &str, to_calendar: &str) -> CmdResult {
        if self.account(to_account).is_none() {
            return Err(CmdError::Params(format!("no account `{to_account}`")));
        }
        if !self.pim.get(from_account).is_some_and(|p| p.calendars.iter().any(|c| c.id == from_calendar)) {
            return Err(CmdError::Params(format!("no calendar `{from_calendar}` in `{from_account}`")));
        }
        // Someone else's appointments set aside away from the calendar are brought back first.
        if self.parked.contains(from_account)
            && let Some(store) = self.store.clone()
        {
            self.unpark(&store, from_account);
        }
        self.calendar_copy((from_account, from_calendar), (to_account, to_calendar)).map_err(|r| CmdError::Disabled(r.reason().into()))?;
        let copies: Vec<CalEvent> = self.copied_from(from_account, from_calendar).into_iter().map(|e| copy_of(&e.event)).collect();
        let changed_occurrences = self
            .pim
            .get(from_account)
            .map_or(0, |p| p.events.iter().filter(|e| e.calendar == from_calendar && e.event.recurrence_id.is_some()).count());
        let (mut kept, mut left) = (Vec::with_capacity(copies.len()), 0usize);
        for mut e in copies {
            if check_event(&e).is_err() {
                left += 1;
                continue;
            }
            e.uid = self.new_uid();
            kept.push(e);
        }
        let remote = to_calendar != LOCAL;
        let copied = kept.len();
        let p = self.pim_mut(to_account);
        p.events.extend(kept.into_iter().map(|event| StoredEvent {
            calendar: to_calendar.to_string(),
            href: String::new(),
            etag: String::new(),
            event,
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
        }));
        self.pim_revision = self.pim_revision.wrapping_add(1);
        self.after_pim_change(to_account, remote);
        Ok(serde_json::json!({
            "account": to_account, "calendar": to_calendar, "copied": copied, "leftOut": left, "changedOccurrences": changed_occurrences,
        }))
    }
}
