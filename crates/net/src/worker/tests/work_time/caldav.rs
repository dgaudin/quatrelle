// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The work time a CalDAV server keeps on the user's inbox, through a worker whose mail server
//! is out of reach: the account's thread takes it all the same, a refusal to keep one is met
//! once, any other failure is tried again with the next read, a server with no inbox leaves the
//! work time set here, and an answer of any size is read only up to its cap.

use quatrelle_model::pim::{PIM_DOC, Pim};

use super::*;
use crate::fakes::fake_dav;

/// An account whose mail server can't be reached (nothing listens on port 1), with its
/// calendars on `server`: its store and the account.
fn calendars_on(server: &fake_dav::Server, name: &str) -> (Store, AccountConfig) {
    let store = crate::fake::tests_store(name);
    let nowhere = quatrelle_model::ServerConfig { host: "127.0.0.1".into(), port: 1, security: quatrelle_model::Security::None };
    let acc = AccountConfig { id: "a1".into(), email: fake_dav::USER.into(), imap: nowhere.clone(), smtp: nowhere, ..Default::default() };
    let saved = Pim {
        caldav_home: Some(format!("{}/dav/cal/", server.base)),
        carddav_home: Some(String::new()),
        dav_checked: Some(now()),
        ..Default::default()
    };
    store.save_account_doc("a1", PIM_DOC, &saved).unwrap();
    (store, acc)
}

/// A worker for that account, and the pool its events go to.
fn caldav_worker(server: &fake_dav::Server, name: &str) -> (Worker, Pool) {
    let (store, acc) = calendars_on(server, name);
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    (Worker::new(acc, Auth::shared(fake_dav::PASSWORD.to_string().into()), store, pool.sink.clone(), SyncOptions::default()), pool)
}

/// A server that schedules, its inbox keeping `value`.
fn scheduling(value: Option<String>) -> fake_dav::Server {
    let s = fake_dav::serve();
    {
        let mut d = s.data.lock().unwrap();
        d.schedules = true;
        d.availability = value;
    }
    s
}

/// Monday to Friday, `start` to `end` o'clock in Berlin.
fn berlin(start: u16, end: u16) -> WorkHours {
    let zone = WorkZone { name: Some("Europe/Berlin".into()), ..Default::default() };
    WorkHours { periods: vec![WorkPeriod { days: MONDAY_TO_FRIDAY, start: start * 60, end: end * 60 }], zone }
}

/// The `PROPPATCH`es a server was sent.
fn patched(s: &fake_dav::Server) -> usize {
    s.data.lock().unwrap().log.iter().filter(|l| l.starts_with("PROPPATCH")).count()
}

/// Whether an error is said as it is (once a run), not taken for a server out of reach.
fn said(error: &Option<String>, words: &str) -> bool {
    error.as_deref().is_some_and(|e| e.contains(words) && !e.starts_with(WORK_TIME_UNREACHED))
}

/// The account's thread answers for its calendar server's work time though its mail server is
/// out of reach: it goes on the second connection, which needs no mail connection for it.
#[test]
fn a_calendar_only_account_gets_its_work_time_read() {
    let server = scheduling(Some(quatrelle_model::ical::write_availability(&berlin(9, 17), "theirs", now())));
    let (store, acc) = calendars_on(&server, "work-time-caldav-thread");
    let mut pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    pool.submit(Job::Start { account: acc, password: Some(quatrelle_model::job::Secret::from(fake_dav::PASSWORD)) });
    pool.submit(Job::WorkTime { account: "a1".into(), request: 5, set: None, seen: None });
    let end = Instant::now() + Duration::from_secs(30);
    let (request, work, error, written) = loop {
        assert!(Instant::now() < end, "no answer");
        if let Some(Event::WorkTime { request, work, error, written, .. }) = pool.wait(Duration::from_millis(200)) {
            break (request, work, error, written);
        }
    };
    assert_eq!((request, error, written), (5, None, false));
    assert!(work.is_some_and(|w| w.same(&berlin(9, 17))));
    pool.submit(Job::Remove { account: "a1".into() });
    pool.shutdown();
    let _ = std::fs::remove_dir_all(store.root());
}

