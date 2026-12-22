// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! EWS calendars: appointments read as events (their recurrence in Graph's terms) and written back as fields.

use super::*;

/// Quatrelle's own property set: where the Webex id of an appointment is kept (Exchange and
/// Graph both name it by this GUID). The literal is written once, here.
macro_rules! webex_set {
    () => {
        "5b7a1c3e-8f44-4f0e-9c1d-3e2a7d6b4c11"
    };
}
pub(crate) const WEBEX_SET: &str = webex_set!();
/// The id of the Webex meeting made for an appointment (a string named `WebexId`), what
/// `ExtendedFieldURI` calls it in a read, a create and an update.
pub(crate) const WEBEX_ID: &str =
    concat!("<t:ExtendedFieldURI PropertySetId=\"", webex_set!(), "\" PropertyName=\"WebexId\" PropertyType=\"String\"/>");
/// The id of the Teams meeting made for an appointment (a string named `TeamsMeetingId`, in the
/// same set), what `ExtendedFieldURI` calls it in a read, a create, an update and a removal.
pub(crate) const TEAMS_MEETING_ID: &str =
    concat!("<t:ExtendedFieldURI PropertySetId=\"", webex_set!(), "\" PropertyName=\"TeamsMeetingId\" PropertyType=\"String\"/>");
/// The link of the Talk meeting made for an appointment (a string named `TalkLink`, in the same
/// set), what `ExtendedFieldURI` calls it in a read, a create and an update.
pub(crate) const TALK_LINK: &str =
    concat!("<t:ExtendedFieldURI PropertySetId=\"", webex_set!(), "\" PropertyName=\"TalkLink\" PropertyType=\"String\"/>");

/// What the organizer meant the meeting to show as for a guest who accepts
/// ([MS-OXOCAL] `PidLidIntendedBusyStatus`, valued as `PidLidBusyStatus`: 0 free, 1 tentative,
/// 2 busy, 3 out of the office, 4 working elsewhere), on the guest's copy as on the invitation. EWS names it only on a
/// meeting request (`IntendedFreeBusyStatus`), so it's asked for as the property it is.
pub(crate) const INTENDED_BUSY: &str =
    "<t:ExtendedFieldURI DistinguishedPropertySetId=\"Appointment\" PropertyId=\"33316\" PropertyType=\"Integer\"/>";

/// The Show As an item's `PidLidIntendedBusyStatus` says, when it has one that reads.
fn intended_busy(it: &El) -> Option<ShowAs> {
    let value = it
        .children("ExtendedProperty")
        .find(|p| {
            p.child("ExtendedFieldURI").is_some_and(|u| {
                u.attr("DistinguishedPropertySetId").is_some_and(|s| s.trim().eq_ignore_ascii_case("Appointment"))
                    && u.attr("PropertyId").is_some_and(|id| matches!(id.trim(), "33316" | "0x8224" | "0x00008224"))
            })
        })
        .and_then(|p| p.text_of("Value"))?;
    match value.trim() {
        "0" => Some(ShowAs::Free),
        "1" => Some(ShowAs::Tentative),
        "2" => Some(ShowAs::Busy),
        "3" => Some(ShowAs::OutOfOffice),
        "4" => Some(ShowAs::WorkingElsewhere),
        _ => None,
    }
}

