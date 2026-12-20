// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin

//! The invitation in the open message (or the answer to one, or its cancellation) as the reading
//! pane's card shows it, and why one can't be taken into the calendar.

use super::*;

/// An invitation (or an answer to one, or a cancellation) in the open message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invite {
    /// `REQUEST`, `REPLY` or `CANCEL`.
    pub method: String,
    pub event: CalEvent,
    /// The user's answer so far (`NEEDS-ACTION`, `ACCEPTED`…), from their calendar when it's there.
    pub answer: String,
    /// The event is in one of the user's calendars.
    pub in_calendar: bool,
    /// For a reply: who answered, and how.
    pub replier: Option<Attendee>,
    /// For a reply: the calendar has that answer already (recorded as it arrived, or by Record the
    /// answer).
    pub recorded: bool,
    /// Why it can't be taken into the calendar, when it can't.
    pub problem: Option<InviteProblem>,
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
