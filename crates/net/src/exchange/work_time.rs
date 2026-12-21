// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The mailbox's own work time, the one Outlook keeps, so colleagues see Quatrelle's: for an
//! Exchange mailbox an item of the calendar's (`IPM.Configuration.WorkHours`) whose document
//! MS-OXOCFG sets out, read and written through EWS's `GetUserConfiguration`; for a Microsoft 365
//! one, Microsoft Graph's `mailboxSettings.workingHours`. Both keep the days worked and one set of
//! hours for all of them, in a time zone of their own; not the day weeks start on.
//!
//! What a server gives is hostile like any answer. The document: 64 KB at most, well formed or
//! refused, and what isn't understood in it is kept as it is when it's written back
//! ([`ews_document`]). Graph's: at most as many names of days as a fortnight has, times that are
//! ones (`24:00` as an end only), and a zone that can place them: by a name of 100 characters at
//! most known here, or one of the user's own making whose bias and changes of clocks are within
//! a day and exist. Graph's zone is written back as the mailbox gave it.
//!
//! What's written is written only over what was seen, read again just before: but the read and
//! the write are two requests, and a change made in Outlook between them is written over. Neither
//! API writes on a condition here (the configuration item is updated without its change key;
//! Graph's mailbox settings take no `If-Match`): the moment is a fraction of a second, a change
//! made by hand rarely falls in it, and what's kept is read again after the write. A document
//! that can't be read is never written over.

use quatrelle_model::pim::work_hours::{BIAS_MAX, ClockChange, PERIODS_MAX, WorkHours, WorkPeriod, WorkZone, ZONE_NAME_MAX, clock_minute};
use quatrelle_model::zone::Zone;
use serde_json::{Value, json};

use crate::ews::El;
use crate::{NetError, Result};

mod ews_document;
pub use ews_document::{from_xml, new_xml, with_work, with_work_in};

/// The weekdays as the document names them, 0 Monday … 6 Sunday.
const DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
/// Graph's type of a zone of the user's own making.
const CUSTOM_ZONE: &str = "#microsoft.graph.customTimeZone";
/// The longest work time document read (Outlook's are under a kilobyte).
const XML_MAX: usize = 64 * 1024;
/// The document's namespace, as Outlook writes it.
const NAMESPACE: &str = "WorkingHours.xsd";
/// The day's last second: how a day's end at midnight is written (`xs:time` ends there).
const LAST_SECOND: &str = "23:59:59";

/// The days in a list of weekdays' names (any case), as `WorkPeriod::days` holds them; a name
/// that isn't a weekday's is passed over.
fn days_named<'a>(names: impl Iterator<Item = &'a str>) -> u8 {
    names.fold(0u8, |m, d| m | DAYS.iter().position(|x| x.eq_ignore_ascii_case(d.trim())).map_or(0, |i| 1 << i))
}

/// Minutes past midnight of a time the document gives (`08:30:00`); a day's end may be midnight,
/// written as its last second (`23:59:59`) or `24:00:00`.
fn minutes(t: &str, end_of_day: bool) -> Option<u16> {
    let t = t.trim();
    if end_of_day && t.split('.').next() == Some(LAST_SECOND) {
        return Some(24 * 60);
    }
    clock_minute(t, end_of_day)
}

/// `08:30:00`; a day's end at midnight as its last second.
fn clock(m: u16) -> String {
    if m >= 24 * 60 {
        return LAST_SECOND.into();
    }
    format!("{:02}:{:02}:00", m / 60, m % 60)
}

/// A period that can be worked: some days, and an end after its start, within the day.
fn sound(p: WorkPeriod) -> Option<WorkPeriod> {
    (p.days & 0b111_1111 != 0 && p.start < p.end && p.end <= 24 * 60).then_some(p)
}

/// The weekdays' names of `days`, from Monday.
fn day_names(days: u8) -> Vec<&'static str> {
    DAYS.iter().enumerate().filter(|(i, _)| days & (1 << i) != 0).map(|(_, d)| *d).collect()
}

/// The operation on the work hours configuration of the account's calendar.
fn configuration_op(op: &str, inner: &str) -> String {
    format!(
        "<m:{op}><m:UserConfiguration><t:UserConfigurationName Name=\"WorkHours\"><t:DistinguishedFolderId Id=\"calendar\"/>\
         </t:UserConfigurationName>{inner}</m:UserConfiguration></m:{op}>"
    )
}

