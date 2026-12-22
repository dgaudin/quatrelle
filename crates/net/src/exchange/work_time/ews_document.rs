// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The work hours document (MS-OXOCFG), read, changed in place, or made again:
//!
//! ```xml
//! <Root xmlns="WorkingHours.xsd"><WorkHoursVersion1>
//!   <TimeZone><Bias>-60</Bias>
//!     <Standard><Bias>0</Bias><ChangeDate><Time>03:00:00</Time><Date>0000/10/05</Date><DayOfWeek>0</DayOfWeek></ChangeDate></Standard>
//!     <DaylightSavings><Bias>-60</Bias><ChangeDate>…</ChangeDate></DaylightSavings>
//!     <Name>Romance Standard Time</Name></TimeZone>
//!   <TimeSlot><Start>08:00:00</Start><End>17:00:00</End></TimeSlot>
//!   <WorkDays>Monday Tuesday Wednesday Thursday Friday</WorkDays>
//! </WorkHoursVersion1></Root>
//! ```
//!
//! What a server gives is hostile: a document over 64 KB, one that isn't well formed (cut
//! short), one with no time slot, more names of days than a fortnight has, a bias past a day or
//! a zone known only by a name not known here is none that can be read. A name not known here
//! beside a bias is passed over: the bias places the hours.
//!
//! Written in another zone than its own, the document has its zone's elements written again
//! where they are, and keeps the rest, as it keeps it when only its hours change.

use quatrelle_model::pim::work_hours::{BIAS_MAX, ClockChange, PERIODS_MAX, WorkHours, WorkPeriod, WorkZone, ZONE_NAME_MAX};
use quick_xml::Reader;
use quick_xml::events::Event as X;

use super::{DAYS, NAMESPACE, XML_MAX, clock, day_names, days_named, minutes, sound};
use crate::ews::{El, esc, parse};

/// How deep the document's elements go at most (Outlook's go four deep).
const DEPTH_MAX: usize = 32;

/// Whether `doc` is well formed: every element ended, and in the order begun (a document cut
/// short isn't).
fn well_formed(doc: &str) -> bool {
    let mut r = Reader::from_str(doc);
    let mut depth = 0usize;
    let mut any = false;
    loop {
        match r.read_event() {
            Ok(X::Start(_)) => {
                depth = depth.saturating_add(1);
                any = true;
                if depth > DEPTH_MAX {
                    return false;
                }
            }
            Ok(X::End(_)) => match depth.checked_sub(1) {
                Some(d) => depth = d,
                None => return false,
            },
            Ok(X::Empty(_)) => any = true,
            Ok(X::Eof) => return any && depth == 0,
            Ok(_) => {}
            Err(_) => return false,
        }
    }
}

/// The work time in a work hours document; `None` when it holds none that can be read.
pub fn from_xml(doc: &str) -> Option<WorkHours> {
    // A byte-order mark before it, as .NET writes UTF-8.
    let doc = doc.trim_start_matches('\u{feff}');
    if doc.len() > XML_MAX || !well_formed(doc) {
        return None;
    }
    let doc = parse(doc);
    let w = doc.find("WorkHoursVersion1")?;
    let slot = w.child("TimeSlot")?;
    let names: Vec<&str> = w.text_of("WorkDays").unwrap_or("").split_whitespace().collect();
    if names.len() > PERIODS_MAX {
        return None;
    }
    let start = minutes(slot.text_of("Start")?, false)?;
    let end = minutes(slot.text_of("End")?, true)?;
    let period = sound(WorkPeriod { days: days_named(names.into_iter()), start, end })?;
    let zone = match w.child("TimeZone") {
        Some(z) => xml_zone(z)?,
        None => WorkZone::default(),
    };
    WorkHours { periods: vec![period], zone }.kept()
}

/// A bias the document gives (minutes west of UTC): 0 when there's none, `None` when it isn't a
/// whole number of minutes within a day.
fn bias(e: &El) -> Option<i32> {
    match e.text_of("Bias") {
        None => Some(0),
        Some(b) => b.trim().parse::<i32>().ok().filter(|b| (-BIAS_MAX..=BIAS_MAX).contains(b)),
    }
}

/// A change of clocks written as EWS's schema has one (`SerializableTimeZoneTime`), in the element
/// itself: `<Time>`, `<DayOrder>`, `<Month>` and the weekday's name; `None` when there's none, or
/// one that isn't a change every year (month 0: the clocks never change).
fn schema_change(e: &El, bias: i32) -> Option<ClockChange> {
    let number = |name: &str| e.text_of(name)?.trim().parse::<u32>().ok();
    let (month, order) = (number("Month")?, number("DayOrder")?);
    if !(1..=12).contains(&month) || !(1..=5).contains(&order) {
        return None;
    }
    let day = e.text_of("DayOfWeek")?.trim();
    let weekday = u32::try_from(DAYS.iter().position(|d| d.eq_ignore_ascii_case(day))?).ok()?;
    let minute = u32::from(minutes(e.text_of("Time")?, false)?);
    Some(ClockChange { bias, month, order, weekday, minute })
}

