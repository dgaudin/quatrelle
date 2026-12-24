// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Graph: a message's marks — read, flagged or complete, its follow-up dates, replied to or
//! forwarded — as Graph's JSON gives them, and the changes made to them.

use quatrelle_model::{FieldChange, Flag};

use super::*;

/// A message's flags as the model knows them.
pub(super) fn flags(m: &Value) -> Flags {
    let mut names: Vec<&str> = Vec::new();
    if m.get("isRead").and_then(Value::as_bool) == Some(true) {
        names.push("\\Seen");
    }
    if m.get("isDraft").and_then(Value::as_bool) == Some(true) {
        names.push("\\Draft");
    }
    let flag = m.get("flag");
    let complete = match flag.and_then(|f| f.get("flagStatus")).and_then(Value::as_str) {
        Some("flagged") => {
            names.push("\\Flagged");
            false
        }
        // Marked complete: Graph keeps one status for both.
        Some("complete") => {
            names.push(quatrelle_model::FOLLOW_UP_COMPLETE);
            true
        }
        _ => false,
    };
    let mut f = Flags::from_imap(names);
    // A time Graph gives (a `dateTimeTimeZone`), in UTC (asked so: `PREFER`); one in another
    // zone is left out, as the completion's.
    let time = |key: &str| {
        let t = flag?.get(key)?;
        t.get("timeZone").and_then(Value::as_str).is_none_or(|z| z.eq_ignore_ascii_case("UTC")).then_some(t)?;
        t.get("dateTime").and_then(Value::as_str).and_then(jmap::utc_date).filter(|t| *t > 0)
    };
    // When it was done, in UTC (asked so: `PREFER`); a time in another zone is left out.
    if complete {
        f.completed = time("completedDateTime").unwrap_or(0);
    }
    // Its follow-up dates (Graph's `message.flag`): no reminder, which Graph has nowhere for.
    // Graph keeps them as instants; each is a day ([`day_of`]), kept as the floating midnight
    // (`day * 86_400`) Exchange's `PidLidTask*Date` uses, so one convention serves both.
    let zone = crate::system_zone();
    let as_floating = |t: i64| day_of(t, &zone).saturating_mul(86_400);
    f.follow_up = quatrelle_model::FollowUp {
        start: time("startDateTime").map(as_floating).unwrap_or(0),
        due: time("dueDateTime").map(as_floating).unwrap_or(0),
        ..Default::default()
    };
    // Replied to (102, 103 to all, with the keyword that says so) or forwarded (104), the last of
    // them, and when, read as EWS reads them.
    let prop = |tag: &str| extended(m, tag);
    let verb = prop("0x1081").and_then(|v| v.trim().parse::<i64>().ok());
    f.answered = matches!(verb, Some(crate::ews::VERB_REPLY | crate::ews::VERB_REPLY_ALL));
    f.forwarded = verb == Some(crate::ews::VERB_FORWARD);
    if verb == Some(crate::ews::VERB_REPLY_ALL) {
        f.set_keyword(quatrelle_model::REPLIED_ALL, true);
    }
    if f.answered || f.forwarded {
        f.acted = prop("0x1082").map_or(0, crate::ews::verb_time);
    }
    super::sorting::read(m, &mut f);
    f
}

/// The day (since 1970) of a follow-up date Graph gives as the instant `t`: the date it's written
/// at, when that's a midnight UTC (Microsoft To Do, and [`flag_patch`]); the day that starts here
/// then, when it's a midnight here (Outlook, and Quatrelle up to 1.12); otherwise the nearest date,
/// another zone's midnight being less than half a day from it.
fn day_of(t: i64, zone: &quatrelle_model::zone::Zone) -> i64 {
    const DAY: i64 = 86_400;
    let here = t.saturating_add(zone.offset_at(t));
    if t.rem_euclid(DAY) != 0 && here.rem_euclid(DAY) == 0 { here.div_euclid(DAY) } else { t.saturating_add(DAY / 2).div_euclid(DAY) }
}

