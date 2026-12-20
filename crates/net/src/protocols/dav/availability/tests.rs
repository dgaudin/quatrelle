// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The work time on the fake CalDAV server's inbox: read in CDATA or escaped, written over the
//! `UID` it had, never over one the model can't hold nor over a change made meanwhile; and
//! nothing at all sent to an inbox named on another server, or moved to one.

use quatrelle_model::pim::work_hours::{WorkHours, WorkPeriod, WorkZone};

use super::*;
use crate::fakes::fake_dav::{self, INBOX, PASSWORD, USER};

/// 2026-12-10, 00:00 UTC.
const NOW: i64 = 1_796_860_800;

/// As Nextcloud 31 writes one: Monday to Friday, 08:00 to 17:00 in Berlin, with the zone's
/// definition, no `UID` of the availability's own.
const NEXTCLOUD: &str = "BEGIN:VCALENDAR\r\nPRODID:Nextcloud DAV app\r\nBEGIN:VTIMEZONE\r\nTZID:Europe/Berlin\r\n\
BEGIN:DAYLIGHT\r\nTZOFFSETFROM:+0100\r\nTZOFFSETTO:+0200\r\nTZNAME:CEST\r\nDTSTART:19700329T020000\r\n\
RRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU\r\nEND:DAYLIGHT\r\nBEGIN:STANDARD\r\nTZOFFSETFROM:+0200\r\nTZOFFSETTO:+0100\r\n\
TZNAME:CET\r\nDTSTART:19701025T030000\r\nRRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU\r\nEND:STANDARD\r\nEND:VTIMEZONE\r\n\
BEGIN:VAVAILABILITY\r\nBEGIN:AVAILABLE\r\nDTSTART;TZID=Europe/Berlin:20261213T080000\r\n\
DTEND;TZID=Europe/Berlin:20261213T170000\r\nUID:3b0d4c1e-7f6a-4d0b-9a59-2f1c8e6d5a40\r\n\
RRULE:FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR\r\nEND:AVAILABLE\r\nEND:VAVAILABILITY\r\nEND:VCALENDAR\r\n";

/// As Stalwart keeps one, under a `UID` of its own: Monday to Thursday 09:00 to 17:00, Friday
/// 08:00 to 13:00, in UTC.
const STALWART: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VAVAILABILITY\r\nUID:working-hours-2\r\n\
DTSTAMP:20240101T000000Z\r\nBUSYTYPE:BUSY-UNAVAILABLE\r\nBEGIN:AVAILABLE\r\nUID:working-hours-2-0\r\n\
DTSTAMP:20240101T000000Z\r\nDTSTART:20240101T090000Z\r\nDURATION:PT8H\r\nRRULE:FREQ=WEEKLY;BYDAY=MO,TU,WE,TH\r\n\
END:AVAILABLE\r\nBEGIN:AVAILABLE\r\nDTSTART:20240105T080000Z\r\nDTEND:20240105T130000Z\r\nRRULE:FREQ=WEEKLY\r\n\
END:AVAILABLE\r\nEND:VAVAILABILITY\r\nEND:VCALENDAR\r\n";

/// A session trusting the fake servers under both their names (`127.0.0.1` and `localhost`),
/// as an account that allowed both would: only the work time's own rules stop a request.
fn session() -> Dav {
    Dav::new(USER, PASSWORD, Trust::of(&AccountConfig { email: USER.into(), ..Default::default() }, &["127.0.0.1", "localhost"]))
}

/// Where a server's calendars are.
fn home(s: &fake_dav::Server) -> String {
    format!("{}/dav/cal/", s.base)
}

/// A server that schedules, its inbox keeping `value`.
fn scheduling(value: Option<&str>) -> fake_dav::Server {
    let s = fake_dav::serve();
    {
        let mut d = s.data.lock().unwrap();
        d.schedules = true;
        d.availability = value.map(str::to_string);
    }
    s
}

/// Monday to Friday, `start` to `end` o'clock in Berlin.
fn week(start: u16, end: u16) -> WorkHours {
    let zone = WorkZone { name: Some("Europe/Berlin".into()), ..Default::default() };
    WorkHours { periods: vec![WorkPeriod { days: 0b001_1111, start: start * 60, end: end * 60 }], zone }
}

/// The requests a server was sent with this method.
fn sent(s: &fake_dav::Server, method: &str) -> usize {
    s.data.lock().unwrap().log.iter().filter(|l| l.starts_with(method)).count()
}

/// A multistatus giving `value` (as it's written inside the property) for the inbox.
fn answer(value: &str) -> Vec<Item> {
    multistatus(&format!(
        "<d:multistatus xmlns:d=\"DAV:\" xmlns:c=\"urn:ietf:params:xml:ns:caldav\"><d:response><d:href>/inbox/</d:href><d:propstat><d:prop>\
<c:calendar-availability>{value}</c:calendar-availability></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"
    ))
}

