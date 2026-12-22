// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Guests' answers to the user's meetings, recorded in the calendar: by Record the answer, or as
//! they arrive (upstream #236, #473), as Outlook records them. The answer's message stays in the
//! Inbox; nothing is sent. Exchange, Microsoft 365 and grommunio record them on their server: their
//! accounts are left to it, the next sync of the calendar bringing the answer.
//!
//! What's hostile: anyone can write a message that says it's a guest's answer. One is recorded as
//! it arrives only when all of this holds, else it waits for Record the answer: it answers a
//! meeting the user organizes from the account it came to (`addresses_in`), in that account's own
//! calendars; its sender is the guest it names (the `From` address, no alias nor list); that guest
//! is on the meeting's list; the answer is a plain one (accepted, tentative, declined: delegating
//! waits); it's for the meeting as it is (its `SEQUENCE` not older); and the sender check (the one
//! the reading pane shows, `opening/senders.rs`) has nothing to say about its sender, nor did its
//! receiving server find that the sender's domain doesn't vouch for it. An answer naming one
//! occurrence changes that occurrence alone; one naming an occurrence or a meeting gone changes
//! nothing. One written before the guest's answer recorded last (its `DTSTAMP`, then its
//! `SEQUENCE`, RFC 5546 §2.1.5: `Pim::answer_stamps`) changes nothing either: an old answer come
//! late (the messages' sources come in any order), or sent again by someone else.

use quatrelle_model::pim::{AnswerStamp, MAX_ANSWER_STAMPS};

use super::*;

/// The answers recorded as they arrive: a guest's own. Any other (delegating it, or none) waits.
pub(super) const PLAIN_ANSWERS: [&str; 3] = ["ACCEPTED", "TENTATIVE", "DECLINED"];

/// What recording an answer did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Recorded {
    /// What it answers isn't in the calendar: the meeting, or the occurrence it names.
    Gone,
    /// The calendar said so already.
    Same,
    /// Recorded. `remote`: on a server's calendar, which has it to learn.
    Changed { remote: bool },
}

/// The part of a calendar's meeting shown on its card, and the one an answer speaks for: the
/// series, else its first.
pub(super) fn answered_part(cal: &ICalendar) -> Option<&CalEvent> {
    cal.events.iter().find(|e| e.recurrence_id.is_none()).or_else(|| cal.events.first())
}

/// Whether `e` has `who` answering `stat` (case aside).
fn says(e: &CalEvent, who: &str, stat: &str) -> bool {
    e.attendees.iter().any(|a| same_address(&a.email, who) && a.partstat.trim().eq_ignore_ascii_case(stat))
}

/// `who`'s answer written on a meeting: their place among its guests says it, or they're added.
fn put_answer(e: &mut CalEvent, who: &Attendee, stat: &str) {
    match e.attendees.iter_mut().find(|a| same_address(&a.email, &who.email)) {
        Some(a) => {
            a.partstat = stat.to_string();
            a.rsvp = false;
        }
        None => e.attendees.push(Attendee { rsvp: false, partstat: stat.to_string(), ..who.clone() }),
    }
}

impl Session {
    /// The answer of `who` recorded in the meeting `uid` in `account`, on the occurrence it answers
    /// (`at`; none: the series, or an Exchange appointment of its own). An occurrence without a
    /// copy of its own gets one, made from the series, which keeps the answer. Not saved: the
    /// caller saves it.
    pub(super) fn record_answer(&mut self, account: &str, uid: &str, at: Option<i64>, who: &Attendee) -> Recorded {
        let stat = who.partstat.trim().to_ascii_uppercase();
        let Some(p) = self.pim.get(account) else { return Recorded::Gone };
        // Only the user's own copy: a calendar they subscribe to keeps what its owner published.
        let own_part = p.events.iter().any(|e| e.event.uid == uid && e.event.recurrence_id == at && owned(&p.calendars, &e.calendar));
        if let (Some(t), false) = (at, own_part) {
            let Some(mut e) = self.occurrence_event_in(account, uid, t) else { return Recorded::Gone };
            if says(&e, &who.email, &stat) {
                return Recorded::Same;
            }
            // In its series' calendar (the series found may carry the meeting's other name).
            let calendar = p
                .events
                .iter()
                .find(|s| s.event.uid == e.uid && s.event.recurrence_id.is_none() && owned(&p.calendars, &s.calendar))
                .map_or_else(|| LOCAL.to_string(), |s| s.calendar.clone());
            put_answer(&mut e, who, &stat);
            let remote = put_occurrence(self.pim_mut(account), &calendar, e);
            return Recorded::Changed { remote };
        }
        if !own_part {
            return Recorded::Gone;
        }
        let (mut changed, mut remote) = (false, false);
        let p = self.pim_mut(account);
        for e in p.events.iter_mut().filter(|e| e.event.uid == uid && e.event.recurrence_id == at && owned(&p.calendars, &e.calendar)) {
            if says(&e.event, &who.email, &stat) {
                continue;
            }
            e.changing();
            put_answer(&mut e.event, who, &stat);
            changed = true;
            remote |= e.calendar != LOCAL;
            e.dirty |= e.calendar != LOCAL;
        }
        if changed { Recorded::Changed { remote } } else { Recorded::Same }
    }

