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
use quatrelle_model::pim::notices::warnings::Said;
use quatrelle_model::pim::{BookInfo, CalendarInfo, DavSync, LOCAL, Pim, RefusedChange, StoredCard, StoredEvent, TaskListInfo};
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

/// How a guest is invited, as Graph says it.
fn guest_type(a: &Attendee) -> &'static str {
    if a.is_resource() {
        "resource"
    } else if a.is_optional() {
        "optional"
    } else {
        "required"
    }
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
        "attendees": e.attendees.iter().map(|a| json!({"type": guest_type(a), "emailAddress": {"address": a.email, "name": a.name}})).collect::<Vec<_>>(),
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

mod answering;
pub(crate) use answering::received_as_delegate;
mod changed;
mod contacts;
pub use contacts::{card_json, card_of};
mod files;
pub mod mailtips;
mod occurrences;
mod reading;
mod recurrence;
pub use recurrence::{recurrence_of, rrule_of};
mod reminders;
pub mod scheduling;
pub mod sharing;
mod tasks;
#[doc(hidden)]
pub(crate) use tasks::recurrence_keeps;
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

/// Whether the account sees the private appointments of a calendar, as Microsoft 365 says; not
/// said, it doesn't.
fn sees_private(calendar: &Value) -> bool {
    calendar.get("canViewPrivateItems").and_then(Value::as_bool) == Some(true)
}

/// [`sync`], with whether the account is signed in without Microsoft To Do's permission (its
/// organisation took it away): a 403 on a To Do list change then keeps the change waiting for the
/// next sign-in, rather than dropping it.
pub fn sync_as(c: &Client, pim: &Pim, now: i64, without_tasks: bool) -> Result<DavSync> {
    let mut out = DavSync { caldav_home: Some("graph".into()), carddav_home: Some("graph".into()), checked: now, ..Default::default() };
    // The calendars.
    let cals = c.all("/me/calendars?$top=100&$select=id,name,canEdit,canViewPrivateItems,hexColor,isDefaultCalendar,owner", 200)?;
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
                sees_private: sees_private(v),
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
        let list = match c.all(&format!("/me/calendarGroups/{}/calendars?$top=100&$select=id,name,canEdit,canViewPrivateItems,owner", seg(&gid)), 200)
        {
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
                        sees_private: sees_private(v),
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
            answering::give(c, pim, &calendars, &mut out, e);
            continue;
        }
        // One occurrence of a series: changed on its own there, not made a new event.
        if e.event.recurrence_id.is_some() && e.calendar != LOCAL {
            match occurrences::push(c, pim, e) {
                Ok(occurrences::Pushed::Stored(x)) => out.pushed_events.push(*x),
                Ok(occurrences::Pushed::Gone) => {
                    out.refused_changes.push(RefusedChange::of(e));
                    out.warn(Said::OccurrenceGone, &e.event.summary, "", "");
                }
                Ok(occurrences::Pushed::Waiting) => {}
                // Refused for want of rights (a colleague's meeting in a calendar the user may only
                // read): refused again at every sync, it stayed stuck here for good.
                Err(x) if crate::ews::access_denied(&x) => refuse_change(&mut out, e, &x),
                Err(x) => out.warn(Said::Failed, &e.event.summary, "", &x.to_string()),
            }
            continue;
        }
        // The mark that makes it a Teams meeting, and the zone, are its organizer's: they go with
        // an appointment made here (the user's) and with a change to one the user organizes, never
        // with a change to their copy of someone else's meeting (it keeps its times in UTC), nor to
        // a colleague's copy of theirs.
        let guests_copy =
            !e.href.is_empty() && (organized_elsewhere(&e.event, me.as_deref()) || !quatrelle_model::pim::owned(&calendars, &e.calendar));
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
        // Whether the guests may propose another time, the organizer's to say: a meeting made
        // here says it, yes unless they said no, as Outlook makes one. Only when it's made: a
        // change to one read before the server's answer was would put back what the organizer
        // set elsewhere.
        if e.href.is_empty()
            && !organized_elsewhere(&e.event, me.as_deref())
            && e.event.attendees.iter().any(|a| me.as_deref().is_none_or(|me| !a.email.trim().eq_ignore_ascii_case(me)))
            && let Some(fields) = body.as_object_mut()
        {
            fields.insert("allowNewTimeProposals".into(), json!(!e.event.no_new_times));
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
            // What was changed here alone; not known (a change kept by a version before), all.
            if let Some(was) = e.was.as_deref() {
                changed::only(&mut body, &if guests_copy { event_json(&without_zone(was)) } else { event_json(was) });
            }
            changed::send(c, &format!("{}/events/{}", owner_path(&e.calendar), seg(&e.href)), &body)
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
            // The same for a change to an appointment there (a new one refused so is said, and
            // tried again).
            Err(x) if !e.href.is_empty() && crate::ews::access_denied(&x) => refuse_change(&mut out, e, &x),
            Err(x) => out.warn(Said::Failed, &e.event.summary, "", &x.to_string()),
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
            Ok(v) => {
                let now = StoredCard {
                    book: CONTACTS.into(),
                    href: format!("contact:{}", s(&v, "id")),
                    etag: s(&v, "changeKey"),
                    card: k.card.clone(),
                    dirty: false,
                };
                out.card_stored(k, now);
            }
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
                .map(|l| TaskListInfo { id: l.id.clone(), name: l.name.clone(), state: String::new(), foreign: l.foreign, ..Default::default() })
                .collect(),
        );
    }
    Ok(out)
}

/// A change the server refused for want of rights: said once, and given up (the engine lets it
/// go, and the server's copy, read in this sync, comes back in its place).
fn refuse_change(out: &mut DavSync, e: &StoredEvent, why: &NetError) {
    out.refused_changes.push(RefusedChange::of(e));
    out.warn(Said::ServersKept, &e.event.summary, "", &why.to_string());
}

#[cfg(test)]
mod tests;
