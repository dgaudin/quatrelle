// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A work time as a CalDAV server keeps it (RFC 7953): a `VAVAILABILITY` in the scheduling
//! inbox's `calendar-availability`, its `AVAILABLE` times repeating each week, which Nextcloud's
//! Availability settings write and Stalwart keeps, and which both give colleagues as free/busy
//! time (outside them, unavailable). Unlike Exchange's, each day may have hours of its own.
//!
//! The value comes from a server, so it's hostile: it's read whole or not at all, within its
//! caps ([`AVAILABILITY_MAX`] octets, [`LINE_MAX`] octets a line unfolded, [`PARTS_MAX`] parts,
//! [`AVAILABLE_MAX`] times). Anything Quatrelle can't hold as a work week, or would lose by
//! writing it back, is an error saying why in a few words: the server's value is left as it is.

use super::*;
use crate::pim::work_hours::{PERIODS_MAX, WorkHours, WorkPeriod, WorkZone};
use crate::zone::Zone;

/// The longest value read, in octets: a longer one is left as it is.
pub const AVAILABILITY_MAX: usize = 64 * 1024;
/// The most `AVAILABLE` times read from one value.
pub const AVAILABLE_MAX: usize = 100;
/// The longest line read, unfolded, in octets.
pub(super) const LINE_MAX: usize = 4 * 1024;
/// The most parts (components) a value holds: the calendar, its zones and theirs, the
/// availability and its times.
pub(super) const PARTS_MAX: usize = 400;
/// The longest `UID` written again, in characters.
pub(super) const UID_MAX: usize = 255;
/// The most characters of the server's own text a reason quotes.
const QUOTED_MAX: usize = 40;
/// A Monday (2024-01-01): the week the times written start in.
const MONDAY: i64 = 19_723;
const DAY_MINUTES: u16 = 24 * 60;

const TOO_LONG: &str = "its work time is too long to read";
const LINE_TOO_LONG: &str = "its work time has a line too long to read";
const NOT_CALENDAR: &str = "its work time isn't a calendar Quatrelle can read";
const CUT: &str = "its work time is cut short (a part opened and never closed)";
const TOO_MANY_PARTS: &str = "its work time has too many parts";
const TOO_MANY_TIMES: &str = "its work time has too many times";
const SEVERAL: &str = "its work time is in several parts";
const BOUNDED: &str = "its work time holds from or until a date";
const NO_HOURS: &str = "its work time has no working hours (unavailable all week)";
const TWO_ON_ONE_DAY: &str = "its work time has two times on one day";
const PAST_MIDNIGHT: &str = "its work time has hours that run past midnight in its time zone";
const NO_ZONE: &str = "its work time is in no time zone";
const UNREADABLE: &str = "its work time has a time Quatrelle can't read";
const ONE_OFF: &str = "its work time has a time that isn't every week (one day only, as a holiday)";
const EVERY_OTHER: &str = "its work time has a time that isn't every week (every other week, or further apart)";
const ENDS: &str = "its work time has a time that isn't every week (a rule that ends)";
const NUMBERED: &str = "its work time has a time that isn't every week (a numbered weekday)";
const FREQUENCY: &str = "its work time has a time that isn't every week (another frequency)";
const EXCEPTIONS: &str = "its work time has a time that isn't every week (with exceptions)";
const ADDED: &str = "its work time has a time that isn't every week (with dates added)";
const CHANGED: &str = "its work time has a time that isn't every week (an occurrence changed)";
const RULES: &str = "its work time has a time that isn't every week (more than one rule)";

/// What a write may go without, besides a time's own lines: the `UID` (written again), and when
/// it was stamped, made and last changed and how often (`DTSTAMP` written new; `CREATED`,
/// `LAST-MODIFIED` and `SEQUENCE` not written: a server's own record of the value, which a new
/// value starts again). Anything else (a summary, a place, a description, a property of a
/// server's own) a write would lose.
const KEPT: [&str; 5] = ["UID", "DTSTAMP", "CREATED", "LAST-MODIFIED", "SEQUENCE"];
/// A time's own lines: when, how long, how it repeats (and what would make it other than weekly).
const TIME_OWN: [&str; 7] = ["DTSTART", "DTEND", "DURATION", "RRULE", "RDATE", "EXDATE", "RECURRENCE-ID"];

