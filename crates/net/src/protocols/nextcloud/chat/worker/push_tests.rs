// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the Talk worker holding Client Push, over the fake server's channel. The worker's clock
//! is moved by hand; the channel's own reads are real, in 20 ms slices. The pace of the
//! notifications while the channel holds and once it is lost, a burst read once, the waits between
//! connections, sleep and offline, a sign-in lost or an account removed, and the probes: an address
//! refused, the token, a message's text.

use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use quatrelle_model::pim::talk::{Event, Job, PushState};
use quatrelle_model::pim::teams::Status;
use quatrelle_store::Store;

use super::super::worker_tests::{ACCOUNT, Harness, Moved, connecting, harness, harness_with, room};
use super::push::{GATHER, GATHER_IN};
use super::{Msg, Worker};
use crate::fake_nextcloud::{self, Chat, Data, FakePush, Said, Server};
use crate::nextcloud::{PushEnd, PushNews};

/// The fake with Client Push on (and as `push` says beyond that) and a room, a worker over it.
fn pushing_with(push: FakePush, store: Store) -> Harness {
    let server = Arc::new(fake_nextcloud::serve(Data {
        chat: Chat { caps: true, rooms: vec![room("abc123", 1..=3)], ..Chat::default() },
        push: FakePush { on: true, ..push },
        ..Data::default()
    }));
    let (connect, base) = (connecting(&server), server.base.clone());
    harness_with(store, Some(server), connect, Moved::new(), &base, "ana")
}

fn pushing(push: FakePush) -> Harness {
    pushing_with(push, Store::memory())
}

/// The worker with its channel open, and what it read when it was told so: nothing left to hear,
/// and a second gone by since that reading (a signal is read within [`GATHER_IN`]).
fn connected(push: FakePush) -> Harness {
    let mut h = pushing(push);
    h.settle();
    h.hear_until(|e| told(e, PushState::Connected));
    h.settle();
    h.take();
    advance_by(&h, GATHER);
    h
}

/// Whether `e` tells that Client Push is `state`.
fn told(e: &Event, state: PushState) -> bool {
    matches!(e, Event::Push { state: s, .. } if *s == state)
}

/// What the channel says, heard until `done` holds of the worker (five seconds at most).
fn hear_while(h: &mut Harness, done: impl Fn(&Worker) -> bool) {
    let start = Instant::now();
    while !done(&h.w) {
        assert!(start.elapsed() < Duration::from_secs(5), "the channel never said it");
        if let Ok(m) = h.rx.recv_timeout(Duration::from_millis(10)) {
            h.w.hear(m);
        }
    }
}

