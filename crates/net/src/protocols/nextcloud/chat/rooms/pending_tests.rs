// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the settings that wait for the network and of the removals that never do, over the
//! fake server, the worker driven by hand: the last value goes once, a listing shows what is
//! wanted, a refusal stands and the room is read again, leaving drops what waited, the record
//! survives a restart and is read as hostile, and the log names nothing.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use quatrelle_model::job::Secret;
use quatrelle_model::pim::talk::{Event, Job, Place, TalkRoom};
use quatrelle_model::pim::teams::{ChatSetting, MAX_PENDING, NotifyLevel, OutState, Outcome, Removal, Unsent};
use quatrelle_store::Store;
use serde_json::json;

use super::super::store::{Copy, Identity};
use super::super::worker::Connect;
use super::super::worker_tests::{ACCOUNT, Harness, Moved, connecting, harness, harness_with, ids, room, serving};
use super::pending::Pending;
use super::*;
use crate::fake_nextcloud::{APP_PASSWORD, ChatRoom, LOGIN};

/// A room the user moderates and may leave or delete.
fn moderated(token: &str) -> ChatRoom {
    ChatRoom { participant_type: 2, can_leave: true, can_delete: true, ..room(token, 1..=3) }
}

fn set(h: &mut Harness, token: &str, setting: ChatSetting) {
    h.job(Job::Setting { account: ACCOUNT.into(), room: token.into(), setting });
}

fn remove(h: &mut Harness, token: &str, what: Removal) {
    h.job(Job::Remove { account: ACCOUNT.into(), room: token.into(), what });
}

/// The writes asked of the server, (method, path after `…/api/`).
fn writes(h: &Harness) -> Vec<(String, String)> {
    h.server().data.lock().unwrap().chat.writes()
}

fn writes_to(h: &Harness, method: &str, path: &str) -> usize {
    writes(h).iter().filter(|(m, p)| m == method && p == path).count()
}

fn settings_done(events: &[Event]) -> Vec<(String, ChatSetting, Outcome)> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::SettingDone { room, setting, outcome, .. } => Some((room.clone(), setting.clone(), *outcome)),
            _ => None,
        })
        .collect()
}

fn removals_done(events: &[Event]) -> Vec<(String, Removal, Outcome)> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::RemovalDone { room, what, outcome, .. } => Some((room.clone(), *what, *outcome)),
            _ => None,
        })
        .collect()
}

fn done(token: &str, setting: ChatSetting, outcome: Outcome) -> (String, ChatSetting, Outcome) {
    (token.to_string(), setting, outcome)
}

fn server_room(h: &Harness, token: &str) -> ChatRoom {
    h.server().data.lock().unwrap().chat.rooms.iter().find(|r| r.token == token).cloned().unwrap()
}

/// A worker whose network can be cut: while the flag is on, its requests reach nothing.
fn cuttable(rooms: Vec<ChatRoom>) -> (Harness, Arc<AtomicBool>) {
    let server = serving(rooms);
    let down = Arc::new(AtomicBool::new(false));
    let (base, cut) = (server.base.clone(), down.clone());
    let connect: Connect = Arc::new(move || {
        let to = if cut.load(Ordering::SeqCst) { "http://127.0.0.1:1" } else { base.as_str() };
        Some(Nextcloud::on(to).with_app_password(LOGIN, Secret::from(APP_PASSWORD)))
    });
    let base = server.base.clone();
    (harness_with(Store::memory(), Some(server), connect, Moved::new(), &base, "ana"), down)
}

