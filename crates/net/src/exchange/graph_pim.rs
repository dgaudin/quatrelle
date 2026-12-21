// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Exchange Online calendars, contacts and tasks through Microsoft Graph, synced into the same
//! calendars, address books and task lists as CalDAV and CardDAV ([`DavSync`], which the engine
//! merges).
//!
//! Events and contacts are Graph's JSON resources mapped to and from Quatrelle's model: times read
//! in UTC (`Prefer: outlook.timezone="UTC"`) with the zone each was made in, written in that zone
//! (a series keeps its time of day there), recurrence patterns as RRULEs (RFC 5545), attendees
//! with their responses. Changes made here go first (new, changed, deleted), then every calendar
//! and the contacts are read again, and the Microsoft To Do lists and their tasks last of all. A
//! series' occurrences taken out or changed go both ways ([`occurrences`]).

use quatrelle_model::ical::{Attendee, CalEvent};
use quatrelle_model::pim::{BookInfo, CalendarInfo, DavSync, LOCAL, Pim, StoredCard, StoredEvent, TaskListInfo};
use quatrelle_model::vcard::{Card, PostalAddress, Typed};
use quatrelle_model::zone::Zone;
use serde_json::{Value, json};

use crate::graph::Client;
use crate::{NetError, Result};

/// Most events read from one calendar, and contacts in all.
const MAX_ITEMS: usize = 5000;
/// The address book Graph's contacts go into.
pub const CONTACTS: &str = "graph:contacts";
const EVENT_FIELDS: &str = "id,iCalUId,subject,body,start,end,isAllDay,location,attendees,organizer,recurrence,changeKey,isCancelled,type,categories,onlineMeeting,isOnlineMeeting,onlineMeetingProvider,isReminderOn,reminderMinutesBeforeStart,sensitivity,showAs,hasAttachments,responseStatus,originalStartTimeZone,allowNewTimeProposals";
/// Asks each event for Quatrelle's own property too, the Webex id (percent-encoded, as
/// `graph.rs` writes its own).
fn events_query() -> String {
    format!(
        "$select={EVENT_FIELDS}&$expand=singleValueExtendedProperties($filter=id%20eq%20'{}'%20or%20id%20eq%20'{}')",
        quatrelle_jmap::pct(&webex_property_id()),
        quatrelle_jmap::pct(&talk_property_id())
    )
}

/// How Graph names the Webex id property: its type, property set and name.
fn webex_property_id() -> String {
    format!("String {{{}}} Name WebexId", crate::ews_pim::events::WEBEX_SET)
}

/// How Graph names the Talk link property: its type, property set and name.
fn talk_property_id() -> String {
    format!("String {{{}}} Name TalkLink", crate::ews_pim::events::WEBEX_SET)
}

/// What Graph holds in an event's extended property of that id, trimmed.
fn extended_value(v: &Value, id: &str) -> Option<String> {
    v.get("singleValueExtendedProperties")
        .and_then(Value::as_array)?
        .iter()
        .find(|p| s(p, "id").eq_ignore_ascii_case(id))
        .map(|p| s(p, "value").trim().to_string())
}

const CONTACT_FIELDS: &str = "id,changeKey,displayName,givenName,middleName,surname,generation,title,emailAddresses,businessPhones,homePhones,mobilePhone,companyName,department,jobTitle,profession,officeLocation,manager,assistantName,businessHomePage,imAddresses,nickName,spouseName,personalNotes,businessAddress,homeAddress,otherAddress,birthday,categories";

fn seg(id: &str) -> String {
    quatrelle_jmap::pct(id)
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_default().to_string()
}

/// `{"dateTime": "2026-10-15T09:00:00.0000000", "timeZone": "UTC"}` in Unix seconds.
fn when(v: Option<&Value>) -> Option<i64> {
    quatrelle_jmap::utc_date(v?.get("dateTime")?.as_str()?)
}

fn date_time(t: i64) -> Value {
    clock_in(t, "UTC")
}

