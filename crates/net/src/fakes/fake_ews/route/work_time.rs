// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake EWS server's work time: when colleagues work, as `GetUserAvailability` lays it in
//! each one's free/busy view.

/// What the fake keeps of people's work time.
#[derive(Default)]
pub struct WorkTime {
    /// A colleague's `<t:WorkingHours>` element as written in their free/busy view, by address.
    pub working_hours: Vec<(String, String)>,
}

impl WorkTime {
    /// The `WorkingHours` element of `email`'s free/busy view: none when it isn't set.
    pub(super) fn working_hours_of(&self, email: &str) -> &str {
        self.working_hours.iter().find(|(e, _)| e.eq_ignore_ascii_case(email.trim())).map_or("", |(_, xml)| xml.as_str())
    }
}