#[test]
fn a_setting_offline_leaves_once_back_with_its_last_value() {
    let mut h = harness(vec![moderated("abc123")]);
    h.settle();
    h.take();
    // Working offline: two names, the second over the first; nothing is asked nor answered.
    h.w.set_offline(true);
    set(&mut h, "abc123", ChatSetting::Name("First".into()));
    set(&mut h, "abc123", ChatSetting::Name("Second".into()));
    h.pass_time(60);
    assert_eq!(writes_to(&h, "PUT", "v4/room/abc123"), 0);
    assert!(settings_done(&h.take()).is_empty());
    // Back: the last name goes, once.
    h.w.set_offline(false);
    h.settle();
    assert_eq!(writes_to(&h, "PUT", "v4/room/abc123"), 1);
    assert_eq!(server_room(&h, "abc123").name, "Second");
    assert_eq!(settings_done(&h.take()), [done("abc123", ChatSetting::Name("Second".into()), Outcome::Done)]);
    h.pass_time(301);
    h.settle();
    assert_eq!(writes_to(&h, "PUT", "v4/room/abc123"), 1, "sent once");
    assert!(settings_done(&h.take()).is_empty());

    // The network cut as it is asked: it waits, unanswered, and goes once the network is back.
    let (mut h, down) = cuttable(vec![room("abc123", 1..=3)]);
    h.settle();
    h.take();
    down.store(true, Ordering::SeqCst);
    set(&mut h, "abc123", ChatSetting::Favorite(true));
    assert!(settings_done(&h.take()).is_empty(), "no answer: it waits");
    down.store(false, Ordering::SeqCst);
    h.pass_time(31);
    h.settle();
    assert_eq!(writes_to(&h, "POST", "v4/room/abc123/favorite"), 1);
    assert!(server_room(&h, "abc123").favorite);
    assert_eq!(settings_done(&h.take()), [done("abc123", ChatSetting::Favorite(true), Outcome::Done)]);
    h.pass_time(301);
    h.settle();
    assert_eq!(writes_to(&h, "POST", "v4/room/abc123/favorite"), 1, "sent once");
}

#[test]
fn a_listing_while_a_setting_waits_shows_the_wanted_value() {
    let mut h = harness(vec![room("abc123", 1..=3)]);
    h.settle();
    h.take();
    h.w.set_offline(true);
    set(&mut h, "abc123", ChatSetting::Favorite(true));
    set(&mut h, "abc123", ChatSetting::Notify(NotifyLevel::Mentions));
    // Long enough for the next listing to be a whole one.
    h.pass_time(301);
    h.w.set_offline(false);
    h.settle();
    let events = h.take();
    let listed = events.iter().position(|e| matches!(e, Event::Rooms { full: true, .. })).expect("a whole listing");
    let Some(Event::Rooms { rooms, .. }) = events.get(listed) else { panic!("{events:?}") };
    let row = rooms.iter().find(|r| r.token == "abc123").unwrap();
    assert!(row.favorite, "the wanted value, not the server's");
    assert_eq!(row.notification_level, 2);
    let answered = events.iter().position(|e| matches!(e, Event::SettingDone { .. })).expect("sent");
    assert!(listed < answered, "listed while they waited: {events:?}");
    assert_eq!(writes_to(&h, "POST", "v4/room/abc123/favorite"), 1);
    assert_eq!(writes_to(&h, "POST", "v4/room/abc123/notify"), 1);
    // The next whole listing says the same (the server's now), and nothing more is sent.
    h.pass_time(301);
    h.settle();
    let events = h.take();
    assert!(
        events.iter().any(|e| matches!(e, Event::Rooms { full: true, rooms, .. }
            if rooms.iter().any(|r| r.token == "abc123" && r.favorite && r.notification_level == 2))),
        "{events:?}"
    );
    assert_eq!(writes_to(&h, "POST", "v4/room/abc123/favorite"), 1);
    assert_eq!(writes_to(&h, "POST", "v4/room/abc123/notify"), 1);
}