/// `{"dateTime": …, "timeZone": zone}` for `local`, a time as the clock shows it in `zone`.
fn clock_in(local: i64, zone: &str) -> Value {
    let days = local.div_euclid(86_400);
    let secs = local.rem_euclid(86_400);
    let (y, m, d) = quatrelle_model::dates::civil_from_days(days);
    json!({"dateTime": format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60), "timeZone": zone})
}

/// An event's start or end, `t`: in its zone, by the Windows name Exchange knows it by (issue
/// #365), so that a series keeps its time of day there when summer time starts or ends; else
/// in UTC.
fn event_time(e: &CalEvent, t: i64) -> Value {
    match windows_zone(e) {
        Some((zone, name)) => clock_in(zone.local(t), name),
        None => date_time(t),
    }
}

/// The zone Graph names an event's `originalStartTimeZone` by (a Windows name, an IANA one, or
/// `tzone://Microsoft/Utc`) as an event keeps it: its IANA name, or `UTC`. Empty when it isn't a
/// zone Quatrelle knows (`tzone://Microsoft/Custom`, or anything else the server says): the
/// event's times stay UTC's, as before. `Zone::named` bounds what it reads.
fn zone_of_name(name: &str) -> String {
    let name = name.trim();
    match Zone::named(name.strip_prefix("tzone://Microsoft/").unwrap_or(name)) {
        Some(Zone::UTC) => "UTC".into(),
        Some(z) => z.name().map_or_else(|| z.id(), str::to_string),
        None => String::new(),
    }
}

/// The zone an event's times are in and the Windows name Exchange knows it by (its own, or one
/// keeping its time): none for an all-day event, or one in no zone (its times are UTC).
fn windows_zone(e: &CalEvent) -> Option<(Zone, &'static str)> {
    if e.all_day || e.tzid.is_empty() {
        return None;
    }
    let zone = Zone::named(&e.tzid)?;
    Some((zone, zone.windows_like(e.start)?))
}

/// Where an event's rule is counted from: its start as the clock shows it in its zone (its day
/// there, not UTC's).
fn rule_start(e: &CalEvent) -> i64 {
    windows_zone(e).map_or(e.start, |(zone, _)| zone.local(e.start))
}

/// `e` as written without its zone: its times in UTC, its rule counted from its UTC day, as
/// everything was before issue #365. A guest's copy of someone else's meeting goes so: the time
/// and zone of a meeting are its organizer's to set (Exchange on premises refuses a zone set on a
/// guest's copy), and the copy keeps the instant it had.
fn without_zone(e: &CalEvent) -> CalEvent {
    CalEvent { tzid: String::new(), ..e.clone() }
}

fn ymd(t: i64) -> String {
    let (y, m, d) = quatrelle_model::dates::civil_from_days(t.div_euclid(86_400));
    format!("{y:04}-{m:02}-{d:02}")
}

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

fn partstat(response: &str) -> &'static str {
    match response {
        "accepted" | "organizer" => "ACCEPTED",
        "declined" => "DECLINED",
        "tentativelyAccepted" => "TENTATIVE",
        _ => "NEEDS-ACTION",
    }
}

fn person(v: &Value) -> Option<Attendee> {
    let e = v.get("emailAddress")?;
    let email = s(e, "address");
    (!email.is_empty()).then(|| Attendee {
        email,
        name: s(e, "name"),
        partstat: String::new(),
        rsvp: false,
        cutype: String::new(),
        role: String::new(),
    })
}

