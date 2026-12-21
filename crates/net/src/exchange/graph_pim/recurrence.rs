// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Repeat rules: Graph's recurrence (a pattern and a range) read as an RRULE (RFC 5545), and an
//! RRULE written as Graph's recurrence.

use super::*;

const DAYS: [(&str, &str); 7] =
    [("sunday", "SU"), ("monday", "MO"), ("tuesday", "TU"), ("wednesday", "WE"), ("thursday", "TH"), ("friday", "FR"), ("saturday", "SA")];
const INDEX: [(&str, i32); 5] = [("first", 1), ("second", 2), ("third", 3), ("fourth", 4), ("last", -1)];

fn day_code(name: &str) -> Option<&'static str> {
    DAYS.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, c)| *c)
}

fn day_name(code: &str) -> Option<&'static str> {
    DAYS.iter().find(|(_, c)| c.eq_ignore_ascii_case(code)).map(|(n, _)| *n)
}

/// A Graph recurrence (pattern and range) as an RRULE.
pub fn rrule_of(r: &Value) -> Option<String> {
    let p = r.get("pattern")?;
    let interval = p.get("interval").and_then(Value::as_u64).unwrap_or(1).max(1);
    let days: Vec<&str> =
        p.get("daysOfWeek").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).filter_map(day_code).collect()).unwrap_or_default();
    let index = INDEX.iter().find(|(n, _)| *n == s(p, "index")).map_or(1, |(_, i)| *i);
    let month = p.get("month").and_then(Value::as_u64).unwrap_or(0);
    let mday = p.get("dayOfMonth").and_then(Value::as_u64).unwrap_or(0);
    // The nth of one weekday is that weekday's nth; of several ("weekday", "weekend day",
    // "day"), the nth day that is one of them, not the nth of each (five days a month).
    let by_index = match days.as_slice() {
        // No day named (EWS sends `Day`/`Weekday`/`WeekendDay` for that, read as the set below):
        // no BYSETPOS, the series keeps its start's day as before — `BYDAY=;BYSETPOS=n` would
        // match nothing and the series would disappear.
        [] => String::new(),
        [_] => format!("{index}{}", days.join(",")),
        _ => format!("{};BYSETPOS={index}", days.join(",")),
    };
    // A day past the 28th is the month's last where it has no such day, as Exchange has it.
    let by_mday = if (29..=31).contains(&mday) {
        format!("{};BYSETPOS=-1", (28..=mday).map(|d| d.to_string()).collect::<Vec<_>>().join(","))
    } else {
        mday.to_string()
    };
    // The day weeks start on, for a rule every so many weeks (Monday needn't be said).
    let week_start = day_code(&s(p, "firstDayOfWeek")).filter(|d| *d != "MO" && interval > 1).map(|d| format!(";WKST={d}")).unwrap_or_default();
    let mut rule = match s(p, "type").as_str() {
        "daily" => "FREQ=DAILY".to_string(),
        "weekly" if !days.is_empty() => format!("FREQ=WEEKLY;BYDAY={}{week_start}", days.join(",")),
        "weekly" => "FREQ=WEEKLY".to_string(),
        "absoluteMonthly" => format!("FREQ=MONTHLY;BYMONTHDAY={by_mday}"),
        "relativeMonthly" => format!("FREQ=MONTHLY;BYDAY={by_index}"),
        "absoluteYearly" => format!("FREQ=YEARLY;BYMONTH={month};BYMONTHDAY={mday}"),
        "relativeYearly" => format!("FREQ=YEARLY;BYMONTH={month};BYDAY={by_index}"),
        _ => return None,
    };
    if interval > 1 {
        rule.push_str(&format!(";INTERVAL={interval}"));
    }
    let range = r.get("range").cloned().unwrap_or(Value::Null);
    match s(&range, "type").as_str() {
        "endDate" => {
            let end = s(&range, "endDate").replace('-', "");
            if end.len() == 8 && end.chars().all(|c| c.is_ascii_digit()) {
                rule.push_str(&format!(";UNTIL={end}T235959Z"));
            }
        }
        "numbered" => {
            if let Some(n) = range.get("numberOfOccurrences").and_then(Value::as_u64).filter(|n| *n > 0) {
                rule.push_str(&format!(";COUNT={n}"));
            }
        }
        _ => {}
    }
    Some(rule)
}