#[test]
fn one_value_waits_per_room_and_setting() {
    // One value per room and setting, the last: the read settings share theirs.
    let mut p = Pending::default();
    assert!(p.put("abc123", ChatSetting::Read));
    assert!(p.put("abc123", ChatSetting::Unread));
    assert!(p.put("abc123", ChatSetting::Favorite(true)));
    assert!(p.put("abc123", ChatSetting::Favorite(false)));
    assert_eq!(p.len(), 2);
    let mut rooms = vec![TalkRoom { token: "abc123".into(), favorite: true, ..TalkRoom::default() }];
    p.overlay(&mut rooms);
    assert!(!rooms[0].favorite && rooms[0].unread == 1, "{:?}", rooms[0]);
    // At most MAX_PENDING over every room: the next is refused; a value replaced is not one more.
    let mut p = Pending::default();
    for i in 0..MAX_PENDING {
        assert!(p.put(&format!("room{i}"), ChatSetting::Favorite(true)), "{i}");
    }
    assert!(!p.put("roomx", ChatSetting::Favorite(true)), "the 1001st");
    assert!(p.put("room7", ChatSetting::Favorite(false)), "a value replaced");
    assert_eq!(p.len(), MAX_PENDING);
    // The worker answers the one past them at once, refused here, and keeps nothing of it.
    let mut h = harness(vec![room("abc123", 1..=3)]);
    h.settle();
    h.take();
    h.w.set_offline(true);
    h.w.pending = p;
    set(&mut h, "abc123", ChatSetting::Favorite(true));
    assert_eq!(settings_done(&h.take()), [done("abc123", ChatSetting::Favorite(true), Outcome::Refused { code: 0 })]);
    assert_eq!(h.w.pending.len(), MAX_PENDING);
}

#[test]
fn a_refused_setting_is_dropped_and_the_room_read_again() {
    // Not a moderator: the server refuses the name, and the room comes back as the server has it.
    let mut h = harness(vec![room("abc123", 1..=3)]);
    h.settle();
    h.take();
    set(&mut h, "abc123", ChatSetting::Name("Mine".into()));
    let events = h.take();
    assert_eq!(settings_done(&events), [done("abc123", ChatSetting::Name("Mine".into()), Outcome::Refused { code: 403 })]);
    let reread = events.iter().find_map(|e| match e {
        Event::Rooms { rooms, full: false, .. } => rooms.iter().find(|r| r.token == "abc123").cloned(),
        _ => None,
    });
    assert_eq!(reread.map(|r| r.name), Some("Budget".to_string()), "{events:?}");
    assert!(h.server().calls().iter().any(|c| c.method == "GET" && c.target.contains("/v4/room/abc123?")));
    assert!(h.w.pending.is_empty());
    assert_eq!(h.w.rooms.get("abc123").map(|r| r.room.name.as_str()), Some("Budget"));
    h.pass_time(301);
    h.settle();
    assert_eq!(writes_to(&h, "PUT", "v4/room/abc123"), 1, "not asked again");

    // A room that refuses with 400, and a server without favourites (refused here, before asking).
    let mut h = harness(vec![ChatRoom { refuse: Some(400), ..room("abc123", 1..=3) }, room("def456", 1..=2)]);
    h.server().data.lock().unwrap().chat.features_off = vec!["favorites"];
    h.settle();
    h.take();
    set(&mut h, "abc123", ChatSetting::Archived(true));
    set(&mut h, "def456", ChatSetting::Favorite(true));
    let events = h.take();
    assert_eq!(
        settings_done(&events),
        [
            done("abc123", ChatSetting::Archived(true), Outcome::Refused { code: 400 }),
            done("def456", ChatSetting::Favorite(true), Outcome::Refused { code: 0 })
        ]
    );
    assert_eq!(writes_to(&h, "POST", "v4/room/def456/favorite"), 0, "nothing asked without the capability");
    assert!(h.w.pending.is_empty());
    assert!(!h.w.rooms.get("abc123").unwrap().room.archived);
    // A value that can't be one (a name on two lines, a sourdine Talk doesn't have here) isn't kept.
    set(&mut h, "def456", ChatSetting::Name("two\nlines".into()));
    set(&mut h, "def456", ChatSetting::MuteUntil(4_102_444_800));
    let refused = settings_done(&h.take());
    assert!(refused.iter().all(|(_, _, o)| *o == Outcome::Refused { code: 0 }) && refused.len() == 2, "{refused:?}");
    assert!(h.w.pending.is_empty());
}