/// Real time goes by until `done` holds of the fake (five seconds at most).
fn wait_for(server: &Server, done: impl Fn(&Server) -> bool) {
    let start = Instant::now();
    while !done(server) {
        assert!(start.elapsed() < Duration::from_secs(5), "the fake never saw it");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The burst said so far, taken by the channel and heard by the worker. A channel that ended has
/// nobody to take it (the clock that opens the next one stands still): said so, with how many ended.
fn burst_heard(h: &mut Harness) {
    let ended = h.server().push_ended();
    wait_for(h.server(), |s| {
        assert_eq!(s.push_ended(), ended, "the channel ended before it said it all");
        s.data.lock().unwrap().push.script.is_empty()
    });
    h.hear_all(Duration::from_millis(100));
}

fn say(h: &Harness, word: &str) {
    h.server().data.lock().unwrap().push.script.push_back(Said::Text(word.into()));
}

/// The notifications read so far.
fn readings(h: &Harness) -> usize {
    h.routes_matching("/apps/notifications/api/v2/notifications").len()
}

/// The conversations listed so far.
fn listings(h: &Harness) -> usize {
    h.server().routes().iter().filter(|r| *r == "GET /ocs/v2.php/apps/spreed/api/v4/room").count()
}

fn pre_auths(h: &Harness) -> usize {
    h.routes_matching("/apps/notify_push/pre_auth").len()
}

/// The worker's clock moves on by less than a second (the wall clock by whole seconds only).
fn advance_by(h: &Harness, by: Duration) {
    let mut t = h.clock.0.lock().unwrap();
    t.0 += by;
    t.1 += i64::try_from(by.as_secs()).unwrap();
}

#[test]
fn push_connected_reads_notifications_every_five_minutes() {
    let mut h = connected(FakePush::default());
    let before = readings(&h);
    for step in 1..30 {
        h.advance(10);
        h.w.work();
        assert_eq!(readings(&h), before, "read at +{} s", step * 10);
    }
    h.advance(10);
    h.w.work();
    assert_eq!(readings(&h), before + 1, "read at +300 s");
}

#[test]
fn push_ten_notifications_make_one_read_within_the_second() {
    let mut h = connected(FakePush::default());
    let (reads, lists) = (readings(&h), listings(&h));
    for _ in 0..10 {
        say(&h, "notify_notification");
    }
    let now = h.w.now();
    hear_while(&mut h, |w| w.notes.due <= now + GATHER_IN);
    burst_heard(&mut h);
    h.w.work();
    assert_eq!((readings(&h), listings(&h)), (reads, lists), "nothing before {GATHER_IN:?}");
    advance_by(&h, GATHER_IN);
    h.w.work();
    assert_eq!((readings(&h), listings(&h)), (reads + 1, lists + 1));
    advance_by(&h, GATHER / 2);
    h.w.work();
    assert_eq!((readings(&h), listings(&h)), (reads + 1, lists + 1), "one reading for the burst");
}

#[test]
fn push_file_changes_are_said_at_most_once_a_second() {
    let mut h = connected(FakePush::default());
    let changed = |events: &[Event]| events.iter().filter(|e| matches!(e, Event::FilesChanged { account } if account == ACCOUNT)).count();
    for _ in 0..20 {
        say(&h, "notify_file");
    }
    h.hear_until(|e| matches!(e, Event::FilesChanged { .. }));
    burst_heard(&mut h);
    h.w.work();
    assert_eq!(changed(&h.take()), 0, "twenty make one");
    // Another within the second: nothing before the second is over, then once.
    say(&h, "notify_file");
    hear_while(&mut h, |w| w.push.files_waiting);
    advance_by(&h, GATHER / 2);
    h.w.work();
    assert_eq!(changed(&h.take()), 0);
    advance_by(&h, GATHER / 2);
    h.w.work();
    assert_eq!(changed(&h.take()), 1);
    h.w.work();
    assert_eq!(changed(&h.take()), 0);
}

#[test]
fn push_lost_reads_at_once_and_goes_back_to_ten_seconds() {
    let mut h = connected(FakePush::default());
    let (sockets, before) = (h.server().push_sockets(), readings(&h));
    h.server().data.lock().unwrap().push.script.push_back(Said::Close);
    h.hear_until(|e| told(e, PushState::Reconnecting));
    h.w.work();
    assert_eq!(readings(&h), before + 1, "read at once");
    for step in 1..=2 {
        h.advance(10);
        h.w.work();
        assert_eq!(readings(&h), before + 1 + step, "every 10 s");
    }
    h.advance(9);
    h.w.work();
    assert!(h.w.push.run.is_none(), "no connection before +30 s");
    assert_eq!(h.server().push_sockets(), sockets);
    h.advance(1);
    h.w.work();
    assert_eq!(readings(&h), before + 4);
    h.hear_until(|e| told(e, PushState::Connected));
    assert_eq!(h.server().push_sockets(), sockets + 1);
}

/// Review focus 2: a server (or a proxy) that signs the channel in and closes it, over and over.
#[test]
fn push_flapping_server_backs_off_to_five_minutes() {
    let mut h = pushing(FakePush { script: std::iter::repeat_n(Said::Close, 8).collect(), ..FakePush::default() });
    h.settle();
    h.hear_until(|e| told(e, PushState::Reconnecting));
    assert_eq!(h.server().push_sockets(), 1);
    let mut gaps = Vec::new();
    for _ in 0..6 {
        let sockets = h.server().push_sockets();
        let mut waited = 0;
        loop {
            let reads = readings(&h);
            h.advance(10);
            waited += 10;
            h.w.work();
            assert!(readings(&h) > reads, "the notifications are read every 10 s");
            if h.w.push.run.is_some() {
                break;
            }
            assert_eq!(h.server().push_sockets(), sockets, "no connection before it is due");
            assert!(waited < 600, "never connected again");
        }
        h.take();
        h.hear_until(|e| told(e, PushState::Reconnecting));
        assert_eq!(h.server().push_sockets(), sockets + 1, "one connection");
        gaps.push(waited);
    }
    assert_eq!(gaps, [30, 60, 120, 240, 300, 300]);
}

#[test]
fn push_not_offered_keeps_polling_and_asks_again_after_an_hour() {
    let mut h = harness(vec![room("abc123", 1..=3)]);
    h.settle();
    h.hear_until(|e| told(e, PushState::NotOffered));
    let (generation, asked) = (h.w.push.generation, h.routes_matching("cloud/capabilities").len());
    for _ in 0..3 {
        let reads = readings(&h);
        h.advance(10);
        h.w.work();
        assert_eq!(readings(&h), reads + 1, "read every 10 s");
    }
    h.pass_time(3_560);
    assert_eq!(h.w.push.generation, generation, "not asked again within the hour");
    assert_eq!(h.routes_matching("cloud/capabilities").len(), asked);
    h.advance(10);
    h.w.work();
    assert_eq!(h.w.push.generation, generation + 1, "asked again after an hour");
    hear_while(&mut h, |w| w.push.run.is_none());
    assert_eq!(h.routes_matching("cloud/capabilities").len(), asked + 1);
}

/// Probe (an address the server announces): one on another port isn't used, the log says so for
/// the account, and no line of it holds the address.
#[test]
fn push_refused_address_is_logged_without_it() {
    let tap = crate::fakes::logs::tap(|_| true);
    let elsewhere = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = elsewhere.local_addr().unwrap().port();
    let announced = format!("ws://127.0.0.1:{port}/push/ws");
    let mut h = pushing(FakePush { websocket: Some(announced.clone()), ..FakePush::default() });
    h.settle();
    h.hear_until(|e| told(e, PushState::NotOffered));
    let lines = tap.lines();
    let said = format!("{ACCOUNT}: talk: client push isn't used");
    assert!(lines.iter().any(|l| l.starts_with(&said)), "nothing said for the account");
    for line in &lines {
        assert!(!line.contains(&announced) && !line.contains(&format!("127.0.0.1:{port}/")), "the address in the log: {line}");
    }
    assert_eq!(h.server().push_sockets(), 0);
}

/// Review focus 3: offline, nothing is tried; back online, and back from sleep, a new channel
/// (once the one stopped has ended).
#[test]
fn push_after_sleep_or_offline_reconnects() {
    let mut h = connected(FakePush::default());
    let sockets = h.server().push_sockets();
    let stop = Arc::clone(&h.w.push.run.as_ref().unwrap().stop);
    assert!(h.w.hear(Msg::Offline(true)));
    assert!(stop.load(Ordering::SeqCst), "the channel is stopped");
    assert!(h.take().iter().any(|e| told(e, PushState::Reconnecting)));
    h.pass_time(600);
    assert!(h.w.push.run.is_none());
    assert_eq!(h.server().push_sockets(), sockets, "nothing tried offline");
    assert!(h.w.hear(Msg::Offline(false)));
    h.settle();
    h.hear_until(|e| told(e, PushState::Connected));
    assert_eq!(h.server().push_sockets(), sockets + 1);
    // The computer slept an hour: the old channel is stopped, a new one opens at once.
    let stop = Arc::clone(&h.w.push.run.as_ref().unwrap().stop);
    let generation = h.w.push.generation;
    h.clock.sleep(3_600);
    h.advance(1);
    h.w.work();
    assert!(stop.load(Ordering::SeqCst), "the old channel is stopped");
    h.settle();
    hear_while(&mut h, |w| w.push.generation > generation + 1 && w.push.connected_at.is_some());
    assert_eq!(h.server().push_sockets(), sockets + 2);
}

/// Review focus 3: what a channel says once another took its place changes nothing.
#[test]
fn push_news_of_an_old_channel_is_ignored() {
    let mut h = connected(FakePush::default());
    let generation = h.w.push.generation;
    h.w.push.run.as_ref().unwrap().flags.notes.store(true, Ordering::SeqCst);
    let before = (h.w.push.told, h.w.notes.due, h.w.push.due);
    h.w.pushed(generation - 1, PushNews::Wake);
    h.w.pushed(generation - 1, PushNews::Ended(PushEnd::Lost));
    assert_eq!((h.w.push.told, h.w.notes.due, h.w.push.due), before);
    assert!(h.w.push.run.is_some());
}

/// Review focus 5: a sign-in lost while the channel holds closes it, and the token isn't asked
/// while signed out; an account removed closes it within the second. (A token refused alone:
/// [`push_token_refused_leaves_the_account_signed_in`].)
#[test]
fn push_closes_when_the_account_is_signed_out_or_removed() {
    let mut h = connected(FakePush::default());
    h.server().data.lock().unwrap().revoked = true;
    h.advance(31);
    h.w.work();
    let events = h.take();
    assert!(events.iter().any(|e| matches!(e, Event::Status { status: Status::SignInAgain, .. })), "{events:?}");
    assert!(events.iter().any(|e| told(e, PushState::Reconnecting)), "{events:?}");
    wait_for(h.server(), |s| s.push_ended() == 1);
    h.pass_time(900);
    assert_eq!(pre_auths(&h), 1, "not asked while signed out");

    let mut h = connected(FakePush::default());
    let start = Instant::now();
    assert!(!h.w.job(Job::Stop { account: ACCOUNT.into(), forget: false }));
    wait_for(h.server(), |s| s.push_ended() == 1);
    assert!(start.elapsed() < Duration::from_secs(1), "{:?}", start.elapsed());
}

#[test]
fn push_silent_channel_is_reopened() {
    let mut h = connected(FakePush::default());
    let sockets = h.server().push_sockets();
    h.pass_time(600);
    h.hear_until(|e| told(e, PushState::Reconnecting));
    assert_eq!(h.server().push_sockets(), sockets);
    h.advance(29);
    h.w.work();
    assert!(h.w.push.run.is_none(), "after the wait, not before");
    h.advance(1);
    h.w.work();
    h.hear_until(|e| told(e, PushState::Connected));
    assert_eq!(h.server().push_sockets(), sockets + 1);
}

/// Probe (the token): a new one for each connection, never one served before, and none of them
/// in the log or in a file of the store.
#[test]
fn push_token_is_asked_for_each_connection_and_kept_nowhere() {
    let tap = crate::fakes::logs::tap(|l| l.contains("push-token"));
    let dir = std::env::temp_dir().join(format!("quatrelle-talk-push-token-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open_packed(dir.join("app"), dir.join("files")).unwrap();
    let mut h = pushing_with(FakePush { script: [Said::Close, Said::Close].into(), ..FakePush::default() }, store);
    h.settle();
    for wait in [30, 60] {
        h.hear_until(|e| told(e, PushState::Reconnecting));
        h.take();
        h.pass_time(wait);
    }
    h.hear_until(|e| told(e, PushState::Connected));
    let server = Arc::clone(h.server.as_ref().unwrap());
    assert_eq!((server.push_tokens().len(), server.push_sockets()), (3, 3));
    assert_eq!(server.push_heard(), ["", "<token>", "", "<token>", "", "<token>"], "a token served before");
    drop(h);
    let tokens = server.push_tokens();
    for line in tap.lines() {
        assert!(!tokens.iter().any(|t| line.contains(t.as_str())), "a token in the log: {line}");
    }
    let mut files = 0;
    let mut dirs = vec![dir.clone()];
    while let Some(d) = dirs.pop() {
        for entry in std::fs::read_dir(&d).unwrap().map(Result::unwrap) {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            files += 1;
            let bytes = std::fs::read(&path).unwrap();
            assert!(!tokens.iter().any(|t| bytes.windows(t.len()).any(|w| w == t.as_bytes())), "a token in {path:?}");
        }
    }
    assert!(files > 0, "the store wrote nothing");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Probe (a message's content): what the channel says is never more than a wake.
#[test]
fn push_message_text_never_reaches_an_event() {
    let mut h = pushing(FakePush::default());
    h.settle();
    hear_while(&mut h, |w| w.push.connected_at.is_some());
    h.settle();
    advance_by(&h, GATHER);
    let reads = readings(&h);
    say(&h, "custom {\"x\":\"MARK-7Q\"}");
    say(&h, "notify_notification");
    let now = h.w.now();
    hear_while(&mut h, |w| w.notes.due <= now + GATHER_IN);
    burst_heard(&mut h);
    advance_by(&h, GATHER_IN);
    h.w.work();
    assert_eq!(readings(&h), reads + 1, "the wake was read");
    // Every event the worker told, from its start.
    let events = h.take();
    assert!(events.iter().any(|e| told(e, PushState::Connected)), "{events:?}");
    assert!(!events.iter().any(|e| format!("{e:?}").contains("MARK-7Q")), "{events:?}");
}

/// Probe (the pace, whatever holds the notifications back): the notifications app missing, or
/// the notifications put off by the server, ten signals 100 ms apart list the conversations once
/// in the second, and the next listing comes a second after it.
#[test]
fn push_signals_list_at_most_once_a_second_while_the_notifications_wait() {
    for missing in [true, false] {
        let mut h = pushing(FakePush::default());
        if missing {
            h.server().set_notifications_app(false);
        } else {
            h.server().set_notes_busy(Some(60));
        }
        h.settle();
        h.hear_until(|e| told(e, PushState::Connected));
        h.settle();
        let lists = listings(&h);
        for _ in 0..10 {
            say(&h, "notify_notification");
            burst_heard(&mut h);
            h.w.work();
            advance_by(&h, GATHER / 10);
        }
        assert_eq!(listings(&h), lists + 1, "one listing in the second (app missing: {missing})");
        advance_by(&h, GATHER_IN);
        h.w.work();
        assert_eq!(listings(&h), lists + 2, "the next, a second after it (app missing: {missing})");
    }
}

/// Probe (back from sleep): the channel that slept is stopped at once and said to be
/// reconnecting, never connected, until the new one signs in.
#[test]
fn push_back_from_sleep_says_reconnecting_until_signed_in_again() {
    let mut h = connected(FakePush::default());
    h.clock.sleep(3_600);
    h.advance(1);
    h.w.work();
    assert_eq!(h.w.push.told, Some(PushState::Reconnecting), "the screen still says connected");
    assert!(h.take().iter().any(|e| told(e, PushState::Reconnecting)));
    h.settle();
    h.hear_until(|e| told(e, PushState::Connected));
}

/// Probe (a token refused, 401 on its request alone, as a proxy in front of Client Push may
/// answer): said refused by the server, never "not offered"; the account isn't signed out, the
/// notifications are read every 10 seconds, and the token is asked again after the hour, or once
/// the account is started again.
#[test]
fn push_token_refused_leaves_the_account_signed_in() {
    let mut h = pushing(FakePush { pre_auth_status: 401, ..FakePush::default() });
    h.settle();
    let events = h.take();
    assert!(!events.iter().any(|e| matches!(e, Event::Status { status: Status::SignInAgain, .. })), "{events:?}");
    assert_eq!(h.w.push.told, Some(PushState::Refused), "{events:?}");
    assert!(events.iter().any(|e| told(e, PushState::Refused)), "{events:?}");
    for _ in 0..3 {
        let reads = readings(&h);
        h.advance(10);
        h.w.work();
        assert_eq!(readings(&h), reads + 1, "read every 10 s");
    }
    h.pass_time(3_560);
    assert_eq!(pre_auths(&h), 1, "not asked again within the hour");
    h.advance(10);
    h.settle();
    assert_eq!(pre_auths(&h), 2, "asked again after the hour");
    let base = h.server().base.clone();
    h.job(Job::Start { account: ACCOUNT.into(), base, user: "ana".into(), threads: false });
    h.settle();
    assert_eq!(pre_auths(&h), 3, "asked again once the account is started again");
}

/// Probe (the network comes and goes): the next channel waits as after any loss, 30 seconds,
/// then twice as long once the one cut was still opening; never at once on the network's return.
#[test]
fn push_network_back_waits_as_after_any_loss() {
    let mut h = connected(FakePush::default());
    for wait in [30, 60] {
        assert!(h.w.hear(Msg::Offline(true)));
        assert!(h.w.hear(Msg::Offline(false)));
        h.settle();
        assert!(h.w.push.run.is_none(), "opened again at once");
        h.advance(wait - 1);
        h.settle();
        assert!(h.w.push.run.is_none(), "opened before {wait} s");
        h.advance(1);
        h.w.work();
        assert!(h.w.push.run.is_some(), "not opened after {wait} s");
    }
}

/// Probe (one opening at a time): an opening that waits on its server is stopped by the
/// computer's sleep, then by the network going and coming back; no other channel opens while it
/// lives, and the next opens once it has ended.
#[test]
fn push_opens_one_channel_at_a_time() {
    let mut h = pushing(FakePush { mute: true, ..FakePush::default() });
    // Its reads wait a second each: a stop is seen that late.
    (h.w.d.timing.push_slice, h.w.d.timing.push_open) = (Duration::from_secs(1), Duration::from_secs(10));
    h.w.work();
    wait_for(h.server(), |s| s.push_sockets() == 1);
    h.clock.sleep(3_600);
    h.advance(1);
    h.w.work();
    assert!(h.w.push.run.is_none(), "another opened while the first lived (sleep)");
    assert!(h.w.hear(Msg::Offline(true)));
    assert!(h.w.hear(Msg::Offline(false)));
    h.w.work();
    assert!(h.w.push.run.is_none(), "another opened while the first lived (network)");
    wait_for(h.server(), |s| s.push_ended() == 1);
    h.hear_all(Duration::from_millis(100));
    h.w.work();
    assert!(h.w.push.run.is_some(), "the next didn't open");
    wait_for(h.server(), |s| s.push_sockets() == 2);
}

/// Probe (the channel refuses its token, its first word not `authenticated`): said refused by
/// the server, and tried again after the growing wait.
#[test]
fn push_channel_refusing_its_token_is_said_refused() {
    let mut h = pushing(FakePush { refuse_auth: true, ..FakePush::default() });
    h.settle();
    assert!(h.take().iter().any(|e| told(e, PushState::Refused)));
    assert_eq!(h.server().push_sockets(), 1);
    h.advance(29);
    h.settle();
    assert_eq!(h.server().push_sockets(), 1, "tried again before 30 s");
    h.advance(1);
    h.settle();
    assert_eq!(h.server().push_sockets(), 2, "not tried again after 30 s");
    assert_eq!(h.w.push.told, Some(PushState::Refused));
}