/// The change a flag or follow-up op makes to a message on the server (`None`: nothing Graph
/// keeps). Graph's one `flagStatus` holds both the flag and the follow-up marked complete: the
/// engine sends the keyword taken off before the flag is set, and put on after it (adapted from
/// upstream 39d8684).
pub(super) fn flag_patch(op: &Op) -> Option<Value> {
    match op {
        Op::SetFlag { flag: Flag::Seen, on, .. } => Some(json!({"isRead": on})),
        Op::SetFlag { flag: Flag::Flagged, on, .. } => Some(json!({"flag": {"flagStatus": if *on { "flagged" } else { "notFlagged" }}})),
        Op::SetKeyword { keyword, on, .. } if keyword.eq_ignore_ascii_case(quatrelle_model::FOLLOW_UP_COMPLETE) => {
            Some(json!({"flag": {"flagStatus": if *on { "complete" } else { "notFlagged" }}}))
        }
        // Its follow-up dates (Graph's `message.flag.startDateTime`/`dueDateTime`, in UTC): only
        // the fields the change names are sent — a date taken off is nulled, an unnamed one left
        // as the server has it. Graph has no reminder on a flag. A day comes as its floating
        // midnight (`day * 86_400`) and goes as its date at midnight UTC, not as the instant it
        // starts where the user is: Microsoft To Do and Outlook show the date as written, which
        // east of UTC was the day before's.
        Op::SetFollowUp { start, due, .. } => {
            let time = |c: Option<FieldChange>| match c {
                Some(FieldChange::Set(t)) => {
                    Some(json!({"dateTime": utc(t.saturating_sub(t.rem_euclid(86_400))).trim_end_matches('Z'), "timeZone": "UTC"}))
                }
                Some(FieldChange::Clear) => Some(Value::Null),
                None => None,
            };
            let due_v = time(*due);
            let start_v = time(*start);
            // Graph refuses a due date without a start one (a 400): the engine sends the start
            // along only when the server has none yet, so a named due never rewrites a start
            // the server already has.
            let mut flag = serde_json::Map::new();
            if let Some(v) = start_v {
                flag.insert("startDateTime".into(), v);
            }
            if let Some(v) = due_v {
                flag.insert("dueDateTime".into(), v);
            }
            if flag.is_empty() {
                return None;
            }
            // Its dates with the flag still on: it stays flagged (clearing them all leaves the
            // flag as it was).
            if matches!(start, Some(FieldChange::Set(_))) || matches!(due, Some(FieldChange::Set(_))) {
                flag.insert("flagStatus".into(), json!("flagged"));
            }
            Some(json!({ "flag": Value::Object(flag) }))
        }
        // Replied to or forwarded here: the original marked as Outlook marks it (as over EWS:
        // `crate::ews` says where the values come from). Taken off, nothing: the next one
        // replaces the last.
        Op::SetFlag { flag: flag @ (Flag::Answered | Flag::Forwarded), on: true, all, .. } => {
            let (verb, icon) = crate::ews::replied_verb(*flag == Flag::Forwarded, *all);
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
            Some(json!({"singleValueExtendedProperties": [
                {"id": "Integer 0x1081", "value": verb.to_string()},
                {"id": "SystemTime 0x1082", "value": quatrelle_jmap::utc_date_string(now)},
                {"id": "Integer 0x1080", "value": icon.to_string()},
            ]}))
        }
        _ => None,
    }
}

/// How many times a message's change is sent while the server answers that the message is being
/// changed there too (HTTP 412, `ErrorIrresolvableConflict`).
const CONFLICT_ROUNDS: u32 = 3;