/// An EWS `Recurrence` element as Graph's pattern and range.
pub fn recurrence_json(r: &El) -> Option<Value> {
    let p = r.kids.iter().find(|k| k.name.ends_with("Recurrence") && !k.name.contains("End") && !k.name.contains("Numbered"))?;
    let kind = match p.name.as_str() {
        "DailyRecurrence" => "daily",
        "WeeklyRecurrence" => "weekly",
        "AbsoluteMonthlyRecurrence" => "absoluteMonthly",
        "RelativeMonthlyRecurrence" => "relativeMonthly",
        "AbsoluteYearlyRecurrence" => "absoluteYearly",
        "RelativeYearlyRecurrence" => "relativeYearly",
        _ => return None,
    };
    let num = |n: &str| p.text_of(n).and_then(|v| v.trim().parse::<u64>().ok());
    let days: Vec<String> = p
        .text_of("DaysOfWeek")
        .unwrap_or("")
        .split_whitespace()
        .flat_map(|t| match t.to_ascii_lowercase().as_str() {
            // EWS names a set of days by one word (a relative pattern's `DaysOfWeek` is a single
            // value there, not a list): read it as the days it stands for, so `rrule_of` writes
            // the `BYDAY` of them.
            "day" => DAYS.iter().map(|d| d.to_ascii_lowercase()).collect::<Vec<_>>(),
            "weekday" => DAYS[1..6].iter().map(|d| d.to_ascii_lowercase()).collect(),
            "weekendday" => vec![DAYS[6].to_ascii_lowercase(), DAYS[0].to_ascii_lowercase()], // Saturday, Sunday
            other => vec![other.to_string()],
        })
        .collect();
    let month = p.text_of("Month").and_then(|m| MONTHS.iter().position(|x| x.eq_ignore_ascii_case(m.trim()))).map(|i| i + 1);
    let mut pattern = json!({
        "type": kind,
        "interval": num("Interval").unwrap_or(1),
        "daysOfWeek": days,
        "index": p.text_of("DayOfWeekIndex").unwrap_or("first").trim().to_ascii_lowercase(),
        "month": month.unwrap_or(0),
        "dayOfMonth": num("DayOfMonth").unwrap_or(0),
    });
    // The day weeks start on, when the server says (`FirstDayOfWeek` in a `WeeklyRecurrence`).
    if kind == "weekly"
        && let Some(d) = p.text_of("FirstDayOfWeek")
    {
        pattern["firstDayOfWeek"] = json!(d.trim().to_ascii_lowercase());
    }
    let date = |e: &El, n: &str| e.text_of(n).map(|d| d.trim().get(..10).unwrap_or("").to_string());
    let range = if let Some(e) = r.child("EndDateRecurrence") {
        json!({"type": "endDate", "startDate": date(e, "StartDate"), "endDate": date(e, "EndDate")})
    } else if let Some(e) = r.child("NumberedRecurrence") {
        json!({"type": "numbered", "startDate": date(e, "StartDate"), "numberOfOccurrences": e.text_of("NumberOfOccurrences").and_then(|n| n.trim().parse::<u64>().ok()).unwrap_or(1)})
    } else {
        json!({"type": "noEnd"})
    };
    Some(json!({"pattern": pattern, "range": range}))
}

/// An RRULE as an EWS `Recurrence` element (starting on the event's day).
pub fn recurrence_xml(rule: &str, start: i64) -> Option<String> {
    let r = recurrence_of(rule, start)?;
    let p = &r["pattern"];
    let interval = p["interval"].as_u64().unwrap_or(1).max(1);
    let day = |d: &Value| d.as_str().and_then(|n| DAYS.iter().find(|x| x.eq_ignore_ascii_case(n))).copied();
    let days = p["daysOfWeek"].as_array().map(|a| a.iter().filter_map(day).collect::<Vec<_>>()).unwrap_or_default();
    // A relative pattern's `DaysOfWeek` is a single value, not a list: a set of days is written
    // as the one word EWS has for it.
    let days_text = |days: &[&str]| {
        if days.len() == DAYS.len() {
            "Day".to_string()
        } else if days == ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday"] {
            "Weekday".to_string()
        } else if days.len() == 2 && days.contains(&"Saturday") && days.contains(&"Sunday") {
            "WeekendDay".to_string()
        } else {
            days.join(" ")
        }
    };
    let days_list = days.join(" ");
    let index = p["index"].as_str().map(|i| {
        let mut c = i.chars();
        c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default()
    });
    let month = p["month"].as_u64().and_then(|m| MONTHS.get(usize::try_from(m).ok()?.checked_sub(1)?)).copied().unwrap_or("January");
    let mday = p["dayOfMonth"].as_u64().unwrap_or(1);
    let pattern = match p["type"].as_str()? {
        "daily" => format!("<t:DailyRecurrence><t:Interval>{interval}</t:Interval></t:DailyRecurrence>"),
        "weekly" => format!("<t:WeeklyRecurrence><t:Interval>{interval}</t:Interval><t:DaysOfWeek>{days_list}</t:DaysOfWeek></t:WeeklyRecurrence>"),
        "absoluteMonthly" => format!(
            "<t:AbsoluteMonthlyRecurrence><t:Interval>{interval}</t:Interval><t:DayOfMonth>{mday}</t:DayOfMonth></t:AbsoluteMonthlyRecurrence>"
        ),
        "relativeMonthly" => format!(
            "<t:RelativeMonthlyRecurrence><t:Interval>{interval}</t:Interval><t:DaysOfWeek>{}</t:DaysOfWeek><t:DayOfWeekIndex>{}</t:DayOfWeekIndex></t:RelativeMonthlyRecurrence>",
            days_text(&days),
            index.unwrap_or_else(|| "First".into())
        ),
        "absoluteYearly" => {
            format!("<t:AbsoluteYearlyRecurrence><t:DayOfMonth>{mday}</t:DayOfMonth><t:Month>{month}</t:Month></t:AbsoluteYearlyRecurrence>")
        }
        "relativeYearly" => format!(
            "<t:RelativeYearlyRecurrence><t:DaysOfWeek>{}</t:DaysOfWeek><t:DayOfWeekIndex>{}</t:DayOfWeekIndex><t:Month>{month}</t:Month></t:RelativeYearlyRecurrence>",
            days_text(&days),
            index.unwrap_or_else(|| "First".into())
        ),
        _ => return None,
    };
    let rg = &r["range"];
    let first = rg["startDate"].as_str().unwrap_or("");
    let range = match rg["type"].as_str() {
        Some("endDate") => format!(
            "<t:EndDateRecurrence><t:StartDate>{first}</t:StartDate><t:EndDate>{}</t:EndDate></t:EndDateRecurrence>",
            rg["endDate"].as_str().unwrap_or(first)
        ),
        Some("numbered") => format!(
            "<t:NumberedRecurrence><t:StartDate>{first}</t:StartDate><t:NumberOfOccurrences>{}</t:NumberOfOccurrences></t:NumberedRecurrence>",
            rg["numberOfOccurrences"].as_u64().unwrap_or(1)
        ),
        _ => format!("<t:NoEndRecurrence><t:StartDate>{first}</t:StartDate></t:NoEndRecurrence>"),
    };
    Some(format!("<t:Recurrence>{pattern}{range}</t:Recurrence>"))
}