/// A Graph event as an event.
pub fn event_of(v: &Value) -> Option<CalEvent> {
    let all_day = v.get("isAllDay").and_then(Value::as_bool).unwrap_or(false);
    let start = when(v.get("start"))?;
    let end = when(v.get("end")).unwrap_or(start + 3600).max(start);
    let body = v.get("body").cloned().unwrap_or(Value::Null);
    let content = s(&body, "content");
    let description = if s(&body, "contentType").eq_ignore_ascii_case("html") { quatrelle_mime::html_to_text(&content) } else { content };
    let attendees = v
        .get("attendees")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .take(500)
                .filter_map(|x| {
                    let mut p = person(x)?;
                    p.partstat = partstat(&x.get("status").map(|st| s(st, "response")).unwrap_or_default()).to_string();
                    p.rsvp = true;
                    // A room or equipment booked (Graph's `resource` attendee), not a guest.
                    if s(x, "type").eq_ignore_ascii_case("resource") {
                        p.cutype = "RESOURCE".into();
                    } else if s(x, "type").eq_ignore_ascii_case("optional") {
                        p.role = quatrelle_model::ical::OPTIONAL.into();
                    }
                    Some(p)
                })
                .collect()
        })
        .unwrap_or_default();
    let reminder =
        (v.get("isReminderOn").and_then(Value::as_bool) == Some(true)).then(|| v.get("reminderMinutesBeforeStart").and_then(Value::as_i64)).flatten();
    let uid = [s(v, "iCalUId"), s(v, "id")].into_iter().find(|u| !u.is_empty())?;
    // `normal`, a missing or an unreadable sensitivity is a public appointment.
    let kind = quatrelle_model::ical::PrivateKind::from_sensitivity(&s(v, "sensitivity"));
    let event = CalEvent {
        uid,
        private: kind.is_some(),
        private_kind: kind.unwrap_or_default(),
        show_as: quatrelle_model::ical::ShowAs::from_cdo(&s(v, "showAs")).unwrap_or_default(),
        summary: s(v, "subject"),
        description: description.trim().to_string(),
        reminder,
        location: v.get("location").map(|l| s(l, "displayName")).unwrap_or_default(),
        start,
        end,
        all_day,
        // The zone it was made in (issue #365): its series repeats at that time of day there.
        tzid: if all_day { String::new() } else { zone_of_name(&s(v, "originalStartTimeZone")) },
        my_answer: answering::my_answer(v),
        // Whether the organizer takes new times proposed, as EWS's `AllowNewTimeProposal` says.
        no_new_times: v.get("allowNewTimeProposals").and_then(Value::as_bool) == Some(false),
        rrule: v.get("recurrence").filter(|r| !r.is_null()).and_then(rrule_of),
        organizer: v.get("organizer").and_then(person),
        attendees,
        status: if v.get("isCancelled").and_then(Value::as_bool).unwrap_or(false) { "CANCELLED".into() } else { String::new() },
        webex_id: extended_value(v, &webex_property_id()).filter(|id| quatrelle_model::ical::valid_webex_id(id)),
        talk_link: extended_value(v, &talk_property_id()).filter(|l| quatrelle_model::talk_link_parts(l).is_some()),
        categories: v
            .get("categories")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(str::trim).filter(|c| !c.is_empty()).take(20).map(str::to_string).collect())
            .unwrap_or_default(),
        teams_online: v.get("isOnlineMeeting").and_then(Value::as_bool) == Some(true) && s(v, "onlineMeetingProvider") == "teamsForBusiness",
        // The server's own link, only when it can be handed to a browser.
        join_url: v
            .get("onlineMeeting")
            .and_then(|m| m.get("joinUrl"))
            .and_then(Value::as_str)
            .filter(|u| quatrelle_model::ical::launchable_link(u))
            .unwrap_or_default()
            .to_string(),
        ..Default::default()
    };
    Some(event)
}

/// Whether `e` is someone else's meeting, the user's copy of it: its organizer is named, and
/// isn't the mailbox's owner (`me`, as Graph names its main calendar's; not known, anyone named
/// is taken for someone else).
fn organized_elsewhere(e: &CalEvent, me: Option<&str>) -> bool {
    e.organizer.as_ref().map(|o| o.email.trim()).filter(|o| !o.is_empty()).is_some_and(|o| me.is_none_or(|me| !o.eq_ignore_ascii_case(me)))
}