/// An RRULE as a Graph recurrence, starting on `start`'s day; `None` for what Graph can't say.
pub fn recurrence_of(rule: &str, start: i64) -> Option<Value> {
    let parts: Vec<(String, String)> =
        rule.split(';').filter_map(|p| p.split_once('=')).map(|(k, v)| (k.trim().to_ascii_uppercase(), v.trim().to_ascii_uppercase())).collect();
    let get = |k: &str| parts.iter().find(|(x, _)| x == k).map(|(_, v)| v.as_str());
    let interval: u64 = get("INTERVAL").and_then(|v| v.parse().ok()).unwrap_or(1);
    let byday: Vec<(i32, &str)> = get("BYDAY")
        .map(|v| {
            v.split(',')
                .filter_map(|d| {
                    let code = d.get(d.len().saturating_sub(2)..)?;
                    let n = d.get(..d.len().saturating_sub(2)).and_then(|n| if n.is_empty() { Some(0) } else { n.parse().ok() })?;
                    Some((n, day_name(code)?))
                })
                .collect()
        })
        .unwrap_or_default();
    let (y, m, d) = quatrelle_model::dates::civil_from_days(start.div_euclid(86_400));
    // The nth of several weekdays is said with `BYSETPOS` (its days without a number); the
    // 29th to 31st, or the month's last, as those days and `BYSETPOS=-1`: its largest.
    let set_pos = get("BYSETPOS").and_then(|v| v.parse::<i32>().ok());
    let byday: Vec<(i32, &str)> = match set_pos {
        Some(nth) if byday.iter().all(|(n, _)| *n == 0) => byday.into_iter().map(|(_, d)| (nth, d)).collect(),
        _ => byday,
    };
    let month_days: Vec<u32> = get("BYMONTHDAY").map(|v| v.split(',').filter_map(|d| d.trim().parse::<u32>().ok()).collect()).unwrap_or_default();
    // The 29th to 31st, or the month's last, said as `BYMONTHDAY=28,…,N` with `BYSETPOS=-1`: its
    // largest day. Any other list keeps the start's day, as before (one day alone is taken).
    let month_day = match (set_pos, month_days.as_slice()) {
        (Some(-1), [28, rest @ ..])
            if !rest.is_empty()
                && rest.iter().copied().eq(29..=28 + u32::try_from(rest.len()).unwrap_or(0))
                && rest.last().is_some_and(|n| *n <= 31) =>
        {
            month_days.last().copied()
        }
        (_, [day]) => Some(*day),
        _ => None,
    };
    let index = |n: i32| INDEX.iter().find(|(_, i)| *i == n).map_or("first", |(name, _)| *name);
    let days: Vec<&str> = byday.iter().map(|(_, d)| *d).collect();
    let pattern = match get("FREQ")? {
        "DAILY" => json!({"type": "daily", "interval": interval}),
        "WEEKLY" => {
            let start_day = DAYS.get(usize::try_from((start.div_euclid(86_400) + 4).rem_euclid(7)).unwrap_or(0)).map_or("monday", |(n, _)| *n);
            // Weeks start on the rule's day (Monday when it doesn't say: RFC 5545's).
            let first = get("WKST").and_then(day_name).unwrap_or("monday");
            json!({"type": "weekly", "interval": interval, "daysOfWeek": if days.is_empty() { vec![start_day] } else { days }, "firstDayOfWeek": first})
        }
        "MONTHLY" => match byday.first() {
            Some((n, _)) => json!({"type": "relativeMonthly", "interval": interval, "daysOfWeek": days, "index": index(*n)}),
            None => {
                json!({"type": "absoluteMonthly", "interval": interval, "dayOfMonth": month_day.unwrap_or(d)})
            }
        },
        "YEARLY" => {
            let month = get("BYMONTH").and_then(|v| v.parse::<u32>().ok()).unwrap_or(m);
            match byday.first() {
                Some((n, _)) => json!({"type": "relativeYearly", "interval": interval, "month": month, "daysOfWeek": days, "index": index(*n)}),
                None => {
                    json!({"type": "absoluteYearly", "interval": interval, "month": month, "dayOfMonth": month_day.unwrap_or(d)})
                }
            }
        }
        _ => return None,
    };
    let start_date = format!("{y:04}-{m:02}-{d:02}");
    // The rule comes from a calendar file: an `UNTIL` is a date only when it starts with eight
    // digits (cut on bytes, anything else stopped the account's thread).
    let until = get("UNTIL").and_then(|u| u.get(..8)).filter(|d| d.bytes().all(|b| b.is_ascii_digit()));
    let range = if let Some((y, m, d)) = until.and_then(|u| Some((u.get(0..4)?, u.get(4..6)?, u.get(6..8)?))) {
        json!({"type": "endDate", "startDate": start_date, "endDate": format!("{y}-{m}-{d}")})
    } else if let Some(n) = get("COUNT").and_then(|v| v.parse::<u64>().ok()) {
        json!({"type": "numbered", "startDate": start_date, "numberOfOccurrences": n})
    } else {
        json!({"type": "noEnd", "startDate": start_date})
    };
    Some(json!({"pattern": pattern, "range": range}))
}