/// Make these changes to messages (`PATCH`), each sent again to those the server says are being
/// changed there too (412: a flag, its day and its mark go one after the other), as it comes out
/// the same sent twice. One that's gone is fine, as in [`Client::batch_ok`]. Every message is seen
/// to before a refusal is said: one refused doesn't leave the others without the change.
pub(super) fn patch_all(c: &Client, mut changes: Vec<(&str, String, Option<Value>)>) -> Result<()> {
    let mut refused = Ok(());
    for round in 1..=CONFLICT_ROUNDS {
        let answers = c.batch(&changes)?;
        let mut again = Vec::new();
        for (change, (status, body)) in changes.into_iter().zip(answers) {
            match status {
                412 if round < CONFLICT_ROUNDS => again.push(change),
                404 => log::info!("graph: an item not on the server any more, passed over"),
                _ => refused = refused.and_then(|()| status_error_of(status, Some(&body))),
            }
        }
        if again.is_empty() {
            break;
        }
        changes = again;
        std::thread::sleep(std::time::Duration::from_millis(u64::from(round) * 50));
    }
    refused
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Mark Complete, its Undo and a flag set again reach Graph's one flag status in the order
    /// the engine sends them; categories go their own way ([`super::super::sorting`]).
    #[test]
    fn follow_up_changes_as_graph_keeps_them() {
        let keys = vec![MessageKey::default()];
        let status = |op: Op| flag_patch(&op).and_then(|p| p["flag"]["flagStatus"].as_str().map(str::to_string));
        let flag = |on| Op::SetFlag { keys: keys.clone(), flag: Flag::Flagged, on, all: false };
        let complete = |on| Op::SetKeyword { keys: keys.clone(), keyword: quatrelle_model::FOLLOW_UP_COMPLETE.into(), on, name: None };
        // Mark Complete: the flag off, then complete.
        assert_eq!([status(flag(false)), status(complete(true))], [Some("notFlagged".into()), Some("complete".into())]);
        // Its Undo, or flagged again: the keyword off, then the flag on.
        assert_eq!([status(complete(false)), status(flag(true))], [Some("notFlagged".into()), Some("flagged".into())]);
        assert_eq!(flag_patch(&Op::SetKeyword { keys: keys.clone(), keyword: "work".into(), on: true, name: None }), None);
        assert_eq!(flag_patch(&Op::SetFlag { keys: keys.clone(), flag: Flag::Seen, on: true, all: false }), Some(json!({"isRead": true})));
        // Replied to: the verb, its time and the icon, as Outlook writes them; an arrow taken
        // off (before the other is put on) writes nothing.
        let p = flag_patch(&Op::SetFlag { keys: keys.clone(), flag: Flag::Answered, on: true, all: false }).unwrap();
        let props = p["singleValueExtendedProperties"].as_array().unwrap();
        assert_eq!((props[0]["id"].as_str(), props[0]["value"].as_str()), (Some("Integer 0x1081"), Some("102")));
        assert!(props[1]["value"].as_str().and_then(jmap::utc_date).is_some_and(|t| t > 1_790_000_000), "{p}");
        assert_eq!((props[2]["id"].as_str(), props[2]["value"].as_str()), (Some("Integer 0x1080"), Some("261")));
        // Replied to all: its own verb, the reply's icon; a forward is one whatever it says.
        let marked = |flag, all| {
            let p = flag_patch(&Op::SetFlag { keys: keys.clone(), flag, on: true, all }).unwrap();
            let props = p["singleValueExtendedProperties"].as_array().unwrap().clone();
            let value = |id: &str| props.iter().find(|q| q["id"] == id).and_then(|q| q["value"].as_str().map(str::to_string));
            (value("Integer 0x1081"), value("Integer 0x1080"))
        };
        assert_eq!(marked(Flag::Answered, true), (Some("103".into()), Some("261".into())));
        assert_eq!(marked(Flag::Answered, false), (Some("102".into()), Some("261".into())));
        assert_eq!(marked(Flag::Forwarded, true), (Some("104".into()), Some("262".into())));
        assert_eq!(flag_patch(&Op::SetFlag { keys, flag: Flag::Forwarded, on: false, all: false }), None);
    }

    /// A follow-up's day is the same wherever the user is: written as its date at midnight UTC
    /// (Microsoft To Do, and Quatrelle), or as the instant it starts there (Outlook, and Quatrelle
    /// up to 1.12).
    #[test]
    fn a_follow_ups_day_is_read_as_written_in_every_zone() {
        let day = quatrelle_model::dates::days_from_civil(2026, 11, 25);
        for hours in [14, 13, 12, 5, 1, 0, -5, -8, -11] {
            let zone = quatrelle_model::zone::Zone::Fixed(hours * 3600);
            assert_eq!(day_of(day * 86_400, &zone), day, "midnight UTC, read at UTC{hours:+}");
            assert_eq!(day_of(zone.to_utc(day * 86_400), &zone), day, "midnight there, read at UTC{hours:+}");
        }
        // Another person's midnight (the mailbox's zone isn't this computer's): the nearest day.
        assert_eq!(day_of(day * 86_400 - 2 * 3600, &quatrelle_model::zone::Zone::Fixed(-5 * 3600)), day);
    }
}