/// An event as Graph's JSON (for creating or changing it).
pub fn event_json(e: &CalEvent) -> Value {
    let mut v = json!({
        "subject": e.summary,
        "body": {"contentType": "text", "content": e.description},
        "location": {"displayName": e.location},
        "isAllDay": e.all_day,
        "start": if e.all_day { json!({"dateTime": format!("{}T00:00:00", ymd(e.start)), "timeZone": "UTC"}) } else { event_time(e, e.start) },
        "end": if e.all_day { json!({"dateTime": format!("{}T00:00:00", ymd(e.end.max(e.start + 86_400))), "timeZone": "UTC"}) } else { event_time(e, e.end) },
        "attendees": e.attendees.iter().map(|a| json!({"type": if a.is_resource() { "resource" } else { "required" }, "emailAddress": {"address": a.email, "name": a.name}})).collect::<Vec<_>>(),
        "categories": e.categories,
        "isReminderOn": e.reminder.is_some(),
        "reminderMinutesBeforeStart": e.reminder.unwrap_or(0),
        "sensitivity": if e.private { e.private_kind.sensitivity().to_ascii_lowercase() } else { "normal".into() },
        "showAs": e.show_as.graph(),
    });
    v["recurrence"] = e.rrule.as_deref().and_then(|r| recurrence_of(r, rule_start(e))).unwrap_or(Value::Null);
    // Only a meeting that has a Webex id carries the property (an event without one is left as it was).
    let mut props = Vec::new();
    if let Some(id) = e.webex_id.as_deref().filter(|id| quatrelle_model::ical::valid_webex_id(id)) {
        props.push(json!({"id": webex_property_id(), "value": id}));
    }
    if let Some(link) = e.talk_link.as_deref().filter(|l| quatrelle_model::talk_link_parts(l).is_some()) {
        props.push(json!({"id": talk_property_id(), "value": link}));
    }
    if !props.is_empty() {
        v["singleValueExtendedProperties"] = json!(props);
    }
    // Exchange Online makes the Teams meeting. What is not marked says nothing: `false` would
    // take away a meeting the server made.
    if e.teams_online {
        v["isOnlineMeeting"] = json!(true);
        v["onlineMeetingProvider"] = json!("teamsForBusiness");
    }
    v
}

/// A Graph contact as a card.
pub fn card_of(v: &Value) -> Option<Card> {
    let id = s(v, "id");
    if id.is_empty() {
        return None;
    }
    let typed = |value: String, kind: &str| Typed { value, kind: kind.to_string() };
    let mut phones: Vec<Typed> = Vec::new();
    for (k, kind) in [("businessPhones", "work"), ("homePhones", "home")] {
        phones.extend(v.get(k).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(|p| typed(p.to_string(), kind)));
    }
    if let Some(m) = v.get("mobilePhone").and_then(Value::as_str).filter(|m| !m.is_empty()) {
        phones.push(typed(m.to_string(), "cell"));
    }
    let mut card = Card {
        uid: id,
        name: s(v, "displayName"),
        given: s(v, "givenName"),
        family: s(v, "surname"),
        emails: v
            .get("emailAddresses")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|e| s(e, "address"))
            .filter(|a| !a.is_empty())
            .map(|a| typed(a, ""))
            .collect(),
        phones,
        org: s(v, "companyName"),
        department: s(v, "department"),
        title: s(v, "jobTitle"),
        profession: s(v, "profession"),
        office: s(v, "officeLocation"),
        manager: s(v, "manager"),
        assistant: s(v, "assistantName"),
        web_pages: quatrelle_model::vcard::plain_links([s(v, "businessHomePage").as_str()]),
        ims: quatrelle_model::vcard::plain_links(v.get("imAddresses").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str)),
        nickname: s(v, "nickName"),
        spouse: s(v, "spouseName"),
        anniversary: quatrelle_jmap::utc_date(&s(v, "weddingAnniversary"))
            .map(|t| {
                let (y, m, d) = quatrelle_model::dates::civil_from_days((t + 12 * 3600 - 1).div_euclid(86_400));
                format!("{y:04}-{m:02}-{d:02}")
            })
            .unwrap_or_default(),
        note: s(v, "personalNotes"),
        addresses: [("businessAddress", "work"), ("homeAddress", "home"), ("otherAddress", "")]
            .into_iter()
            .filter_map(|(k, kind)| {
                let a = v.get(k)?;
                let a = PostalAddress {
                    kind: kind.into(),
                    street: s(a, "street"),
                    city: s(a, "city"),
                    region: s(a, "state"),
                    postcode: s(a, "postalCode"),
                    country: s(a, "countryOrRegion"),
                };
                (!a.is_empty()).then_some(a)
            })
            .collect(),
        // The start of the day where it was set, in UTC (or noon, as Quatrelle writes it).
        birthday: quatrelle_jmap::utc_date(&s(v, "birthday"))
            .map(|t| {
                let (y, m, d) = quatrelle_model::dates::civil_from_days((t + 12 * 3600 - 1).div_euclid(86_400));
                format!("{y:04}-{m:02}-{d:02}")
            })
            .and_then(|b| quatrelle_model::vcard::birthday_of(&b))
            .unwrap_or_default(),
        categories: quatrelle_model::vcard::card_categories(
            v.get("categories").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str),
        ),
        ..Card::default()
    };
    // The name's other parts: Graph's `title` is the prefix (`Dr.`), `generation` the suffix.
    card.set_name_extras(&s(v, "middleName"), &s(v, "title"), &s(v, "generation"));
    Some(card)
}

