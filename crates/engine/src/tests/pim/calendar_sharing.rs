// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a calendar sent by mail (a calendar file on a new message, nothing sent, no
//! guest's address in it), copied into another of the user's calendars (without guests, nobody
//! told), and the calendars shown saved as a new group on Exchange; a folder's permissions
//! ([`permissions`]).

use quatrelle_model::pim::{CalendarInfo, DavSync, LOCAL, shared_calendar_id};

use super::*;

mod by_person;
mod dav_care;
pub(in crate::tests) mod delegates;
mod others;
mod permissions;

fn ymd(day: i64) -> String {
    let (y, m, d) = quatrelle_model::dates::civil_from_days(day);
    format!("{y:04}-{m:02}-{d:02}")
}

/// The calendar file attached to the message being written.
fn attached(s: &Session) -> (String, String, String) {
    let c = s.compose.as_ref().expect("a message is being written");
    assert_eq!(c.attachments.len(), 1, "one file");
    let a = &c.attachments[0];
    (a.name.clone(), a.mime.clone(), String::from_utf8(a.data.clone()).unwrap())
}

/// The calendar on this computer, two weeks either side of today, goes in a calendar file on a
/// new message: the appointments and the series, not the private lunch unless asked for, and no
/// guest's or organizer's address. Nothing is sent.
#[test]
fn a_calendar_goes_by_mail_in_a_file_without_guests() {
    let mut s = sample_session("calendar-mail");
    let today = quatrelle_model::dates::today(&s.clock);
    let around =
        json!({"account": "sample", "calendar": LOCAL, "from": ymd(today - 14), "to": ymd(today + 14), "subject": "My week\r\nBcc: x@y.example"});
    let r = s.run("calendar.sendByMail", &around).unwrap();
    let (name, mime, text) = attached(&s);
    assert_eq!((name.as_str(), mime.as_str()), ("Calendar.ics", "text/calendar"));
    for there in ["Team stand-up", "RRULE:FREQ=WEEKLY", "Storyboard review", "Sound mix playback", "Poster to the print shop", "Winter group show"] {
        assert!(text.contains(there), "{there} is in the file");
    }
    assert!(!text.contains("Lunch with Jun"), "a private one stays out unless asked for");
    assert!(!text.contains("Revised frames"), "the notes stay out unless asked for");
    for gone in ["ATTENDEE", "ORGANIZER", "zoe@studio.example", "ana@soundlab.example", "X-QUATRELLE"] {
        assert!(!text.contains(gone), "{gone} isn't in the file");
    }
    assert_eq!(r["events"], 5);
    let parsed = quatrelle_model::ical::parse(&text, 0);
    assert_eq!(parsed.events.len(), 5, "it reads back");
    let c = s.compose.as_ref().unwrap();
    assert_eq!(c.subject, "My week Bcc: x@y.example", "the subject on one line");
    assert!(c.to.is_empty() && !c.sending, "left to address and send");
    assert_eq!(s.module, crate::Module::Mail, "the sample writes messages in a window of their own: the module shown stays");
    // A meeting whose place is the link to join it: the link stays out with the notes (anyone
    // with it can join); the rest of a place stays.
    let day = format!("{}T15:00", ymd(today + 1));
    let link = "https://studio.webex.com/meet/zoe.lab";
    s.run("event.create", &json!({"summary": "Lab call", "start": day, "location": link})).unwrap();
    let day = format!("{}T17:00", ymd(today + 1));
    s.run("event.create", &json!({"summary": "Mix review", "start": day, "location": "Suite B https://meet.example/mix-42"})).unwrap();
    s.run("calendar.sendByMail", &around).unwrap();
    let (_, _, text) = attached(&s);
    assert!(text.contains("Lab call") && text.contains("Mix review"), "{text}");
    assert!(!text.contains("webex.com") && !text.contains("meet.example"), "no link to join: {text}");
    assert!(text.contains("LOCATION:Suite B"), "the rest of the place: {text}");
    // A private series whose one occurrence changed lost the mark: the occurrence stays out too.
    let series = quatrelle_model::ical::CalEvent {
        uid: "series-1".into(),
        summary: "Therapy".into(),
        start: s.clock.utc((today + 2) * 86_400 + 9 * 3_600),
        end: s.clock.utc((today + 2) * 86_400 + 10 * 3_600),
        rrule: Some("FREQ=WEEKLY".into()),
        private: true,
        ..Default::default()
    };
    let moved = quatrelle_model::ical::CalEvent {
        recurrence_id: Some(series.start),
        summary: "Therapy, moved".into(),
        start: series.start + 3_600,
        end: series.end + 3_600,
        rrule: None,
        private: false,
        ..series.clone()
    };
    for event in [series, moved] {
        s.pim_mut("sample").events.push(quatrelle_model::pim::StoredEvent { calendar: LOCAL.into(), event, ..Default::default() });
    }
    s.run("calendar.sendByMail", &around).unwrap();
    assert!(!attached(&s).2.contains("Therapy"), "a private series goes whole or not at all");
    // The notes too, when asked for.
    let weeks = json!({"account": "sample", "calendar": LOCAL, "from": ymd(today - 14), "to": ymd(today + 14), "notes": true});
    s.run("calendar.sendByMail", &weeks).unwrap();
    assert!(attached(&s).2.contains("Revised frames"), "the notes, asked for");
    assert!(attached(&s).2.contains(link), "and the links");
    // Private ones too, when asked for; the subject the calendar's name when none is given.
    s.run("calendar.sendByMail", &json!({"account": "sample", "calendar": LOCAL, "from": ymd(today), "to": ymd(today), "private": true})).unwrap();
    let (_, _, text) = attached(&s);
    assert!(text.contains("Lunch with Jun"));
    assert_eq!(s.compose.as_ref().unwrap().subject, "Calendar");
    // The Studio calendar: named after it.
    s.run("calendar.sendByMail", &json!({"account": "sample", "calendar": crate::sample::STUDIO_CALENDAR, "from": ymd(today), "to": ymd(today + 1)}))
        .unwrap();
    assert_eq!(attached(&s).0, "Studio.ics");
    // A name with slashes isn't a path: they stay, as `_` (issue #468).
    for c in s.pim_mut("sample").calendars.iter_mut().filter(|c| c.id == crate::sample::STUDIO_CALENDAR) {
        c.name = "Studio 2026/27".into();
    }
    s.run("calendar.sendByMail", &json!({"account": "sample", "calendar": crate::sample::STUDIO_CALENDAR, "from": ymd(today), "to": ymd(today + 1)}))
        .unwrap();
    assert_eq!(attached(&s).0, "Studio 2026_27.ics");
    done(s);
}

