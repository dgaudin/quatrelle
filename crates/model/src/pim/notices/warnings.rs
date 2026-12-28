// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a sync has to say of an appointment it couldn't store whole ([`DavSync::warnings`]): the
//! wording apart from what goes in it, so that the interface says it in its language. (Said as
//! one English text, it was in English in every language.) The same text is in
//! [`DavSync::errors`], for the logs and the command line.
//!
//! What's hostile here: the appointment's title, its guests' names and the server's words are
//! anyone's; they're only put in the wording, never read as one.

use serde::{Deserialize, Serialize};

use super::super::DavSync;

/// What happened to an appointment's change, or to the answer to a meeting.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Said {
    /// Saved; the server wouldn't send to its guests (`names`).
    GuestsNotTold,
    GuestsChangedThere,
    GuestsWaiting,
    /// The server's copy still unreadable: its guests told of what's stored all the same…
    GuestsToldLate,
    /// …or not.
    GuestsNeverTold,
    /// An occurrence cancelled with its guests, that the server kept.
    NotCancelled,
    /// A day taken out of a series, that the server kept.
    DayNotDeleted,
    /// Refused for good: the change made here goes.
    ServersKept,
    OccurrenceGone,
    /// The change refused for that item alone (a calendar server's condition).
    Refused,
    /// A new time proposed to an organizer who takes none.
    NoNewTimes,
    AnswerUnsure,
    /// A contact deleted here that someone changed on the server since: not deleted there.
    KeptThere,
    /// Any other error, tried again at the next sync.
    Failed,
}

impl Said {
    pub const ALL: [Said; 14] = [
        Said::GuestsNotTold,
        Said::GuestsChangedThere,
        Said::GuestsWaiting,
        Said::GuestsToldLate,
        Said::GuestsNeverTold,
        Said::NotCancelled,
        Said::DayNotDeleted,
        Said::ServersKept,
        Said::OccurrenceGone,
        Said::Refused,
        Said::NoNewTimes,
        Said::AnswerUnsure,
        Said::KeptThere,
        Said::Failed,
    ];

    /// The wording, `{event}` (the title), `{names}` (guests) and `{error}` to put in; the
    /// interface translates it.
    pub fn template(self) -> &'static str {
        match self {
            Said::GuestsNotTold => "{event}: saved, but the server wouldn't tell the guests ({names}): {error}",
            Said::GuestsChangedThere => "{event}: its guests were changed on the server meanwhile; those taken off here stay there",
            Said::GuestsWaiting => "{event}: its guests weren't changed: the server's copy couldn't be read; tried again at the next sync",
            Said::GuestsToldLate => {
                "{event}: the server's copy still can't be read; its guests were told of the change, but those added or taken off here aren't on the server"
            }
            Said::GuestsNeverTold => {
                "{event}: the server's copy still can't be read; it's changed on the server, and its guests couldn't be told: tell them yourself"
            }
            Said::NotCancelled => "{event}: an occurrence couldn't be cancelled on the server; it stays, and its guests weren't told: {error}",
            Said::DayNotDeleted => "{event}: a day taken out of it couldn't be deleted on the server: {error}",
            Said::ServersKept => "{event}: {error}; the server's copy is kept",
            Said::OccurrenceGone => "{event}: the series on the server no longer has that occurrence; the server's copy is kept",
            Said::Refused => "{event}: the server refused the change ({error})",
            Said::NoNewTimes => "{event}: the organizer takes no new time; your answer wasn't sent",
            Said::AnswerUnsure => "{event}: the server didn't say whether it took your answer, which may have gone; it isn't sent again",
            Said::KeptThere => "{event}: deleted here, but changed on the server since: it's kept there, and is back here",
            Said::Failed => "calendars, contacts and tasks: {event}: {error}",
        }
    }
}