    /// An arrived message (`parsed`, in `account`; its calendar `cal`, from `sender`) that answers
    /// one of the user's meetings: the answer recorded when it's one to record without asking (see
    /// the module), its message left where it is. `Ok(Some(remote))`: the account changed (not
    /// saved: the caller saves it), and its server has something to learn when `remote`;
    /// `Ok(None)`: nothing to record (not an answer, not the user's meeting, what it answers gone,
    /// an older answer, or the account's server records it); `Err`: it waits for Record the answer.
    pub(super) fn take_answer(&mut self, account: &str, parsed: &mime::Parsed, cal: &ICalendar, sender: &str) -> Result<Option<bool>, InviteProblem> {
        if !self.takes_invitations(account) || cal.method.as_deref() != Some("REPLY") {
            return Ok(None);
        }
        let Some(answer) = answered_part(cal).filter(|e| !e.uid.trim().is_empty()) else { return Ok(None) };
        // From the guest it names: its sender, by address (an alias or a list waits).
        let Some(who) = answer.attendees.iter().find(|a| same_address(&a.email, sender)).cloned() else {
            return Err(InviteProblem::NotFromGuest);
        };
        let stat = who.partstat.trim().to_ascii_uppercase();
        if !PLAIN_ANSWERS.contains(&stat.as_str()) {
            return Err(InviteProblem::NotFromGuest);
        }
        // The user's meeting, organized from this account, in its own calendars.
        let mine = self.addresses_in(account);
        let master = self
            .pim
            .get(account)
            .and_then(|p| p.events.iter().find(|e| e.event.uid == answer.uid && e.event.recurrence_id.is_none() && owned(&p.calendars, &e.calendar)));
        let Some(meeting) = master.map(|e| e.event.clone()) else { return Ok(None) };
        if !meeting.organizer.as_ref().is_some_and(|o| mine.contains(&without_mailto(&o.email).to_ascii_lowercase())) {
            return Ok(None);
        }
        // What it answers: the occurrence it names (gone: nothing changes), else the series.
        let answered = match answer.recurrence_id {
            Some(at) => match self.occurrence_event_in(account, &answer.uid, at) {
                Some(e) => e,
                None => return Ok(None),
            },
            None => meeting,
        };
        if !answered.attendees.iter().any(|a| same_address(&a.email, &who.email)) {
            return Err(InviteProblem::NotFromGuest);
        }
        if answer.sequence < answered.sequence {
            return Err(InviteProblem::OutOfDate);
        }
        if self.doubtful_sender(parsed) {
            return Err(InviteProblem::NotFromGuest);
        }
        if !self.latest_answer(account, answer, &who.email) {
            return Ok(None);
        }
        if says(&answered, &who.email, &stat) {
            return Ok(Some(false));
        }
        let (uid, at) = (answer.uid.clone(), answer.recurrence_id);
        Ok(Some(match self.record_answer(account, &uid, at, &who) {
            Recorded::Changed { remote } => remote,
            Recorded::Gone | Recorded::Same => false,
        }))
    }

    /// Whether `answer`, `who`'s, was written after the one of theirs recorded last for its
    /// meeting (its occurrence): then it's the one recorded last. An older one, come late or sent
    /// again, isn't. A `DTSTAMP` more than a day ahead of the clock counts as a day ahead.
    fn latest_answer(&mut self, account: &str, answer: &CalEvent, who: &str) -> bool {
        let guest = without_mailto(who).to_ascii_lowercase();
        let dtstamp = answer.dtstamp.min(self.clock.now.saturating_add(86_400));
        let p = self.pim_mut(account);
        let here = p.answer_stamps.iter().position(|s| s.uid == answer.uid && s.at == answer.recurrence_id && s.guest == guest);
        if here.and_then(|i| p.answer_stamps.get(i)).is_some_and(|s| s.after(dtstamp, answer.sequence)) {
            return false;
        }
        match here {
            Some(i) => {
                p.answer_stamps.remove(i);
            }
            None if p.answer_stamps.len() >= MAX_ANSWER_STAMPS => {
                p.answer_stamps.remove(0);
            }
            None => {}
        }
        p.answer_stamps.push(AnswerStamp { uid: answer.uid.clone(), at: answer.recurrence_id, guest, dtstamp, sequence: answer.sequence });
        true
    }

    /// Whether a message's sender is in doubt: the sender check says something about them (what
    /// the reading pane warns of), or the receiving server wrote that the sender's domain doesn't
    /// vouch for them (anyone can write a `From`). No check gathered: no telling, so in doubt.
    pub(super) fn doubtful_sender(&mut self, parsed: &mime::Parsed) -> bool {
        self.keep_senders();
        self.sender_in_doubt(parsed)
    }

    /// [`Session::doubtful_sender`] as the check stands, gathering nothing (the card of the
    /// message on view, whose opening gathered it; a guest's proposal, `proposals`).
    pub(super) fn sender_in_doubt(&self, parsed: &mime::Parsed) -> bool {
        self.senders.is_none() || parsed.dmarc_failed || self.warning_now(parsed).is_some()
    }

    /// For an answer on view (`answer`, from `replier`; `parts`, what the account keeps of its
    /// meeting): whether what it answers is in the calendar (the occurrence it names too), and
    /// whether the calendar has that answer already.
    pub(super) fn answer_in_calendar(&self, account: &str, parts: &[&StoredEvent], answer: &CalEvent, replier: Option<&Attendee>) -> (bool, bool) {
        let Some(first) = parts.first() else { return (false, false) };
        // An Exchange appointment of its own (`UID#start`) stands for whatever the answer names.
        let single = first.event.uid != answer.uid;
        let answered = match answer.recurrence_id {
            Some(at) if !single => parts
                .iter()
                .find(|e| e.event.recurrence_id == Some(at))
                .map(|e| e.event.clone())
                .or_else(|| self.occurrence_event_in(account, &first.event.uid, at)),
            _ => Some(parts.iter().find(|e| e.event.recurrence_id.is_none()).unwrap_or(first).event.clone()),
        };
        let Some(answered) = answered else { return (false, false) };
        (true, replier.is_some_and(|w| says(&answered, &w.email, w.partstat.trim())))
    }
}
