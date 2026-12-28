// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin

//! The invitation in the open message (or the answer to one, its cancellation, a guest's proposal
//! of a new time or the organizer's refusal of one) as the reading pane's card shows it, and why
//! one can't be taken into the calendar.

use super::*;

/// An invitation (or an answer to one, or a cancellation) in the open message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invite {
    /// `REQUEST`, `REPLY`, `CANCEL`, `COUNTER` (a guest proposes a new time) or `DECLINECOUNTER`
    /// (the organizer turned the user's proposal down: shown, nothing to do).
    pub method: String,
    pub event: CalEvent,
    /// The user's answer so far (`NEEDS-ACTION`, `ACCEPTED`…), from their calendar when it's there.
    pub answer: String,
    /// The event is in one of the user's calendars.
    pub in_calendar: bool,
    /// For a reply or a proposal: who answered, and how (the guest it names whose address is its
    /// sender's).
    pub replier: Option<Attendee>,
    /// For a reply: the calendar has that answer already (recorded as it arrived, or by Record the
    /// answer). For a proposal: the meeting is at that time already (taken).
    pub recorded: bool,
    /// Why it can't be taken into the calendar, when it can't.
    pub problem: Option<InviteProblem>,
    /// For an invitation (`REQUEST`) that can be answered: the address it came from, when it isn't
    /// its organizer's (one passed on, or sent by a calendar service: Exchange's or Microsoft 365's
    /// copy of the meeting is answered all the same, but the user is told who wrote). `None`
    /// when the organizer sent it, has no address to compare, or is the user. One received for
    /// someone else says it whatever the user's own calendar has.
    pub sent_by: Option<String>,
    /// For a guest's proposal (`COUNTER`): who proposes what. Accept proposal takes it when
    /// `in_calendar` holds (the user's own meeting), `problem` is `None` and it isn't `recorded`.
    pub proposal: Option<Proposal>,
    /// The meeting is the user's own: its organizer is an address of the account the message is
    /// in (an invitation they sent), or the owner of the shared mailbox it's in. Nothing to answer,
    /// forward or propose: they change it in its form.
    pub organized: bool,
    /// Whom it was received for, when that isn't surely the user ([`Received`]): then nothing of
    /// the user's calendar is said here, and nothing of theirs is done with it.
    pub received: Received,
}

impl Invite {
    /// One received for someone else: what was worked out from the user's own calendar and their
    /// addresses says nothing of it.
    pub(super) fn of_someone_else(self) -> Invite {
        let answer = match &self.received {
            Received::For(f) => match &f.meeting {
                Some(quatrelle_model::job::TheirMeeting::There { answer, .. }) => answer.clone(),
                _ => "NEEDS-ACTION".into(),
            },
            _ => "NEEDS-ACTION".into(),
        };
        Invite { answer, in_calendar: false, recorded: false, problem: None, organized: false, ..self }
    }
}

/// A guest's proposal of a new time, as its card shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proposal {
    /// Who proposes: the guest's name, else their address (the sender's, when the guest it names
    /// isn't who sent it).
    pub who: String,
    /// The time proposed, Unix seconds: as the meeting would have it (one that names no end keeps
    /// the meeting's length; an all-day meeting stays on whole days).
    pub start: i64,
    pub end: i64,
    /// The occurrence it's for (its `RECURRENCE-ID`), when it names one of a series.
    pub occurrence: Option<i64>,
    /// The account it came to, and the UID the user's meeting is kept under there (an Exchange
    /// appointment of its own as `UID#start`), when it's the user's meeting there.
    pub account: String,
    pub kept: Option<String>,
    /// That meeting's title, and its guests (their names, else their addresses) of what it's
    /// for: told of the change when the proposal is taken.
    pub meeting: String,
    pub guests: Vec<String>,
}

/// Why an invitation can't be taken into the calendar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InviteProblem {
    /// A change or cancellation sent by someone other than the event's organizer.
    NotFromOrganizer,
    /// An answer sent by someone other than the guest it speaks for.
    NotFromGuest,
    /// Older than the copy in the calendar.
    OutOfDate,
}

impl InviteProblem {
    /// What to tell the user (the interface translates it).
    pub fn reason(self) -> &'static str {
        match self {
            Self::NotFromOrganizer => "This update wasn't sent by the meeting's organizer, so it can't change your calendar.",
            Self::NotFromGuest => "This answer wasn't sent by the guest it's from, so it can't be recorded.",
            Self::OutOfDate => "This invitation is out of date: your calendar has a newer version.",
        }
    }
}