/// The parts a value may hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Calendar,
    Zone,
    /// A zone's `STANDARD` or `DAYLIGHT`.
    ZoneTime,
    Availability,
    Available,
}

fn part(name: &str) -> Option<Part> {
    match name {
        "VCALENDAR" => Some(Part::Calendar),
        "VTIMEZONE" => Some(Part::Zone),
        "STANDARD" | "DAYLIGHT" => Some(Part::ZoneTime),
        "VAVAILABILITY" => Some(Part::Availability),
        "AVAILABLE" => Some(Part::Available),
        _ => None,
    }
}

/// The bit of a weekday (0 Monday … 6 Sunday) in a time's or a period's days; none past Sunday.
fn bit(weekday: usize) -> u8 {
    u32::try_from(weekday).ok().filter(|d| *d < 7).and_then(|d| 1u8.checked_shl(d)).unwrap_or(0)
}

/// Whether a part goes where it's opened.
fn fits(within: Option<Part>, p: Part) -> bool {
    matches!(
        (within, p),
        (None, Part::Calendar)
            | (Some(Part::Calendar), Part::Zone | Part::Availability)
            | (Some(Part::Zone), Part::ZoneTime)
            | (Some(Part::Availability), Part::Available)
    )
}

/// The server's own text as a reason quotes it: on one line, a few words at most.
fn quoted(text: &str) -> String {
    let text = text.trim();
    let mut out: String = text.chars().filter(|c| !c.is_control()).take(QUOTED_MAX).collect();
    if text.chars().filter(|c| !c.is_control()).nth(QUOTED_MAX).is_some() {
        out.push('…');
    }
    out
}

fn not_kept(name: &str) -> String {
    format!("its work time holds a {} Quatrelle wouldn't keep", quoted(name))
}

/// The parts of a value, checked before anything in them is read: one calendar, each part in its
/// place (a zone's definitions and one availability in the calendar, times in the availability)
/// and ended where it's begun, nothing before or after the calendar, within [`PARTS_MAX`].
/// Gives how many availabilities and times it holds.
fn shape(lines: &[Line]) -> Result<(usize, usize), String> {
    let mut open: Vec<(String, Part)> = Vec::new();
    let (mut parts, mut availabilities, mut times) = (0usize, 0usize, 0usize);
    let mut ended = false;
    for l in lines {
        match l.name.as_str() {
            "BEGIN" => {
                // A second calendar, or a part after the first one's end.
                if ended {
                    return Err(NOT_CALENDAR.into());
                }
                parts = parts.saturating_add(1);
                if parts > PARTS_MAX {
                    return Err(TOO_MANY_PARTS.into());
                }
                let name = l.value.trim().to_ascii_uppercase();
                let within = open.last().map(|(_, p)| *p);
                let p = match (within, part(&name)) {
                    (_, Some(p)) if fits(within, p) => p,
                    (None, _) => return Err(NOT_CALENDAR.into()),
                    // The same part opened again before it ended: the first one is cut short.
                    (Some(w), Some(p)) if w == p => return Err(CUT.into()),
                    (Some(_), Some(_)) => return Err(format!("its work time has a {} out of place", quoted(&name))),
                    (Some(_), None) => return Err(format!("its work time holds a {}", quoted(&name))),
                };
                match p {
                    Part::Availability => availabilities = availabilities.saturating_add(1),
                    Part::Available => times = times.saturating_add(1),
                    _ => {}
                }
                open.push((name, p));
            }
            "END" => match open.pop() {
                Some((name, _)) if l.value.trim().eq_ignore_ascii_case(&name) => ended = open.is_empty(),
                _ => return Err(CUT.into()),
            },
            // A line before the calendar, or after it.
            _ if open.is_empty() => return Err(NOT_CALENDAR.into()),
            _ => {}
        }
    }
    if !open.is_empty() {
        return Err(CUT.into());
    }
    if !ended {
        return Err(NOT_CALENDAR.into());
    }
    Ok((availabilities, times))
}