/// Why something of an appointment waits or was refused, in Quatrelle's own words (the interface
/// translates them; a server's stay as they came).
pub const CHANGED_THERE: &str = "changed on the server meanwhile";
pub const CHANGED_THERE_UNREAD: &str = "changed on the server meanwhile, and it couldn't be read again";
pub const ADDRESS_TAKEN: &str = "its address is taken on the server";
pub const ADDRESS_TAKEN_UNREAD: &str = "its address is taken on the server, and it couldn't be read";
pub const ADDRESS_TAKEN_BY_ANOTHER: &str = "its address is taken on the server by another item";
pub const SERIES_NOT_THERE: &str = "the series isn't on the server yet";
pub const NO_SUCH_OCCURRENCE: &str = "the series has no such occurrence on the server";
pub const NOT_YOUR_CALENDAR: &str = "that calendar isn't yours: an answer is given in its own";
pub const YOUR_OWN_MEETING: &str = "it is your own meeting: there is nothing to answer";
pub const NO_NEW_TIMES: &str = "the organizer takes no new time proposals";

/// Those said whole; [`REASONS_BEFORE`] come before what went wrong (`{reason}: {error}`).
pub const REASONS: [&str; 8] =
    [CHANGED_THERE, ADDRESS_TAKEN, ADDRESS_TAKEN_BY_ANOTHER, SERIES_NOT_THERE, NO_SUCH_OCCURRENCE, NOT_YOUR_CALENDAR, YOUR_OWN_MEETING, NO_NEW_TIMES];
pub const REASONS_BEFORE: [&str; 2] = [CHANGED_THERE_UNREAD, ADDRESS_TAKEN_UNREAD];

/// Something a sync says of an appointment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventWarning {
    pub said: Said,
    /// The appointment's title, or the contact's name.
    pub event: String,
    /// Guests' names, for [`Said::GuestsNotTold`].
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub names: String,
    /// What went wrong, when the wording gives it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
}

impl EventWarning {
    /// What goes in the wording ([`Said::template`]).
    pub fn values(&self) -> [(&'static str, &str); 3] {
        [("event", &self.event), ("names", &self.names), ("error", &self.error)]
    }
}

/// In English, as [`DavSync::errors`] has it (without the head the interface gives any other).
impl std::fmt::Display for EventWarning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut rest = match self.said {
            Said::Failed => "{event}: {error}",
            said => said.template(),
        };
        // Each name once, from the wording alone: a title with `{error}` in it is only a title.
        while let Some(at) = rest.find('{') {
            let (before, from) = rest.split_at(at);
            f.write_str(before)?;
            let Some((name, value)) = self.values().into_iter().find(|(k, _)| from.get(1..).is_some_and(|x| x.starts_with(&format!("{k}}}")))) else {
                return f.write_str(from);
            };
            f.write_str(value)?;
            rest = from.get(name.len().saturating_add(2)..).unwrap_or_default();
        }
        f.write_str(rest)
    }
}

impl DavSync {
    /// Say `said` of the appointment titled `event` (`names`, `error`: what its wording takes).
    pub fn warn(&mut self, said: Said, event: &str, names: &str, error: &str) {
        let w = EventWarning { said, event: event.into(), names: names.into(), error: error.into() };
        self.errors.push(w.to_string());
        self.warnings.push(w);
    }

    /// The appointment's warning that `error`, one of [`DavSync::errors`], says.
    pub fn warning_of(&self, error: &str) -> Option<&EventWarning> {
        self.warnings.iter().find(|w| w.to_string() == error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_warning_is_said_in_english_and_found_by_its_text() {
        let mut out = DavSync::default();
        out.warn(Said::GuestsNotTold, "Board {error}", "Ana", "no: {names}");
        out.warn(Said::Failed, "Lunch", "", "HTTP 500");
        out.errors.push("address books: HTTP 500".into());
        assert_eq!(out.errors[0], "Board {error}: saved, but the server wouldn't tell the guests (Ana): no: {names}");
        assert_eq!(out.errors[1], "Lunch: HTTP 500");
        let found: Vec<Option<Said>> = out.errors.iter().map(|e| out.warning_of(e).map(|w| w.said)).collect();
        assert_eq!(found, [Some(Said::GuestsNotTold), Some(Said::Failed), None]);
        for said in Said::ALL {
            assert!(said.template().contains("{event}"), "{said:?}");
        }
    }
}
