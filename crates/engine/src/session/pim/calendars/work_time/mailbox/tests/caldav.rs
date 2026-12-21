// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the work time a CalDAV server keeps (RFC 7953, on the user's inbox), kept in step
//! by the same rules as a mailbox's, but day by day: each day's own hours are given and taken as
//! they are. And what that changes for a mailbox met beside it: hours taken from one keep the days'
//! own within them, and an agreement saved before days had their own reads as the one set it held.

use super::*;

const FROM_SERVER: &str = "Work time taken from your calendar server";

/// An IMAP account whose calendars a sync found on a CalDAV server, in `s`; its read asked.
fn calendars(s: &mut Session, email: &str) -> String {
    calendars_on(s, email, Some(true))
}

/// [`calendars`], on a server that says it schedules (`calendar-auto-schedule`) as `schedules`
/// says.
fn calendars_on(s: &mut Session, email: &str, schedules: Option<bool>) -> String {
    let id = s.run("account.add", &json!({"email": email, "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    s.take_jobs();
    let sync =
        quatrelle_model::pim::DavSync { caldav_home: Some("https://dav.studio.example/cal/".into()), auto_schedule: schedules, ..Default::default() };
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(sync) });
    id
}

/// A calendar server that doesn't schedule (Radicale) has no inbox to keep a work time on: never
/// asked, whatever asks; one that says it does, read with its calendar.
#[test]
fn a_calendar_server_that_doesnt_schedule_is_never_asked() {
    let mut s = Session::open(Some(temp("caldav-work-no-inbox")), quatrelle_model::dates::Clock::new(NOW, 0));
    for schedules in [None, Some(false)] {
        let id = calendars_on(&mut s, &format!("zoe.{}@studio.example", schedules.is_some()), schedules);
        s.run("calendar.workHours", &json!({"start": "09:00"})).unwrap();
        s.clock.now += READ_EVERY;
        synced(&mut s, &id);
        assert_eq!(work_jobs(&mut s), [], "{schedules:?}: never asked");
    }
    let id = calendars(&mut s, "zoe@studio.example");
    assert_eq!(work_jobs(&mut s), [(id, None, None)], "read with its calendar");
    done(s);
}

/// A session with one such account, this computer at UTC.
fn caldav(name: &str) -> (Session, String) {
    let mut s = Session::open(Some(temp(name)), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = calendars(&mut s, "zoe@studio.example");
    (s, id)
}

/// A week, a period for each (days, start hour, end hour), in `zone`.
fn week(periods: &[(u8, u16, u16)], zone: WorkZone) -> WorkHours {
    WorkHours { periods: periods.iter().map(|(days, start, end)| WorkPeriod { days: *days, start: start * 60, end: end * 60 }).collect(), zone }
}

/// This computer's zone as hours are written to a calendar server: by its IANA name.
fn here(s: &Session) -> WorkZone {
    WorkZone { name: Some(s.clock.local_zone().id()), ..s.local_work_zone() }
}

/// Dhaka's zone (six hours east, no summer time), as Nextcloud's settings write it.
fn dhaka() -> WorkZone {
    WorkZone { name: Some("Asia/Dhaka".into()), ..WorkZone::default() }
}

/// Friday to 13:00 set here, the other days 08:00 to 17:00.
fn shorter_friday(s: &mut Session) {
    s.run("calendar.workHours", &json!({"eachDay": true})).unwrap();
    s.run("calendar.workHours", &json!({"day": 4, "end": "13:00"})).unwrap();
}

/// Read with its calendar, as a mailbox is; but a server that has none is given nothing till the
/// work time is set here: then Quatrelle's, in this computer's zone by its IANA name.
#[test]
fn a_caldav_server_with_none_gets_nothing_until_set_here() {
    let (mut s, id) = caldav("caldav-work-none");
    assert_eq!(work_jobs(&mut s), [(id.clone(), None, None)], "read with its calendar");
    said(&mut s, &id, None);
    assert_eq!(work_jobs(&mut s), [], "the work time at first isn't given");
    s.run("calendar.workHours", &json!({"start": "09:00"})).unwrap();
    assert_eq!(work_jobs(&mut s), [(id.clone(), None, None)], "read at once");
    said(&mut s, &id, None);
    let set = week(&[(MONDAY_TO_FRIDAY, 9, 17)], here(&s));
    assert_eq!(set.zone.name.as_deref(), Some(s.clock.local_zone().id().as_str()));
    assert_eq!(work_jobs(&mut s), [(id.clone(), Some(set), None)]);
    done(s);
}

/// A week a calendar server keeps with a shorter Thursday (as Nextcloud's settings set it) is
/// taken as it is, each day its own hours, moved into this computer's zone; the same again is
/// agreed; one set of hours for every day there is taken as that.
#[test]
fn a_caldav_week_is_taken_with_each_days_own_hours() {
    let (mut s, id) = caldav("caldav-work-taken");
    work_jobs(&mut s);
    let theirs = week(&[(0b000_0111, 9, 17), (0b000_1000, 10, 14)], dhaka());
    said(&mut s, &id, Some(theirs.clone()));
    assert!(s.hours_each_day(), "the days have their own");
    assert_eq!(s.work_time().days, 0b000_1111, "Friday not worked there");
    assert_eq!([s.day_hours(0), s.day_hours(2), s.day_hours(3)], [(3 * 60, 11 * 60), (3 * 60, 11 * 60), (4 * 60, 8 * 60)]);
    assert_eq!(work_jobs(&mut s), [], "nothing written");
    assert!(!s.prefs.calendar_look.work_set, "taken, not set here");
    said(&mut s, &id, Some(theirs));
    assert_eq!((work_jobs(&mut s), told(&s, FROM_SERVER)), (vec![], 1), "the same again: agreed");
    said(&mut s, &id, Some(week(&[(MONDAY_TO_FRIDAY, 9, 17)], dhaka())));
    assert!(!s.hours_each_day());
    assert_eq!(s.work_time(), WorkPeriod { days: MONDAY_TO_FRIDAY, start: 3 * 60, end: 11 * 60 });
    done(s);
}

/// Days with hours of their own are given to a calendar server as they are (a period for each
/// set of hours), not the earliest start to the latest end; agreed once written, and a change
/// made here is written in the server's zone over what was read.
#[test]
fn each_days_hours_are_written_as_work_periods() {
    let (mut s, id) = caldav("caldav-work-each-day");
    work_jobs(&mut s);
    shorter_friday(&mut s);
    work_jobs(&mut s);
    said(&mut s, &id, None);
    let mine = week(&[(0b000_1111, 8, 17), (0b001_0000, 8, 13)], here(&s));
    assert_eq!(work_jobs(&mut s), [(id.clone(), Some(mine.clone()), None)], "a period for each set of hours");
    answer(&mut s, &id, Some(mine.clone()), true);
    said(&mut s, &id, Some(mine.clone()));
    assert_eq!(work_jobs(&mut s), [], "agreed");
    assert!(s.prefs.calendar_look.mailbox_work.get(&id).is_some_and(|a| a.each_day == mine.periods), "agreed day by day");
    // Kept in Dhaka's zone there (08:00 here is 14:00 there): written in it.
    let theirs = week(&[(0b000_1111, 14, 23), (0b001_0000, 14, 19)], dhaka());
    s.run("calendar.workHours", &json!({"day": 4, "end": "12:00"})).unwrap();
    work_jobs(&mut s);
    said(&mut s, &id, Some(theirs.clone()));
    assert_eq!(work_jobs(&mut s), [(id.clone(), Some(week(&[(0b000_1111, 14, 23), (0b001_0000, 14, 18)], dhaka())), Some(theirs))]);
    done(s);
}

/// A day's hours changed within the others' leave the earliest start and the latest end as they
/// were: the calendar server is read at once, to be given them; a mailbox, which keeps only those,
/// is left as it was.
#[test]
fn a_day_changed_within_the_others_reads_the_server_at_once() {
    let (mut s, ex) = exchange("caldav-work-day-within");
    let id = calendars(&mut s, "ann@studio.example");
    s.run("calendar.workHours", &json!({"eachDay": true})).unwrap();
    work_jobs(&mut s);
    s.run("calendar.workHours", &json!({"day": 3, "end": "16:00"})).unwrap();
    assert_eq!(work_jobs(&mut s), [(id.clone(), None, None)], "the calendar server only");
    // One past the others' (Thursday to 18:00): both.
    s.run("calendar.workHours", &json!({"day": 3, "end": "18:00"})).unwrap();
    let mut asked: Vec<String> = work_jobs(&mut s).into_iter().map(|j| j.0).collect();
    asked.sort();
    let mut both = vec![ex, id];
    both.sort();
    assert_eq!(asked, both);
    done(s);
}

/// Hours taken from a mailbox (one set for all its days) while the days here have their own keep
/// them within its hours: the earliest start and the latest end move to the mailbox's, the rest
/// stay where they fit, so a calendar server is still given each day's. A day left outside gets
/// the mailbox's; hours that end before they start are taken without a crash.
#[test]
fn hours_taken_from_a_mailbox_keep_the_days_own_hours_within_them() {
    let (mut s, ex) = exchange("caldav-work-taken-within");
    let id = calendars(&mut s, "ann@studio.example");
    shorter_friday(&mut s);
    work_jobs(&mut s);
    let ours = week(&[(0b000_1111, 8, 17), (0b001_0000, 8, 13)], here(&s));
    asked(&mut s, &ex);
    answer(&mut s, &ex, Some(mailbox(MONDAY_TO_FRIDAY, 8 * 60, 17 * 60, 0)), true);
    asked(&mut s, &id);
    answer(&mut s, &id, Some(ours.clone()), true);
    // Changed in Outlook to 07:00 to 16:00.
    said(&mut s, &ex, Some(mailbox(MONDAY_TO_FRIDAY, 7 * 60, 16 * 60, 0)));
    assert_eq!(s.work_periods(), week(&[(0b000_1111, 7, 16), (0b001_0000, 7, 13)], here(&s)).periods);
    assert_eq!((told(&s, TAKEN), work_jobs(&mut s)), (1, vec![]), "taken from one mailbox: given to no other");
    said(&mut s, &id, Some(ours.clone()));
    assert_eq!(work_jobs(&mut s), [], "the calendar server as agreed");
    // Changed here, Friday to 12:00: the calendar server is given each day's.
    s.run("calendar.workHours", &json!({"day": 4, "end": "12:00"})).unwrap();
    work_jobs(&mut s);
    said(&mut s, &id, Some(ours.clone()));
    assert_eq!(work_jobs(&mut s), [(id.clone(), Some(week(&[(0b000_1111, 7, 16), (0b001_0000, 7, 12)], here(&s))), Some(ours))]);
    // A span that leaves a day's hours out of it gives that day the span.
    said(&mut s, &ex, Some(mailbox(MONDAY_TO_FRIDAY, 7 * 60, 16 * 60, 0)));
    said(&mut s, &ex, Some(mailbox(MONDAY_TO_FRIDAY, 13 * 60, 18 * 60, 0)));
    assert_eq!([s.day_hours(0), s.day_hours(4)], [(13 * 60, 18 * 60), (13 * 60, 18 * 60)]);
    // Hours that end before they start (a server's own): taken as they are, no crash.
    said(&mut s, &ex, Some(mailbox(MONDAY_TO_FRIDAY, 17 * 60, 8 * 60, 0)));
    assert_eq!(s.work_time().days, MONDAY_TO_FRIDAY);
    done(s);
}

/// An agreement saved before days had their own hours (no `eachDay`) reads as the one set of
/// hours it held: a mailbox changed in Outlook since is taken, not written over; one saved now
/// keeps them, and reads back the same.
#[test]
fn an_old_agreement_reads_as_the_one_set_it_held() {
    let (mut s, id) = exchange("caldav-work-old-agreement");
    shorter_friday(&mut s);
    work_jobs(&mut s);
    let theirs = mailbox(MONDAY_TO_FRIDAY, 8 * 60, 17 * 60, 0);
    let old = json!({"local": {"days": 31, "start": 480, "end": 1020}, "mailbox": theirs});
    let agreed: AgreedWork = serde_json::from_value(old).unwrap();
    assert!(agreed.each_day.is_empty());
    s.prefs.calendar_look.mailbox_work.insert(id.clone(), agreed);
    said(&mut s, &id, Some(mailbox(MONDAY_TO_FRIDAY, 7 * 60, 16 * 60, 0)));
    assert_eq!((work_jobs(&mut s), told(&s, TAKEN)), (vec![], 1), "changed in Outlook alone: taken");
    let saved = s.prefs.calendar_look.mailbox_work.get(&id).cloned().unwrap();
    assert_eq!(saved.each_day, [s.work_summary()], "as the mailbox keeps it");
    let text = serde_json::to_value(&saved).unwrap();
    assert!(text.get("eachDay").is_some(), "{text}");
    assert_eq!(serde_json::from_value::<AgreedWork>(text).unwrap(), saved);
    done(s);
}

/// What's taken from one server is agreed with the others as each keeps it: a mailbox, the
/// earliest start to the latest end; a calendar server, each day's.
#[test]
fn a_take_from_one_server_updates_the_others_in_their_own_form() {
    let (mut s, ex) = exchange("caldav-work-take-others");
    let id = calendars(&mut s, "ann@studio.example");
    shorter_friday(&mut s);
    work_jobs(&mut s);
    let ours = week(&[(0b000_1111, 8, 17), (0b001_0000, 8, 13)], here(&s));
    asked(&mut s, &ex);
    answer(&mut s, &ex, Some(mailbox(MONDAY_TO_FRIDAY, 8 * 60, 17 * 60, 0)), true);
    asked(&mut s, &id);
    answer(&mut s, &id, Some(ours), true);
    // Changed on the calendar server alone: Thursday to 15:00, Friday to 18:00.
    let changed = week(&[(0b000_0111, 8, 17), (0b000_1000, 8, 15), (0b001_0000, 8, 18)], here(&s));
    said(&mut s, &id, Some(changed));
    assert_eq!((s.day_hours(3), s.day_hours(4), told(&s, FROM_SERVER)), ((8 * 60, 15 * 60), (8 * 60, 18 * 60), 1));
    let mailbox_side = s.prefs.calendar_look.mailbox_work.get(&ex).cloned().unwrap();
    assert_eq!((mailbox_side.local, mailbox_side.each_day), (s.work_summary(), vec![s.work_summary()]), "the mailbox's: one set");
    let server_side = s.prefs.calendar_look.mailbox_work.get(&id).cloned().unwrap();
    assert_eq!(server_side.each_day, s.work_periods(), "the calendar server's: each day's");
    assert_eq!(work_jobs(&mut s), [], "taken from one: given to no other");
    done(s);
}

/// A calendar server's work time read on 31 December and again on 1 January is the same, though
/// its zone's changes of clocks are worked out for each year (Mexico City's summer time ended with
/// 2022): not taken again.
#[test]
fn a_caldav_week_read_across_new_year_is_not_taken_again() {
    let (mut s, id) = caldav("caldav-work-new-year");
    assert_eq!(work_jobs(&mut s), [(id.clone(), None, None)], "read with its calendar");
    let text = "BEGIN:VCALENDAR\r\nBEGIN:VAVAILABILITY\r\nBEGIN:AVAILABLE\r\nDTSTART;TZID=America/Mexico_City:20240101T090000\r\n\
DTEND;TZID=America/Mexico_City:20240101T170000\r\nRRULE:FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR\r\nEND:AVAILABLE\r\nEND:VAVAILABILITY\r\nEND:VCALENDAR\r\n";
    // 31 December 2022 and 1 January 2023, at noon UTC.
    let read = |t: i64| quatrelle_model::ical::read_availability(text, t).unwrap().unwrap();
    let (december, january) = (read(1_672_488_000), read(1_672_574_400));
    assert_ne!(december.zone, january.zone, "each year's clocks");
    // Agreed in December, each as it was though they differ (09:00 to 17:00 in Mexico City;
    // 08:00 to 17:00 here, at UTC).
    let agreed = AgreedWork { local: s.work_summary(), each_day: s.work_periods(), zone: None, mailbox: december };
    s.prefs.calendar_look.mailbox_work.insert(id.clone(), agreed);
    s.clock.now = 1_672_574_400;
    said(&mut s, &id, Some(january));
    assert_eq!((s.work_time().start, s.work_time().end), (8 * 60, 17 * 60), "not taken");
    assert_eq!((told(&s, FROM_SERVER), work_jobs(&mut s)), (0, vec![]));
    done(s);
}

/// Taking a calendar server's work time says where it came from; a mailbox's still says its own.
#[test]
fn taking_says_from_your_calendar_server() {
    let (mut s, ex) = exchange("caldav-work-said");
    let id = calendars(&mut s, "ann@studio.example");
    let theirs = week(&[(MONDAY_TO_FRIDAY, 9, 18)], here(&s));
    said(&mut s, &id, Some(theirs));
    assert_eq!((told(&s, FROM_SERVER), told(&s, TAKEN)), (1, 0));
    // The mailbox, met second, keeps its own; then changed in Outlook: taken.
    said(&mut s, &ex, Some(mailbox(MONDAY_TO_FRIDAY, 8 * 60, 17 * 60, 0)));
    said(&mut s, &ex, Some(mailbox(MONDAY_TO_FRIDAY, 7 * 60, 16 * 60, 0)));
    assert_eq!((told(&s, FROM_SERVER), told(&s, TAKEN)), (1, 1));
    done(s);
}