/// A card as Graph's JSON.
pub fn card_json(c: &Card) -> Value {
    let [middle, prefix, suffix] = c.name_extras();
    let phones = |kind: &str| c.phones.iter().filter(|p| p.kind.to_ascii_lowercase().contains(kind)).map(|p| p.value.clone()).collect::<Vec<_>>();
    let mut work = phones("work");
    let other: Vec<String> = c.phones.iter().filter(|p| p.kind.is_empty()).map(|p| p.value.clone()).collect();
    work.extend(other);
    let address = |kind: &str| {
        let a = c.addresses.iter().find(|a| if kind.is_empty() { !matches!(a.kind.as_str(), "work" | "home") } else { a.kind == kind });
        a.map_or_else(
            || json!({}),
            |a| json!({"street": a.street, "city": a.city, "state": a.region, "postalCode": a.postcode, "countryOrRegion": a.country}),
        )
    };
    json!({
        "displayName": c.display(),
        "givenName": c.given,
        "middleName": middle,
        "surname": c.family,
        "generation": suffix,
        "title": prefix,
        "emailAddresses": c.emails.iter().map(|e| json!({"address": e.value, "name": c.display()})).collect::<Vec<_>>(),
        "businessPhones": work,
        "homePhones": phones("home"),
        "mobilePhone": phones("cell").first().cloned().unwrap_or_default(),
        "companyName": c.org,
        "department": c.department,
        "jobTitle": c.title,
        "profession": c.profession,
        "officeLocation": c.office,
        "manager": c.manager,
        "assistantName": c.assistant,
        "businessHomePage": c.web_pages.first().map(|t| t.value.as_str()).unwrap_or_default(),
        "imAddresses": c.ims.iter().map(|t| t.value.trim()).filter(|v| !v.is_empty()).take(3).collect::<Vec<_>>(),
        "nickName": c.nickname,
        "spouseName": c.spouse,
        "personalNotes": c.note,
        "businessAddress": address("work"),
        "homeAddress": address("home"),
        "otherAddress": address(""),
        "birthday": quatrelle_model::vcard::birthday_for_exchange(&c.birthday).map(|b| format!("{b}T12:00:00Z")),
        "categories": quatrelle_model::vcard::card_categories(c.categories.iter().map(String::as_str)),
    })
}

mod answering;
mod files;
pub mod mailtips;
mod occurrences;
mod reading;
mod reminders;
pub mod scheduling;
mod tasks;
#[doc(hidden)]
pub use tasks::{list_of_fuzz, moment_fuzz, recurrence_keeps_fuzz, task_of_fuzz};

pub use files::attachment;

/// Where a calendar's events live: `/me`, or `/users/<address>` for someone else's.
fn owner_path(calendar: &str) -> String {
    match quatrelle_model::pim::shared_calendar_owner(calendar) {
        Some(email) => format!("/users/{}", seg(email)),
        None => "/me".into(),
    }
}

/// Sync an account's calendars, contacts and tasks with Exchange Online.
pub fn sync(c: &Client, pim: &Pim, now: i64) -> Result<DavSync> {
    sync_as(c, pim, now, false)
}