fn person(m: &El) -> Option<Attendee> {
    let mb = if m.name == "Mailbox" { m } else { m.find("Mailbox")? };
    let email = text(mb, "EmailAddress");
    email.contains('@').then(|| Attendee {
        email,
        name: text(mb, "Name"),
        partstat: String::new(),
        rsvp: false,
        cutype: String::new(),
        role: String::new(),
    })
}

/// The organizer of a meeting when Exchange names them by their internal (`EX`) address, which
/// isn't read as an address: one whose calendar's owner answered "Organizer" is the owner's
/// (`owner`: that calendar's mailbox). Without it, the owner's own meetings passed for having no
/// organizer: dragged or stretched, their guests weren't offered the update.
pub fn own_organizer(e: &mut CalEvent, it: &El, owner: &str) {
    if e.organizer.is_none() && owner.contains('@') && it.text_of("MyResponseType").is_some_and(|r| r.trim() == "Organizer") {
        let name = it.child("Organizer").and_then(|o| o.find("Mailbox")).map(|mb| text(mb, "Name")).unwrap_or_default();
        e.organizer = Some(Attendee { email: owner.to_ascii_lowercase(), name, ..Default::default() });
        // Their own place among the guests (Outlook lists the organizer there) is accepted, as
        // below, whatever answer the server gives it (issue #144).
        for a in e.attendees.iter_mut().filter(|a| a.email.eq_ignore_ascii_case(owner)) {
            a.partstat = "ACCEPTED".into();
        }
    }
}

/// All-day times are local midnights: the nearest UTC midnight is the day.
fn day(t: i64) -> i64 {
    (t + 43_200).div_euclid(86_400) * 86_400
}

/// An appointment as an event: a single one, or a series (its deleted occurrences as the days
/// taken out of it). An occurrence, changed or not, is left to its series ([`exception_of`]).
pub fn event_of(it: &El) -> Option<CalEvent> {
    if matches!(it.text_of("CalendarItemType"), Some("Occurrence" | "Exception")) {
        return None;
    }
    let mut e = appointment(it)?;
    if let Some(gone) = it.child("DeletedOccurrences") {
        e.exdates = gone
            .children("DeletedOccurrence")
            .filter_map(|d| quatrelle_jmap::utc_date(&text(d, "Start")))
            .map(|t| if e.all_day { day(t) } else { t })
            .take(1000)
            .collect();
    }
    Some(e)
}

/// An occurrence of a series changed on its own (moved, renamed: Exchange's `Exception`) as an
/// instance of its own, named by the occurrence it stands in for (`OriginalStart`), under its
/// series' UID ([`series_uid`]).
pub fn exception_of(it: &El) -> Option<CalEvent> {
    if !matches!(it.text_of("CalendarItemType"), Some("Occurrence" | "Exception")) {
        return None;
    }
    let mut e = appointment(it)?;
    let original = quatrelle_jmap::utc_date(&text(it, "OriginalStart"))?;
    e.recurrence_id = Some(if e.all_day { day(original) } else { original });
    e.rrule = None;
    e.uid = series_uid(&e.uid);
    Some(e)
}