/// A time zone as the document writes one: minutes west of UTC, and when its clocks change;
/// `None` when a bias in it can't be read.
fn xml_zone(z: &El) -> Option<WorkZone> {
    let change = |e: &El| -> Option<Option<ClockChange>> {
        let bias = bias(e)?;
        let Some(at) = e.child("ChangeDate") else { return Some(schema_change(e, bias)) };
        let read = || -> Option<ClockChange> {
            let (year, rest) = at.text_of("Date")?.trim().split_once('/')?;
            let (month, order) = rest.split_once('/')?;
            let (month, order) = (month.parse::<u32>().ok()?, order.parse::<u32>().ok()?);
            // A change on a weekday of a month every year (year 0000); one of a year alone, or
            // month 0 (as Windows writes a zone whose clocks never change), isn't kept.
            if year != "0000" || !(1..=12).contains(&month) || !(1..=5).contains(&order) {
                return None;
            }
            // The document's weekdays run from Sunday (0); Quatrelle's from Monday.
            let sunday_first = at.text_of("DayOfWeek")?.trim().parse::<u32>().ok().filter(|d| *d < 7)?;
            let minute = u32::from(minutes(at.text_of("Time")?, false)?);
            Some(ClockChange { bias, month, order, weekday: (sunday_first + 6) % 7, minute })
        };
        Some(read())
    };
    // Outlook's names, and those of EWS's own zones, which some servers write (their changes in
    // Outlook's form or in the schema's).
    let either = |a: &str, b: &str| z.child(a).or_else(|| z.child(b));
    let standard = match either("Standard", "StandardTime") {
        Some(e) => change(e)?,
        None => None,
    };
    let daylight = match either("DaylightSavings", "DaylightTime") {
        Some(e) => change(e)?,
        None => None,
    };
    // A name not known here (as an older Outlook or a Windows in another language writes it, or
    // another program), or longer than a zone's, says no more than the bias beside it: the bias
    // and the changes of clocks place the hours, as Microsoft Graph's are read. With no bias, the
    // name was all there was.
    let known = |n: &str| n.chars().count() <= ZONE_NAME_MAX && quatrelle_model::zone::Zone::named(n).is_some();
    let name = z.text_of("Name").map(str::trim).filter(|n| !n.is_empty()).filter(|n| z.text_of("Bias").is_none() || known(n)).map(str::to_string);
    Some(WorkZone { bias: bias(z)?, standard, daylight, name })
}

/// `doc` with `p`'s hours and days in place of its own, all else in it kept as it was (the
/// specification asks what isn't understood to be kept); `None` when it can't be read, or
/// couldn't be changed so.
pub fn with_work(doc: &str, p: WorkPeriod) -> Option<String> {
    edited(doc, p, None)
}

/// `doc` with `p`'s hours and days, in `zone`: the document's zone written again where it is (its
/// bias, its changes of clocks and its name), all else in it kept as it was, in its zone as
/// beside it; `None` when it can't be read, has no zone to write over, or couldn't be changed so.
pub fn with_work_in(doc: &str, p: WorkPeriod, zone: &WorkZone) -> Option<String> {
    edited(doc, p, Some(zone))
}

/// [`with_work`] and [`with_work_in`]: `doc` changed to `p` in place, and its zone written again
/// as `zone` when given; only a document that reads back as asked is given.
fn edited(doc: &str, p: WorkPeriod, zone: Option<&WorkZone>) -> Option<String> {
    let before = from_xml(doc)?;
    let p = sound(p)?;
    let slot = between(doc, "TimeSlot", 0)?;
    let days = esc(&day_names(p.days).join(" "));
    // The new zone goes first in its element, the elements it says removed after it.
    let mut edits = match zone {
        Some(z) => zone_edits(doc, z)?,
        None => Vec::new(),
    };
    // Read, the document has its days (none worked is none that can be read).
    edits.extend([
        (between(doc, "Start", slot.start)?, clock(p.start)),
        (between(doc, "End", slot.start)?, clock(p.end)),
        (between(doc, "WorkDays", 0)?, days),
    ]);
    // Stable: the zone's insertion stays before a removal starting where it does.
    edits.sort_by_key(|(r, _)| r.start);
    // Each piece of the document between the places changed, kept; places that overlap (a
    // document whose tags nest oddly) are left to be made again.
    let mut out = String::with_capacity(doc.len().saturating_add(512));
    let mut at = 0;
    for (r, text) in edits {
        out.push_str(doc.get(at..r.start)?);
        out.push_str(&text);
        at = r.end;
    }
    out.push_str(doc.get(at..)?);
    // Found by its text, the time slot changed might not be the one read (one in a comment before
    // it, say): only a document that reads back as `p`, in the zone asked (or the one it had), is
    // written.
    let wanted = zone.unwrap_or(&before.zone);
    from_xml(&out).filter(|h| h.periods == [p] && h.zone == *wanted).map(|_| out)
}

