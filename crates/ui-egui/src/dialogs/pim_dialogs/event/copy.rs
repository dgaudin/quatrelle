// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Which copy of an appointment the user acts on: the one clicked in a calendar's view, or
//! opened in its window. A meeting is under one UID in the user's own calendar and in each
//! colleague's calendar opened here; the commands naming it by its UID alone change the user's
//! own copy first. What the user does from a colleague's calendar names that calendar (and its
//! account), so it's that copy that changes, or the command is refused as the calendar is
//! read-only for the user, as Outlook acts on the item clicked; never the user's own copy.
//!
//! What's hostile here: nothing; the account and calendar come from the calendar's own lists.

use quatrelle_engine::AgendaItem;
use serde_json::{Value, json};

/// The account and calendar of the copy acted on; empty: not said (the commands then take the
/// user's own copy first, as before).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EventCopy {
    pub account: String,
    pub calendar: String,
}

impl EventCopy {
    /// The copy shown by `item` in a calendar's view.
    pub fn of(item: &AgendaItem) -> EventCopy {
        EventCopy { account: item.account.clone(), calendar: item.calendar.clone() }
    }

    /// The copy in `calendar` of `account`.
    pub fn at(account: &str, calendar: &str) -> EventCopy {
        EventCopy { account: account.to_string(), calendar: calendar.to_string() }
    }

    /// `p`, a command's params naming an appointment by its UID, naming this copy as well.
    pub fn named(&self, mut p: Value) -> Value {
        if let Some(map) = p.as_object_mut() {
            if !self.account.trim().is_empty() {
                map.insert("account".into(), json!(self.account));
            }
            if !self.calendar.trim().is_empty() {
                map.insert("calendar".into(), json!(self.calendar));
            }
        }
        p
    }
}