/// The work time a `calendar-availability` value gives: each weekday's hours, the days with the
/// same hours one period, in the zone of its first time (the others moved into it as the clocks
/// stand at `now`). `Ok(None)` only when it holds nothing at all: no text, or a calendar with
/// nothing in it (a time zone's definition alone).
///
/// Anything else Quatrelle can't hold as a work week is an error, saying why, so what the server
/// has is left as it is and never written over: a time that isn't every week with no end (a
/// holiday, every other week, a rule that ends, a numbered weekday, other parts of a rule,
/// exceptions), two times on one day (a lunch break), hours that run past midnight in their
/// zone, a time in no zone or one not known, availability bounded in time or in several parts,
/// time outside it marked other than unavailable (tentative, say), what a write wouldn't keep
/// (another part of the calendar, a property of the calendar's own besides its version, maker
/// and calendar system, a time's summary or place, a property of the server's own), text that
/// isn't a calendar, is cut short or is past one of the caps. An end in another zone than its
/// start (UTC, say) is taken as the instant it is.
pub fn read_availability(text: &str, now: i64) -> Result<Option<WorkHours>, String> {
    // Read whole or not at all: the part before a cut is never taken for the whole.
    if text.len() > AVAILABILITY_MAX {
        return Err(TOO_LONG.into());
    }
    if text.trim().is_empty() {
        return Ok(None);
    }
    let lines = lines(text);
    if lines.iter().any(|l| l.raw.len() > LINE_MAX) {
        return Err(LINE_TOO_LONG.into());
    }
    let (availabilities, times) = shape(&lines)?;
    if availabilities > 1 {
        return Err(SEVERAL.into());
    }
    if times > AVAILABLE_MAX {
        return Err(TOO_MANY_TIMES.into());
    }
    let mut open: Vec<Part> = Vec::new();
    let mut block: Vec<&Line> = Vec::new();
    let mut days: [Option<(u16, u16)>; 7] = [None; 7];
    let mut first_zone: Option<Zone> = None;
    for l in &lines {
        match l.name.as_str() {
            "BEGIN" => {
                // `shape` has seen each in its place.
                let name = l.value.trim().to_ascii_uppercase();
                let Some(p) = part(&name) else { return Err(format!("its work time holds a {}", quoted(&name))) };
                if p == Part::Available {
                    block.clear();
                }
                open.push(p);
            }
            "END" => {
                if open.pop() == Some(Part::Available) {
                    let a = available(&block)?;
                    let zone = *first_zone.get_or_insert(a.zone);
                    place(&a, zone, now, &mut days)?;
                }
            }
            name => match open.last() {
                Some(Part::Calendar) => calendar_line(l)?,
                Some(Part::Availability) => availability_line(l)?,
                Some(Part::Available) => block.push(l),
                // A zone's definition: written again from the database's.
                Some(Part::Zone | Part::ZoneTime) => {}
                None => return Err(format!("its work time holds a {} out of its calendar", quoted(name))),
            },
        }
    }
    if availabilities == 0 {
        return Ok(None);
    }
    let Some(zone) = first_zone else { return Err(NO_HOURS.into()) };
    let mut periods: Vec<WorkPeriod> = Vec::new();
    for (d, h) in days.iter().enumerate() {
        let Some((start, end)) = *h else { continue };
        match periods.iter_mut().find(|p| p.start == start && p.end == end) {
            Some(p) => p.days |= bit(d),
            None => periods.push(WorkPeriod { days: bit(d), start, end }),
        }
    }
    let year = civil_from_days(now.div_euclid(86_400)).0;
    WorkHours { periods, zone: work_zone(zone, year) }.kept().map(Some).ok_or_else(|| UNREADABLE.to_string())
}

/// A property of the calendar's own: only those a write gives again (its version, its maker, the
/// Gregorian calendar).
fn calendar_line(l: &Line) -> Result<(), String> {
    match l.name.as_str() {
        "VERSION" | "PRODID" => Ok(()),
        "CALSCALE" if l.value.trim().eq_ignore_ascii_case("GREGORIAN") => Ok(()),
        name => Err(not_kept(name)),
    }
}

