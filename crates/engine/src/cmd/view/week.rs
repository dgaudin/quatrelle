// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Commands: how the calendar's weeks are shown (File › Options › Calendar): the number of each
//! week beside it in the month grids, the day weeks start on, and the time zone the work hours
//! are in.

use super::*;

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("calendar.weekNumbers", "Show week numbers", "File › Options › Calendar", |s, v| {
            let look = &mut s.prefs.calendar_look;
            look.week_numbers = p::bool(v, "on").unwrap_or(!look.week_numbers);
            Ok(json!({"on": look.week_numbers}))
        })
        .params(r#"{"on"?: bool (each week's ISO 8601 number beside it in the month grids; default: the other way; kept)}"#),
        CommandSpec::new("calendar.firstDay", "First day of week", "File › Options › Calendar", |s, v| {
            let day = match v.get("day") {
                None => return Err(CmdError::Params("`day` is required: a weekday, 0 (Monday) to 6 (Sunday), or null".into())),
                Some(Value::Null) => None,
                Some(d) => Some(
                    d.as_u64()
                        .and_then(|d| u8::try_from(d).ok())
                        .filter(|d| *d < 7)
                        .ok_or_else(|| CmdError::Params("`day` is a weekday, 0 (Monday) to 6 (Sunday), or null".into()))?,
                ),
            };
            s.set_first_day(day);
            Ok(json!({"day": day, "first": s.first_day()}))
        })
        .params(r#"{"day": 0..6 (0 Monday … 6 Sunday) | null (the interface language's)} → {"day": the one chosen or null, "first": the one weeks start on} (the calendar's weeks only: its views, small months, date boxes, repeats and printing; kept)"#),
        // The work hours stay as they read; a mailbox's they were taken from, which colleagues see,
        // is written over: an agent asks first.
        CommandSpec::new("calendar.workTimeHere", "Use this computer's time zone", "File › Options › Calendar", |s, _| s.work_time_here())
            .params(r#"{} → as calendar.workHours answers (the work hours, taken from a mailbox in a time zone where they'd run past midnight here, put back in this computer's: they read the same, now in this zone; an Exchange mailbox's work time follows; nothing changes when they're in it already)"#)
            .asks(),
    ]
}
