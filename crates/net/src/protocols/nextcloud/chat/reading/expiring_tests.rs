// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message whose time is past goes from the copy: online or not, at the start too, with the
//! list's last message and what the others quote of it; a copy of before still opens.

use std::sync::Arc;
use std::time::Duration;

use quatrelle_model::pim::talk::{Event, Job, MAX_KEPT};
use quatrelle_model::pim::teams::ChatMessage;
use quatrelle_store::Store;
use serde_json::{Value, json};

use super::super::store::{Copy, Identity, RoomRecord};
use super::super::worker::Clock;
use super::super::worker_tests::{ACCOUNT, Harness, connecting, harness, harness_with, ids, news_in};
use crate::fake_nextcloud::{ChatRoom, FakeHit, Message};

/// The harness's clock at its start.
const NOW: i64 = 1_793_000_000;

/// Message `id`, written a while ago, gone `secs` seconds from the start (0: never).
fn lasting(id: i64, secs: i64) -> Message {
    let expires = if secs == 0 { 0 } else { NOW + secs };
    Message { timestamp: NOW - 100_000 + id, expires, ..Message::said(id, "bob", &format!("m{id}")) }
}

fn opened(messages: Vec<Message>) -> Harness {
    let mut h = harness(vec![ChatRoom { messages, ..ChatRoom::new("abc123", "Budget", 2) }]);
    h.open("abc123", true);
    h.settle();
    h
}

/// The messages of the room on the disk.
fn on_disk(copy: &Copy) -> Vec<ChatMessage> {
    copy.before(&copy.room("abc123").unwrap(), i64::MAX, MAX_KEPT)
}

fn kept(h: &Harness) -> Vec<i64> {
    ids(&on_disk(&h.w.copy))
}

fn last_line(h: &Harness) -> Option<String> {
    h.w.copy.room("abc123").unwrap().room.preview.map(|p| p.text)
}

fn chat_reads(h: &Harness) -> usize {
    h.routes_matching("/chat/abc123").len()
}