#[test]
fn a_room_gone_ends_what_waited_for_it_once() {
    let mut h = harness(vec![room("abc123", 1..=3), room("def456", 1..=2)]);
    h.settle();
    h.take();
    h.w.set_offline(true);
    set(&mut h, "abc123", ChatSetting::Favorite(true));
    set(&mut h, "abc123", ChatSetting::Archived(true));
    // Gone from the server meanwhile: the first answer (404) ends the room and what else waited.
    h.server().data.lock().unwrap().chat.rooms[0].gone = true;
    h.w.set_offline(false);
    h.settle();
    let events = h.take();
    assert_eq!(settings_done(&events), [done("abc123", ChatSetting::Archived(true), Outcome::Gone)]);
    assert_eq!(events.iter().filter(|e| matches!(e, Event::Gone { room, .. } if room == "abc123")).count(), 1, "{events:?}");
    assert_eq!(writes(&h).iter().filter(|(_, p)| p.contains("abc123")).count(), 1, "{:?}", writes(&h));
    assert!(h.w.pending.is_empty() && !h.w.rooms.contains_key("abc123"));
}

#[test]
fn a_removal_offline_is_never_queued() {
    // Working offline: each is said not done at once, and nothing is asked once back.
    let mut h = harness(vec![moderated("abc123")]);
    h.settle();
    h.take();
    h.w.set_offline(true);
    for what in [Removal::Leave, Removal::Delete, Removal::ClearHistory] {
        remove(&mut h, "abc123", what);
    }
    let events = h.take();
    let offline = |what| ("abc123".to_string(), what, Outcome::Offline);
    assert_eq!(removals_done(&events), [offline(Removal::Leave), offline(Removal::Delete), offline(Removal::ClearHistory)]);
    assert!(!events.iter().any(|e| matches!(e, Event::Gone { .. })));
    h.w.set_offline(false);
    h.settle();
    h.pass_time(301);
    h.settle();
    let deletes: Vec<_> = writes(&h).into_iter().filter(|(m, _)| m == "DELETE").collect();
    assert!(deletes.is_empty(), "{deletes:?}");
    assert!(h.w.rooms.contains_key("abc123") && !server_room(&h, "abc123").gone);
    assert!(removals_done(&h.take()).is_empty());

    // The network cut: tried once and said offline; then, while it waits, said so without asking.
    let (mut h, down) = cuttable(vec![moderated("abc123")]);
    h.settle();
    h.take();
    down.store(true, Ordering::SeqCst);
    remove(&mut h, "abc123", Removal::Delete);
    remove(&mut h, "abc123", Removal::Leave);
    let offline = |what| ("abc123".to_string(), what, Outcome::Offline);
    assert_eq!(removals_done(&h.take()), [offline(Removal::Delete), offline(Removal::Leave)]);
    down.store(false, Ordering::SeqCst);
    h.pass_time(301);
    h.settle();
    assert!(writes(&h).iter().all(|(m, _)| m != "DELETE"), "{:?}", writes(&h));
    assert!(!server_room(&h, "abc123").gone);
}