#[test]
fn the_inbox_and_the_availability_are_read_cdata_or_escaped() {
    let s = scheduling(Some(NEXTCLOUD));
    let dav = session();
    let inbox = dav.inbox(&home(&s)).unwrap();
    assert_eq!(inbox, Some(format!("{}{INBOX}", s.base)));
    let (work, uid) = dav.work_time(&home(&s), &inbox.unwrap_or_default(), NOW).unwrap().unwrap();
    assert!(work.same(&week(8, 17)), "{work:?}");
    assert_eq!(uid, None, "Nextcloud's availability has no UID of its own");
    // Escaped, as Nextcloud answers (a carriage return as a reference), or in CDATA, as
    // Stalwart does: read alike, with the availability's UID.
    let (escaped, cdata) = (kept_in(&answer(&in_xml(STALWART)), NOW).unwrap(), kept_in(&answer(&format!("<![CDATA[{STALWART}]]>")), NOW).unwrap());
    assert_eq!(escaped, cdata);
    let (work, uid) = cdata.unwrap();
    assert_eq!((work.periods.len(), uid.as_deref()), (2, Some("working-hours-2")));
    // None kept: none read, and an empty value is none.
    assert_eq!(kept_in(&answer(""), NOW).unwrap(), None);
    s.data.lock().unwrap().availability = None;
    let inbox = format!("{}{INBOX}", s.base);
    assert_eq!(dav.work_time(&home(&s), &inbox, NOW).unwrap(), None);
    // A server that doesn't schedule names no inbox.
    let plain = fake_dav::serve();
    assert_eq!(dav.inbox(&home(&plain)).unwrap(), None);
}

#[test]
fn a_property_refused_in_a_multistatus_is_told() {
    let answer = |inner: &str| {
        format!(
            "<d:multistatus xmlns:d=\"DAV:\" xmlns:c=\"urn:ietf:params:xml:ns:caldav\"><d:response><d:href>/inbox/</d:href>{inner}</d:response></d:multistatus>"
        )
    };
    let stat =
        |status: &str| answer(&format!("<d:propstat><d:prop><c:calendar-availability/></d:prop><d:status>HTTP/1.1 {status}</d:status></d:propstat>"));
    assert_eq!(proppatch_status(&stat("200 OK")), Ok(()));
    assert_eq!(proppatch_status(&stat("403 Forbidden")), Err(403));
    assert_eq!(proppatch_status(&stat("405 Method Not Allowed")), Err(405));
    assert_eq!(proppatch_status(&stat("409 Conflict")), Err(409));
    let two = "<d:propstat><d:prop><c:x/></d:prop><d:status>HTTP/1.1 424 Failed Dependency</d:status></d:propstat>\
<d:propstat><d:prop><c:calendar-availability/></d:prop><d:status>HTTP/1.1 403 Forbidden</d:status></d:propstat>";
    assert_eq!(proppatch_status(&answer(two)), Err(403), "the refusal, not what failed after it");
    // A response's own status, with no propstat (RFC 4918 §13): refused too.
    assert_eq!(proppatch_status(&answer("<d:status>HTTP/1.1 403 Forbidden</d:status>")), Err(403));
    // Saying nothing isn't saying it was done.
    assert_eq!(proppatch_status(&answer("")), Err(207));
    assert_eq!(proppatch_status("junk"), Err(207));
}

/// An inbox, or a principal, the server names on another server (here the same host on another
/// port, a site the account trusts): nothing at all is sent there, read or written.
#[test]
fn an_inbox_on_another_server_is_asked_nothing() {
    let other = scheduling(Some(NEXTCLOUD));
    let dav = session();
    let there = format!("{}{INBOX}", other.base);
    let s = scheduling(None);
    s.data.lock().unwrap().inbox_elsewhere = Some(there.clone());
    let untrusted = |r: &Result<Option<String>>| matches!(r, Err(NetError::Untrusted { .. }));
    let r = dav.inbox(&home(&s));
    assert!(untrusted(&r), "{r:?}");
    let mut refused = false;
    let r = dav.keep_work_time(&home(&s), Some(&week(9, 17)), None, &mut refused, NOW);
    assert!(matches!(r, Err(NetError::Untrusted { .. })), "{r:?}");
    // Named to it straight away: the same.
    assert!(matches!(dav.work_time(&home(&s), &there, NOW), Err(NetError::Untrusted { .. })));
    assert!(matches!(dav.set_work_time(&home(&s), &there, &week(9, 17), None, NOW), Err(NetError::Untrusted { .. })));
    // A principal there.
    let s = scheduling(None);
    s.data.lock().unwrap().principal_at = other.base.clone();
    let r = dav.inbox(&home(&s));
    assert!(untrusted(&r), "{r:?}");
    assert_eq!(other.data.lock().unwrap().log, Vec::<String>::new(), "nothing went there");
}