/// The start of every Outlook Global Object ID written out ([MS-OXOCAL] 2.2.1.27: its Byte Array
/// ID), as a server gives it for a `UID`.
pub(crate) const GOID_ARRAY_ID: &str = "040000008200E00074C5B7101A82E008";

/// A changed occurrence's `UID` as its series has it. A server that gives the occurrence's own
/// Global Object ID (grommunio does) gives it with the occurrence's day in it (its YH, YL, M and D
/// bytes, right after the Byte Array ID), where the series' has zeros ([MS-OXOCAL] 2.2.1.27, as
/// `PidLidCleanGlobalObjectId` has them). Taken for another meeting, the occurrence wasn't its
/// series': the series' copy of it was shown in its place, with the series' answer. Any other UID
/// is the series' already.
pub(crate) fn series_uid(uid: &str) -> String {
    let goid = uid.len() >= 40 && uid.get(..32).is_some_and(|p| p.eq_ignore_ascii_case(GOID_ARRAY_ID));
    match (goid, uid.get(..32), uid.get(40..)) {
        (true, Some(head), Some(rest)) => format!("{head}00000000{rest}"),
        _ => uid.to_string(),
    }
}

/// An occurrence changed on its own as its series says of it (`o`, one of its
/// `ModifiedOccurrences`): the series' event at the occurrence's own times. For one the server
/// doesn't give when asked (it refused a colleague's 41, 29/10): the meeting shows on its new day,
/// under the series' subject, rather than on its old one.
pub fn listed_exception(master: &CalEvent, o: &El) -> Option<CalEvent> {
    let start = quatrelle_jmap::utc_date(&text(o, "Start"))?;
    let original = quatrelle_jmap::utc_date(&text(o, "OriginalStart"))?;
    let end = quatrelle_jmap::utc_date(&text(o, "End")).unwrap_or_else(|| start.saturating_add(master.end.saturating_sub(master.start))).max(start);
    let mut e = master.clone();
    (e.start, e.end) = if e.all_day { (day(start), day(end).max(day(start) + 86_400)) } else { (start, end) };
    e.recurrence_id = Some(if e.all_day { day(original) } else { original });
    e.rrule = None;
    e.exdates.clear();
    // Its own version isn't known (the series' is often higher): 0, never newer than an invitation.
    e.sequence = 0;
    Some(e)
}

/// An occurrence made from what its series says of it ([`listed_exception`]), its own item not
/// given: when someone else (not `owner`, the calendar's mailbox) organizes the meeting and it
/// isn't at its series' time any more, its organizer moved it, and it waits for the user's answer
/// again, as the server keeps one the organizer changed ([MS-OXOCAL] 3.1.4.7.4.2). The series'
/// answer, copied with the rest, isn't its own.
pub(crate) fn awaited_if_moved(e: &mut CalEvent, master: &CalEvent, owner: &str) {
    let theirs = e.organizer.as_ref().is_some_and(|o| !o.email.eq_ignore_ascii_case(owner));
    let length = |x: &CalEvent| x.end.saturating_sub(x.start);
    let moved = e.recurrence_id.is_some_and(|at| at != e.start) || length(e) != length(master);
    if !theirs || !moved {
        return;
    }
    if !e.my_answer.is_empty() {
        e.my_answer = "NEEDS-ACTION".into();
    }
    for a in e.attendees.iter_mut().filter(|a| a.email.eq_ignore_ascii_case(owner)) {
        a.partstat = "NEEDS-ACTION".into();
    }
}

/// A series' occurrences changed on their own, as the series lists them (each with its item):
/// from `since` on, those ending then or later or that stood then or later (one whose times
/// aren't said is kept). The older ones aren't shown, as the appointments before then aren't
/// read: a colleague's meetings moved now and then for years were hundreds, and reading them
/// took longer than the rest of the calendar (29/10).
pub fn modified_occurrences(it: &El, since: Option<i64>) -> Vec<&El> {
    let recent = |o: &El| {
        let Some(since) = since else { return true };
        let at = |name: &str| quatrelle_jmap::utc_date(&text(o, name));
        match (at("End"), at("OriginalStart")) {
            (None, None) => true,
            (end, original) => end.is_some_and(|t| t >= since) || original.is_some_and(|t| t >= since),
        }
    };
    it.child("ModifiedOccurrences")
        .map(|m| m.children("Occurrence").filter(|o| recent(o) && o.child("ItemId").and_then(|i| i.attr("Id")).is_some()).take(1000).collect())
        .unwrap_or_default()
}

