// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The mailbox's own work time through a worker on the fake EWS server: read, made, changed in
//! place; never written over a change made in Outlook meanwhile; a server that won't keep it
//! (grommunio) said as it is, and an account offline as not reached.

use quatrelle_model::pim::work_hours::{WORK_TIME_UNREACHED, WorkHours, WorkPeriod, WorkZone};

use super::*;
use crate::fakes::fake_ews::{self, DOMAIN, Data, PASSWORD, USER};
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
    let mut w = Worker::new(acc, Auth::shared(PASSWORD), store, pool.sink.clone(), SyncOptions::default());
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