/// An inbox that answers with a redirect to another server (one the account trusts): not
/// followed, so neither the request nor the password goes there.
#[test]
fn a_redirect_is_not_followed() {
    let other = scheduling(Some(NEXTCLOUD));
    let s = scheduling(Some(NEXTCLOUD));
    s.data.lock().unwrap().inbox_moved = Some(format!("{}{INBOX}", other.base.replace("127.0.0.1", "localhost")));
    let dav = session();
    let inbox = dav.inbox(&home(&s)).unwrap().unwrap_or_default();
    let r = dav.work_time(&home(&s), &inbox, NOW);
    assert!(matches!(&r, Err(NetError::No(why)) if why.contains("HTTP 302")), "{r:?}");
    let r = dav.set_work_time(&home(&s), &inbox, &week(9, 17), None, NOW);
    assert!(matches!(&r, Err(NetError::No(why)) if why.contains("HTTP 302")), "{r:?}");
    assert_eq!(other.data.lock().unwrap().log, Vec::<String>::new(), "nothing went there");
}

#[test]
fn written_over_the_uid_it_had() {
    let theirs = ical::write_availability(&week(9, 17), "the-servers-own", NOW);
    let s = scheduling(Some(&theirs));
    let dav = session();
    let mut refused = false;
    let (read, written) = dav.keep_work_time(&home(&s), None, None, &mut refused, NOW).unwrap();
    assert!(!written && read.as_ref().is_some_and(|r| r.same(&week(9, 17))), "a read writes nothing: {read:?}");
    assert_eq!(sent(&s, "PROPPATCH"), 0);
    let (work, written) = dav.keep_work_time(&home(&s), Some(&week(7, 15)), read.as_ref(), &mut refused, NOW).unwrap();
    assert!(written && work.is_some_and(|w| w.same(&week(7, 15))), "read back as written");
    let kept = s.data.lock().unwrap().availability.clone().unwrap_or_default();
    assert!(kept.contains("UID:the-servers-own\r\n") && !kept.contains("UID:quatrelle-work-time"), "{kept}");
    // One that had none: under Quatrelle's.
    let s = scheduling(None);
    let (_, written) = dav.keep_work_time(&home(&s), Some(&week(7, 15)), None, &mut refused, NOW).unwrap();
    let kept = s.data.lock().unwrap().availability.clone().unwrap_or_default();
    assert!(written && kept.contains("UID:quatrelle-work-time\r\n"), "{kept}");
}

#[test]
fn one_the_model_cannot_hold_is_never_written_over() {
    // The week, and a holiday blocked out beside it.
    let holiday = ical::write_availability(&week(9, 17), "the-servers-own", NOW)
        .replace("END:VAVAILABILITY", "BEGIN:AVAILABLE\r\nDTSTART:20261224T000000Z\r\nDTEND:20261227T000000Z\r\nEND:AVAILABLE\r\nEND:VAVAILABILITY");
    let s = scheduling(Some(&holiday));
    let dav = session();
    let mut refused = false;
    for seen in [None, Some(week(9, 17))] {
        let r = dav.keep_work_time(&home(&s), Some(&week(7, 15)), seen.as_ref(), &mut refused, NOW);
        assert!(matches!(&r, Err(NetError::No(why)) if why.contains("isn't every week")), "{r:?}");
    }
    assert_eq!(sent(&s, "PROPPATCH"), 0);
    assert_eq!(s.data.lock().unwrap().availability.as_deref(), Some(holiday.as_str()), "left as it was");
}

#[test]
fn written_only_while_still_as_seen() {
    // Mexico City's clocks changed for good in 2022: each year's zone is another, the same.
    let monday = "BEGIN:VCALENDAR\r\nBEGIN:VAVAILABILITY\r\nBEGIN:AVAILABLE\r\nDTSTART;TZID=America/Mexico_City:20240101T090000\r\n\
DTEND;TZID=America/Mexico_City:20240101T170000\r\nRRULE:FREQ=WEEKLY;BYDAY=MO\r\nEND:AVAILABLE\r\nEND:VAVAILABILITY\r\nEND:VCALENDAR\r\n";
    // 31 December 2022 and 1 January 2023, at noon UTC.
    let (december, january) = (1_672_488_000, 1_672_574_400);
    let s = scheduling(Some(monday));
    let dav = session();
    let inbox = format!("{}{INBOX}", s.base);
    let seen = dav.work_time(&home(&s), &inbox, december).unwrap().map(|(w, _)| w);
    let there = dav.work_time(&home(&s), &inbox, january).unwrap().map(|(w, _)| w);
    let mut refused = false;
    // Seen as none, or as another: what's there now is said, not written over.
    for other in [None, Some(week(9, 17))] {
        let (work, written) = dav.keep_work_time(&home(&s), Some(&week(7, 15)), other.as_ref(), &mut refused, january).unwrap();
        assert_eq!((work, written), (there.clone(), false));
    }
    assert_eq!(sent(&s, "PROPPATCH"), 0);
    assert_eq!(s.data.lock().unwrap().availability.as_deref(), Some(monday));
    // Seen as it is, read on 31 December and written on 1 January: written.
    let (work, written) = dav.keep_work_time(&home(&s), Some(&week(7, 15)), seen.as_ref(), &mut refused, january).unwrap();
    assert!(written && work.is_some_and(|w| w.same(&week(7, 15))));
    assert_eq!(sent(&s, "PROPPATCH"), 1);
}