/// What can't be sent opens no message: days with no appointment, days the wrong way round or
/// too many, a calendar that isn't there or is someone else's, dates that aren't.
#[test]
fn a_calendar_that_cant_go_opens_no_message() {
    let mut s = sample_session("calendar-mail-refused");
    let today = quatrelle_model::dates::today(&s.clock);
    // A Sunday far ahead: no stand-up (Monday, Wednesday and Friday), nothing else.
    let sunday = today + 400 + (6 - (today + 400 + 3).rem_euclid(7)).rem_euclid(7);
    let base = |from: Value, to: Value| json!({"account": "sample", "calendar": LOCAL, "from": from, "to": to});
    for bad in [
        base(json!(ymd(sunday)), json!(ymd(sunday))),
        base(json!(ymd(today + 2)), json!(ymd(today))),
        base(json!(ymd(today)), json!(ymd(today + crate::CALENDAR_MAIL_DAYS))),
        base(json!("someday"), json!(ymd(today))),
        base(json!(5), json!(ymd(today))),
        json!({"account": "sample", "calendar": "nowhere"}),
        json!({"account": "sample", "calendar": shared_calendar_id("zoe@studio.example"), "from": ymd(today), "to": ymd(today)}),
        json!({"account": "nobody", "calendar": LOCAL}),
        json!({"calendar": LOCAL}),
    ] {
        assert!(s.run("calendar.sendByMail", &bad).is_err(), "{bad}");
        assert!(s.compose.is_none(), "{bad}: no message");
    }
    // Days of their own, as the calendar shows them when none are given.
    s.run("calendar.view", &json!({"mode": "week", "date": "today"})).unwrap();
    s.run("calendar.sendByMail", &json!({"account": "sample", "calendar": LOCAL})).unwrap();
    assert!(attached(&s).2.contains("Storyboard review"));
    done(s);
}