#[test]
fn leaving_the_open_room_drops_what_waits_for_it() {
    let mut h = harness(vec![moderated("abc123"), room("def456", 1..=2)]);
    h.open("abc123", true);
    h.settle();
    h.take();
    // While offline: a setting, a read marker and a message wait for the room; a setting for the other.
    h.w.set_offline(true);
    set(&mut h, "abc123", ChatSetting::Favorite(true));
    set(&mut h, "def456", ChatSetting::Favorite(true));
    h.job(Job::MarkRead { account: ACCOUNT.into(), room: "abc123".into(), last: 3 });
    h.job(Job::Send { account: ACCOUNT.into(), room: "abc123".into(), local: "l-1".into(), text: "Hello".into(), place: Place::default() });
    h.w.set_offline(false);
    // Left before anything else goes.
    remove(&mut h, "abc123", Removal::Leave);
    let asked = h.server().calls().len();
    let events = h.take();
    let left = events.iter().position(|e| matches!(e, Event::RemovalDone { what: Removal::Leave, outcome: Outcome::Done, .. }));
    let gone = events.iter().position(|e| matches!(e, Event::Gone { room, .. } if room == "abc123"));
    assert!(left.is_some() && left < gone, "done, then gone: {events:?}");
    assert!(server_room(&h, "abc123").gone);
    assert!(h.w.open.is_none() && h.w.poll.is_none());
    assert_eq!(h.w.pending.len(), 1, "the other room's setting only");
    assert!(!h.w.pending_read.contains_key("abc123"));
    assert!(matches!(h.w.outbox.first().map(|r| &r.state), Some(OutState::NotSent { reason: Unsent::Left, .. })));
    assert_eq!(Pending::load(&h.w.copy).len(), 1, "the copy forgot it too");
    // Nothing more is asked for it; the other room's setting goes.
    h.settle();
    h.pass_time(301);
    h.settle();
    let after: Vec<String> = h.server().calls()[asked..].iter().map(|c| c.target.clone()).filter(|t| t.contains("abc123")).collect();
    assert!(after.is_empty(), "{after:?}");
    assert_eq!(writes_to(&h, "POST", "v4/room/def456/favorite"), 1);
    assert!(h.w.pending.is_empty());
}

#[test]
fn clearing_the_history_empties_the_copy_and_reads_the_open_room_again() {
    let mut h = harness(vec![moderated("abc123")]);
    h.open("abc123", true);
    h.settle();
    h.take();
    assert_eq!(h.w.rooms.get("abc123").map(|r| r.newest), Some(3));
    remove(&mut h, "abc123", Removal::ClearHistory);
    let events = h.take();
    assert_eq!(removals_done(&events), [("abc123".to_string(), Removal::ClearHistory, Outcome::Done)]);
    assert!(!events.iter().any(|e| matches!(e, Event::Gone { .. })), "the room stays: {events:?}");
    let rec = h.w.rooms.get("abc123").cloned().unwrap();
    assert!(rec.pages.is_empty() && h.w.copy.newest_page(&rec).is_empty(), "{rec:?}");
    // The room open is read again: what the server has now, none of the messages cleared.
    h.settle();
    let events = h.take();
    let shown = events.iter().find_map(|e| match e {
        Event::Messages { room, messages, older: false, .. } if room == "abc123" => Some(ids(messages)),
        _ => None,
    });
    assert!(shown.is_some_and(|shown| !shown.iter().any(|i| (1..=3).contains(i))), "{events:?}");
}

