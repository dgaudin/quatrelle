// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The mailbox's own work time through a worker on the fake EWS server: read, made, changed in
//! place, made again in another zone; never written over a change made in Outlook meanwhile; a
//! server that won't keep it (grommunio) said as it is, and an account offline as not reached.
//! And on the fake Graph server (Microsoft 365): read, written in the mailbox's zone as it gave
//! it or in another (by its name, or as the user's own), a day's end at midnight as its last
//! second, never over a change made meanwhile.

use quatrelle_model::pim::work_hours::{WORK_TIME_UNREACHED, WorkHours, WorkPeriod, WorkZone};

use super::*;
use crate::fakes::fake_ews::{self, DOMAIN, Data, PASSWORD, USER};
use crate::fakes::fake_graph;
use crate::work_time::{from_xml, new_xml};

const MONDAY_TO_FRIDAY: u8 = 0b001_1111;

/// The mailbox's work time an hour east of UTC, its hours from `start` to `end`.
fn hours(start: u16, end: u16) -> WorkHours {
    WorkHours { periods: vec![WorkPeriod { days: MONDAY_TO_FRIDAY, start, end }], zone: WorkZone { bias: -60, ..WorkZone::default() } }
}

/// A worker on the fake server, connected, and the pool its events go to.
fn worker(server: &fake_ews::Server, name: &str) -> (Worker, Pool) {
    let store = crate::fake::store(name);
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let acc = AccountConfig {
        id: "a1".into(),
        email: "riley@contoso.example".into(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(server.url.clone()),
        ..Default::default()
    };
    let mut w = Worker::new(acc, Auth::shared(PASSWORD.to_string().into()), store, pool.sink.clone(), SyncOptions::default());
    w.connect().unwrap();
    (w, pool)
}

/// The work time asked for (`request`), written with `set` over `seen`: what came back.
fn ask(w: &mut Worker, pool: &Pool, request: u64, set: Option<WorkHours>, seen: Option<WorkHours>) -> (Option<WorkHours>, Option<String>, bool) {
    w.handle(Job::WorkTime { account: "a1".into(), request, set, seen });
    loop {
        match pool.wait(Duration::from_secs(10)) {
            Some(Event::WorkTime { account, request: r, work, error, written }) => {
                assert_eq!((account.as_str(), r), ("a1", request));
                return (work, error, written);
            }
            Some(_) => {}
            None => panic!("no answer"),
        }
    }
}

/// The operations the fake was asked for, named.
fn asked_for(server: &fake_ews::Server, op: &str) -> usize {
    server.data.lock().unwrap().calls.iter().filter(|c| *c == op).count()
}

#[test]
fn an_ews_mailbox_work_time_is_read_and_written() {
    let server = fake_ews::serve(Data::default());
    let (mut w, pool) = worker(&server, "work-time-ews");
    // None set in Outlook: none, and nothing written by a read.
    assert_eq!(ask(&mut w, &pool, 1, None, None), (None, None, false));
    // Made: Quatrelle's in the zone given.
    let ours = hours(9 * 60, 17 * 60);
    assert_eq!(ask(&mut w, &pool, 2, Some(ours.clone()), None), (Some(ours.clone()), None, true));
    assert_eq!(asked_for(&server, "CreateUserConfiguration"), 1);
    assert_eq!(server.data.lock().unwrap().work_time.own().and_then(from_xml), Some(ours.clone()));
    // Changed in Outlook, what it doesn't understand with it: read as it is.
    let outlook =
        new_xml(WorkPeriod { days: MONDAY_TO_FRIDAY, start: 8 * 60, end: 16 * 60 }, &ours.zone).replace("</TimeZone>", "<Extra>x</Extra></TimeZone>");
    server.data.lock().unwrap().work_time.set_own(&outlook);
    let theirs = hours(8 * 60, 16 * 60);
    assert_eq!(ask(&mut w, &pool, 3, None, None), (Some(theirs.clone()), None, false));
    // Written over what was seen: changed in place, the rest of the document kept.
    let later = hours(10 * 60, 24 * 60);
    assert_eq!(ask(&mut w, &pool, 4, Some(later.clone()), Some(theirs)), (Some(later), None, true));
    assert_eq!(asked_for(&server, "UpdateUserConfiguration"), 1);
    let kept = server.data.lock().unwrap().work_time.own().map(str::to_string).unwrap_or_default();
    assert!(kept.contains("<Extra>x</Extra>") && kept.contains("<End>23:59:59</End>"), "{kept}");
}

#[test]
fn a_write_over_a_changed_work_time_writes_nothing() {
    let server = fake_ews::serve(Data::default());
    let (mut w, pool) = worker(&server, "work-time-changed");
    let seen = hours(8 * 60, 16 * 60);
    server.data.lock().unwrap().work_time.set_own(&new_xml(seen.periods[0], &seen.zone));
    // Changed in Outlook after it was seen, before the write: the mailbox's comes back.
    let meanwhile = hours(7 * 60, 15 * 60);
    server.data.lock().unwrap().work_time.set_own(&new_xml(meanwhile.periods[0], &meanwhile.zone));
    assert_eq!(ask(&mut w, &pool, 1, Some(hours(9 * 60, 17 * 60)), Some(seen)), (Some(meanwhile.clone()), None, false));
    assert_eq!(asked_for(&server, "UpdateUserConfiguration") + asked_for(&server, "CreateUserConfiguration"), 0);
    // Made in Outlook after none was seen: not made over it either.
    assert_eq!(ask(&mut w, &pool, 2, Some(hours(9 * 60, 17 * 60)), None), (Some(meanwhile.clone()), None, false));
    assert_eq!(asked_for(&server, "CreateUserConfiguration"), 0);
    // One that can't be read: said, never written over.
    server.data.lock().unwrap().work_time.set_own("<Root><WorkHoursVersion1><TimeSlot><Start>09:00");
    let (work, error, written) = ask(&mut w, &pool, 3, Some(hours(9 * 60, 17 * 60)), Some(meanwhile));
    assert_eq!((work, written), (None, false));
    assert!(error.as_deref().is_some_and(|e| e.contains("couldn't be read") && !e.starts_with(WORK_TIME_UNREACHED)), "{error:?}");
    assert_eq!(asked_for(&server, "UpdateUserConfiguration"), 0);
}

/// Hours written in another zone than the document's (the mailbox's hours would run past midnight
/// in it): the document's zone is written again in that one, not its hours changed in its own,
/// and it reads back as written, what it doesn't understand kept; in the same zone, it's changed
/// in place.
#[test]
fn the_document_is_made_again_in_another_zone() {
    let server = fake_ews::serve(Data::default());
    let (mut w, pool) = worker(&server, "work-time-another-zone");
    let paris = hours(8 * 60, 16 * 60);
    let outlook = new_xml(paris.periods[0], &paris.zone).replace("</TimeZone>", "<Extra>x</Extra></TimeZone>");
    server.data.lock().unwrap().work_time.set_own(&outlook);
    assert_eq!(ask(&mut w, &pool, 1, None, None), (Some(paris.clone()), None, false));
    let sydney = WorkZone::of_zone(&quatrelle_model::zone::Zone::named("Australia/Sydney").unwrap(), 2026);
    let ours = WorkHours { periods: vec![WorkPeriod { days: MONDAY_TO_FRIDAY, start: 9 * 60, end: 17 * 60 }], zone: sydney };
    assert_eq!(ask(&mut w, &pool, 2, Some(ours.clone()), Some(paris)), (Some(ours.clone()), None, true));
    assert_eq!((asked_for(&server, "UpdateUserConfiguration"), asked_for(&server, "CreateUserConfiguration")), (1, 0));
    let made = server.data.lock().unwrap().work_time.own().map(str::to_string).unwrap_or_default();
    assert!(
        made.contains("<Name>AUS Eastern Standard Time</Name>") && made.contains("<Bias>-600</Bias>") && made.contains("<Extra>x</Extra>"),
        "{made}"
    );
    // In the zone it's in now: changed in place.
    let later = WorkHours { periods: vec![WorkPeriod { days: MONDAY_TO_FRIDAY, start: 7 * 60, end: 15 * 60 }], ..ours.clone() };
    assert_eq!(ask(&mut w, &pool, 3, Some(later.clone()), Some(ours)), (Some(later), None, true));
    assert_eq!(asked_for(&server, "UpdateUserConfiguration"), 2);
}

/// Exchange failing for a while (a 500 with no SOAP answer, a proxy's page): not reached, tried
/// again with the next sync, never said to be a mailbox that keeps no work time.
#[test]
fn an_exchange_failing_for_a_while_is_not_reached() {
    let server = fake_ews::serve(Data::default());
    let (mut w, pool) = worker(&server, "work-time-ews-500");
    server.data.lock().unwrap().work_time.fails = Some(500);
    for (request, set) in [(1, None), (2, Some(hours(9 * 60, 17 * 60)))] {
        let (work, error, written) = ask(&mut w, &pool, request, set, None);
        assert_eq!((work, written), (None, false));
        assert!(error.as_deref().is_some_and(|e| e.starts_with(WORK_TIME_UNREACHED) && e.contains("HTTP 500")), "{error:?}");
    }
    server.data.lock().unwrap().work_time.fails = None;
    assert_eq!(ask(&mut w, &pool, 3, None, None), (None, None, false));
}

#[test]
fn grommunio_refusing_the_configuration_is_an_error_event() {
    let mut d = Data::default();
    d.grommunio = fake_ews::Grommunio::all();
    let server = fake_ews::serve(d);
    let (mut w, pool) = worker(&server, "work-time-grommunio");
    for (request, set) in [(1, None), (2, Some(hours(9 * 60, 17 * 60)))] {
        let (work, error, written) = ask(&mut w, &pool, request, set, None);
        assert_eq!((work, written), (None, false));
        // Its refusal as it is: not an account that wasn't reached.
        assert!(error.as_deref().is_some_and(|e| e.contains("Unknown request") && !e.starts_with(WORK_TIME_UNREACHED)), "{error:?}");
    }
    assert_eq!(asked_for(&server, "UpdateUserConfiguration") + asked_for(&server, "CreateUserConfiguration"), 0);
    assert!(server.data.lock().unwrap().work_time.own().is_none());
}

/// An account with no worker (offline): not reached, said as such.
#[test]
fn an_offline_account_is_not_reached() {
    let mut pool = Pool::new(crate::fake::store("work-time-offline"), Arc::new(MemoryCredentials::default()));
    pool.submit(Job::WorkTime { account: "a1".into(), request: 7, set: None, seen: None });
    let Some(Event::WorkTime { request: 7, work: None, error: Some(error), written: false, .. }) = pool.wait(Duration::from_secs(5)) else {
        panic!("no answer")
    };
    assert!(error.starts_with(WORK_TIME_UNREACHED), "{error}");
}

/// A worker on the fake Graph server (Microsoft 365), connected, and the pool its events go to.
fn graph_worker(server: &fake_graph::Server, name: &str) -> (Worker, Pool) {
    let store = crate::fake::store(name);
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let acc = AccountConfig { id: "a1".into(), email: "riley@contoso.example".into(), graph: Some(server.base.clone()), ..Default::default() };
    let mut w = Worker::new(acc, Auth::shared(fake_graph::TOKEN.to_string().into()), store, pool.sink.clone(), SyncOptions::default());
    w.connect().unwrap();
    (w, pool)
}

/// The fake Graph server, its mailbox's work time `working_hours` (Graph's first ones when null).
fn graph_server(working_hours: serde_json::Value) -> fake_graph::Server {
    let mut d = fake_graph::Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.working_hours = working_hours;
    fake_graph::serve(d)
}

/// The changes of the mailbox's settings the fake Graph server was sent.
fn graph_writes(server: &fake_graph::Server) -> usize {
    server.data.lock().unwrap().calls.iter().filter(|c| c.starts_with("PATCH /me/mailboxSettings")).count()
}

/// A Graph mailbox's work time, Monday to Friday from `start` to `end`, in UTC.
fn utc(start: u16, end: u16) -> WorkHours {
    WorkHours { periods: vec![WorkPeriod { days: MONDAY_TO_FRIDAY, start, end }], zone: WorkZone { name: Some("UTC".into()), ..WorkZone::default() } }
}

/// Graph refuses `24:00:00` (not an `Edm.TimeOfDay`): a day's end at midnight is written as its
/// last second, and read back as the day's end. Read, Graph always has one: nothing written by a
/// read.
#[test]
fn graph_refuses_24_00_so_midnight_is_written_as_its_last_second() {
    let server = graph_server(serde_json::Value::Null);
    let (mut w, pool) = graph_worker(&server, "work-time-graph-midnight");
    let first = utc(8 * 60, 17 * 60);
    assert_eq!(ask(&mut w, &pool, 1, None, None), (Some(first.clone()), None, false));
    assert_eq!(graph_writes(&server), 0, "nothing written by a read");
    let late = utc(10 * 60, 24 * 60);
    assert_eq!(ask(&mut w, &pool, 2, Some(late.clone()), Some(first)), (Some(late), None, true));
    assert_eq!(graph_writes(&server), 1);
    let kept = server.data.lock().unwrap().own_working_hours();
    assert_eq!((kept["startTime"].as_str(), kept["endTime"].as_str()), (Some("10:00:00.0000000"), Some("23:59:59.0000000")));
}

/// A write over a work time changed since it was seen (in Outlook on the web, meanwhile) writes
/// nothing: the mailbox's comes back, the newer. One that can't be read is said, never written
/// over.
#[test]
fn a_graph_write_over_a_changed_work_time_writes_nothing() {
    let server = graph_server(serde_json::Value::Null);
    let (mut w, pool) = graph_worker(&server, "work-time-graph-changed");
    let seen = utc(8 * 60, 17 * 60);
    let meanwhile = utc(7 * 60, 15 * 60);
    server.data.lock().unwrap().working_hours = serde_json::json!({
        "daysOfWeek": ["monday", "tuesday", "wednesday", "thursday", "friday"],
        "startTime": "07:00:00.0000000", "endTime": "15:00:00.0000000", "timeZone": {"name": "UTC"}
    });
    assert_eq!(ask(&mut w, &pool, 1, Some(utc(9 * 60, 17 * 60)), Some(seen)), (Some(meanwhile.clone()), None, false));
    assert_eq!(graph_writes(&server), 0);
    // One that can't be read (a zone not known here): said, never written over.
    server.data.lock().unwrap().working_hours["timeZone"] = serde_json::json!({"name": "Mars Standard Time"});
    let (work, error, written) = ask(&mut w, &pool, 2, Some(utc(9 * 60, 17 * 60)), Some(meanwhile));
    assert_eq!((work, written), (None, false));
    assert!(error.as_deref().is_some_and(|e| e.contains("couldn't be read") && !e.starts_with(WORK_TIME_UNREACHED)), "{error:?}");
    assert_eq!(graph_writes(&server), 0);
}

/// Graph's zone is written back as the mailbox gave it, what Quatrelle doesn't read in it kept.
#[test]
fn a_graph_zone_is_kept_as_the_mailbox_gave_it() {
    let zone = serde_json::json!({"@odata.type": "#microsoft.graph.timeZoneBase", "name": "Pacific Standard Time", "extra": [1, "kept"]});
    let server = graph_server(serde_json::json!({
        "daysOfWeek": ["monday", "tuesday", "wednesday", "thursday", "friday"],
        "startTime": "08:00:00.0000000", "endTime": "17:00:00.0000000", "timeZone": zone
    }));
    let (mut w, pool) = graph_worker(&server, "work-time-graph-zone");
    let (read, error, _) = ask(&mut w, &pool, 1, None, None);
    let read = read.unwrap_or_else(|| panic!("{error:?}"));
    assert_eq!(read.zone, WorkZone { name: Some("Pacific Standard Time".into()), ..WorkZone::default() });
    let set = WorkHours { periods: vec![WorkPeriod { days: 0b011_1100, start: 9 * 60 + 15, end: 16 * 60 }], zone: read.zone.clone() };
    assert_eq!(ask(&mut w, &pool, 2, Some(set.clone()), Some(read)), (Some(set), None, true));
    let kept = server.data.lock().unwrap().own_working_hours();
    assert_eq!(kept["timeZone"], zone);
    assert_eq!(kept["daysOfWeek"], serde_json::json!(["wednesday", "thursday", "friday", "saturday"]));
}

/// Hours written in another zone than the mailbox's: Graph is given it by its Windows name when
/// it's one known here, else as a zone of the user's own (its offset and changes of clocks),
/// which reads back as it was.
#[test]
fn graph_is_given_the_zone_by_its_name_or_as_its_own() {
    let server = graph_server(serde_json::json!({
        "daysOfWeek": ["monday", "tuesday", "wednesday", "thursday", "friday"],
        "startTime": "08:00:00.0000000", "endTime": "17:00:00.0000000", "timeZone": {"name": "Pacific Standard Time"}
    }));
    let (mut w, pool) = graph_worker(&server, "work-time-graph-another-zone");
    let (read, error, _) = ask(&mut w, &pool, 1, None, None);
    let read = read.unwrap_or_else(|| panic!("{error:?}"));
    let period = WorkPeriod { days: MONDAY_TO_FRIDAY, start: 9 * 60, end: 17 * 60 };
    let named = |z: &str| WorkZone::of_zone(&quatrelle_model::zone::Zone::named(z).unwrap(), 2026);
    let paris = WorkHours { periods: vec![period], zone: named("Europe/Paris") };
    let (now, error, written) = ask(&mut w, &pool, 2, Some(paris), Some(read));
    assert_eq!((error, written), (None, true));
    assert_eq!(server.data.lock().unwrap().own_working_hours()["timeZone"], serde_json::json!({"name": "Romance Standard Time"}));
    // A zone with no name known here: as the user's own.
    let own = WorkZone { name: None, ..named("Australia/Sydney") };
    let sydney = WorkHours { periods: vec![period], zone: own };
    assert_eq!(ask(&mut w, &pool, 3, Some(sydney.clone()), now), (Some(sydney), None, true));
    let kept = server.data.lock().unwrap().own_working_hours();
    assert_eq!((kept["timeZone"]["@odata.type"].as_str(), kept["timeZone"]["bias"].as_i64()), (Some("#microsoft.graph.customTimeZone"), Some(-600)));
    assert_eq!(graph_writes(&server), 2);
}

mod caldav;