/// The elements of a zone the document says: its bias, its changes of clocks (Outlook's names
/// and EWS's) and its name.
const ZONE_PARTS: [&str; 6] = ["Bias", "Standard", "StandardTime", "DaylightSavings", "DaylightTime", "Name"];

/// The changes writing `zone` over the document's zone: `zone` put first in its `<TimeZone>`, then
/// each of its own elements that [`ZONE_PARTS`] names taken away, any other one kept; `None` when
/// it has no zone, or one that isn't well formed.
fn zone_edits(doc: &str, zone: &WorkZone) -> Option<Vec<(std::ops::Range<usize>, String)>> {
    let inner = between(doc, "TimeZone", 0)?;
    let mut edits = vec![(inner.start..inner.start, zone_xml(zone))];
    let mut r = Reader::from_str(doc.get(inner.clone())?);
    let at = |r: &Reader<&[u8]>| usize::try_from(r.buffer_position()).ok().map(|n| n.saturating_add(inner.start));
    let ours = |name: &str| ZONE_PARTS.contains(&name);
    let mut depth = 0usize;
    // Where the element of the zone's own being read began, if it's one of [`ZONE_PARTS`].
    let mut open: Option<usize> = None;
    loop {
        let from = at(&r)?;
        match r.read_event() {
            Ok(X::Start(e)) => {
                if depth == 0 && ours(e.local_name().as_ref()) {
                    open = Some(from);
                }
                depth = depth.saturating_add(1);
                if depth > DEPTH_MAX {
                    return None;
                }
            }
            Ok(X::End(_)) => {
                depth = depth.checked_sub(1)?;
                if depth == 0
                    && let Some(start) = open.take()
                {
                    edits.push((start..at(&r)?, String::new()));
                }
            }
            Ok(X::Empty(e)) if depth == 0 && ours(e.local_name().as_ref()) => edits.push((from..at(&r)?, String::new())),
            Ok(X::Eof) => return (depth == 0).then_some(edits),
            Ok(_) => {}
            Err(_) => return None,
        }
    }
}

/// Where the text of the first `<name>…</name>` at or after `from` lies (unprefixed, as Outlook
/// writes the document).
fn between(doc: &str, name: &str, from: usize) -> Option<std::ops::Range<usize>> {
    let open = format!("<{name}>");
    let start = doc.get(from..)?.find(&open)?.saturating_add(from).saturating_add(open.len());
    let end = doc.get(start..)?.find(&format!("</{name}>"))?.saturating_add(start);
    Some(start..end)
}

/// A new document for `p` in `zone` (the mailbox's, or this computer's for a mailbox that has
/// none).
pub fn new_xml(p: WorkPeriod, zone: &WorkZone) -> String {
    format!(
        "<?xml version=\"1.0\"?><Root xmlns=\"{NAMESPACE}\"><WorkHoursVersion1><TimeZone>{}</TimeZone>\
         <TimeSlot><Start>{}</Start><End>{}</End></TimeSlot><WorkDays>{}</WorkDays></WorkHoursVersion1></Root>",
        zone_xml(zone),
        clock(p.start),
        clock(p.end),
        day_names(p.days).join(" ")
    )
}

/// What a `<TimeZone>` holds for `zone`: its bias, its two changes of clocks, its name.
fn zone_xml(zone: &WorkZone) -> String {
    let change = |name: &str, c: Option<ClockChange>| {
        // None: no change of clocks (month 0, as Windows writes a zone without one). One on no
        // weekday (a hand-edited setting) is none, as reading it takes it.
        let c = c.filter(|c| c.weekday < 7 && c.month != 0).unwrap_or(ClockChange { bias: 0, month: 0, order: 0, weekday: 6, minute: 0 });
        format!(
            "<{name}><Bias>{}</Bias><ChangeDate><Time>{}</Time><Date>0000/{:02}/{:02}</Date><DayOfWeek>{}</DayOfWeek></ChangeDate></{name}>",
            c.bias.clamp(-BIAS_MAX, BIAS_MAX),
            clock(u16::try_from(c.minute.min(24 * 60 - 1)).unwrap_or(0)),
            c.month.min(12),
            c.order.min(5),
            (c.weekday + 1) % 7
        )
    };
    let name = zone.name.as_deref().map(|n| format!("<Name>{}</Name>", esc(n))).unwrap_or_default();
    format!(
        "<Bias>{}</Bias>{}{}{name}",
        zone.bias.clamp(-BIAS_MAX, BIAS_MAX),
        change("Standard", zone.standard),
        change("DaylightSavings", zone.daylight)
    )
}