/// A work time the mailbox gave whole that can't be read: a refusal, not an answer that may
/// pass.
fn unreadable() -> NetError {
    NetError::No("the mailbox's work time couldn't be read".into())
}

impl crate::ews::Client {
    /// The work hours document the mailbox keeps, as it is; `None` when it has none (Outlook
    /// never set one: `ErrorItemNotFound`).
    fn work_document(&self) -> Result<Option<String>> {
        let doc = self.call(
            "<m:GetUserConfiguration><m:UserConfigurationName Name=\"WorkHours\"><t:DistinguishedFolderId Id=\"calendar\"/>\
             </m:UserConfigurationName><m:UserConfigurationProperties>XmlData</m:UserConfigurationProperties></m:GetUserConfiguration>",
        )?;
        let m: &El = crate::ews::messages(&doc).first().copied().ok_or_else(|| NetError::Protocol("an empty answer".into()))?;
        if m.attr("ResponseClass") == Some("Error") && m.text_of("ResponseCode").map(str::trim) == Some("ErrorItemNotFound") {
            return Ok(None);
        }
        crate::ews::check_message(m)?;
        let data = m.find("XmlData").map(|x| x.text.trim()).unwrap_or("");
        // Base64 takes four bytes for three.
        if data.len() > XML_MAX.saturating_mul(4) / 3 + 4 {
            return Err(NetError::No("the mailbox's work time is too long to read".into()));
        }
        let bytes = crate::ews::unb64(data).ok_or_else(unreadable)?;
        // A byte-order mark before it, as .NET writes UTF-8.
        Ok(Some(String::from_utf8_lossy(&bytes).trim_start_matches('\u{feff}').to_string()))
    }

    /// The mailbox's work time, first changed to `set` (its hours and days, in its zone: the
    /// mailbox's own, or another the document's zone is then written as; its zone for a mailbox
    /// that has none) when given and the mailbox's is still as seen (`None`: it had none); `None` when
    /// it has none, and whether it was written. A document that can't be read is an error, and is
    /// never written over.
    pub fn work_time(&self, set: Option<(&WorkHours, Option<&WorkHours>)>) -> Result<(Option<WorkHours>, bool)> {
        let now = self.work_document()?;
        let read = match &now {
            None => None,
            Some(doc) => Some(from_xml(doc).ok_or_else(unreadable)?),
        };
        // Not asked to write, or changed since it was seen (in Outlook, meanwhile): as it is.
        let Some((set, _)) = set.filter(|(_, seen)| *seen == read.as_ref()) else { return Ok((read, false)) };
        let p = set.periods.first().copied().and_then(sound).ok_or_else(|| NetError::Bad("no work time to keep".into()))?;
        // Changed in place: its hours, and its zone too when `set`'s is another; made again, in
        // `set`'s, only when it can't be changed so (no time slot or no zone to change).
        let same_zone = read.as_ref().is_some_and(|r| r.zone == set.zone);
        let (op, doc) = match now.as_deref() {
            Some(doc) => (
                "UpdateUserConfiguration",
                if same_zone { with_work(doc, p) } else { with_work_in(doc, p, &set.zone) }.unwrap_or_else(|| new_xml(p, &set.zone)),
            ),
            None => ("CreateUserConfiguration", new_xml(p, &set.zone)),
        };
        let data = format!("<t:XmlData>{}</t:XmlData>", crate::imap::base64(doc.as_bytes()));
        self.call_one(&configuration_op(op, &data))?;
        log::info!("ews: the mailbox's work time written ({op})");
        Ok((self.work_time(None)?.0, true))
    }
}

/// The work time in Graph's `workingHours`; `None` when it holds none that can be read: days
/// that aren't a list or more names of them than a fortnight has, times that aren't ones, no
/// zone, or one that can't place the hours.
pub fn from_graph(v: &Value) -> Option<WorkHours> {
    let names = v.get("daysOfWeek")?.as_array()?;
    if names.len() > PERIODS_MAX {
        return None;
    }
    let days = days_named(names.iter().filter_map(Value::as_str));
    let at = |k: &str, end_of_day: bool| minutes(v.get(k)?.as_str()?, end_of_day);
    let period = sound(WorkPeriod { days, start: at("startTime", false)?, end: at("endTime", true)? })?;
    WorkHours { periods: vec![period], zone: graph_zone(v.get("timeZone")?)? }.kept()
}

