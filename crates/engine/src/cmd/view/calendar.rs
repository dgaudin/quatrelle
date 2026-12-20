// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Commands: the calendar's own view (Calendar › View and its side pane): the calendars shown,
//! their colours, places and groups, side by side or overlaid; the time scale, the working hours
//! and the tasks due under the days; calendars made, renamed, deleted, copied, and sent by mail.

use super::*;

/// Most calendar group headers remembered as folded on this computer: a run of commands can't
/// fill the setting. The oldest name gives way when the list is full.
const MAX_FOLDED_CALENDAR_GROUPS: usize = 128;

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("calendar.show", "Show or hide a calendar", "Calendar › Calendars", |s, v| {
            let account = p::req_str(v, "account")?.to_string();
            let calendar = p::req_str(v, "calendar")?.to_string();
            if !s.pim.get(&account).is_some_and(|p| p.calendars.iter().any(|c| c.id == calendar)) {
                return Err(CmdError::Params(format!("no calendar `{calendar}` in `{account}`")));
            }
            let key = Session::calendar_key(&account, &calendar);
            let shown = p::bool(v, "shown").unwrap_or(s.prefs.hidden_calendars.contains(&key));
            if shown {
                s.prefs.hidden_calendars.remove(&key);
            } else {
                s.prefs.hidden_calendars.insert(key);
            }
            s.pim_revision = s.pim_revision.wrapping_add(1);
            Ok(json!({"account": account, "calendar": calendar, "shown": shown}))
        })
        .params(r#"{"account": string, "calendar": string, "shown"?: bool (default: the other way)}"#),
        CommandSpec::new("calendar.groupFold", "Fold or unfold a calendar group", "Calendar › Calendars", |s, v| {
            let group: String = p::req_str(v, "group")?.chars().take(quatrelle_model::pim::MAX_CALENDAR_NAME + 64).collect();
            let folded = p::bool(v, "folded").unwrap_or(!s.prefs.folded_calendar_groups.contains(&group));
            if folded {
                if !s.prefs.folded_calendar_groups.contains(&group)
                    && s.prefs.folded_calendar_groups.len() >= MAX_FOLDED_CALENDAR_GROUPS
                    && let Some(oldest) = s.prefs.folded_calendar_groups.iter().next().cloned()
                {
                    s.prefs.folded_calendar_groups.remove(&oldest);
                }
                s.prefs.folded_calendar_groups.insert(group.clone());
            } else {
                s.prefs.folded_calendar_groups.remove(&group);
            }
            Ok(json!({"group": group, "folded": folded}))
        })
        .params(r#"{"group": string, "folded"?: bool (default: the other way)} (kept on this computer)"#),
        CommandSpec::new("calendar.sideBySide", "Side by side", "Calendar › View", |s, v| {
            s.prefs.calendars_side_by_side = p::bool(v, "on").unwrap_or(!s.prefs.calendars_side_by_side);
            Ok(json!({"on": s.prefs.calendars_side_by_side}))
        })
        .params(r#"{"on"?: bool (each calendar in a column of its own in day and week)}"#),
        CommandSpec::new("calendar.months", "Months in the side pane", "Calendar › Side pane", |s, v| {
            let n = p::u64(v, "count").ok_or_else(|| CmdError::Params("`count` is required (1 to 6)".into()))?;
            s.prefs.calendar_months = u8::try_from(n.clamp(1, 6)).unwrap_or(1);
            Ok(json!({"count": s.prefs.calendar_months}))
        })
        .params(r#"{"count": number (1 to 6)}"#),
        CommandSpec::new("calendar.showOnly", "Show only this calendar", "Calendar › Calendars", |s, v| {
            s.show_only_calendar(p::req_str(v, "account")?, p::req_str(v, "calendar")?)
        })
        .params(r#"{"account": string, "calendar": string} (every other calendar, of every account, hidden)"#),
        CommandSpec::new("calendar.color", "Calendar color", "Calendar › Calendars", |s, v| {
            let color = match v.get("color") {
                None => return Err(CmdError::Params("`color` is required (0 to 15, 16, or null)".into())),
                Some(Value::Null) => None,
                Some(c) => Some(c.as_u64().and_then(|n| u8::try_from(n).ok()).ok_or_else(|| CmdError::Params("`color` is 0 to 15, 16, or null".into()))?),
            };
            s.set_calendar_color(p::req_str(v, "account")?, p::req_str(v, "calendar")?, color)
        })
        .params(r#"{"account": string, "calendar": string, "color": 0..15 (one of the palette's 16) | 16 (the account's) | null (automatic: the server's)} (kept on this computer)"#),
        CommandSpec::new("calendar.moveUp", "Move up", "Calendar › Calendars", |s, v| s.move_calendar(p::req_str(v, "account")?, p::req_str(v, "calendar")?, true))
            .params(r#"{"account": string, "calendar": string} (before the one above it in its group, kept on this computer)"#),
        CommandSpec::new("calendar.moveDown", "Move down", "Calendar › Calendars", |s, v| {
            s.move_calendar(p::req_str(v, "account")?, p::req_str(v, "calendar")?, false)
        })
        .params(r#"{"account": string, "calendar": string} (after the one below it in its group, kept on this computer)"#),
        CommandSpec::new("calendar.place", "Move calendar", "Calendar › Calendars", |s, v| {
            s.place_calendar(p::req_str(v, "account")?, p::req_str(v, "calendar")?, p::req_str(v, "target")?, p::bool(v, "after").unwrap_or(false))
        })
        .params(r#"{"account": string, "calendar": string, "target": string, "after"?: bool} (put just before, or after, `target`, as a drag in the pane puts it: in target's group, moved there on the server when it's another; the order kept on this computer)"#),
        CommandSpec::new("calendar.create", "New calendar", "Calendar › Calendars", |s, v| s.create_calendar(p::req_str(v, "account")?, p::req_str(v, "name")?))
            .params(r#"{"account": string, "name": string (up to 255 characters)} (made on the account's server, Microsoft 365's or Exchange's; it shows once the calendars are read again)"#)
            .when(calendars_made),
        CommandSpec::new("calendar.rename", "Rename calendar", "Calendar › Calendars", |s, v| {
            s.rename_calendar(p::req_str(v, "account")?, p::req_str(v, "calendar")?, p::req_str(v, "name")?)
        })
        .params(r#"{"account": string, "calendar": string, "name": string (up to 255 characters)} (one of the account's own, not its main one)"#)
        .when(calendars_made),
        CommandSpec::new("calendar.delete", "Delete calendar", "Calendar › Calendars", |s, v| s.delete_calendar(p::req_str(v, "account")?, p::req_str(v, "calendar")?))
            .params(r#"{"account": string, "calendar": string} (one of the account's own, not its main one; its events go with it, into Deleted Items)"#)
            .when(calendars_made)
            .asks(),
        CommandSpec::new("calendar.group.create", "New calendar group", "Calendar › Calendars", |s, v| {
            s.create_calendar_group(p::req_str(v, "account")?, p::req_str(v, "name")?)
        })
        .params(r#"{"account": string, "name": string (up to 255 characters)} (kept on the account's server: Exchange's navigation shortcuts, Microsoft 365's calendar groups)"#)
        .when(calendars_made),
        CommandSpec::new("calendar.group.rename", "Rename calendar group", "Calendar › Calendars", |s, v| {
            s.rename_calendar_group(p::req_str(v, "account")?, p::req_str(v, "group")?, p::req_str(v, "name")?)
        })
        .params(r#"{"account": string, "group": string, "name": string (up to 255 characters)} (kept on the account's server)"#)
        .when(calendars_made),
        CommandSpec::new("calendar.group.delete", "Delete calendar group", "Calendar › Calendars", |s, v| {
            s.delete_calendar_group(p::req_str(v, "account")?, p::req_str(v, "group")?)
        })
        .params(r#"{"account": string, "group": string} (the account's own calendars go back to My Calendars; other people's leave the list)"#)
        .when(calendars_made),
        CommandSpec::new("calendar.group.move", "Move calendar group", "Calendar › Calendars", |s, v| {
            let up = p::bool(v, "up").ok_or_else(|| CmdError::Params("`up` is required (true: up, false: down)".into()))?;
            s.move_calendar_group(p::req_str(v, "account")?, p::req_str(v, "group")?, up)
        })
        .params(r#"{"account": string, "group": string, "up": bool} (the order is the server's)"#)
        .when(calendars_made),
        CommandSpec::new("calendar.moveTo", "Move a calendar to a group", "Calendar › Calendars", |s, v| {
            s.move_calendar_to_group(p::req_str(v, "account")?, p::req_str(v, "calendar")?, p::str(v, "group").unwrap_or(""))
        })
        .params(r#"{"account": string, "calendar": string, "group": string} (empty: My Calendars; kept on the account's server)"#)
        .when(calendars_made),
        CommandSpec::new("calendar.remove", "Remove from the list", "Calendar › Calendars", |s, v| {
            s.remove_calendar(p::req_str(v, "account")?, p::req_str(v, "calendar")?)
        })
        .params(r#"{"account": string, "calendar": string} (on this computer only, never on the server: out of the side pane and the calendar, no longer read on Exchange and Microsoft 365; not the account's main one, nor one opened by its owner's address or subscribed to by its link)"#),
        CommandSpec::new("calendar.restore", "Bring back to the list", "Calendar › Calendars", |s, v| {
            s.restore_calendar(p::req_str(v, "account")?, p::req_str(v, "calendar")?)
        })
        .params(r#"{"account": string, "calendar": string} → {"restored": bool} (a calendar removed from the list: listed, and read again)"#),
        CommandSpec::new("calendar.timeScale", "Time scale", "Calendar › View › Arrangement", |s, v| {
            if let Some(m) = v.get("minutes") {
                let n = m.as_u64().and_then(|n| u8::try_from(n).ok()).filter(|n| crate::TIME_SCALES.contains(n));
                s.prefs.calendar_look.time_scale = n.ok_or_else(|| CmdError::Params("`minutes` is 60, 30, 15, 10, 6 or 5".into()))?;
            }
            Ok(json!({"minutes": s.prefs.calendar_look.scale()}))
        })
        .params(r#"{"minutes"?: 60|30|15|10|6|5 (what a line of the Day and Week views stands for; kept)}"#),
        CommandSpec::new("calendar.workHours", "Working hours", "Calendar › View › Arrangement", work_hours).params(
            r#"{"only"?: bool (only the working hours drawn in the Day and Week views), "start"?: "HH:MM", "end"?: "HH:MM" (when the working day starts and ends, on the half hour; kept; every day's, unless "day" is given), "days"?: [number] (the days worked, 0 Monday … 6 Sunday; the work week shows those alone), "eachDay"?: bool (each day its own hours; off, those most of the days had), "day"?: number (0 Monday … 6 Sunday: the one whose own hours "start" and "end" set; needs eachDay)} → {"only", "start", "end", "days", "eachDay"?: [{"day", "start", "end"}], "zone"?: {"name", "offset": minutes east of UTC now} (the time zone the hours are in, when it isn't this computer's: a far mailbox's, see calendar.workTimeHere)} (an Exchange mailbox's work time, which colleagues see, follows)"#,
        )
        .asks(),
        CommandSpec::new("calendar.dailyTasks", "Daily task list", "Calendar › View › Layout", |s, v| {
            let look = &mut s.prefs.calendar_look;
            look.daily_tasks = p::bool(v, "on").unwrap_or(!look.daily_tasks);
            Ok(json!({"on": look.daily_tasks}))
        })
        .params(r#"{"on"?: bool (the tasks and flagged mail due listed under each day of the Day and Week views; default: the other way)}"#),
        CommandSpec::new("calendar.tasksDue", "Tasks due by day", "Calendar › View › Layout", |s, v| {
            let (d0, d1) = s.cal_days();
            let first = day_param(s, v, "from")?.unwrap_or(d0);
            let days = p::u64(v, "days").map_or(d1 - d0, |n| i64::try_from(n.min(42)).unwrap_or(42));
            let by_day = s.daily_tasks(first, days);
            Ok(json!(by_day.iter().map(|(day, rows, more)| json!({
                "date": ymd(*day),
                "tasks": rows.iter().map(|r| json!({"uid": r.uid(), "subject": r.subject(), "due": r.due().map(ymd), "mail": r.mail().is_some()})).collect::<Vec<_>>(),
                "more": more,
            })).collect::<Vec<_>>()))
        })
        .params(r#"{"from"?: "YYYY-MM-DD", "days"?: number (up to 42; default: the days shown)} → [{"date", "tasks": [{"uid", "subject", "due", "mail"}], "more"}] (what's late under today)"#),
        CommandSpec::new("calendar.sendByMail", "Send calendar by mail", "Calendar › Home › Share", |s, v| {
            let (d0, d1) = s.cal_days();
            let first = day_param(s, v, "from")?.unwrap_or(d0);
            let last = day_param(s, v, "to")?.unwrap_or(d1 - 1);
            let days = crate::session::pim::MailedDays {
                first,
                last,
                private: p::bool(v, "private").unwrap_or(false),
                notes: p::bool(v, "notes").unwrap_or(false),
            };
            s.send_calendar_by_mail(p::req_str(v, "account")?, p::req_str(v, "calendar")?, days, p::str(v, "subject"))
        })
        .params(r#"{"account": string, "calendar": string, "from"?: "YYYY-MM-DD", "to"?: "YYYY-MM-DD" (both included, three years at most; default: the days shown), "private"?: bool (private appointments too; default false), "notes"?: bool (the appointments' notes and links to join them online too; default false), "subject"?: string} → {"compose": id, "attached": file name, "events": n} (a new message with the calendar file attached, to address and send: nothing is sent; no guest's address goes)"#)
        .when(|s| if s.accounts.is_empty() { Some("add an account first") } else { None }),
        CommandSpec::new("calendar.copy", "Copy calendar", "Calendar › Folder › Actions", |s, v| {
            s.copy_calendar(p::req_str(v, "account")?, p::req_str(v, "calendar")?, p::req_str(v, "toAccount")?, p::req_str(v, "toCalendar")?)
        })
        .params(r#"{"account": string, "calendar": string, "toAccount": string, "toCalendar": string} → {"copied": n, "leftOut": n, "changedOccurrences": n} (each appointment a new one of yours in toCalendar, a calendar of your own: without its guests, so nobody is told; a series with its rule, its changed occurrences as the rule has them)"#),
        CommandSpec::new("calendar.group.save", "Save as new calendar group", "Calendar › Home › Manage calendars", |s, v| {
            s.save_calendar_group(p::req_str(v, "account")?, p::req_str(v, "name")?)
        })
        .params(r#"{"account": string, "name": string (up to 255 characters)} → {"group", "moved": [calendar id], "stayed": [{"calendar", "why"}]} (made on the account's server, Exchange's; the account's calendars shown move into it, not its main one)"#)
        .when(calendars_made),
    ]
}

/// The working hours set, whether only they are drawn, the days worked, and each day's own hours.
/// A refusal changes nothing.
fn work_hours(s: &mut Session, v: &Value) -> CmdResult {
    let time = |name: &str| match v.get(name) {
        None => Ok(None),
        Some(t) => {
            t.as_str().and_then(crate::parse_time_of_day).map(Some).ok_or_else(|| CmdError::Params(format!("`{name}` is a time of day, HH:MM")))
        }
    };
    let days = match v.get("days") {
        None => None,
        Some(d) => {
            let list = d.as_array().ok_or_else(|| CmdError::Params("`days` is a list of days, 0 (Monday) to 6 (Sunday)".into()))?;
            Some(list.iter().map(|x| x.as_u64().and_then(|x| u32::try_from(x).ok()).unwrap_or(u32::MAX)).collect::<Vec<u32>>())
        }
    };
    let day = v.get("day").map(|d| d.as_u64().and_then(|d| u32::try_from(d).ok()).unwrap_or(u32::MAX));
    let each = match v.get("eachDay") {
        None => None,
        Some(on) => Some(on.as_bool().ok_or_else(|| CmdError::Params("`eachDay` is true or false".into()))?),
    };
    let only = match v.get("only") {
        None => None,
        Some(on) => Some(on.as_bool().ok_or_else(|| CmdError::Params("`only` is true or false".into()))?),
    };
    let (start, end) = (time("start")?, time("end")?);
    let was = s.prefs.calendar_look.clone();
    let done = (|| {
        if let Some(on) = each {
            s.set_hours_each_day(on)?;
        }
        s.set_work_time(days.as_deref(), start, end, day)?;
        if let Some(only) = only {
            s.prefs.calendar_look.working_hours_only = only;
        }
        Ok(s.work_json())
    })();
    if done.is_err() {
        s.prefs.calendar_look = was;
    }
    done
}

/// A local day given as `YYYY-MM-DD` (or `today`), when it's given.
fn day_param(s: &Session, v: &Value, name: &str) -> Result<Option<i64>, CmdError> {
    let Some(text) = v.get(name) else { return Ok(None) };
    let text = text.as_str().map(str::trim).ok_or_else(|| CmdError::Params(format!("`{name}` is a date (YYYY-MM-DD)")))?;
    if text == "today" {
        return Ok(Some(quatrelle_model::dates::today(&s.clock)));
    }
    parse_local(text, &quatrelle_model::dates::Clock::default())
        .filter(|(_, all_day)| *all_day)
        .map(|(t, _)| Some(t.div_euclid(86_400)))
        .ok_or_else(|| CmdError::Params(format!("`{text}` is not a date (YYYY-MM-DD)")))
}

/// A local day as `YYYY-MM-DD`.
fn ymd(day: i64) -> String {
    let (y, m, d) = quatrelle_model::dates::civil_from_days(day);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Calendars are made, renamed and deleted where an account's server allows it (each calendar
/// says more: `Session::calendar_change`).
fn calendars_made(s: &Session) -> Option<&'static str> {
    if s.accounts.iter().any(|a| a.config.makes_calendars()) { None } else { Some("add a Microsoft 365 or Exchange account first") }
}