/// The item of one occurrence of a series (`at`: the start the series' rule gives it), with its
/// change key: asked for by its place in the series (`OccurrenceItemId`, counting from the
/// first occurrence, days taken out included), as Outlook opens one. The item the server gives
/// for that place must start at `at` in the series (or, moved, start at it): one that doesn't —
/// the series changed on the server since it was read — is never answered, changed or deleted in
/// the place of the one meant.
pub fn occurrence_item_id(c: &Client, master_id: &str, master: &CalEvent, at: i64) -> Result<(String, String)> {
    let index = quatrelle_model::ical::starts(master, at.saturating_add(1))
        .iter()
        .position(|s| *s == at)
        .ok_or_else(|| NetError::No("the series has no such occurrence".into()))?;
    // The series deleted on the server: said as such (`NetError::Gone`).
    let m = super::push::call_item(
        c,
        &format!(
            "<m:GetItem><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>\
         <t:FieldURI FieldURI=\"calendar:Start\"/><t:FieldURI FieldURI=\"calendar:OriginalStart\"/></t:AdditionalProperties>\
         </m:ItemShape><m:ItemIds><t:OccurrenceItemId RecurringMasterId=\"{}\" InstanceIndex=\"{}\"/></m:ItemIds></m:GetItem>",
            esc(master_id),
            index.saturating_add(1)
        ),
    )?;
    let (id, key) = new_id(&m);
    if id.is_empty() {
        return Err(NetError::Protocol("the occurrence came back without an id".into()));
    }
    let item = m.find("CalendarItem");
    let given: Vec<i64> = ["OriginalStart", "Start"]
        .iter()
        .filter_map(|n| item.and_then(|i| i.child(n)).and_then(|e| quatrelle_jmap::utc_date(&e.text)))
        .map(|t| if master.all_day { day(t) } else { t })
        .collect();
    if !given.is_empty() && !given.contains(&at) {
        return Err(NetError::No("the server's occurrence at that place in the series isn't the one meant: it changed there".into()));
    }
    Ok((id, key))
}