/// Zoe's calendar (someone else's) copied into the Studio calendar: each appointment a new one of
/// the user's, with a new name; the calendar on this computer (a meeting with guests, one Ana
/// organizes, a series) copied too: no guest, no organizer, the rule kept. Never into someone
/// else's calendar, nor into itself.
#[test]
fn a_calendar_is_copied_into_one_of_the_users_own_without_its_guests() {
    let mut s = sample_session("calendar-copy");
    let zoe = shared_calendar_id("zoe@studio.example");
    let studio = crate::sample::STUDIO_CALENDAR;
    let copy = |s: &mut Session, from: &str, to: &str| {
        s.run("calendar.copy", &json!({"account": "sample", "calendar": from, "toAccount": "sample", "toCalendar": to}))
    };
    assert!(copy(&mut s, LOCAL, &zoe).is_err(), "not into a colleague's calendar");
    assert!(copy(&mut s, studio, studio).is_err(), "not into itself");
    assert_eq!(s.calendar_copy(("sample", studio), ("sample", studio)), Err(crate::CopyRefusal::Same));
    assert_eq!(s.calendar_copy(("sample", LOCAL), ("sample", &zoe)), Err(crate::CopyRefusal::Target));
    assert_eq!(s.calendar_copy(("sample", &zoe), ("sample", studio)), Ok(2));
    let in_studio = |s: &Session| s.pim["sample"].events.iter().filter(|e| e.calendar == studio).count();
    let before = in_studio(&s);
    let r = copy(&mut s, &zoe, studio).unwrap();
    assert_eq!((r["copied"].clone(), r["leftOut"].clone()), (json!(2), json!(0)));
    assert_eq!(in_studio(&s), before + 2);
    let copies: Vec<&quatrelle_model::pim::StoredEvent> =
        s.pim["sample"].events.iter().filter(|e| e.calendar == studio && e.event.summary == "Casting session").collect();
    assert_eq!(copies.len(), 1);
    assert!(!copies[0].event.uid.contains("zoe-casting"), "a new name: {}", copies[0].event.uid);
    assert!(copies[0].dirty, "sent to the calendar's server");
    assert_eq!(s.pim["sample"].events.iter().filter(|e| e.calendar == zoe).count(), 2, "Zoe's own stay as they were");
    // The calendar on this computer: the meetings without their guests, the series with its rule.
    let r = copy(&mut s, LOCAL, studio).unwrap();
    assert_eq!(r["copied"], 6);
    let copied = |summary: &str| s.pim["sample"].events.iter().find(|e| e.calendar == studio && e.event.summary == summary).cloned().unwrap();
    let review = copied("Storyboard review");
    assert!(review.event.attendees.is_empty() && review.event.organizer.is_none(), "nobody is invited or told");
    let mix = copied("Sound mix playback");
    assert!(mix.event.organizer.is_none() && mix.event.my_answer.is_empty(), "Ana's meeting becomes the user's appointment");
    assert!(copied("Team stand-up").event.rrule.is_some(), "the series keeps its rule");
    assert!(copied("Lunch with Jun").event.private, "a private one stays private");
    let jobs = s.take_jobs();
    assert!(!jobs.iter().any(|j| matches!(j, Job::Send { .. })), "nothing sent: {jobs:?}");
    // A calendar with nothing in it, a calendar that isn't there, an account that isn't.
    s.pim_mut("sample").calendars.push(CalendarInfo { id: "empty".into(), name: "Empty".into(), ..Default::default() });
    assert_eq!(s.calendar_copy(("sample", "empty"), ("sample", studio)), Err(crate::CopyRefusal::Empty));
    for bad in [
        ("sample", "empty", "sample", studio),
        ("sample", "nowhere", "sample", studio),
        ("sample", LOCAL, "nobody", studio),
        ("sample", LOCAL, "sample", "nowhere"),
    ] {
        assert!(s.run("calendar.copy", &json!({"account": bad.0, "calendar": bad.1, "toAccount": bad.2, "toCalendar": bad.3})).is_err(), "{bad:?}");
    }
    done(s);
}