/// SOGo says it schedules, then won't keep the property (403): said, and the next write isn't
/// sent at all while the account runs.
#[test]
fn sogo_refusal_is_asked_once() {
    let server = scheduling(None);
    server.data.lock().unwrap().refuses_availability = Some("403 Forbidden");
    let (mut w, pool) = caldav_worker(&server, "work-time-caldav-sogo");
    let (work, error, written) = ask(&mut w, &pool, 1, Some(berlin(9, 17)), None);
    assert!(work.is_none() && !written && said(&error, "HTTP 403"), "{error:?}");
    let (_, error, _) = ask(&mut w, &pool, 2, Some(berlin(9, 17)), None);
    assert!(said(&error, crate::dav::KEEPS_NONE), "{error:?}");
    assert_eq!(patched(&server), 1, "one refusal");
    // A read still reads.
    assert_eq!(ask(&mut w, &pool, 3, None, None), (None, None, false));
}

/// Whether an error is a server out of reach for a while: tried again with the next sync, never
/// said to the user.
fn unreached(error: &Option<String>, words: &str) -> bool {
    error.as_deref().is_some_and(|e| e.contains(words) && e.starts_with(WORK_TIME_UNREACHED))
}

/// A failure that passes (a 500 or a 503, writing or reading, a server too busy): not reached,
/// tried again with the next sync; a refusal of the value (a conflict) is said; none, it's written.
#[test]
fn a_500_is_tried_again_with_the_next_read() {
    let server = scheduling(None);
    server.data.lock().unwrap().refuses_availability = Some("500 Internal Server Error");
    let (mut w, pool) = caldav_worker(&server, "work-time-caldav-500");
    let (_, error, _) = ask(&mut w, &pool, 1, Some(berlin(9, 17)), None);
    assert!(unreached(&error, "HTTP 500"), "{error:?}");
    server.data.lock().unwrap().refuses_availability = Some("429 Too Many Requests");
    let (_, error, _) = ask(&mut w, &pool, 2, Some(berlin(9, 17)), None);
    assert!(unreached(&error, "HTTP 429"), "{error:?}");
    server.data.lock().unwrap().refuses_availability = Some("409 Conflict");
    let (_, error, _) = ask(&mut w, &pool, 3, Some(berlin(9, 17)), None);
    assert!(said(&error, "HTTP 409"), "{error:?}");
    server.data.lock().unwrap().refuses_availability = None;
    server.data.lock().unwrap().availability_unread = Some("503 Service Unavailable");
    let (work, error, written) = ask(&mut w, &pool, 4, Some(berlin(9, 17)), None);
    assert!(work.is_none() && !written && unreached(&error, "HTTP 503"), "{error:?}");
    server.data.lock().unwrap().availability_unread = None;
    let (work, error, written) = ask(&mut w, &pool, 5, Some(berlin(9, 17)), None);
    assert!(written && error.is_none() && work.is_some_and(|w| w.same(&berlin(9, 17))), "{error:?}");
    assert_eq!(patched(&server), 4);
}

/// Radicale has no scheduling inbox: the server keeps no work time, said as such (the engine
/// says it once a run, and keeps the one set here); nothing is written.
#[test]
fn radicale_without_an_inbox_keeps_the_local_setting() {
    let server = fake_dav::serve();
    let (mut w, pool) = caldav_worker(&server, "work-time-caldav-radicale");
    for (request, set) in [(1, None), (2, Some(berlin(9, 17)))] {
        let (work, error, written) = ask(&mut w, &pool, request, set, None);
        assert!(work.is_none() && !written && said(&error, crate::dav::KEEPS_NONE), "{error:?}");
    }
    assert_eq!(patched(&server), 0);
}

/// An answer far past any work time (10 MB) is read only up to its cap, and refused.
#[test]
fn a_hostile_availability_answer_is_kept_small() {
    let server = scheduling(Some("X".repeat(10 << 20)));
    let (mut w, pool) = caldav_worker(&server, "work-time-caldav-hostile");
    let (work, error, written) = ask(&mut w, &pool, 1, Some(berlin(9, 17)), None);
    assert!(work.is_none() && !written && said(&error, "larger than 1024 KB"), "{error:?}");
    assert_eq!(patched(&server), 0);
}

/// An inbox the server names on another server: said, and nothing sent there.
#[test]
fn an_inbox_elsewhere_is_said_and_asked_nothing() {
    let other = scheduling(None);
    let server = scheduling(None);
    server.data.lock().unwrap().inbox_elsewhere = Some(format!("{}{}", other.base, fake_dav::INBOX));
    let (mut w, pool) = caldav_worker(&server, "work-time-caldav-elsewhere");
    let (work, error, _) = ask(&mut w, &pool, 1, Some(berlin(9, 17)), None);
    assert!(work.is_none() && said(&error, "named another server"), "{error:?}");
    assert_eq!(other.data.lock().unwrap().log, Vec::<String>::new());
}