/// Any appointment item as an event, whatever its place in a series.
pub(super) fn appointment(it: &El) -> Option<CalEvent> {
    let all_day = it.text_of("IsAllDayEvent").is_some_and(|v| v == "true");
    let start = quatrelle_jmap::utc_date(&text(it, "Start"))?;
    let end = quatrelle_jmap::utc_date(&text(it, "End")).unwrap_or(start + 3600).max(start);
    let (start, end) = if all_day { (day(start), day(end).max(day(start) + 86_400)) } else { (start, end) };
    let body = it.child("Body");
    let content = body.map(|b| b.text.clone()).unwrap_or_default();
    let html = body.and_then(|b| b.attr("BodyType")).is_some_and(|t| t.eq_ignore_ascii_case("HTML"));
    // A Teams or Zoom invitation's join link, whole, from the HTML (its text wraps long ones).
    let join_url = if html {
        quatrelle_mime::html_links(&content).into_iter().find(|l| quatrelle_model::ical::is_meeting_link(l)).unwrap_or_default()
    } else {
        String::new()
    };
    let description = if html { quatrelle_mime::html_to_text(&content) } else { content };
    // Outlook's reminder: set, and how long before the start.
    let reminder = (it.text_of("ReminderIsSet") == Some("true"))
        .then(|| it.text_of("ReminderMinutesBeforeStart").and_then(|m| m.trim().parse::<i64>().ok()))
        .flatten();
    let organizer = it.child("Organizer").and_then(person);
    let mut attendees = Vec::new();
    // The people invited, then the rooms and equipment booked (Exchange's resources, kept
    // apart as `RESOURCE`: a room's mailbox books itself and isn't a guest).
    for (list, resource) in [("RequiredAttendees", false), ("OptionalAttendees", false), ("Resources", true)] {
        let optional = list == "OptionalAttendees";
        if let Some(l) = it.child(list) {
            for a in l.children("Attendee").take(500) {
                if let Some(mut p) = person(a) {
                    // The organizer among the guests (Outlook lists them) attends their own
                    // meeting, whatever answer the server gives that place, grommunio's being
                    // none (issue #144): it read as waiting for their answer, tentative.
                    let organizes = organizer.as_ref().is_some_and(|o| o.email.eq_ignore_ascii_case(&p.email));
                    p.partstat = match a.text_of("ResponseType").unwrap_or("") {
                        _ if organizes => "ACCEPTED",
                        "Accept" | "Organizer" => "ACCEPTED",
                        "Decline" => "DECLINED",
                        "Tentative" => "TENTATIVE",
                        _ => "NEEDS-ACTION",
                    }
                    .to_string();
                    p.rsvp = true;
                    if resource {
                        p.cutype = "RESOURCE".into();
                    }
                    if optional {
                        p.role = quatrelle_model::ical::OPTIONAL.into();
                    }
                    attendees.push(p);
                }
            }
        }
    }
    let id = it.child("ItemId").and_then(|i| i.attr("Id")).unwrap_or("").to_string();
    let uid = [text(it, "UID"), id].into_iter().find(|u| !u.is_empty())?;
    // Single items can share a UID: some organizers' series reach Exchange as so many separate
    // appointments, all keeping the series' UID (an Exchange 2016 server does this), and a UID
    // kept alone would leave but one of them. The start makes each its own appointment — and
    // stays the same when the item moves to another calendar.
    let uid = if it.text_of("CalendarItemType") == Some("Single") { format!("{uid}#{start}") } else { uid };
    // The zone it was set in (Exchange 2010 on names it the Windows way, `Romance Standard
    // Time`): a series repeats at its time there, summer or winter, as Outlook shows it.
    let tzid = it
        .child("StartTimeZone")
        .and_then(|z| z.attr("Id"))
        .or_else(|| it.text_of("StartTimeZoneId"))
        .map(str::trim)
        .filter(|id| !all_day && Zone::named(id).is_some())
        .unwrap_or_default()
        .to_string();
    Some(CalEvent {
        uid,
        tzid,
        summary: text(it, "Subject"),
        description: description.trim().to_string(),
        join_url,
        reminder,
        location: text(it, "Location"),
        start,
        end,
        all_day,
        rrule: it.child("Recurrence").and_then(recurrence_json).as_ref().and_then(rrule_of),
        organizer,
        attendees,
        status: if it.text_of("IsCancelled") == Some("true") { "CANCELLED".into() } else { String::new() },
        categories: it
            .child("Categories")
            .map(|c| c.children("String").map(|s| s.text.trim().to_string()).filter(|s| !s.is_empty()).take(20).collect())
            .unwrap_or_default(),
        // Outlook's Show As, Private and response options (EWS gives Busy, and the rest, unsaid).
        show_as: it.text_of("LegacyFreeBusyStatus").and_then(ShowAs::from_cdo).unwrap_or_default(),
        private: private_kind(it).is_some(),
        private_kind: private_kind(it).unwrap_or_default(),
        webex_id: crate::ews::extended_named(it, WEBEX_SET, "WebexId")
            .map(str::trim)
            .filter(|id| quatrelle_model::ical::valid_webex_id(id))
            .map(str::to_string),
        teams_meeting_id: crate::ews::extended_named(it, WEBEX_SET, "TeamsMeetingId")
            .map(str::trim)
            .filter(|id| quatrelle_model::pim::teams::valid_teams_meeting_id(id))
            .map(str::to_string),
        talk_link: crate::ews::extended_named(it, WEBEX_SET, "TalkLink")
            .map(str::trim)
            .filter(|l| quatrelle_model::talk_link_parts(l).is_some())
            .map(str::to_string),
        // Its version: Outlook raises it at each change of the organizer's.
        sequence: it.text_of("AppointmentSequenceNumber").and_then(|n| n.trim().parse::<u32>().ok()).unwrap_or(0),
        no_responses: it.text_of("IsResponseRequested").map(str::trim) == Some("false"),
        no_new_times: it.text_of("AllowNewTimeProposal").map(str::trim) == Some("false"),
        my_answer: match it.text_of("MyResponseType").map(str::trim) {
            Some("Accept") => "ACCEPTED",
            Some("Tentative") => "TENTATIVE",
            Some("Decline") => "DECLINED",
            Some("NoResponseReceived" | "Unknown") => "NEEDS-ACTION",
            _ => "",
        }
        .to_string(),
        // What the organizer meant it to show as once accepted, as an invitation says it: the
        // engine shows it so as soon as the meeting is accepted (else Busy, until read again).
        extra: intended_busy(it).map(|s| format!("X-MICROSOFT-CDO-INTENDEDSTATUS:{}", s.cdo())).into_iter().collect(),
        ..Default::default()
    })
}

