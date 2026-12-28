// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A meeting's message received for someone else, as a delegate receives them: whom its server
//! says it came for, how the meeting is in *their* calendar, and the answer given there in their
//! name.
//!
//! What the message itself says is never taken for it: its header fields are its sender's to
//! write, and on some servers a part of the message (`winmail.dat`) can fill even what the server
//! then says of it. So the answer goes on one thing only: the meeting in the calendar of the
//! person the server names, opened with the rights they gave, when it's the very one the message
//! shows ([`shows_the_same`]). No such meeting there, nothing is answered.

use serde::{Deserialize, Serialize};

use crate::ical::CalEvent;

/// The messages asked about in one request, at most.
pub const MAX_ASKED_FOR: usize = 50;

/// Someone a meeting's message was received for: their address as their server gives it, whole,
/// and their name on one line (empty when there's none), never shown without the address.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Principal {
    pub address: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
}

impl Principal {
    /// Whether `address` is theirs.
    pub fn is(&self, address: &str) -> bool {
        !self.address.is_empty() && self.address.eq_ignore_ascii_case(address.trim())
    }

    /// Their name with their address, or the address alone.
    pub fn said(&self) -> String {
        if self.name.is_empty() || self.name.eq_ignore_ascii_case(&self.address) {
            self.address.clone()
        } else {
            format!("{} <{}>", self.name, self.address)
        }
    }
}

/// Whom a meeting's message was received for, as its server says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Whose {
    /// For the account's owner.
    Own,
    /// For someone else, whose delegate the account's owner is.
    For(Principal),
    /// For someone else the server doesn't name.
    Unnamed,
}

/// A meeting as the calendar of the person its message was received for has it, for the account's
/// owner to answer in their name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TheirMeeting {
    /// There, as the message shows it: their answer so far (`NEEDS-ACTION`, `ACCEPTED`…), and how
    /// many others of *their* meetings it overlaps, when the server says.
    There { answer: String, overlaps: Option<u32> },
    /// There, called off by its organizer.
    Cancelled,
    /// Not in their calendar: declined, deleted, or never put there by the server.
    NotThere,
    /// One is there under the same name, but at another time, from another organizer, or in a
    /// newer version than the message shows.
    Another,
    /// Their calendar doesn't open for the account's owner.
    NoAccess,
    /// It opens, to be read only.
    ReadOnly,
    /// It couldn't be looked at, for this reason.
    Unread(String),
}

/// What a server says of a meeting's message: whom it came for, and how the meeting is in their
/// calendar, when that was asked and it's someone else's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReceivedFor {
    pub whose: Whose,
    pub meeting: Option<TheirMeeting>,
}

/// An answer to give in someone else's name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnswerFor {
    /// Whose name it's given in: the address the user was shown.
    pub address: String,
    /// `ACCEPTED`, `TENTATIVE` or `DECLINED`.
    pub answer: String,
    /// The user's words to the organizer.
    pub note: String,
    /// The organizer isn't told.
    pub quiet: bool,
    /// The answer their calendar had when the user was shown it: another there now, nothing goes.
    pub seen: String,
    /// The meeting as the message shows it.
    pub event: Box<CalEvent>,
}

/// What came of an answer given in someone else's name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AnsweredFor {
    /// Taken by the server. `kept`: their calendar, read again, has it.
    Given { kept: bool },
    /// That answer was there already: nothing was sent.
    Already,
    /// The message, the meeting or their answer isn't as the user was shown it: nothing was sent.
    Changed,
    /// Refused, for this reason: nothing was sent.
    Refused(String),
    /// Refused, for this reason, once their calendar had changed as asked: the organizer may not
    /// have been told.
    Untold(String),
    /// The server's answer didn't come, and their calendar doesn't show the answer: it may have
    /// gone, and isn't sent again.
    Unsure(String),
}

/// Said when what was shown isn't so any more: nothing was sent.
pub const NOT_AS_SHOWN: &str = "this changed meanwhile, and nothing was sent: look at it again, then answer";

impl AnsweredFor {
    /// Why the answer isn't given, if it isn't, or not surely.
    pub fn failure(&self) -> Option<String> {
        match self {
            AnsweredFor::Given { .. } | AnsweredFor::Already => None,
            AnsweredFor::Changed => Some(NOT_AS_SHOWN.into()),
            AnsweredFor::Refused(why) => Some(why.clone()),
            AnsweredFor::Untold(why) => {
                Some(format!("their calendar changed, but the server refused the rest, and the organizer may not have been told: {why}"))
            }
            AnsweredFor::Unsure(why) => Some(format!("the server didn't say whether it took the answer: {why}")),
        }
    }
}

/// Whether `theirs`, the meeting in someone's calendar, is what a message shows (`shown`): its
/// organizer's, at its times, and in no newer version. (That it's the same meeting is known by its
/// identifier before.)
pub fn shows_the_same(theirs: &CalEvent, shown: &CalEvent) -> bool {
    let address = |e: &CalEvent| {
        let o = e.organizer.as_ref().map(|o| o.email.trim().to_ascii_lowercase()).unwrap_or_default();
        o.strip_prefix("mailto:").map(|a| a.trim().to_string()).unwrap_or(o)
    };
    let (organizer, said) = (address(theirs), address(shown));
    organizer.contains('@')
        && organizer == said
        && (theirs.start, theirs.end, theirs.all_day) == (shown.start, shown.end, shown.all_day)
        && theirs.sequence <= shown.sequence
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ical::Attendee;

    fn meeting() -> CalEvent {
        CalEvent {
            uid: "m1".into(),
            start: 1_800_000_000,
            end: 1_800_003_600,
            sequence: 2,
            organizer: Some(Attendee { email: "tom@film.example".into(), ..Default::default() }),
            ..Default::default()
        }
    }

    #[test]
    fn a_meeting_is_the_one_shown_only_by_its_organizer_times_and_version() {
        let shown = meeting();
        assert!(shows_the_same(&meeting(), &shown));
        // As servers write them: another case, a scheme, no version said.
        let mut m = meeting();
        m.organizer = Some(Attendee { email: "MAILTO:Tom@Film.example".into(), ..Default::default() });
        m.sequence = 0;
        assert!(shows_the_same(&m, &shown));
        let other = |change: fn(&mut CalEvent)| {
            let mut m = meeting();
            change(&mut m);
            m
        };
        assert!(!shows_the_same(&other(|m| m.start += 60), &shown), "moved");
        assert!(!shows_the_same(&other(|m| m.end += 60), &shown), "longer");
        assert!(!shows_the_same(&other(|m| m.all_day = true), &shown));
        assert!(!shows_the_same(&other(|m| m.sequence = 3), &shown), "a newer version than the message's");
        assert!(!shows_the_same(&other(|m| m.organizer.as_mut().unwrap().email = "eve@elsewhere.example".into()), &shown));
        // Nobody to compare isn't the same person.
        assert!(!shows_the_same(&other(|m| m.organizer = None), &CalEvent { organizer: None, ..meeting() }));
    }

    #[test]
    fn someone_is_never_said_without_their_address() {
        let p = Principal { address: "claire@studio.example".into(), name: "Claire Roy".into() };
        assert_eq!(p.said(), "Claire Roy <claire@studio.example>");
        assert_eq!(Principal { name: String::new(), ..p.clone() }.said(), "claire@studio.example");
        assert_eq!(Principal { name: "Claire@studio.example".into(), ..p.clone() }.said(), "claire@studio.example");
        assert!(p.is(" CLAIRE@studio.example ") && !p.is("claire@studio.example.evil.example"));
        assert!(!Principal::default().is(""), "nobody is no one");
    }
}
