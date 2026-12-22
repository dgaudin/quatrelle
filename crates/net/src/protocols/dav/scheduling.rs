// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Who sends a meeting's invitations and answers, for the copy stored on a calendar server that
//! could send them itself (RFC 6638): Quatrelle does (see `quatrelle_model::ical`'s scheduling).

use quatrelle_model::ical::{self, CalEvent};
use quatrelle_model::pim::{Pim, StoredEvent};

/// The user's own addresses, by which their meetings and their answers are known: the account's
/// address, and its user name when that is an address too.
#[derive(Clone, Copy, Debug, Default)]
pub struct Me<'a> {
    pub email: &'a str,
    pub username: &'a str,
}

impl Me<'_> {
    /// Whether an address (`mailto:` and case aside) is one of the user's own.
    pub fn is(&self, address: &str) -> bool {
        let a = address.trim();
        let a = a.get(..7).filter(|p| p.eq_ignore_ascii_case("mailto:")).map_or(a, |_| a.get(7..).unwrap_or("")).trim();
        !a.is_empty() && [self.email, self.username].iter().any(|m| m.contains('@') && m.trim().eq_ignore_ascii_case(a))
    }
}

/// Who sends a meeting's invitations or answers, for the copy stored on the server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Role {
    /// The server doesn't schedule: nothing is said.
    Plain,
    /// The user's own meeting on a server that schedules, made here or already left to
    /// Quatrelle: Quatrelle sends its messages (`SCHEDULE-AGENT=CLIENT`). One the server already
    /// schedules (stored there without that) stays the server's: [`Role::AsItIs`].
    Organizer,
    /// The user's own copy of someone else's meeting, put on the server by Quatrelle (the server
    /// never had it): Quatrelle answers, and the copy is marked as such.
    GuestCopy,
    /// Anything else as it is: a meeting the server put in the calendar is answered there, and
    /// the server takes the answer on.
    AsItIs,
}

impl Role {
    /// The role of an item (an event with its changed occurrences) about to be stored.
    pub(super) fn of(me: Me<'_>, pim: &Pim, parts: &[&StoredEvent], schedules: bool) -> Role {
        let Some(master) = parts.iter().find(|e| e.event.recurrence_id.is_none()).or_else(|| parts.first()) else { return Role::Plain };
        if !schedules {
            return Role::Plain;
        }
        let Some(organizer) = master.event.organizer.as_ref() else { return Role::AsItIs };
        if me.is(&organizer.email) {
            let guests = parts.iter().any(|p| !p.event.attendees.is_empty());
            return if guests && !server_schedules(parts) { Role::Organizer } else { Role::AsItIs };
        }
        // Never stored there (an invitation taken from the mail), or known to be the user's own
        // copy from before (its mark, or the list kept here, as an update from the organizer's
        // mail comes without the mark).
        let marked = pim.guest_copies.contains(&master.event.uid) || parts.iter().any(|p| ical::is_guest_copy(&p.event));
        if marked || master.href.is_empty() { Role::GuestCopy } else { Role::AsItIs }
    }

    /// The copy to store.
    pub(super) fn prepare(self, e: &CalEvent) -> CalEvent {
        let mut e = e.clone();
        match self {
            Role::Plain => e.client_scheduled = false,
            Role::Organizer => e.client_scheduled = true,
            Role::GuestCopy => {
                e.client_scheduled = true;
                ical::mark_guest_copy(&mut e);
            }
            Role::AsItIs => {}
        }
        e
    }
}

/// Whether the server already schedules the user's meeting: it has it (stored by another
/// program, or by Quatrelle before it said who sends), and its copy doesn't leave the messages to
/// Quatrelle. It goes on sending them: said now, it would call the meeting off for the guests it
/// mailed (SabreDAV does), and they'd hear of it from two senders.
pub(super) fn server_schedules(parts: &[&StoredEvent]) -> bool {
    let stored = parts.iter().find(|e| e.event.recurrence_id.is_none()).or_else(|| parts.first()).is_some_and(|m| !m.href.is_empty());
    stored && !parts.iter().any(|p| p.event.client_scheduled)
}

/// An answer still to come.
pub(super) fn unanswered(partstat: &str) -> bool {
    partstat.trim().is_empty() || partstat.trim().eq_ignore_ascii_case("NEEDS-ACTION")
}

/// Whether an answer here isn't to be told to the organizer ([`StoredEvent::reply`]).
pub(super) fn kept_quiet(parts: &[&StoredEvent]) -> bool {
    parts.iter().any(|p| p.reply.quiet)
}

/// The user's answer to a meeting (any part of it), upper case: the one whose message waits to
/// go ([`Pim::notices`]), else the one kept from the organizer, else the one the engine noted,
/// else the one on their own address. An invitation sent to another of their addresses (another
/// account's) is answered there, which only the first three say.
pub(super) fn given_answer(me: Me<'_>, pim: &Pim, parts: &[&StoredEvent]) -> Option<String> {
    let uid = parts.first()?.event.uid.as_str();
    let waiting = pim
        .notices
        .iter()
        .rev()
        .find(|n| n.uid == uid && n.method.eq_ignore_ascii_case("REPLY") && !unanswered(&n.answer))
        .map(|n| n.answer.as_str());
    let noted = || parts.iter().map(|p| p.event.my_answer.as_str()).find(|a| !unanswered(a));
    let own =
        || parts.iter().flat_map(|p| p.event.attendees.iter()).find(|a| me.is(&a.email) && !unanswered(&a.partstat)).map(|a| a.partstat.as_str());
    // One kept from the organizer: nothing waits to say it.
    let quiet = || parts.iter().map(|p| p.reply.answer.as_str()).find(|a| !unanswered(a));
    waiting.or_else(quiet).or_else(noted).or_else(own).map(|a| a.trim().to_ascii_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The user's addresses: the account's, and a user name that is one, `mailto:` and case aside;
    /// nothing else, and never an empty one.
    #[test]
    fn the_users_addresses_are_the_accounts() {
        let me = Me { email: "me@studio.example", username: "Login@Work.example" };
        for yes in ["me@studio.example", "MAILTO:Me@Studio.example", " mailto: login@work.example ", "login@WORK.example"] {
            assert!(me.is(yes), "{yes}");
        }
        for no in ["", "mailto:", "you@studio.example", "me@studio.example.evil", "login"] {
            assert!(!me.is(no), "{no}");
        }
        let plain_login = Me { email: "me@studio.example", username: "login" };
        assert!(!plain_login.is("login") && plain_login.is("me@studio.example"), "a user name that isn't an address is none");
        assert!(!Me::default().is(""), "no address is anyone's");
    }
}
