// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An appointment's change the server refused for good, or whose server's copy won
//! ([`crate::pim::DavSync::refused_changes`], [`crate::pim::DavSync::set_aside`]), and the copy it was made
//! to: its UID, its occurrence and its calendar. A meeting is under one UID in the user's own
//! calendar and in each colleague's calendar opened here, and a series shares its UID with its
//! changed occurrences: the refusal named the UID and the occurrence only, so a change refused on
//! a colleague's copy (a calendar the user may only read) let go of the change waiting on the
//! user's own copy too, which never went, and had the server's copy read back over it. Only the
//! copy refused is touched now.
//!
//! What's hostile here: a sync's result written by an older version, without the calendar (a
//! pair). It's read all the same, and means what it meant then, as nearly as it can: the copy
//! that isn't the user's own, when there's one (only those were refused for want of rights),
//! else every copy, as before.

use serde::{Deserialize, Serialize};

use super::kept_with_own;
use crate::pim::StoredEvent;

/// The copy of an appointment whose change the server refused or set aside.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Kept", into = "(String, Option<i64>, String)")]
pub struct RefusedChange {
    pub uid: String,
    /// The occurrence (`RECURRENCE-ID`); `None`: the series, or a single appointment.
    pub recurrence_id: Option<i64>,
    /// The calendar of the copy; empty: not said (a result kept by an older version).
    pub calendar: String,
}

/// How a refusal is kept: `[uid, occurrence, calendar]`, or `[uid, occurrence]` by an older
/// version.
#[derive(Deserialize)]
#[serde(untagged)]
enum Kept {
    Now(String, Option<i64>, String),
    Before(String, Option<i64>),
}

impl From<Kept> for RefusedChange {
    fn from(k: Kept) -> Self {
        match k {
            Kept::Now(uid, recurrence_id, calendar) => RefusedChange { uid, recurrence_id, calendar },
            Kept::Before(uid, recurrence_id) => RefusedChange { uid, recurrence_id, calendar: String::new() },
        }
    }
}

impl From<RefusedChange> for (String, Option<i64>, String) {
    fn from(r: RefusedChange) -> Self {
        (r.uid, r.recurrence_id, r.calendar)
    }
}

impl RefusedChange {
    /// The refusal of the change made to `e`: that copy alone.
    pub fn of(e: &StoredEvent) -> Self {
        RefusedChange { uid: e.event.uid.clone(), recurrence_id: e.event.recurrence_id, calendar: e.calendar.clone() }
    }

    /// Whether `e`, one of `events` (an account's), is the copy refused: the one in its calendar;
    /// with none said, one that isn't the user's own when `events` has one, else any.
    pub fn names(&self, e: &StoredEvent, events: &[StoredEvent]) -> bool {
        let same = |x: &StoredEvent| x.event.uid == self.uid && x.event.recurrence_id == self.recurrence_id;
        if !same(e) {
            return false;
        }
        if !self.calendar.is_empty() {
            return e.calendar == self.calendar;
        }
        !kept_with_own(&e.calendar) || !events.iter().any(|x| same(x) && !kept_with_own(&x.calendar))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ical::CalEvent;

    fn copy(calendar: &str, uid: &str, at: Option<i64>) -> StoredEvent {
        StoredEvent { calendar: calendar.into(), event: CalEvent { uid: uid.into(), recurrence_id: at, ..Default::default() }, ..Default::default() }
    }

    /// Kept with its calendar; one kept by an older version, without it, still read, and taken
    /// for the colleague's copy beside the user's own, or for the only copy there is.
    #[test]
    fn a_refusal_names_its_copy_and_one_kept_without_a_calendar_is_read() {
        let r = RefusedChange { uid: "m".into(), recurrence_id: Some(7), calendar: "shared:ana@example.com".into() };
        let json = serde_json::to_value(&r).unwrap();
        assert_eq!(json, serde_json::json!(["m", 7, "shared:ana@example.com"]));
        assert_eq!(serde_json::from_value::<RefusedChange>(json).unwrap(), r);
        let old: Vec<RefusedChange> = serde_json::from_value(serde_json::json!([["m", null], ["n", 7]])).unwrap();
        assert_eq!(old[0], RefusedChange { uid: "m".into(), recurrence_id: None, calendar: String::new() });
        assert!(serde_json::from_value::<RefusedChange>(serde_json::json!(["m"])).is_err());
        assert!(serde_json::from_value::<RefusedChange>(serde_json::json!({"uid": 3})).is_err());
        let (mine, hers) = (copy("ews:calendar", "m", None), copy("shared:ana@example.com", "m", None));
        let both = [mine.clone(), hers.clone()];
        assert!(!old[0].names(&mine, &both) && old[0].names(&hers, &both), "the colleague's copy");
        assert!(old[0].names(&mine, std::slice::from_ref(&mine)), "the only one");
        let said = RefusedChange::of(&mine);
        assert!(said.names(&mine, &both) && !said.names(&hers, &both));
        assert!(!said.names(&copy("ews:calendar", "m", Some(7)), &both), "another occurrence");
    }
}