#[test]
fn pending_settings_survive_a_restart_and_a_damaged_record_is_ignored() {
    let mut h = harness(vec![room("abc123", 1..=3), moderated("def456")]);
    h.settle();
    h.take();
    h.w.set_offline(true);
    set(&mut h, "abc123", ChatSetting::Favorite(true));
    set(&mut h, "def456", ChatSetting::Name("Renamed".into()));
    let (store, server, clock) = (h.store.clone(), h.server.clone(), h.clock.clone());
    drop(h);
    // A new worker over the same copy: it starts with the wanted values and sends them, once.
    let connect = connecting(server.as_ref().unwrap());
    let base = server.as_ref().unwrap().base.clone();
    let mut h = harness_with(store, server, connect, clock, &base, "ana");
    let started = h.take();
    assert!(
        matches!(started.first(), Some(Event::Rooms { rooms, .. })
            if rooms.iter().any(|r| r.token == "abc123" && r.favorite) && rooms.iter().any(|r| r.token == "def456" && r.name == "Renamed")),
        "{started:?}"
    );
    h.settle();
    assert_eq!(writes_to(&h, "POST", "v4/room/abc123/favorite"), 1);
    assert_eq!(writes_to(&h, "PUT", "v4/room/def456"), 1);
    assert_eq!(settings_done(&h.take()).len(), 2);
    assert!(Pending::load(&h.w.copy).is_empty());

    // The record read as hostile: only the one that is what its key says, and sound, is kept.
    let store = Store::memory();
    let who = Identity { base: "https://cloud.example".into(), user: "ana".into() };
    let (copy, _) = Copy::open(store.clone(), &who).unwrap();
    let record = json!({
        "abc123/favorite": {"room": "abc123", "setting": {"favorite": true}},
        "def456/favorite": {"room": "ghi789", "setting": {"favorite": true}},
        "def456/name": {"room": "def456", "setting": {"favorite": true}},
        "def456/notify": {"room": "def456", "setting": {"notify": "loud"}},
        "../x/favorite": {"room": "../x", "setting": {"favorite": true}},
        "ghi789/name": {"room": "ghi789", "setting": {"name": "two\nlines"}},
        "ghi789/mute": {"room": "ghi789", "setting": {"muteUntil": 4_102_444_800_i64}},
        "ghi789": {"room": "ghi789", "setting": "read"},
        "ghi789/read": "read",
    });
    copy.write(&[("pending-settings.json".into(), serde_json::to_vec(&record).unwrap())]).unwrap();
    let p = Pending::load(&copy);
    assert_eq!(p.len(), 1);
    let mut rooms = vec![TalkRoom { token: "abc123".into(), ..TalkRoom::default() }, TalkRoom { token: "def456".into(), ..TalkRoom::default() }];
    p.overlay(&mut rooms);
    assert!(rooms[0].favorite && !rooms[1].favorite);
    // More than can wait: the first MAX_PENDING only.
    let many: serde_json::Map<String, serde_json::Value> =
        (0..MAX_PENDING + 5).map(|i| (format!("room{i}/favorite"), json!({"room": format!("room{i}"), "setting": {"favorite": true}}))).collect();
    copy.write(&[("pending-settings.json".into(), serde_json::to_vec(&many).unwrap())]).unwrap();
    assert_eq!(Pending::load(&copy).len(), MAX_PENDING);
    // Not JSON at all: nothing waits, and a worker starts over it.
    copy.write(&[("pending-settings.json".into(), b"{not json".to_vec())]).unwrap();
    assert!(Pending::load(&copy).is_empty());
    let nobody: Connect = Arc::new(|| None);
    let h = harness_with(store, None, nobody, Moved::new(), "https://cloud.example", "ana");
    assert!(h.w.pending.is_empty());
}

#[test]
fn a_setting_logs_neither_name_nor_token() {
    const TOKEN: &str = "zq7x9k2mlog";
    let tap = crate::fakes::logs::tap(|l| l.contains("zq7x9k2mlog") || l.contains("Zebrafish") || (l.contains("talk:") && l.contains("setting")));
    let mut h = harness(vec![ChatRoom::new(TOKEN, "Zebrafish plans", 2)]);
    h.settle();
    // Refused (not a moderator), done, waiting then sent; removals refused, offline and done.
    set(&mut h, TOKEN, ChatSetting::Name("Zebrafish secrets".into()));
    set(&mut h, TOKEN, ChatSetting::Favorite(true));
    h.w.set_offline(true);
    set(&mut h, TOKEN, ChatSetting::Archived(true));
    remove(&mut h, TOKEN, Removal::Delete);
    h.w.set_offline(false);
    h.settle();
    remove(&mut h, TOKEN, Removal::Delete);
    remove(&mut h, TOKEN, Removal::Leave);
    let lines = tap.lines();
    assert!(lines.iter().any(|l| l.contains("setting")), "the worker says what came of a setting: {lines:?}");
    let told: Vec<&String> = lines.iter().filter(|l| l.contains(TOKEN) || l.contains("Zebrafish")).collect();
    assert!(told.is_empty(), "{told:?}");
    let events = h.take();
    assert_eq!(removals_done(&events).len(), 3, "{events:?}");
}