/// A `workingHours`' zone as Graph gives one: by its name (Windows' or IANA's), or one of the
/// user's own making (`customTimeZone`, which Outlook on the web names "Customized Time Zone"):
/// its offset, minutes west of UTC as Windows counts (480 for Pacific time, as Graph's own
/// example of `getSchedule` gives it), and its two changes of clocks each year. A change that
/// comes in one year alone, or one without the other, leaves its standard time all year.
///
/// `None` when it can't place hours: neither a name nor a zone of its own, a name of more than
/// [`ZONE_NAME_MAX`] characters, a bias past a day, a change of clocks that isn't one. A name
/// this computer doesn't know is left to [`WorkHours::kept`], which keeps no hours in it; given
/// with a zone of the user's own, it's kept only when known here (it then places the hours).
pub fn graph_zone(z: &Value) -> Option<WorkZone> {
    let name = match z.get("name") {
        None | Some(Value::Null) => None,
        Some(n) => {
            let n = n.as_str()?.trim();
            if n.chars().nth(ZONE_NAME_MAX).is_some() {
                return None;
            }
            Some(n).filter(|n| !n.is_empty()).map(str::to_string)
        }
    };
    let custom = z.get("bias").is_some() || z.get("@odata.type").and_then(Value::as_str).is_some_and(|t| t.eq_ignore_ascii_case(CUSTOM_ZONE));
    if !custom {
        return Some(WorkZone { name: Some(name?), ..WorkZone::default() });
    }
    let bias = graph_bias(z.get("bias")?)?;
    // Both or neither: one change alone says nothing of when the other comes.
    let (standard, daylight) = match (graph_change(z.get("standardOffset"), None)?, graph_change(z.get("daylightOffset"), Some("daylightBias"))?) {
        (Some(s), Some(d)) => (Some(s), Some(d)),
        _ => (None, None),
    };
    // "Customized Time Zone" names none.
    Some(WorkZone { bias, standard, daylight, name: name.filter(|n| Zone::named(n).is_some()) })
}

/// Minutes Graph gives a zone's offset or a change of it in: a whole number within a day.
fn graph_bias(v: &Value) -> Option<i32> {
    v.as_i64().and_then(|b| i32::try_from(b).ok()).filter(|b| (-BIAS_MAX..=BIAS_MAX).contains(b))
}

/// A change of clocks of a zone of the user's own (`standardOffset`; `daylightOffset`, whose
/// bias is `bias`): `Some(None)` when there's none to keep (none given, month 0 as Windows
/// writes a zone whose clocks never change, one of a single year); `None` when it isn't one (not
/// an object; a month, an order, a weekday or a time that doesn't exist; a bias past a day).
fn graph_change(c: Option<&Value>, bias: Option<&str>) -> Option<Option<ClockChange>> {
    let Some(c) = c.filter(|c| !c.is_null()) else { return Some(None) };
    if !c.is_object() {
        return None;
    }
    // A number not given is 0, as Graph leaves out what's nothing; one given must be whole.
    let whole = |k: &str| c.get(k).map_or(Some(0), Value::as_i64);
    let month = u32::try_from(whole("month")?).ok().filter(|m| *m <= 12)?;
    // Each year (year 0) or never (month 0).
    if month == 0 || whole("year")? != 0 {
        return Some(None);
    }
    let order = u32::try_from(whole("dayOccurrence")?).ok().filter(|o| (1..=5).contains(o))?;
    let weekday = c.get("dayOfWeek")?.as_str().and_then(|d| DAYS.iter().position(|x| x.eq_ignore_ascii_case(d.trim())))?;
    let minute = minutes(c.get("time")?.as_str()?, false)?;
    let bias = match bias.and_then(|k| c.get(k)) {
        Some(b) => graph_bias(b)?,
        None => 0,
    };
    Some(Some(ClockChange { bias, month, order, weekday: u32::try_from(weekday).ok()?, minute: u32::from(minute) }))
}