/// A property of the availability's own: what a write gives again, and the time outside its
/// times only as unavailable (RFC 7953's default), for good (no bounds of its own).
fn availability_line(l: &Line) -> Result<(), String> {
    match l.name.as_str() {
        "BUSYTYPE" if l.value.trim().eq_ignore_ascii_case("BUSY-UNAVAILABLE") => Ok(()),
        "BUSYTYPE" => Err(format!("its work time marks the time outside it {}", quoted(&l.value.to_ascii_lowercase()))),
        "DTSTART" | "DTEND" | "DURATION" => Err(BOUNDED.into()),
        name if KEPT.contains(&name) => Ok(()),
        name => Err(not_kept(name)),
    }
}

/// One `AVAILABLE`'s weekly times: its weekdays (bit 0 Monday), its hours, its zone.
struct Available {
    days: u8,
    start: u16,
    end: u16,
    zone: Zone,
}

/// A time's hours put on its days, in the zone of the first time (`zone`) as the clocks stand
/// at `now`: refused when that puts them past midnight, or on a day that has hours already.
fn place(a: &Available, zone: Zone, now: i64, days: &mut [Option<(u16, u16)>; 7]) -> Result<(), String> {
    let shift = zone.offset_at(now).saturating_sub(a.zone.offset_at(now)).div_euclid(60);
    let (start, end) = (i64::from(a.start).saturating_add(shift), i64::from(a.end).saturating_add(shift));
    let (Ok(start), Ok(end)) = (u16::try_from(start), u16::try_from(end)) else { return Err(PAST_MIDNIGHT.into()) };
    if end > DAY_MINUTES {
        return Err(PAST_MIDNIGHT.into());
    }
    for (d, slot) in days.iter_mut().enumerate() {
        if a.days & bit(d) == 0 {
            continue;
        }
        // Two times on one day (09:00 to 12:00 and 13:00 to 17:00): one span would lose the
        // break between them.
        if slot.is_some() {
            return Err(TWO_ON_ONE_DAY.into());
        }
        *slot = Some((start, end));
    }
    Ok(())
}

/// A date-time's zone: UTC, its `TZID`'s, or (floating) `None`.
fn zone_of(l: &Line, utc: bool) -> Result<Option<Zone>, String> {
    match (utc, l.param("TZID")) {
        (true, _) => Ok(Some(Zone::UTC)),
        (false, Some(id)) => {
            Zone::named(id).map(Some).ok_or_else(|| format!("its work time is in a time zone Quatrelle doesn't know ({})", quoted(id)))
        }
        (false, None) => Ok(None),
    }
}

/// The weekdays a weekly rule repeats on (`None`: its start's), or why it isn't one Quatrelle
/// holds: every week, on some weekdays, for good (`FREQ`, `BYDAY`, `WKST` and an `INTERVAL` of
/// 1 alone).
fn weekly(rule: &str) -> Result<Option<u8>, String> {
    let (mut freq, mut byday) = (None::<String>, None::<String>);
    let (mut apart, mut ends) = (false, false);
    let mut other: Option<String> = None;
    for piece in rule.split(';').map(str::trim).filter(|p| !p.is_empty()) {
        let Some((k, v)) = piece.split_once('=') else {
            other.get_or_insert_with(|| piece.to_string());
            continue;
        };
        let (k, v) = (k.trim().to_ascii_uppercase(), v.trim().to_ascii_uppercase());
        match k.as_str() {
            "FREQ" if freq.is_none() => freq = Some(v),
            "BYDAY" if byday.is_none() => byday = Some(v),
            "WKST" if weekday_code(&v).is_some() => {}
            "INTERVAL" if v.parse::<u32>() == Ok(1) => {}
            "INTERVAL" => apart = true,
            "UNTIL" | "COUNT" => ends = true,
            _ => {
                other.get_or_insert(k);
            }
        }
    }
    if freq.as_deref() != Some("WEEKLY") {
        return Err(FREQUENCY.into());
    }
    if apart {
        return Err(EVERY_OTHER.into());
    }
    if ends {
        return Err(ENDS.into());
    }
    if let Some(k) = other {
        return Err(format!("its work time has a time that isn't every week (a rule's {})", quoted(&k)));
    }
    let Some(list) = byday else { return Ok(None) };
    let mut days = 0u8;
    for d in list.split(',').map(str::trim).filter(|d| !d.is_empty()) {
        // A numbered one (`1MO`, `-1FR`) isn't every week.
        if d.starts_with(|c: char| c.is_ascii_digit() || c == '+' || c == '-') {
            return Err(NUMBERED.into());
        }
        let Some(w) = weekday_code(d) else { return Err(format!("its work time has a time that isn't every week (a day {})", quoted(d))) };
        days |= usize::try_from(w).map_or(0, bit);
    }
    if days == 0 {
        return Err(UNREADABLE.into());
    }
    Ok(Some(days))
}