/// [`sync`], with whether the account is signed in without Microsoft To Do's permission (its
/// organisation took it away): a 403 on a To Do list change then keeps the change waiting for the
/// next sign-in, rather than dropping it.
pub fn sync_as(c: &Client, pim: &Pim, now: i64, without_tasks: bool) -> Result<DavSync> {
    let mut out = DavSync { caldav_home: Some("graph".into()), carddav_home: Some("graph".into()), checked: now, ..Default::default() };
    // The calendars.
    let cals = c.all("/me/calendars?$top=100&$select=id,name,canEdit,hexColor,isDefaultCalendar,owner", 200)?;
    // Whose each is: the account's own are owned as its default calendar is; one someone else
    // owns, shared with it (listed among its own, editable as they let it), or one whose owner
    // isn't said, is never renamed or deleted from here.
    let owner = |v: &Value| v.get("owner").map(|o| s(o, "address").to_ascii_lowercase()).filter(|a| !a.is_empty());
    let me = cals.iter().find(|v| v.get("isDefaultCalendar").and_then(Value::as_bool) == Some(true)).and_then(owner);
    let calendars: Vec<CalendarInfo> = cals
        .iter()
        .enumerate()
        .filter_map(|(i, v)| {
            let id = s(v, "id");
            (!id.is_empty()).then(|| CalendarInfo {
                id,
                name: s(v, "name"),
                color: u8::try_from(i % 8).unwrap_or(0),
                read_only: !v.get("canEdit").and_then(Value::as_bool).unwrap_or(true),
                ctag: String::new(),
                group: String::new(),
                main: v.get("isDefaultCalendar").and_then(Value::as_bool) == Some(true),
                not_own: v.get("isDefaultCalendar").and_then(Value::as_bool) != Some(true) && (me.is_none() || owner(v) != me),
            })
        })
        .collect();
    let default_cal = calendars.iter().find(|x| !x.read_only).map(|x| x.id.clone());
    let own_default = cals.iter().find(|v| v.get("isDefaultCalendar").and_then(Value::as_bool) == Some(true)).map(|v| s(v, "id"));
    // The groups the user keeps in Outlook (My Calendars, a team's, People's Calendars): each
    // calendar is listed under its group, and one shared with the user and kept only in a
    // group (a colleague's, added to a team's) comes in with its events. Where each calendar's
    // events are read: `/me/calendars/…`, or inside its group.
    let mut calendars = calendars;
    let mut events_at: Vec<(String, String)> = calendars.iter().map(|x| (x.id.clone(), format!("/me/calendars/{}/events", seg(&x.id)))).collect();
    // The groups not all read: which calendars are the account's own can't be told (a colleague's
    // kept only in a group would pass for one), so none but the main one counts as such.
    let mut groups_read = true;
    let mut groups_listed = true;
    let mut group_names: Vec<String> = Vec::new();
    let groups = c.all("/me/calendarGroups?$top=50&$select=id,name", 50).unwrap_or_else(|e| {
        log::info!("the calendar groups weren't read: {e}");
        groups_read = false;
        groups_listed = false;
        Vec::new()
    });
    for g in groups {
        let (gid, gname) = (s(&g, "id"), s(&g, "name"));
        if gid.is_empty() {
            continue;
        }
        let list = match c.all(&format!("/me/calendarGroups/{}/calendars?$top=100&$select=id,name,canEdit,owner", seg(&gid)), 200) {
            Ok(list) => list,
            Err(e) => {
                out.errors.push(format!("{gname}: {e}"));
                groups_read = false;
                continue;
            }
        };
        // The group holding the account's own calendar is its My Calendars: listed as its own.
        let mine = list.iter().any(|v| own_default.as_deref() == Some(s(v, "id").as_str()));
        if !mine && !gname.is_empty() && !group_names.iter().any(|n| n.eq_ignore_ascii_case(&gname)) {
            group_names.push(gname.clone());
        }
        let group = if mine { String::new() } else { gname.clone() };
        for v in &list {
            let id = s(v, "id");
            if id.is_empty() {
                continue;
            }
            let n = calendars.len();
            match calendars.iter_mut().find(|x| x.id == id) {
                Some(x) => x.group = group.clone(),
                None if n < 200 => {
                    let owner = v.get("owner").map(|o| s(o, "name")).filter(|n| !n.is_empty());
                    calendars.push(CalendarInfo {
                        id: id.clone(),
                        name: owner.unwrap_or_else(|| s(v, "name")),
                        color: u8::try_from(n % 8).unwrap_or(0),
                        read_only: !v.get("canEdit").and_then(Value::as_bool).unwrap_or(false),
                        ctag: String::new(),
                        group: group.clone(),
                        main: false,
                        not_own: true,
                    });
                    events_at.push((id.clone(), format!("/me/calendarGroups/{}/calendars/{}/events", seg(&gid), seg(&id))));
                }
                None => {}
            }
        }
    }
    if groups_listed {
        out.calendar_groups = Some(group_names);
    }
    if !groups_read {
        calendars.iter_mut().filter(|x| !x.main).for_each(|x| x.not_own = true);
    }
    // Removed from the list on this computer: listed, its events never asked for (what's kept
    // of them stays as it was). Unticked ones are still read, as before.
    events_at.retain(|(id, _)| !pim.removed.contains(id));
    // What changed here goes first. A To Do task's deletion goes with the task writes, after
    // every fallible read below ([`tasks::push_deletions`]).
    for t in &pim.deleted {
        if quatrelle_model::pim::is_todo_task(&t.href) {
            continue;
        }
        let path = if t.href.starts_with("contact:") {
            format!("/me/contacts/{}", seg(t.href.trim_start_matches("contact:")))
        } else {
            format!("{}/events/{}", owner_path(&t.calendar), seg(&t.href))
        };
        match c.delete_item(&path) {
            Ok(_) => out.deleted.push(t.href.clone()),
            Err(e) if crate::gone(&e) => out.deleted.push(t.href.clone()),
            Err(e) => out.errors.push(e.to_string()),
        }
    }
    // Changes kept by a version that didn't read Show As and Private (`Pim::version`): theirs are
    // the defaults, not what the server has, and aren't sent unless one was chosen since.
    let from_before = pim.version < quatrelle_model::pim::PIM_VERSION;
    for e in pim.events.iter().filter(|e| e.dirty) {
        // An answer to a meeting: given there, on its copy; never made an appointment of its own.
        if e.respond.is_some() {
            answering::give(c, pim, &mut out, e);
            continue;
        }
        // One occurrence of a series: changed on its own there, not made a new event.
        if e.event.recurrence_id.is_some() && e.calendar != LOCAL {
            match occurrences::push(c, pim, e) {
                Ok(occurrences::Pushed::Stored(x)) => out.pushed_events.push(*x),
                Ok(occurrences::Pushed::Gone) => {
                    out.refused_changes.push((e.event.uid.clone(), e.event.recurrence_id));
                    out.errors
                        .push(format!("{}: the series on the server no longer has that occurrence; the server's copy is kept", e.event.summary));
                }
                Ok(occurrences::Pushed::Waiting) => {}
                Err(x) => out.errors.push(format!("{}: {x}", e.event.summary)),
            }
            continue;
        }
        // The mark that makes it a Teams meeting, and the zone, are its organizer's: they go with
        // an appointment made here (the user's) and with a change to one the user organizes, never
        // with a change to their copy of someone else's meeting (it keeps its times in UTC).
        let guests_copy = !e.href.is_empty() && organized_elsewhere(&e.event, me.as_deref());
        let mut body = if guests_copy { event_json(&without_zone(&e.event)) } else { event_json(&e.event) };
        // A Talk meeting taken out of the user's appointment (and only then: any other change
        // says nothing of it): Graph can't take a property off, so it is written empty (read
        // back as no link), or it would come back with the next sync and be followed again.
        if !e.href.is_empty()
            && !guests_copy
            && e.talk_link_taken_off
            && e.event.talk_link.is_none()
            && let Some(fields) = body.as_object_mut()
        {
            let empty = json!({"id": talk_property_id(), "value": ""});
            match fields.get_mut("singleValueExtendedProperties").and_then(Value::as_array_mut) {
                Some(props) => props.push(empty),
                None => {
                    fields.insert("singleValueExtendedProperties".into(), json!([empty]));
                }
            }
        }
        if guests_copy && let Some(fields) = body.as_object_mut() {
            fields.remove("isOnlineMeeting");
            fields.remove("onlineMeetingProvider");
        }
        if from_before
            && !e.href.is_empty()
            && let Some(fields) = body.as_object_mut()
        {
            if !e.event.private {
                fields.remove("sensitivity");
            }
            if e.event.show_as == quatrelle_model::ical::ShowAs::Busy {
                fields.remove("showAs");
            }
        }
        let shared = quatrelle_model::pim::shared_calendar_owner(&e.calendar).is_some();
        let r = if e.href.is_empty() && shared {
            // Into someone else's calendar (they let this account edit it).
            c.post(&format!("{}/calendar/events", owner_path(&e.calendar)), &body).map(|v| (v, e.calendar.clone()))
        } else if e.href.is_empty() {
            let cal =
                if e.calendar == LOCAL || !calendars.iter().any(|x| x.id == e.calendar) { default_cal.clone() } else { Some(e.calendar.clone()) };
            let Some(cal) = cal else { continue };
            c.post(&format!("/me/calendars/{}/events", seg(&cal)), &body).map(|v| (v, cal))
        } else {
            let b = serde_json::to_vec(&body).map_err(|x| NetError::Protocol(x.to_string()))?;
            c.patch_item(&format!("{}/events/{}", owner_path(&e.calendar), seg(&e.href)), b)
                .and_then(|v| occurrences::take_out(c, &e.calendar, &e.href, &e.event).map(|()| v))
                .map(|v| (v, e.calendar.clone()))
        };
        match r {
            // Deleted on the server meanwhile: the server wins (the engine lets it go, and says so).
            Err(NetError::Gone(why)) if !e.href.is_empty() => {
                log::info!("{}: deleted on the server ({why}); the change made here is dropped", e.event.summary);
                if !out.gone_events.contains(&e.href) {
                    out.gone_events.push(e.href.clone());
                }
            }
            Ok((v, cal)) => out.pushed_events.push(StoredEvent {
                calendar: cal,
                href: s(&v, "id"),
                etag: s(&v, "changeKey"),
                event: e.event.clone(),
                dirty: false,
                ..Default::default()
            }),
            Err(x) => out.errors.push(format!("{}: {x}", e.event.summary)),
        }
    }
    // Reminders dismissed or snoozed here (issue #40).
    reminders::answer_all(c, pim, &mut out);
    for k in pim.cards.iter().filter(|k| k.dirty) {
        let body = card_json(&k.card);
        let r = match k.href.strip_prefix("contact:") {
            Some(id) => {
                let b = serde_json::to_vec(&body).map_err(|x| NetError::Protocol(x.to_string()))?;
                c.send_raw("PATCH", &format!("/me/contacts/{}", seg(id)), "application/json", b)
            }
            None => c.post("/me/contacts", &body),
        };
        match r {
            Ok(v) => out.pushed_cards.push(StoredCard {
                book: CONTACTS.into(),
                href: format!("contact:{}", s(&v, "id")),
                etag: s(&v, "changeKey"),
                card: k.card.clone(),
                dirty: false,
            }),
            Err(x) => out.errors.push(format!("{}: {x}", k.card.display())),
        }
    }
    // Then everything, read again. Failing there, what was sent is said all the same, so none of
    // it is sent again (an appointment made twice, its guests invited twice).
    if let Err(e) = reading::read_all(c, pim, calendars, &events_at, &mut out) {
        return super::ews_pim::salvage(out, &[], e);
    }
    // To Do writes come after every fallible calendar and contact read: if one fails, no task
    // acknowledgement made here is lost by returning before the engine can take it in.
    let task_lists = tasks::lists(c, pim, &mut out, without_tasks);
    if let Some(lists) = &task_lists {
        tasks::push_deletions(c, pim, &mut out);
        tasks::push(c, pim, lists, &mut out);
        tasks::read(c, pim, lists, &mut out);
        out.task_lists = Some(
            lists
                .iter()
                .filter(|l| !l.id.is_empty())
                .map(|l| TaskListInfo { id: l.id.clone(), name: l.name.clone(), state: String::new(), foreign: l.foreign })
                .collect(),
        );
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