/// A room's messages told (not as news).
fn told(events: &[Event]) -> Vec<Vec<i64>> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Messages { room, messages, .. } if room == "abc123" => Some(ids(messages)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_message_goes_from_the_copy_when_its_time_comes_online_or_not() {
    let mut h = opened(vec![lasting(1, 0), lasting(2, 60), lasting(3, 90)]);
    assert_eq!((kept(&h), last_line(&h).as_deref()), (vec![1, 2, 3], Some("m3")));
    h.take();
    h.advance(59);
    h.w.work();
    assert_eq!(kept(&h), [1, 2, 3], "not a second early");
    h.advance(1);
    h.w.work();
    assert_eq!(kept(&h), [1, 3]);
    h.w.set_offline(true);
    h.advance(30);
    h.w.work();
    assert_eq!((kept(&h), last_line(&h)), (vec![1], None), "offline too, and the list's last line with it");
    assert!(news_in(&h.take(), "abc123").is_empty());
    assert_eq!(h.w.rooms.get("abc123").map(|r| r.newest), Some(3), "the reading goes on from where it was");
}

#[test]
fn what_expired_while_quatrelle_was_closed_is_not_told_at_the_start() {
    let h = opened(vec![lasting(1, 0), lasting(2, 60), lasting(3, 60)]);
    h.advance(3_600);
    let base = h.server().base.clone();
    // No sign-in: the disk alone speaks.
    let h = harness_with(h.store.clone(), h.server.clone(), Arc::new(|| None), h.clock.clone(), &base, "ana");
    let events = h.take();
    assert_eq!(told(&events), [vec![1]], "{events:?}");
    assert!(matches!(&events[0], Event::Rooms { rooms, .. } if rooms.len() == 1 && rooms[0].preview.is_none()), "{events:?}");
    assert_eq!(kept(&h), [1]);
}

#[test]
fn an_answer_keeps_nothing_of_the_message_it_quotes_once_that_one_has_expired() {
    let mut answer = lasting(2, 0);
    answer.parent =
        json!({"id": 1, "timestamp": NOW - 200_000, "message": "a secret", "actorType": "users", "actorId": "bob", "expirationTimestamp": NOW + 60});
    let mut h = opened(vec![answer]);
    let line = |h: &Harness| on_disk(&h.w.copy)[0].quoted.clone().map(|q| (q.id, q.line, q.deleted)).unwrap();
    assert_eq!(line(&h), ("1".into(), "a secret".into(), false));
    h.w.set_offline(true);
    h.advance(60);
    h.w.work();
    assert_eq!(line(&h), ("1".into(), String::new(), true));
}

/// A copy written before the end of a message was read: it has no such field.
#[test]
fn a_copy_of_before_still_opens_and_learns_the_ends_when_its_room_does() {
    let without = |v: &mut Value| {
        let text = v.to_string();
        assert!(!text.contains("expires"), "nothing is written for a message that lasts: {text}");
    };
    let h = harness(vec![ChatRoom { messages: vec![lasting(1, 0), lasting(2, 60)], ..ChatRoom::new("abc123", "Budget", 2) }]);
    let (server, clock, base) = (h.server.clone(), h.clock.clone(), h.server().base.clone());
    let store = Store::memory();
    let (copy, _) = Copy::open(store.clone(), &Identity { base: base.clone(), user: "ana".into() }).unwrap();
    let room = quatrelle_model::pim::talk::TalkRoom { token: "abc123".into(), name: "Budget".into(), ..Default::default() };
    let mut record = serde_json::to_value(RoomRecord { newest: 2, ..RoomRecord::new(room) }).unwrap();
    record["pages"] = json!([{"key": 0, "first": 1, "count": 2}]);
    let mut page: Value = [1, 2]
        .map(|id| serde_json::to_value(ChatMessage { id: format!("{id}"), chat: "abc123".into(), ..Default::default() }).unwrap())
        .to_vec()
        .into();
    without(&mut record);
    without(&mut page);
    let bytes = |v: &Value| serde_json::to_vec(v).unwrap();
    copy.write(&[("rooms/abc123.json".into(), bytes(&record)), ("msgs/abc123/0.json".into(), bytes(&page))]).unwrap();
    let connect = connecting(server.as_ref().unwrap());
    let mut h = harness_with(store, server, connect, clock, &base, "ana");
    assert_eq!(told(&h.take()), [vec![1, 2]]);
    // Its room opened: the newest page is read once more, and says what lasts.
    h.open("abc123", true);
    h.settle();
    assert_eq!(kept(&h), [1, 2]);
    h.w.set_offline(true);
    h.advance(60);
    h.w.work();
    assert_eq!(kept(&h), [1]);
}

/// The copy had only messages that expired: the room open is read again, and shows what is left
/// before them on the server.
#[test]
fn a_room_left_empty_is_read_again_without_news() {
    let mut messages: Vec<Message> = (1..=30).map(|id| lasting(id, 0)).collect();
    messages.extend((31..=150).map(|id| lasting(id, 60)));
    let mut h = opened(messages);
    assert_eq!(kept(&h), (51..=150).collect::<Vec<i64>>());
    h.take();
    h.server().data.lock().unwrap().chat.rooms[0].messages.truncate(30);
    h.advance(61);
    h.settle();
    let events = h.take();
    assert_eq!(kept(&h), (1..=30).collect::<Vec<i64>>());
    assert_eq!(told(&events), [(1..=30).collect::<Vec<i64>>()], "{events:?}");
    assert!(news_in(&events, "abc123").is_empty());
}

/// This computer's clock ahead of the server's: what the server still gives isn't kept, told as
/// news, nor asked for again and again.
#[test]
fn a_server_that_still_gives_what_expired_here_is_not_asked_for_ever() {
    let mut h = opened(vec![lasting(1, 60), lasting(2, 60)]);
    h.advance(61);
    h.settle();
    assert_eq!(kept(&h), Vec::<i64>::new());
    h.take();
    let asked = chat_reads(&h);
    for _ in 0..10 {
        h.w.work();
    }
    assert_eq!(chat_reads(&h), asked);
    let mut late = lasting(3, 62);
    late.timestamp = NOW + 61;
    h.server().data.lock().unwrap().chat.rooms[0].messages.push(late);
    h.advance(31);
    h.settle();
    assert!(news_in(&h.take(), "abc123").is_empty(), "expired before it came");
    assert_eq!(kept(&h), Vec::<i64>::new());
}

/// The server's answers dated by `date` of this computer's time.
fn dated(h: &Harness, date: impl Fn(i64) -> i64 + Send + Sync + 'static) {
    let clock = h.clock.clone();
    h.server().data.lock().unwrap().dated_by = Some(Box::new(move || date(clock.unix())));
}

/// `opened`, the server's clock `ahead` of this computer's.
fn opened_with_clocks(messages: Vec<Message>, ahead: i64) -> Harness {
    let mut h = harness(vec![ChatRoom { messages, ..ChatRoom::new("abc123", "Budget", 2) }]);
    dated(&h, move |now| now + ahead);
    h.open("abc123", true);
    h.settle();
    h
}

fn said_ahead(events: &[Event]) -> Vec<i64> {
    events.iter().filter_map(|e| if let Event::ServerTime { ahead, .. } = e { Some(*ahead) } else { None }).collect()
}

/// This computer is an hour ahead: a message the server keeps for a minute more, over by the clock
/// here, is kept and told, and goes a minute later. The engine hears of the clock first.
#[test]
fn an_end_is_by_the_servers_clock_when_this_one_is_ahead() {
    let mut h = opened_with_clocks(vec![lasting(1, 0), lasting(2, 60 - 3_600)], -3_600);
    assert_eq!(kept(&h), [1, 2]);
    let events = h.take();
    assert_eq!((said_ahead(&events), told(&events)), (vec![-3_600], vec![vec![1, 2]]), "{events:?}");
    let at = |f: fn(&Event) -> bool| events.iter().position(f);
    assert!(at(|e| matches!(e, Event::ServerTime { .. })) < at(|e| matches!(e, Event::Rooms { .. })));
    h.w.set_offline(true);
    h.advance(59);
    h.w.work();
    assert_eq!(kept(&h), [1, 2]);
    h.advance(1);
    h.w.work();
    assert_eq!(kept(&h), [1]);
}

#[test]
fn an_end_is_by_the_servers_clock_when_this_one_is_behind() {
    let h = opened_with_clocks(vec![lasting(1, 0), lasting(2, 60)], 3_600);
    assert_eq!(kept(&h), [1]);
}

/// The next start, without the server, goes by what was known: a clock ahead loses nothing early.
#[test]
fn how_far_the_clocks_are_is_known_at_the_next_start() {
    let h = opened_with_clocks(vec![lasting(1, 0), lasting(2, 60 - 3_600)], -3_600);
    let base = h.server().base.clone();
    let h = harness_with(h.store.clone(), h.server.clone(), Arc::new(|| None), h.clock.clone(), &base, "ana");
    let events = h.take();
    assert_eq!((said_ahead(&events), told(&events)), (vec![-3_600], vec![vec![1, 2]]), "{events:?}");
    // A damaged record, or one that says more than is believed, says nothing.
    for bytes in ["\"soon\"", "9223372036854775807", "-86401", "{"] {
        h.w.copy.write(&[("clock.json".into(), bytes.as_bytes().to_vec())]).unwrap();
        let h = harness_with(h.store.clone(), h.server.clone(), Arc::new(|| None), h.clock.clone(), &base, "ana");
        assert_eq!(said_ahead(&h.take()), Vec::<i64>::new(), "{bytes}");
    }
}

/// This computer was an hour behind, then put right while Quatrelle was closed: the lead kept takes
/// nothing out of the copy before the server says it again, and it doesn't.
#[test]
fn a_lead_kept_from_before_loses_nothing_at_the_next_start() {
    let h = opened_with_clocks(vec![lasting(1, 0), lasting(2, 3_600 + 1_800)], 3_600);
    assert_eq!((kept(&h), h.w.copy.ahead()), (vec![1, 2], 3_600));
    h.clock.sleep(3_600);
    let base = h.server().base.clone();
    let mut h = harness_with(h.store.clone(), h.server.clone(), connecting(h.server.as_ref().unwrap()), h.clock.clone(), &base, "ana");
    let events = h.take();
    assert_eq!((kept(&h), told(&events), said_ahead(&events)), (vec![1, 2], vec![vec![1, 2]], vec![]));
    h.w.expiring();
    h.settle();
    assert_eq!((kept(&h), said_ahead(&h.take())), (vec![1, 2], vec![]));
    h.w.set_offline(true);
    h.pass_time(1_800);
    assert_eq!(kept(&h), [1], "at its end");
}

/// The lead still true: the first answer says it, and it counts from then on.
#[test]
fn a_lead_the_server_says_again_counts() {
    let h = opened_with_clocks(vec![lasting(1, 0), lasting(2, 3_600 + 60)], 3_600);
    h.advance(60);
    let (base, server) = (h.server().base.clone(), h.server.clone());
    let mut h = harness_with(h.store.clone(), server.clone(), connecting(server.as_ref().unwrap()), h.clock.clone(), &base, "ana");
    dated(&h, |now| now + 3_600);
    assert_eq!(kept(&h), [1, 2], "over by the server's clock alone, which hasn't said it");
    h.settle();
    assert_eq!((kept(&h), said_ahead(&h.take())), (vec![1], vec![3_600]));
}

/// A server half a second ahead says 0, then 1, then 0: nothing is written nor told for it.
#[test]
fn a_clock_a_second_off_by_turns_is_neither_written_nor_told() {
    let mut h = opened(vec![lasting(1, 0)]);
    h.take();
    let turn = std::sync::atomic::AtomicI64::new(0);
    dated(&h, move |now| now + turn.fetch_add(1, std::sync::atomic::Ordering::SeqCst) % 2);
    for _ in 0..10 {
        h.advance(31);
        h.settle();
    }
    assert_eq!((said_ahead(&h.take()), h.w.copy.ahead()), (vec![], 0));
    // Three seconds are a clock that was moved.
    dated(&h, |now| now + 3);
    h.advance(31);
    h.settle();
    assert_eq!((said_ahead(&h.take()), h.w.copy.ahead()), (vec![3], 3));
}

/// A date a day and more away is a server's or a proxy's mistake, or a way to have every message
/// lost: not believed.
#[test]
fn an_absurd_date_ends_nothing() {
    for ahead in [86_401, -86_401, 1_000_000_000, -NOW] {
        let mut h = opened_with_clocks(vec![lasting(1, 0), lasting(2, 60)], ahead);
        assert_eq!((kept(&h), said_ahead(&h.take())), (vec![1, 2], vec![]), "{ahead}");
        h.advance(60);
        h.w.work();
        assert_eq!(kept(&h), [1], "{ahead}");
    }
}

/// Messages that last among others that don't leave pages of one message: they stay few enough
/// for the record to be read back whole, the newest last.
#[test]
fn pages_left_nearly_empty_stay_bounded_and_keep_the_newest() {
    let (copy, _) = Copy::open(Store::memory(), &Identity { base: "https://c.example.org".into(), user: "ana".into() }).unwrap();
    let mut rec = RoomRecord::new(quatrelle_model::pim::talk::TalkRoom { token: "abc123".into(), ..Default::default() });
    let message =
        |id: i64| ChatMessage { id: id.to_string(), chat: "abc123".into(), expires: (id % 100 != 0).then_some(NOW * 1000), ..Default::default() };
    for round in 0..3 {
        copy.append(&mut rec, (round * 4_000 + 1..=(round + 1) * 4_000).map(message).collect()).unwrap();
        copy.expire(&mut rec, NOW).unwrap();
    }
    let back = copy.room("abc123").unwrap();
    assert_eq!(back, rec, "read back whole");
    let ids = ids(&copy.before(&back, i64::MAX, MAX_KEPT));
    assert_eq!(ids.last(), Some(&12_000));
    assert!(ids.len() >= 40 && ids.iter().all(|id| id % 100 == 0), "{ids:?}");
    // The history before them: no more pages than the record can say.
    let older: Vec<ChatMessage> = (1..=ids[0] - 1).map(|id| ChatMessage { expires: None, ..message(id) }).collect();
    copy.prepend(&mut rec, older).unwrap();
    assert_eq!(copy.room("abc123").unwrap(), rec);
}

#[test]
fn a_change_of_a_message_that_doesnt_say_its_end_keeps_the_one_known() {
    let mut h = opened(vec![lasting(1, 0), lasting(2, 60)]);
    let mut changed = on_disk(&h.w.copy)[1].clone();
    (changed.expires, changed.edited) = (None, Some(NOW * 1000));
    h.w.keep_changes("abc123", &[changed]);
    h.w.set_offline(true);
    h.advance(60);
    h.w.work();
    assert_eq!(kept(&h), [1]);
}

#[test]
fn the_worker_wakes_for_the_next_end_even_when_the_server_asked_to_wait() {
    let mut h = opened(vec![lasting(1, 0), lasting(2, 10)]);
    h.w.blocked_until = h.w.now() + Duration::from_secs(300);
    assert_eq!(h.w.work(), Duration::from_secs(10));
}

#[test]
fn a_search_result_the_copy_has_carries_its_end() {
    let mut h = opened(vec![lasting(1, 0), lasting(2, 60)]);
    for id in [1, 2, 900] {
        h.server().add_hit(FakeHit { token: "abc123".into(), message: id, title: "Budget".into(), subline: format!("m{id}"), ..Default::default() });
    }
    h.take();
    h.job(Job::Search { account: ACCOUNT.into(), ask: 1, term: "budget".into(), here: None, cursor: None });
    let events = h.take();
    let Some(Event::Found { hits, .. }) = events.iter().find(|e| matches!(e, Event::Found { .. })) else { panic!("{events:?}") };
    assert_eq!(hits.iter().map(|x| (x.message, x.expires)).collect::<Vec<_>>(), [(1, None), (2, Some((NOW + 60) * 1000)), (900, None)]);
}