/// An `AVAILABLE`'s lines as weekly hours, or why they aren't.
fn available(lines: &[&Line]) -> Result<Available, String> {
    if let Some(l) = lines.iter().find(|l| !TIME_OWN.contains(&l.name.as_str()) && !KEPT.contains(&l.name.as_str())) {
        return Err(not_kept(&l.name));
    }
    let count = |n: &str| lines.iter().filter(|l| l.name == n).count();
    let get = |n: &str| lines.iter().find(|l| l.name == n).copied();
    if count("EXDATE") > 0 {
        return Err(EXCEPTIONS.into());
    }
    if count("RDATE") > 0 {
        return Err(ADDED.into());
    }
    if count("RECURRENCE-ID") > 0 {
        return Err(CHANGED.into());
    }
    let rule = match (count("RRULE"), get("RRULE")) {
        (1, Some(rule)) => rule,
        (0, _) => return Err(ONE_OFF.into()),
        _ => return Err(RULES.into()),
    };
    let weekdays = weekly(&rule.value)?;
    // One start, and one end or length.
    if count("DTSTART") != 1 || count("DTEND").saturating_add(count("DURATION")) != 1 {
        return Err(UNREADABLE.into());
    }
    let Some(dtstart) = get("DTSTART") else { return Err(UNREADABLE.into()) };
    let Some((t, false, utc)) = date_time(&dtstart.value) else { return Err(UNREADABLE.into()) };
    let Some(zone) = zone_of(dtstart, utc)? else { return Err(NO_ZONE.into()) };
    let length = match get("DTEND") {
        Some(l) => {
            let Some((end, false, end_utc)) = date_time(&l.value) else { return Err(UNREADABLE.into()) };
            // Each in its own zone (a UTC end to a start in a zone, say), as instants; a floating
            // end in its start's.
            let end_zone = zone_of(l, end_utc)?.unwrap_or(zone);
            end_zone.to_utc(end).saturating_sub(zone.to_utc(t))
        }
        None => match get("DURATION").and_then(|l| duration(&l.value)) {
            Some(d) => d,
            None => return Err(UNREADABLE.into()),
        },
    };
    let start = t.rem_euclid(86_400) / 60;
    let end = start.saturating_add(length / 60);
    if end > i64::from(DAY_MINUTES) {
        return Err(PAST_MIDNIGHT.into());
    }
    let (Ok(start), Ok(end)) = (u16::try_from(start), u16::try_from(end)) else { return Err(UNREADABLE.into()) };
    if end <= start {
        return Err(UNREADABLE.into());
    }
    let own_day = || usize::try_from(crate::dates::weekday_index(t.div_euclid(86_400))).map_or(0, bit);
    Ok(Available { days: weekdays.unwrap_or_else(own_day), start, end, zone })
}

/// A zone as a work time keeps it, named so it reads back as itself.
fn work_zone(zone: Zone, year: i64) -> WorkZone {
    WorkZone { name: Some(zone.id()), ..WorkZone::of_zone(&zone, year) }
}