/// Graph's `timeZone` for a work time's zone: by its name when it's one known here, else as one
/// of the user's own making, its offset and changes of clocks as [`graph_zone`] reads them (each
/// within its bounds; none when they aren't both ones that exist).
pub fn graph_zone_value(z: &WorkZone) -> Value {
    if let Some(name) = z.name.as_deref().filter(|n| Zone::named(n).is_some()) {
        return json!({ "name": name });
    }
    let within = |m: i32| m.clamp(-BIAS_MAX, BIAS_MAX);
    // Graph keeps no bias of standard time's own: it goes with the zone's.
    let extra = z.standard.map_or(0, |c| c.bias);
    let change = |c: &ClockChange| {
        json!({
            "time": format!("{}.0000000", clock(u16::try_from(c.minute).unwrap_or(0))),
            "dayOccurrence": c.order,
            "dayOfWeek": usize::try_from(c.weekday).ok().and_then(|i| DAYS.get(i)).map_or_else(String::new, |d| d.to_ascii_lowercase()),
            "month": c.month,
            "year": 0,
        })
    };
    let exists = |c: &ClockChange| (1..=12).contains(&c.month) && (1..=5).contains(&c.order) && c.weekday < 7 && c.minute < 24 * 60;
    let mut v = json!({ "@odata.type": CUSTOM_ZONE, "bias": within(z.bias.saturating_add(extra)), "name": "Customized Time Zone" });
    if let (Some(s), Some(d), Some(o)) = (z.standard.filter(exists), z.daylight.filter(exists), v.as_object_mut()) {
        o.insert("standardOffset".into(), change(&s));
        let mut summer = change(&d);
        if let Some(summer) = summer.as_object_mut() {
            summer.insert("daylightBias".into(), json!(within(d.bias.saturating_sub(extra))));
        }
        o.insert("daylightOffset".into(), summer);
    }
    v
}

/// Graph's `workingHours` for `p`, in `zone` (the mailbox's own, as it gave it; none when null):
/// the days in lower case, the times as Graph writes them (`08:00:00.0000000`), a day's end at
/// midnight as its last second (Graph refuses `24:00:00`).
pub fn graph_hours(p: WorkPeriod, zone: Value) -> Value {
    let days: Vec<String> = day_names(p.days).iter().map(|d| d.to_ascii_lowercase()).collect();
    let mut v = json!({
        "daysOfWeek": days,
        "startTime": format!("{}.0000000", clock(p.start)),
        "endTime": format!("{}.0000000", clock(p.end)),
    });
    if let Some(o) = v.as_object_mut().filter(|_| !zone.is_null()) {
        o.insert("timeZone".into(), zone);
    }
    v
}

impl crate::graph::Client {
    /// The mailbox's work time, first changed to `set` (its hours and days, in its zone: the
    /// mailbox's own, written back as Graph gave it, or another, given as [`graph_zone_value`]
    /// writes it) when given and the mailbox's is still as seen; whether it was written. Graph
    /// always has one: one that can't be read is an error, and is never written over.
    pub fn work_time(&self, set: Option<(&WorkHours, Option<&WorkHours>)>) -> Result<(Option<WorkHours>, bool)> {
        let now = self.get("/me/mailboxSettings/workingHours")?;
        let read = from_graph(&now).ok_or_else(unreadable)?;
        // Not asked to write, or changed since it was seen (in Outlook, meanwhile): as it is.
        let Some((set, _)) = set.filter(|(_, seen)| *seen == Some(&read)) else { return Ok((Some(read), false)) };
        let p = set.periods.first().copied().and_then(sound).ok_or_else(|| NetError::Bad("no work time to keep".into()))?;
        let zone = match now.get("timeZone") {
            Some(z) if graph_zone(z).as_ref() == Some(&set.zone) => z.clone(),
            _ => graph_zone_value(&set.zone),
        };
        let body = serde_json::to_vec(&json!({ "workingHours": graph_hours(p, zone) })).map_err(|e| NetError::Protocol(e.to_string()))?;
        self.send_raw("PATCH", "/me/mailboxSettings", "application/json", body)?;
        log::info!("graph: the mailbox's work time written");
        Ok((self.work_time(None)?.0, true))
    }
}

#[cfg(test)]
mod tests;
