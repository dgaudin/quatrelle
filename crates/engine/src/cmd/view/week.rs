// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: how the calendar's weeks are shown (File › Options › Calendar): the number of each
//! week beside it in the month grids.

use super::*;

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("calendar.weekNumbers", "Show week numbers", "File › Options › Calendar", |s, v| {
            let look = &mut s.prefs.calendar_look;
            look.week_numbers = p::bool(v, "on").unwrap_or(!look.week_numbers);
            Ok(json!({"on": look.week_numbers}))
        })
        .params(r#"{"on"?: bool (each week's ISO 8601 number beside it in the month grids; default: the other way; kept)}"#),
    ]
}