/// The `UID` of the availability a value holds, to write it again under: its own (not a
/// time's), on one line, [`UID_MAX`] characters at most; none in a value past
/// [`AVAILABILITY_MAX`].
pub fn availability_uid(text: &str) -> Option<String> {
    if text.len() > AVAILABILITY_MAX {
        return None;
    }
    let lines = lines(text);
    let start = lines.iter().position(|l| l.name == "BEGIN" && l.value.trim().eq_ignore_ascii_case("VAVAILABILITY"))?;
    let mut depth = 0usize;
    for l in lines.iter().skip(start.saturating_add(1)) {
        match l.name.as_str() {
            "BEGIN" => depth = depth.saturating_add(1),
            "END" if depth == 0 => return None,
            "END" => depth = depth.saturating_sub(1),
            "UID" if depth == 0 => {
                let uid = stored_uid(&l.value);
                return (!uid.is_empty() && uid.chars().count() <= UID_MAX).then_some(uid);
            }
            _ => {}
        }
    }
    None
}

/// A `calendar-availability` value for `work`: its zone's definition, and one `AVAILABLE` for
/// each set of hours, repeating every week on its days, as Nextcloud writes them; the time
/// outside them unavailable. A zone known by name (Windows' or IANA's) is written by its IANA
/// name; one known only by its offsets as its offset `now`; UTC as UTC. `uid` is the
/// availability's (its times' are made from it), on one line.
pub fn write_availability(work: &WorkHours, uid: &str, now: i64) -> String {
    let zone = work.zone.name.as_deref().and_then(Zone::named).unwrap_or_else(|| {
        let offset = i32::try_from(work.zone.offset_at(now)).unwrap_or(0);
        if offset == 0 { Zone::UTC } else { Zone::Fixed(offset) }
    });
    let id = zone.id();
    let utc = zone == Zone::UTC;
    let year = civil_from_days(now.div_euclid(86_400)).0;
    let uid: String = stored_uid(uid).chars().take(UID_MAX).collect();
    let stamped = format!("DTSTAMP:{}", stamp(now));
    let mut out = vec!["BEGIN:VCALENDAR".to_string(), "VERSION:2.0".into(), "PRODID:-//Quatrelle//Quatrelle//EN".into()];
    if !utc {
        out.extend(zone_definition(&id, zone, year));
    }
    out.push("BEGIN:VAVAILABILITY".into());
    out.push(format!("UID:{uid}"));
    out.push(stamped.clone());
    // Outside its times, unavailable (RFC 7953's default, said as Stalwart says it).
    out.push("BUSYTYPE:BUSY-UNAVAILABLE".into());
    // The days of each set of hours.
    let mut sets: Vec<(u16, u16, u8)> = Vec::new();
    for p in work.periods.iter().take(PERIODS_MAX).filter(|p| p.days & 0x7f != 0 && p.start < p.end && p.end <= DAY_MINUTES) {
        match sets.iter_mut().find(|(start, end, _)| *start == p.start && *end == p.end) {
            Some(set) => set.2 |= p.days & 0x7f,
            None => sets.push((p.start, p.end, p.days & 0x7f)),
        }
    }
    let codes = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];
    let at = |day: i64, minutes: u16| {
        let t = day.saturating_mul(86_400).saturating_add(i64::from(minutes.min(DAY_MINUTES)) * 60);
        if utc { format!(":{}", stamp(t)) } else { format!(";TZID={}:{}", tzid_param(&id), local_stamp(t)) }
    };
    for (i, (start, end, days)) in sets.iter().enumerate() {
        let byday: Vec<&str> = codes.iter().enumerate().filter(|(d, _)| days & bit(*d) != 0).map(|(_, c)| *c).collect();
        let day = MONDAY.saturating_add(i64::from(days.trailing_zeros()));
        out.push("BEGIN:AVAILABLE".into());
        out.push(format!("UID:{uid}-{i}"));
        out.push(stamped.clone());
        out.push(format!("DTSTART{}", at(day, *start)));
        out.push(format!("DTEND{}", at(day, *end)));
        out.push(format!("RRULE:FREQ=WEEKLY;BYDAY={}", byday.join(",")));
        out.push("END:AVAILABLE".into());
    }
    out.push("END:VAVAILABILITY".into());
    out.push("END:VCALENDAR".into());
    let mut text = String::new();
    for l in out {
        fold(&l, &mut text);
    }
    text
}