/// The calendars shown of an Exchange account saved as a new group: the group made, each shown
/// moved into it (on the server through the journal), not the main one; refused, with nothing
/// made, where nothing can go or the server doesn't move calendars between groups.
#[test]
fn the_calendars_shown_are_saved_as_a_group() {
    let mut s = Session::open(Some(temp("ews-save-group")), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s
        .run("account.add", &json!({"email": "zoe@contoso.example", "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    let sync = DavSync {
        calendars: Some(vec![
            CalendarInfo { id: "FOLDER1".into(), name: "Calendar".into(), main: true, ..Default::default() },
            CalendarInfo { id: "FOLDER2".into(), name: "Meetings".into(), ..Default::default() },
            CalendarInfo { id: "FOLDER3".into(), name: "Holidays".into(), group: "Équipe".into(), ..Default::default() },
            CalendarInfo { id: "FOLDER4".into(), name: "Hidden".into(), ..Default::default() },
        ]),
        calendar_groups: Some(vec!["Équipe".into()]),
        my_calendar_group: Some("Mes calendriers".into()),
        checked: NOW,
        ..Default::default()
    };
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(sync) });
    s.run("calendar.show", &json!({"account": id, "calendar": "FOLDER4", "shown": false})).unwrap();
    s.run("calendar.show", &json!({"account": id, "calendar": "FOLDER3", "shown": true})).unwrap();
    let going: Vec<String> = s.calendars_for_new_group(&id).iter().map(|c| c.id.clone()).collect();
    assert_eq!(going, ["FOLDER2", "FOLDER3"], "the shown ones but the main one");
    s.take_jobs();
    let r = s.run("calendar.group.save", &json!({"account": id, "name": "Projet Lune"})).unwrap();
    assert_eq!(r["moved"], json!(["FOLDER2", "FOLDER3"]));
    let p = &s.pim[&id];
    assert!(p.calendar_groups.iter().any(|g| g == "Projet Lune"));
    for c in ["FOLDER2", "FOLDER3"] {
        assert_eq!(p.calendars.iter().find(|x| x.id == c).unwrap().group, "Projet Lune", "{c}");
    }
    assert_eq!(p.calendars.iter().find(|x| x.id == "FOLDER4").unwrap().group, "", "one hidden stays where it was");
    let jobs = s.take_jobs();
    let made = jobs.iter().position(|j| matches!(j, Job::Apply { op: Op::CreateCalendarGroup { name }, .. } if name == "Projet Lune"));
    let moved = jobs.iter().position(|j| matches!(j, Job::Apply { op: Op::MoveCalendarToGroup { group, .. }, .. } if group == "Projet Lune"));
    assert!(made.is_some() && moved.is_some() && made < moved, "made, then moved into: {jobs:?}");
    // Its name taken already, none to move, an account that isn't Exchange's: nothing made.
    assert!(s.run("calendar.group.save", &json!({"account": id, "name": "Projet Lune"})).is_err());
    for c in ["FOLDER2", "FOLDER3"] {
        s.run("calendar.show", &json!({"account": id, "calendar": c, "shown": false})).unwrap();
    }
    let groups = s.pim[&id].calendar_groups.len();
    assert!(s.run("calendar.group.save", &json!({"account": id, "name": "Vide"})).is_err(), "nothing shown to go");
    assert_eq!(s.pim[&id].calendar_groups.len(), groups, "no group made");
    done(s);
    let mut local = sample_session("save-group-local");
    assert!(local.run("calendar.group.save", &json!({"account": "sample", "name": "Studio two"})).is_err(), "the sample keeps no groups on a server");
    done(local);
}

/// Someone else's calendar opened by their address goes into a server's group, as Outlook adds
/// one from the address book: the move goes to the server (which writes the group's shortcut to
/// it), and Save as New Calendar Group takes it too.
#[test]
fn a_calendar_opened_by_address_goes_into_a_group() {
    let mut s = Session::open(Some(temp("ews-opened-group")), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s
        .run("account.add", &json!({"email": "zoe@contoso.example", "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    s.run("calendar.openShared", &json!({"account": id, "email": "ana@contoso.example"})).unwrap();
    let ana = shared_calendar_id("ana@contoso.example");
    let sync = DavSync {
        calendars: Some(vec![
            CalendarInfo { id: "FOLDER1".into(), name: "Calendar".into(), main: true, ..Default::default() },
            CalendarInfo { id: ana.clone(), name: "ana@contoso.example".into(), ..Default::default() },
        ]),
        calendar_groups: Some(vec!["Équipe".into()]),
        my_calendar_group: Some("Mes calendriers".into()),
        checked: NOW,
        ..Default::default()
    };
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(sync) });
    s.take_jobs();
    s.run("calendar.moveTo", &json!({"account": id, "calendar": ana, "group": "Équipe"})).unwrap();
    assert_eq!(s.pim[&id].calendars.iter().find(|c| c.id == ana).map(|c| c.group.as_str()), Some("Équipe"));
    let jobs = s.take_jobs();
    assert!(
        jobs.iter()
            .any(|j| matches!(j, Job::Apply { op: Op::MoveCalendarToGroup { calendar, group, .. }, .. } if *calendar == ana && group == "Équipe")),
        "{jobs:?}"
    );
    let going: Vec<String> = s.calendars_for_new_group(&id).iter().map(|c| c.id.clone()).collect();
    assert!(going.contains(&ana), "{going:?}");
    done(s);
}