/// The fields of an appointment, in the order EWS's schema wants them (a new appointment's are
/// sent in it, and a field out of place fails the schema's check), each with the field URI that
/// names it in an update.
///
/// The URI's prefix is the type the property is declared on, and Exchange refuses the whole
/// `UpdateItem` with "The request is invalid." when one is wrong: `item:Subject`, `item:Body`,
/// `item:Categories` and the reminder's are on `ItemType`, which come first, while
/// `calendar:Start`, `calendar:End`, `calendar:IsAllDayEvent`, `calendar:Location`,
/// `calendar:Recurrence` and the time zones are on `CalendarItemType`, after them. A reminder
/// sent as `calendar:ReminderIsSet` (it's `item:`) did just that, and the change stayed on this
/// computer, Outlook on the old day. Each field now carries its URI instead of it being guessed
/// from the field's name.
///
/// `me`: this account's address; the guests of a meeting it organizes go with it (so the server
/// can invite them, and tell them of a change), someone else's meeting keeps its own list.
pub(crate) fn event_fields(e: &CalEvent, me: &str) -> Vec<(&'static str, String)> {
    let (start, end) = if e.all_day { (e.start, e.end.max(e.start + 86_400)) } else { (e.start, e.end.max(e.start)) };
    let mut f = vec![
        ("item:Subject", format!("<t:Subject>{}</t:Subject>", esc(&e.summary))),
        ("item:Sensitivity", format!("<t:Sensitivity>{}</t:Sensitivity>", sensitivity(e.private, e.private_kind))),
        ("item:Body", format!("<t:Body BodyType=\"Text\">{}</t:Body>", esc(&e.description))),
    ];
    // Categories come between the item's fields and the appointment's (EWS keeps the schema's
    // order); none at all is left out (an empty list isn't allowed).
    if !e.categories.is_empty() {
        let list: String = e.categories.iter().map(|c| format!("<t:String>{}</t:String>", esc(c))).collect();
        f.push(("item:Categories", format!("<t:Categories>{list}</t:Categories>")));
    }
    f.push(("item:ReminderIsSet", format!("<t:ReminderIsSet>{}</t:ReminderIsSet>", e.reminder.is_some())));
    if let Some(m) = e.reminder {
        f.push(("item:ReminderMinutesBeforeStart", format!("<t:ReminderMinutesBeforeStart>{m}</t:ReminderMinutesBeforeStart>")));
    }
    // Quatrelle's own property, after the item's fields and before the appointment's, and only for
    // a meeting that has a Webex id (an event without one is written, and left, as it was).
    if let Some(id) = e.webex_id.as_deref().filter(|id| quatrelle_model::ical::valid_webex_id(id)) {
        f.push((WEBEX_ID, format!("<t:ExtendedProperty>{WEBEX_ID}<t:Value>{}</t:Value></t:ExtendedProperty>", esc(id))));
    }
    if let Some(id) = e.teams_meeting_id.as_deref().filter(|id| quatrelle_model::pim::teams::valid_teams_meeting_id(id)) {
        f.push((TEAMS_MEETING_ID, format!("<t:ExtendedProperty>{TEAMS_MEETING_ID}<t:Value>{}</t:Value></t:ExtendedProperty>", esc(id))));
    }
    if let Some(link) = e.talk_link.as_deref().filter(|l| quatrelle_model::talk_link_parts(l).is_some()) {
        f.push((TALK_LINK, format!("<t:ExtendedProperty>{TALK_LINK}<t:Value>{}</t:Value></t:ExtendedProperty>", esc(link))));
    }
    f.extend([
        ("calendar:Start", format!("<t:Start>{}</t:Start>", utc(start))),
        ("calendar:End", format!("<t:End>{}</t:End>", utc(end))),
        ("calendar:IsAllDayEvent", format!("<t:IsAllDayEvent>{}</t:IsAllDayEvent>", e.all_day)),
        ("calendar:LegacyFreeBusyStatus", format!("<t:LegacyFreeBusyStatus>{}</t:LegacyFreeBusyStatus>", free_busy(e.show_as))),
        ("calendar:Location", format!("<t:Location>{}</t:Location>", esc(&e.location))),
    ]);
    // The guests (the organizer isn't one of them), between the place and the pattern, as the
    // schema has it; then the rooms and equipment booked (`Resources`, which the server asks
    // to book themselves), right after them.
    let mine = e.organizer.as_ref().is_none_or(|o| o.email.eq_ignore_ascii_case(me));
    let meeting = !guests_written(e, me).is_empty();
    // Whether the guests are asked to answer, before them as the schema has it.
    if meeting {
        f.push(("calendar:IsResponseRequested", format!("<t:IsResponseRequested>{}</t:IsResponseRequested>", !e.no_responses)));
    }
    let list = |resource: bool, optional: bool| -> String {
        e.attendees
            .iter()
            .filter(|a| {
                mine && a.is_resource() == resource
                    && (resource || a.is_optional() == optional)
                    && !a.email.eq_ignore_ascii_case(me)
                    && a.email.contains('@')
            })
            .take(500)
            .map(|a| {
                format!(
                    "<t:Attendee><t:Mailbox><t:Name>{}</t:Name><t:EmailAddress>{}</t:EmailAddress><t:RoutingType>SMTP</t:RoutingType></t:Mailbox></t:Attendee>",
                    esc(&a.name),
                    esc(&a.email)
                )
            })
            .collect()
    };
    let guests = list(false, false);
    if !guests.is_empty() {
        f.push(("calendar:RequiredAttendees", format!("<t:RequiredAttendees>{guests}</t:RequiredAttendees>")));
    }
    let optional = list(false, true);
    if !optional.is_empty() {
        f.push(("calendar:OptionalAttendees", format!("<t:OptionalAttendees>{optional}</t:OptionalAttendees>")));
    }
    let resources = list(true, false);
    if !resources.is_empty() {
        f.push(("calendar:Resources", format!("<t:Resources>{resources}</t:Resources>")));
    }
    // The zone it's set in, by its Windows name: a series repeats at its time there, and Outlook
    // shows it so (without one, Exchange keeps it in UTC, an hour off half the year).
    let zone = Zone::named(&e.tzid).filter(|_| !e.all_day);
    // The pattern starts on its first day there.
    let first = zone.map_or(e.start, |z| z.local(e.start));
    // A changed occurrence of a series has no rule of its own, whatever it came with (an
    // invitation for one occurrence may bring the series' RRULE): the server refuses one set on
    // it (grommunio: "Recurrence cannot be set on a single occurrence",
    // `ErrorInvalidPropertySet`), and the change was sent again at every sync (issue #312).
    if let Some(r) = e.rrule.as_deref().filter(|_| e.recurrence_id.is_none()).and_then(|r| recurrence_xml(r, first)) {
        f.push(("calendar:Recurrence", r));
    }
    // After Recurrence in EWS's schema. A zone without a Windows name of its own (Amsterdam,
    // Rome, Lisbon) goes by one keeping its time; a guest's copy never gets one (push.rs).
    if let Some(id) = zone.and_then(|z| z.windows_like(e.start)) {
        f.push(("calendar:StartTimeZone", format!("<t:StartTimeZone Id=\"{}\"/>", esc(id))));
        f.push(("calendar:EndTimeZone", format!("<t:EndTimeZone Id=\"{}\"/>", esc(id))));
    }
    // Whether the guests may propose another time, after the zones.
    if meeting {
        f.push(("calendar:AllowNewTimeProposal", format!("<t:AllowNewTimeProposal>{}</t:AllowNewTimeProposal>", !e.no_new_times)));
    }
    f
}

