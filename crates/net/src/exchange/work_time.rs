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
//! ones (`24:00` as an end only), and a zone that can place them, by a name of 100 characters at
//! most known here; Graph's zone is written back as the mailbox gave it.

use quatrelle_model::pim::work_hours::{PERIODS_MAX, WorkHours, WorkPeriod, WorkZone, ZONE_NAME_MAX, clock_minute};
use serde_json::{Value, json};

use crate::ews::El;
use crate::{NetError, Result};

mod ews_document;
pub use ews_document::{from_xml, new_xml, with_work};

/// The weekdays as the document names them, 0 Monday … 6 Sunday.
const DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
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

/// What can't be read in the mailbox's answer.
fn unreadable() -> NetError {
    NetError::Protocol("the mailbox's work time couldn't be read".into())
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
            return Err(NetError::Protocol("the mailbox's work time is too long to read".into()));
        }
        let bytes = crate::ews::unb64(data).ok_or_else(unreadable)?;
        // A byte-order mark before it, as .NET writes UTF-8.
        Ok(Some(String::from_utf8_lossy(&bytes).trim_start_matches('\u{feff}').to_string()))
    }

    /// The mailbox's work time, first changed to `set` (its hours and days in the mailbox's own
    /// zone; its zone for a mailbox that has none) when given and the mailbox's is still as seen
    /// (`None`: it had none); `None` when it has none, and whether it was written. A document
    /// that can't be read is an error, and is never written over.
    pub fn work_time(&self, set: Option<(&WorkHours, Option<&WorkHours>)>) -> Result<(Option<WorkHours>, bool)> {
        let now = self.work_document()?;
        let read = match &now {
            None => None,
            Some(doc) => Some(from_xml(doc).ok_or_else(unreadable)?),
        };
        // Not asked to write, or changed since it was seen (in Outlook, meanwhile): as it is.
        let Some((set, _)) = set.filter(|(_, seen)| *seen == read.as_ref()) else { return Ok((read, false)) };
        let p = set.periods.first().copied().and_then(sound).ok_or_else(|| NetError::Bad("no work time to keep".into()))?;
        let (op, doc) = match now.as_deref() {
            Some(doc) => ("UpdateUserConfiguration", with_work(doc, p).unwrap_or_else(|| new_xml(p, &set.zone))),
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

/// A `workingHours`' zone as Graph gives one, by its name (Windows' or IANA's); `None` when it
/// names none, or by more than [`ZONE_NAME_MAX`] characters. One this computer doesn't know is
/// left to [`WorkHours::kept`], which keeps no hours in it.
pub fn graph_zone(z: &Value) -> Option<WorkZone> {
    let name = z.get("name")?.as_str()?.trim();
    if name.is_empty() || name.chars().nth(ZONE_NAME_MAX).is_some() {
        return None;
    }
    Some(WorkZone { name: Some(name.to_string()), ..WorkZone::default() })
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
    /// The mailbox's work time, first changed to `set` (its hours and days, in the mailbox's own
    /// zone, which is written back as Graph gave it) when given and the mailbox's is still as
    /// seen; whether it was written. Graph always has one: one that can't be read is an error,
    /// and is never written over.
    pub fn work_time(&self, set: Option<(&WorkHours, Option<&WorkHours>)>) -> Result<(Option<WorkHours>, bool)> {
        let now = self.get("/me/mailboxSettings/workingHours")?;
        let read = from_graph(&now).ok_or_else(unreadable)?;
        // Not asked to write, or changed since it was seen (in Outlook, meanwhile): as it is.
        let Some((set, _)) = set.filter(|(_, seen)| *seen == Some(&read)) else { return Ok((Some(read), false)) };
        let p = set.periods.first().copied().and_then(sound).ok_or_else(|| NetError::Bad("no work time to keep".into()))?;
        let zone = now.get("timeZone").cloned().unwrap_or(Value::Null);
        let body = serde_json::to_vec(&json!({ "workingHours": graph_hours(p, zone) })).map_err(|e| NetError::Protocol(e.to_string()))?;
        self.send_raw("PATCH", "/me/mailboxSettings", "application/json", body)?;
        log::info!("graph: the mailbox's work time written");
        Ok((self.work_time(None)?.0, true))
    }
}

#[cfg(test)]
mod tests;