/// The occurrence at `at` of a series, as the series has it.
pub(crate) fn occurrence_of(master: &CalEvent, at: i64) -> CalEvent {
    CalEvent {
        start: at,
        end: at.saturating_add(master.end.saturating_sub(master.start)),
        recurrence_id: Some(at),
        rrule: None,
        exdates: Vec::new(),
        rdates: Vec::new(),
        ..master.clone()
    }
}

/// The guests [`event_fields`] writes (required, optional and rooms): the attendees of a meeting
/// the user organizes (or no one does) with an address, the user aside. None: there's no one for
/// the server to tell, and asked to, it refuses ("no recipients").
pub(crate) fn guests_written<'a>(e: &'a CalEvent, me: &str) -> Vec<&'a str> {
    let mine = e.organizer.as_ref().is_none_or(|o| o.email.eq_ignore_ascii_case(me));
    if !mine {
        return Vec::new();
    }
    e.attendees.iter().filter(|a| !a.email.eq_ignore_ascii_case(me) && a.email.contains('@')).take(500).map(|a| a.email.as_str()).collect()
}

/// Show As as EWS names it. Working elsewhere came with Exchange 2013's schema, after the 2010 one
/// asked for: it goes as busy, as an Outlook of that time sends it.
fn free_busy(s: ShowAs) -> &'static str {
    match s {
        ShowAs::Free => "Free",
        ShowAs::Tentative => "Tentative",
        ShowAs::Busy | ShowAs::WorkingElsewhere => "Busy",
        ShowAs::OutOfOffice => "OOF",
    }
}
