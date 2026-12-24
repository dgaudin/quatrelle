// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the Talk worker over the fake server. The worker is driven by hand, its clock a
//! number the test moves: nothing here sleeps, and the delays are the ones the worker computes.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use quatrelle_model::job::Secret;
use quatrelle_model::pim::talk::{Event, Job, Place, TalkInvitation};
use quatrelle_model::pim::teams::{OutState, Status, Unsent};
use quatrelle_store::Store;

use super::files::Tries;
use super::outbox::MAX_OUTBOX;
use super::store::{Copy, Identity, Opened, account_name};
use super::worker::{Clock, Connect, Deps, Emit, Msg, Timing, Worker};
use super::*;
use crate::fake_nextcloud::{self, APP_PASSWORD, Chat, ChatRoom, Data, Invitation, LOGIN, Message, Server};

pub(super) const ACCOUNT: &str = "acc-1";

/// A clock the test moves: the monotonic time and the wall clock, apart.
pub(super) struct Moved(pub(super) Mutex<(Duration, i64)>);

impl Moved {
    pub(super) fn new() -> Arc<Moved> {
        Arc::new(Moved(Mutex::new((Duration::from_secs(1_000), 1_793_000_000))))
    }

    /// Both clocks go on.
    pub(super) fn advance(&self, secs: u64) {
        let mut t = self.0.lock().unwrap();
        t.0 += Duration::from_secs(secs);
        t.1 += i64::try_from(secs).unwrap();
    }

    /// The wall clock alone jumps: the computer slept.
    pub(super) fn sleep(&self, secs: i64) {
        self.0.lock().unwrap().1 += secs;
    }
}

impl Clock for Moved {
    fn now(&self) -> Duration {
        self.0.lock().unwrap().0
    }

    fn unix(&self) -> i64 {
        self.0.lock().unwrap().1
    }
}

pub(super) struct Harness {
    pub(super) w: Worker,
    pub(super) rx: Receiver<Msg>,
    pub(super) events: Arc<Mutex<Vec<Event>>>,
    pub(super) clock: Arc<Moved>,
    pub(super) server: Option<Arc<Server>>,
    pub(super) store: Store,
}

fn timing() -> Timing {
    Timing { wait: 0, push_slice: Duration::from_millis(20), push_open: Duration::from_secs(2), ..Timing::default() }
}

pub(super) fn serving(rooms: Vec<ChatRoom>) -> Arc<Server> {
    Arc::new(fake_nextcloud::serve(Data { chat: Chat { caps: true, rooms, ..Chat::default() }, ..Data::default() }))
}

pub(super) fn connecting(server: &Arc<Server>) -> Connect {
    let base = server.base.clone();
    Arc::new(move || Some(Nextcloud::on(&base).with_app_password(LOGIN, Secret::from(APP_PASSWORD))))
}

pub(super) fn harness_with(store: Store, server: Option<Arc<Server>>, connect: Connect, clock: Arc<Moved>, base: &str, user: &str) -> Harness {
    harness_after(store, server, connect, clock, (base, user), Tries::default())
}

/// A worker that comes after others, which left these shares.
pub(super) fn harness_after(
    store: Store,
    server: Option<Arc<Server>>,
    connect: Connect,
    clock: Arc<Moved>,
    (base, user): (&str, &str),
    tries: Tries,
) -> Harness {
    let events: Arc<Mutex<Vec<Event>>> = Arc::default();
    let sink = events.clone();
    let emit: Emit = Arc::new(move |e| sink.lock().unwrap().push(e));
    if let Some(server) = &server {
        let now = clock.clone();
        server.data.lock().unwrap().dated_by = Some(Box::new(move || now.unix()));
    }
    let (tx, rx) = mpsc::channel();
    let d = Deps { store: store.clone(), emit, connect, clock: clock.clone(), timing: timing(), files_dir: None, tries };
    let (w, _) = Worker::new(d, ACCOUNT, base, user, tx).unwrap();
    let mut h = Harness { w, rx, events, clock, server, store };
    h.w.begin();
    h
}

pub(super) fn harness(rooms: Vec<ChatRoom>) -> Harness {
    let server = serving(rooms);
    let connect = connecting(&server);
    let base = server.base.clone();
    harness_with(Store::memory(), Some(server), connect, Moved::new(), &base, "ana")
}

impl Harness {
    pub(super) fn server(&self) -> &Server {
        self.server.as_ref().unwrap()
    }

    /// Do what is due, and hear what the waits answer, until nothing is left.
    pub(super) fn settle(&mut self) {
        for _ in 0..60 {
            self.w.work();
            let mut heard = false;
            while let Ok(m) = self.rx.try_recv() {
                heard |= self.w.hear(m);
            }
            // A wait, or Client Push's channel opening: what it says first.
            if self.w.waiting() || self.w.push_opening() {
                let m = self.rx.recv_timeout(Duration::from_secs(5)).expect("a wait ended");
                self.w.hear(m);
                heard = true;
            }
            if !heard && !self.w.waiting() && !self.w.push_opening() {
                // One more look: a job just heard may have left work.
                self.w.work();
                return;
            }
        }
        panic!("the worker never settled");
    }

    pub(super) fn job(&mut self, job: Job) {
        assert!(self.w.job(job));
    }

    /// What the threads of the previews say, heard by the worker, until `wanted` is told (or
    /// a minute goes by): the event.
    pub(super) fn hear_until(&mut self, wanted: impl Fn(&Event) -> bool) -> Event {
        for _ in 0..6_000 {
            {
                let mut events = self.events.lock().unwrap();
                if let Some(i) = events.iter().position(&wanted) {
                    return events.remove(i);
                }
            }
            if let Ok(m) = self.rx.recv_timeout(Duration::from_millis(10)) {
                self.w.hear(m);
            }
        }
        panic!("the event never came");
    }

    /// Whatever the threads said so far, heard by the worker (waiting a moment for the last).
    pub(super) fn hear_all(&mut self, wait: Duration) {
        while let Ok(m) = self.rx.recv_timeout(wait) {
            self.w.hear(m);
        }
    }

    pub(super) fn take(&self) -> Vec<Event> {
        std::mem::take(&mut *self.events.lock().unwrap())
    }

    /// What was told, but who is in the room open (the participants are read after the messages).
    pub(super) fn take_but_people(&self) -> Vec<Event> {
        self.take().into_iter().filter(|e| !matches!(e, Event::People { .. })).collect()
    }

    pub(super) fn calls(&self) -> usize {
        self.server().calls().len()
    }

    pub(super) fn routes_matching(&self, what: &str) -> Vec<String> {
        self.server().routes().into_iter().filter(|r| r.contains(what)).collect()
    }

    pub(super) fn advance(&self, secs: u64) {
        self.clock.advance(secs);
    }

    /// Time goes by as the loop sees it: a turn at least every minute (a longer jump would be
    /// taken for the computer sleeping).
    pub(super) fn pass_time(&mut self, secs: u64) {
        let mut left = secs;
        while left > 0 {
            let step = left.min(60);
            self.advance(step);
            self.w.work();
            left -= step;
        }
    }

    pub(super) fn open(&mut self, token: &str, focused: bool) {
        self.job(Job::Open { account: ACCOUNT.into(), room: Some(token.into()), focused });
    }

    fn add(&self, token: &str, id: i64, text: &str) {
        let mut data = self.server().data.lock().unwrap();
        data.chat.rooms.iter_mut().find(|r| r.token == token).unwrap().messages.push(Message::said(id, "bob", text));
    }
}

pub(super) fn room(token: &str, ids: std::ops::RangeInclusive<i64>) -> ChatRoom {
    ChatRoom { messages: ids.map(|i| Message::said(i, "bob", &format!("m{i}"))).collect(), ..ChatRoom::new(token, "Budget", 2) }
}

pub(super) fn news_in(events: &[Event], token: &str) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::News { room, messages, .. } if room == token => Some(messages.iter().map(|m| m.id.clone())),
            _ => None,
        })
        .flatten()
        .collect()
}

pub(super) fn ids(messages: &[quatrelle_model::pim::teams::ChatMessage]) -> Vec<i64> {
    messages.iter().map(|m| m.id.parse().unwrap()).collect()
}

#[test]
fn starts_from_its_copy_then_lists() {
    let mut h = harness(vec![room("abc123", 1..=3)]);
    h.open("abc123", true);
    h.settle();
    h.take();
    let (store, server, clock) = (h.store.clone(), h.server.clone(), h.clock.clone());
    let before = h.calls();
    // A new worker over the same copy: the disk is told before a request is made.
    let connect = connecting(server.as_ref().unwrap());
    let base = server.as_ref().unwrap().base.clone();
    let mut h = harness_with(store, server, connect, clock, &base, "ana");
    let events = h.take();
    assert!(matches!(&events[0], Event::Rooms { full: true, rooms, .. } if rooms.len() == 1), "{events:?}");
    assert!(
        matches!(&events[1], Event::Messages { room, messages, older: false, .. } if room == "abc123" && ids(messages) == [1, 2, 3]),
        "{events:?}"
    );
    assert_eq!(h.calls(), before, "nothing asked yet");
    h.settle();
    let events = h.take();
    let at = |f: fn(&Event) -> bool| events.iter().position(f);
    assert!(at(|e| matches!(e, Event::Rooms { full: true, .. })) < at(|e| matches!(e, Event::Status { status: Status::UpToDate, .. })), "{events:?}");
    assert!(h.calls() > before);
}

#[test]
fn the_first_listing_is_not_news() {
    let mut h = harness(vec![room("abc123", 1..=3), room("def456", 1..=2)]);
    h.settle();
    let events = h.take();
    assert!(events.iter().any(|e| matches!(e, Event::Rooms { full: true, rooms, .. } if rooms.len() == 2)), "{events:?}");
    assert!(events.iter().any(|e| matches!(e, Event::Status { status: Status::UpToDate, .. })));
    assert!(!events.iter().any(|e| matches!(e, Event::News { .. })), "{events:?}");
    assert!(h.routes_matching("/chat/").is_empty(), "no message was read: {:?}", h.server().routes());
}

#[test]
fn a_new_message_in_another_room_is_news_once() {
    let mut h = harness(vec![room("abc123", 1..=3), room("def456", 1..=2)]);
    h.settle();
    h.take();
    h.add("def456", 50, "Hello you");
    h.advance(31);
    h.settle();
    let events = h.take();
    assert_eq!(news_in(&events, "def456"), ["50"], "{events:?}");
    assert!(news_in(&events, "abc123").is_empty());
    // The list is read again, the message isn't told twice.
    h.advance(31);
    h.settle();
    h.pass_time(301);
    h.settle();
    assert!(news_in(&h.take(), "def456").is_empty());
}

#[test]
fn the_open_room_gets_its_messages_by_waiting() {
    let mut h = harness(vec![room("abc123", 1..=3)]);
    h.settle();
    h.take();
    h.open("abc123", true);
    h.settle();
    let events = h.take_but_people();
    assert!(
        matches!(events.last(), Some(Event::Messages { messages, older: false, more_before: false, .. }) if ids(messages) == [1, 2, 3]),
        "{events:?}"
    );
    // The wait was made: toward what comes next, and it never shows the user as online (the
    // heartbeat does, and the user's own status stays theirs).
    let waits: Vec<_> = h.server().calls().into_iter().filter(|c| c.target.contains("lookIntoFuture=1")).collect();
    assert!(!waits.is_empty() && waits[0].target.contains("lastKnownMessageId=3") && waits[0].target.contains("noStatusUpdate=1"), "{waits:?}");
    h.add("abc123", 4, "Now");
    h.advance(2);
    h.settle();
    assert_eq!(news_in(&h.take(), "abc123"), ["4"]);
    // The window lost the focus: the waits are the same.
    h.open("abc123", false);
    h.add("abc123", 5, "Later");
    h.advance(2);
    h.settle();
    assert_eq!(news_in(&h.take(), "abc123"), ["5"]);
    let last_wait = h.server().calls().into_iter().rev().find(|c| c.target.contains("lookIntoFuture=1") && c.target.contains("lastKnownMessageId=5"));
    assert!(last_wait.is_some_and(|c| c.target.contains("noStatusUpdate=1")));
}

fn react(h: &Harness, id: i64) {
    let mut m = Message::said(id, "bob", "\u{1F600}");
    m.system = "reaction".into();
    let mut data = h.server().data.lock().unwrap();
    data.chat.rooms.iter_mut().find(|r| r.token == "abc123").unwrap().messages.push(m);
}

#[test]
fn a_reaction_is_not_a_line_of_its_own() {
    let mut h = harness(vec![room("abc123", 1..=1)]);
    h.settle();
    react(&h, 2);
    h.take();
    h.open("abc123", true);
    h.settle();
    let events = h.take_but_people();
    assert!(matches!(events.last(), Some(Event::Messages { messages, .. }) if ids(messages) == [1]), "{events:?}");
    // The copy goes on from the reaction: the next ask is after it.
    let waits: Vec<_> = h.server().calls().into_iter().filter(|c| c.target.contains("lookIntoFuture=1")).collect();
    assert!(waits.last().is_some_and(|c| c.target.contains("lastKnownMessageId=2")), "{waits:?}");
    // One that comes later is no news either, and the copy moves on.
    react(&h, 3);
    h.advance(2);
    h.settle();
    assert!(news_in(&h.take(), "abc123").is_empty());
    let waits: Vec<_> = h.server().calls().into_iter().filter(|c| c.target.contains("lookIntoFuture=1")).collect();
    assert!(waits.last().is_some_and(|c| c.target.contains("lastKnownMessageId=3")), "{waits:?}");
}

#[test]
fn a_page_of_hidden_messages_still_moves_on() {
    let mut h = harness(vec![room("abc123", 1..=1)]);
    h.open("abc123", true);
    h.settle();
    h.take();
    for id in 2..=4 {
        react(&h, id);
    }
    h.advance(2);
    h.settle();
    assert!(news_in(&h.take(), "abc123").is_empty());
    let asked = |h: &Harness, known: i64| h.server().calls().iter().filter(|c| c.target.contains(&format!("lastKnownMessageId={known}"))).count();
    let before = asked(&h, 1);
    h.advance(2);
    h.settle();
    assert_eq!(asked(&h, 1), before, "the same page was asked again");
}

#[test]
fn older_pages_come_back_in_order() {
    let mut h = harness(vec![room("abc123", 1..=250)]);
    h.settle();
    h.open("abc123", true);
    h.settle();
    let events = h.take();
    let Some(Event::Messages { messages, more_before, .. }) = events.iter().rev().find(|e| matches!(e, Event::Messages { .. })) else {
        panic!("{events:?}")
    };
    assert_eq!((ids(messages), *more_before), ((151..=250).collect::<Vec<_>>(), true));
    let older = |h: &mut Harness, before: i64| {
        h.job(Job::Older { account: ACCOUNT.into(), room: "abc123".into(), before });
        h.settle();
        let events = h.take();
        match events.into_iter().find(|e| matches!(e, Event::Messages { older: true, .. })) {
            Some(Event::Messages { messages, more_before, .. }) => (ids(&messages), more_before),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(older(&mut h, 151), ((51..=150).collect::<Vec<_>>(), true));
    assert_eq!(older(&mut h, 51), ((1..=50).collect::<Vec<_>>(), false));
    // What is in the copy comes from it.
    let asked = h.calls();
    assert_eq!(older(&mut h, 151).0.first(), Some(&51));
    assert_eq!(h.calls(), asked, "the page was in the copy");
    // And the copy, started again, holds the last page and the pages before it, in order.
    let (copy, _) = Copy::open(h.store.clone(), &Identity { base: h.server().base.clone(), user: "ana".into() }).unwrap();
    let rec = copy.room("abc123").unwrap();
    assert_eq!((rec.kept(), rec.oldest(), rec.newest, rec.more_before), (250, 1, 250, false));
    assert!(rec.pages.windows(2).all(|p| p[0].first < p[1].first));
}

#[test]
fn nothing_is_marked_read_without_mark_read() {
    let mut h = harness(vec![room("abc123", 1..=3)]);
    h.open("abc123", true);
    h.settle();
    h.add("abc123", 4, "More");
    h.advance(31);
    h.settle();
    assert!(h.routes_matching("/read").is_empty(), "{:?}", h.server().routes());
    assert_eq!(h.server().data.lock().unwrap().chat.rooms[0].last_read, 0);
    h.job(Job::MarkRead { account: ACCOUNT.into(), room: "abc123".into(), last: 4 });
    h.settle();
    assert_eq!(h.routes_matching("/read").len(), 1);
    assert_eq!(h.server().data.lock().unwrap().chat.rooms[0].last_read, 4);
    let events = h.take();
    assert!(
        events.iter().any(|e| matches!(e, Event::Rooms { rooms, full: false, .. } if rooms[0].last_read == 4 && rooms[0].unread == 0)),
        "{events:?}"
    );
}

#[test]
fn a_lost_send_is_not_sent_twice() {
    let mut h = harness(vec![room("abc123", 1..=3)]);
    h.settle();
    h.take();
    h.server().data.lock().unwrap().chat.lose_next_send = true;
    h.job(Job::Send { account: ACCOUNT.into(), room: "abc123".into(), local: "l-1".into(), text: "Hello".into(), place: Place::default() });
    h.w.work();
    let events = h.take();
    let outboxes: Vec<_> = events.iter().filter_map(|e| if let Event::Outbox { outgoing, .. } = e { Some(outgoing.clone()) } else { None }).collect();
    assert_eq!(outboxes[0][0].state, OutState::Waiting);
    assert_eq!(outboxes[0][0].chat, "abc123@acc-1");
    assert_eq!(outboxes[1][0].state, OutState::Sending, "{outboxes:?}");
    let posted = |h: &Harness| h.routes_matching("POST /ocs/v2.php/apps/spreed/api/v1/chat/abc123").len();
    assert_eq!(posted(&h), 1);
    // The reply was lost, the message is there: nothing is sent before the wait is over, and then
    // the room is looked through first.
    h.advance(29);
    h.settle();
    assert_eq!(posted(&h), 1);
    assert!(h.take().iter().all(|e| !matches!(e, Event::Outbox { outgoing, .. } if outgoing.is_empty())));
    h.advance(2);
    h.settle();
    assert_eq!(posted(&h), 1, "found again, not sent again");
    let said = h.server().data.lock().unwrap().chat.rooms[0].messages.iter().filter(|m| m.text == "Hello").count();
    assert_eq!(said, 1);
    let events = h.take();
    assert!(events.iter().any(|e| matches!(e, Event::Outbox { outgoing, .. } if outgoing.is_empty())), "{events:?}");
    assert!(h.w.outbox.is_empty());
}

/// A message the server breaks on each time (500): the rooms are read meanwhile, those of the other rooms
/// go, and after a few tries it is told as not sent, those after it in its room going then, in their order.
/// It held everything for ever: nothing else was sent, nor read.
#[test]
fn a_message_the_server_breaks_on_holds_nothing_for_ever() {
    let mut h = harness(vec![room("abc123", 1..=3), room("def456", 11..=13), room("ghi789", 21..=23)]);
    h.open("ghi789", true);
    h.settle();
    h.server().data.lock().unwrap().chat.breaks_on = Some("\u{1F600}");
    let send = |h: &mut Harness, room: &str, local: &str, text: &str| {
        h.job(Job::Send { account: ACCOUNT.into(), room: room.into(), local: local.into(), text: text.into(), place: Place::default() });
    };
    send(&mut h, "abc123", "l-1", "Good \u{1F600}");
    send(&mut h, "abc123", "l-3", "After it");
    send(&mut h, "def456", "l-2", "Hello");
    h.settle();
    let posted = |h: &Harness, room: &str| h.routes_matching(&format!("POST /ocs/v2.php/apps/spreed/api/v1/chat/{room}")).len();
    assert_eq!((posted(&h, "abc123"), posted(&h, "def456")), (1, 1), "the other room's goes at once, its own waits behind it");
    // A second room's own trouble waits by itself too.
    send(&mut h, "def456", "l-4", "Bad \u{1F600}");
    h.settle();
    h.add("ghi789", 24, "Read meanwhile");
    h.advance(20);
    h.settle();
    let read = |h: &Harness| h.w.rooms.get("ghi789").map(|r| r.newest);
    assert_eq!(read(&h), Some(24), "the rooms are read all the same");
    for _ in 0..60 {
        h.advance(30);
        h.settle();
    }
    assert_eq!((posted(&h, "abc123"), posted(&h, "def456")), (6, 6));
    let left: Vec<_> = h.w.outbox.iter().map(|r| (r.local.clone(), r.state.clone())).collect();
    let broken = OutState::NotSent { reason: Unsent::Unconfirmed, code: Some("HTTP 500".into()) };
    assert_eq!(left, [("l-1".to_string(), broken.clone()), ("l-4".to_string(), broken)]);
    h.job(Job::Discard { account: ACCOUNT.into(), local: "l-4".into() });
    // Broken on everything, the server is down: what waits goes once it is up, however long that is.
    h.server().data.lock().unwrap().chat.breaks_on = None;
    h.server().data.lock().unwrap().next = vec![(500, String::new()); 1_000].into();
    h.job(Job::Retry { account: ACCOUNT.into(), local: "l-1".into() });
    for _ in 0..120 {
        h.advance(30);
        h.settle();
    }
    assert!(h.w.outbox[0].going(), "{:?}", h.w.outbox);
    h.server().data.lock().unwrap().next.clear();
    h.advance(301);
    h.settle();
    assert!(h.w.outbox.is_empty());
}

#[test]
fn a_message_refused_or_too_long_is_not_sent_and_says_why() {
    let mut h = harness(vec![room("abc123", 1..=3)]);
    h.settle();
    h.take();
    h.server().data.lock().unwrap().chat.max_length = 5;
    h.job(Job::Send { account: ACCOUNT.into(), room: "abc123".into(), local: "l-1".into(), text: "Much too long".into(), place: Place::default() });
    h.job(Job::Send { account: ACCOUNT.into(), room: "abc123".into(), local: "l-2".into(), text: "   ".into(), place: Place::default() });
    h.settle();
    let events = h.take();
    let all: Vec<_> =
        events.iter().filter_map(|e| if let Event::Outbox { outgoing, .. } = e { Some(outgoing.clone()) } else { None }).flatten().collect();
    assert!(all.iter().any(|o| o.local == "l-1" && matches!(o.state, OutState::NotSent { reason: Unsent::TooLong, .. })), "{all:?}");
    assert!(all.iter().any(|o| o.local == "l-2" && o.seq == 0 && matches!(o.state, OutState::NotSent { reason: Unsent::Refused, .. })), "{all:?}");
    // Taken back: it is sent again in its place, or deleted.
    h.server().data.lock().unwrap().chat.max_length = 100;
    h.job(Job::Retry { account: ACCOUNT.into(), local: "l-1".into() });
    h.job(Job::Discard { account: ACCOUNT.into(), local: "l-2".into() });
    h.settle();
    assert!(h.w.outbox.is_empty());
    assert!(h.server().data.lock().unwrap().chat.rooms[0].messages.iter().any(|m| m.text == "Much too long"));
}

/// What the outbox has no room for isn't lost: it is told as not sent until its user sends it again or
/// takes it back, whatever else goes meanwhile.
#[test]
fn what_the_outbox_cant_take_stays_until_its_user_decides() {
    let mut h = harness(vec![room("abc123", 1..=3)]);
    h.settle();
    let send = |local: &str, text: &str| Job::Send {
        account: ACCOUNT.into(),
        room: "abc123".into(),
        local: local.into(),
        text: text.into(),
        place: Place::default(),
    };
    (0..MAX_OUTBOX).for_each(|n| h.job(send(&format!("l-{n}"), "Waiting")));
    h.job(send("over", "One too many"));
    h.job(send("over-too", "And another"));
    let told = |h: &mut Harness| -> Vec<String> {
        let last = h.take().into_iter().rev().find_map(|e| if let Event::Outbox { outgoing, .. } = e { Some(outgoing) } else { None });
        last.unwrap().into_iter().filter(|o| matches!(o.state, OutState::NotSent { reason: Unsent::TooMany, .. })).map(|o| o.local).collect()
    };
    assert_eq!(told(&mut h), ["over", "over-too"]);
    // Asked again too soon: still there.
    h.job(Job::Retry { account: ACCOUNT.into(), local: "over".into() });
    assert_eq!(told(&mut h), ["over-too", "over"]);
    h.job(Job::Discard { account: ACCOUNT.into(), local: "over-too".into() });
    // A few at each turn.
    (0..MAX_OUTBOX).for_each(|_| h.settle());
    assert!(h.w.outbox.is_empty());
    assert_eq!(told(&mut h), ["over"], "the outbox emptied itself meanwhile");
    h.job(Job::Retry { account: ACCOUNT.into(), local: "over".into() });
    h.settle();
    assert_eq!(told(&mut h), [""; 0]);
    let said = |text: &str| h.server().data.lock().unwrap().chat.rooms[0].messages.iter().filter(|m| m.text == text).count();
    assert_eq!((said("One too many"), said("And another")), (1, 0));
}

/// A room can't be marked read, its lobby closed since it was read: that is let go, and the account
/// goes on, what comes in its other rooms told at once.
#[test]
fn a_mark_refused_doesnt_hold_the_account() {
    let mut h = harness(vec![room("abc123", 1..=3), room("def456", 1..=3)]);
    h.settle();
    h.take();
    h.server().data.lock().unwrap().chat.rooms[0].lobby = true;
    h.job(Job::MarkRead { account: ACCOUNT.into(), room: "abc123".into(), last: 3 });
    h.settle();
    assert!(h.w.pending_read.is_empty(), "let go");
    assert_eq!(h.w.delay, Duration::ZERO, "the account isn't held for it");
    let asked = |h: &Harness| h.server().calls().iter().filter(|c| c.method == "POST" && c.target.contains("/read")).count();
    let once = asked(&h);
    assert_eq!(once, 1);
    h.advance(400);
    h.settle();
    assert_eq!(asked(&h), once, "nor asked again");
}

#[test]
fn busy_and_offline_slow_down_without_spinning() {
    // A server that says to wait: nothing is asked before 30 seconds are over.
    let mut h = harness(vec![room("abc123", 1..=3)]);
    h.server().data.lock().unwrap().chat.busy = 1;
    h.w.work();
    let asked = h.calls();
    // Who the user is, then the list that was refused.
    assert_eq!(asked, 2);
    assert_eq!(h.w.delay, Duration::from_secs(30));
    h.job(Job::MarkRead { account: ACCOUNT.into(), room: "abc123".into(), last: 3 });
    h.advance(29);
    h.w.work();
    assert_eq!(h.calls(), asked, "nothing before 30 s");
    h.advance(1);
    h.settle();
    assert!(h.calls() > asked);
    assert_eq!(h.w.delay, Duration::ZERO, "the server answered: no more waiting");
    // What the server's own Retry-After says when it is longer, and a hostile one only so far.
    h.w.back_off(Some(900));
    assert_eq!(h.w.delay, Duration::from_secs(900));
    h.w.delay = Duration::ZERO;
    h.w.back_off(Some(u64::MAX));
    assert_eq!(h.w.delay, Duration::from_secs(3_600));

    // A network that is cut, ten turns in a row: 30, 60, 120, 240, then 300 and no more.
    let tried = Arc::new(AtomicUsize::new(0));
    let counter = tried.clone();
    let connect: Connect = Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
        Some(Nextcloud::on("http://127.0.0.1:1").with_app_password(LOGIN, Secret::from(APP_PASSWORD)))
    });
    let mut h = harness_with(Store::memory(), None, connect, Moved::new(), "https://cloud.example", "ana");
    let mut delays = Vec::new();
    for _ in 0..10 {
        let before = tried.load(Ordering::SeqCst);
        h.w.work();
        assert_eq!(tried.load(Ordering::SeqCst), before + 1, "one request per turn");
        let delay = h.w.delay;
        delays.push(delay.as_secs());
        h.pass_time(delay.as_secs() - 1);
        assert_eq!(tried.load(Ordering::SeqCst), before + 1, "nothing while it waits");
        h.advance(1);
    }
    assert_eq!(delays, [30, 60, 120, 240, 300, 300, 300, 300, 300, 300]);
    assert!(matches!(
        h.take().iter().find_map(|e| if let Event::Status { status, .. } = e { Some(status.clone()) } else { None }),
        Some(Status::Offline)
    ));
}

#[test]
fn back_from_sleep_lists_again_and_announces_once() {
    let mut h = harness(vec![room("abc123", 1..=3), room("def456", 1..=2)]);
    h.settle();
    h.take();
    h.add("def456", 60, "While you slept");
    // The computer slept an hour; the clock that counts what's elapsed barely moved.
    h.clock.sleep(3_600);
    h.advance(5);
    let before = h.calls();
    h.settle();
    assert!(h.calls() > before, "listed again at once");
    assert_eq!(news_in(&h.take(), "def456"), ["60"]);
    h.advance(31);
    h.settle();
    h.pass_time(301);
    h.settle();
    assert!(news_in(&h.take(), "def456").is_empty(), "announced once");
}

#[test]
fn a_room_that_is_gone_says_so() {
    let mut h = harness(vec![room("abc123", 1..=3), room("gone12", 1..=2)]);
    h.settle();
    h.take();
    h.server().data.lock().unwrap().chat.rooms[1].gone = true;
    h.job(Job::Send { account: ACCOUNT.into(), room: "gone12".into(), local: "l-1".into(), text: "Anyone?".into(), place: Place::default() });
    h.open("gone12", true);
    h.settle();
    let events = h.take();
    assert!(events.iter().any(|e| matches!(e, Event::Gone { room, .. } if room == "gone12")), "{events:?}");
    let last = events.iter().rev().find_map(|e| if let Event::Outbox { outgoing, .. } = e { Some(outgoing.clone()) } else { None }).unwrap();
    assert!(matches!(last[0].state, OutState::NotSent { reason: Unsent::Left, .. }), "{last:?}");
    assert!(!h.w.rooms.contains_key("gone12") && h.w.copy.room("gone12").is_none());
    // The whole list drops a room the same way.
    h.server().data.lock().unwrap().chat.rooms[0].gone = true;
    h.server().data.lock().unwrap().chat.rooms.push(room("zzz999", 1..=1));
    h.pass_time(301);
    h.settle();
    assert!(h.take().iter().any(|e| matches!(e, Event::Gone { room, .. } if room == "abc123")));
}

#[test]
fn forget_deletes_this_servers_copy_only() {
    let store = Store::memory();
    let (one, two) = (serving(vec![room("abc123", 1..=3)]), serving(vec![room("def456", 1..=3)]));
    let mut a = harness_with(store.clone(), Some(one.clone()), connecting(&one), Moved::new(), &one.base, "ana");
    let mut b = harness_with(store.clone(), Some(two.clone()), connecting(&two), Moved::new(), &two.base, "ana");
    a.open("abc123", true);
    a.settle();
    b.open("def456", true);
    b.settle();
    let (name_a, name_b) = (account_name(&one.base, "ana"), account_name(&two.base, "ana"));
    assert_ne!(name_a, name_b);
    assert!(name_a.starts_with("talk-") && name_a.len() == "talk-".len() + 16);
    let has = |name: &str| store.account_file(name, "identity.json").unwrap().is_some();
    assert!(has(&name_a) && has(&name_b));
    assert!(!a.w.job(Job::Stop { account: ACCOUNT.into(), forget: true }));
    assert!(!has(&name_a), "this copy is gone");
    assert!(has(&name_b) && b.w.copy.room("def456").is_some(), "the other is as it was");
    // Stopped without forgetting: it stays.
    assert!(!b.w.job(Job::Stop { account: ACCOUNT.into(), forget: false }));
    assert!(has(&name_b));
}

#[test]
fn a_damaged_copy_is_set_aside() {
    let t = std::env::temp_dir().join(format!("quatrelle-talk-damaged-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&t);
    let store = Store::open_packed(t.join("app"), t.join("files")).unwrap();
    let who = Identity { base: "https://cloud.example".into(), user: "ana".into() };
    let name = account_name(&who.base, &who.user);
    let (copy, opened) = Copy::open(store.clone(), &who).unwrap();
    assert_eq!(opened, Opened::New);
    copy.put_rooms(&[super::store::RoomRecord::new(quatrelle_model::pim::talk::TalkRoom { token: "abc123".into(), ..Default::default() })]).unwrap();
    drop(copy);
    // The record of whose it is, damaged: its rooms are set aside unread, and an empty copy begun.
    store.write_account_files(&name, &[("identity.json".to_string(), b"{ not json".to_vec())]).unwrap();
    let (copy, opened) = Copy::open(store.clone(), &who).unwrap();
    let Opened::SetAside(aside) = opened else { panic!("{opened:?}") };
    assert!(aside.exists() && aside.to_string_lossy().ends_with(".quatrelle.old"), "{aside:?}");
    assert!(copy.rooms().is_empty());
    // A record that is damaged, or another room's, is passed over: the rest is read.
    copy.put_rooms(&[super::store::RoomRecord::new(quatrelle_model::pim::talk::TalkRoom { token: "def456".into(), ..Default::default() })]).unwrap();
    store.write_account_files(&name, &[("rooms/abc123.json".to_string(), b"garbage".to_vec())]).unwrap();
    let rooms = copy.rooms();
    assert_eq!(rooms.len(), 1);
    assert_eq!(rooms[0].room.token, "def456");
    let _ = std::fs::remove_dir_all(&t);
}

#[test]
fn what_others_are_doing_is_never_written_to_the_disk() {
    use quatrelle_model::pim::talk::{StatusKind, TalkRoom, TalkStatus};
    use quatrelle_model::pim::teams::ChatMessage;
    let t = std::env::temp_dir().join(format!("quatrelle-talk-presence-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&t);
    let store = Store::open_packed(t.join("app"), t.join("files")).unwrap();
    let who = Identity { base: "https://cloud.example".into(), user: "ana".into() };
    let name = account_name(&who.base, &who.user);
    let (copy, _) = Copy::open(store.clone(), &who).unwrap();
    let status = TalkStatus { kind: StatusKind::Dnd, icon: "📅".into(), message: "Secret plans".into(), clear_at: 0 };
    let mut rec = super::store::RoomRecord::new(TalkRoom { token: "abc123".into(), status: Some(status.clone()), ..Default::default() });
    let on_disk = || String::from_utf8(store.account_file(&name, "rooms/abc123.json").unwrap().unwrap_or_default()).unwrap_or_default();
    let message = |id: i64| ChatMessage { id: id.to_string(), chat: "abc123".into(), ..Default::default() };
    // Each way of writing the record leaves the status out, and the one in memory keeps it.
    copy.put_rooms(std::slice::from_ref(&rec)).unwrap();
    assert!(!on_disk().contains("Secret plans"), "put_rooms: {}", on_disk());
    copy.append(&mut rec, vec![message(10), message(11)]).unwrap();
    assert!(on_disk().contains("\"newest\":11") && !on_disk().contains("Secret plans"), "append: {}", on_disk());
    copy.prepend(&mut rec, vec![message(5)]).unwrap();
    assert!(on_disk().contains("\"pages\"") && !on_disk().contains("Secret plans"), "prepend: {}", on_disk());
    assert_eq!(rec.room.status, Some(status));
    // A copy written before this was so is read without it.
    let mut old: serde_json::Value = serde_json::from_slice(&store.account_file(&name, "rooms/abc123.json").unwrap().unwrap_or_default()).unwrap();
    old["room"]["status"] = serde_json::to_value(rec.room.status.clone()).unwrap();
    let with = old.to_string();
    assert!(with.contains("Secret plans"));
    store.write_account_files(&name, &[("rooms/abc123.json".to_string(), with.into_bytes())]).unwrap();
    assert_eq!(copy.room("abc123").map(|r| r.room.status), Some(None));
    let _ = std::fs::remove_dir_all(&t);
}

#[test]
fn an_invitation_is_listed_and_answered() {
    let mut h = harness(vec![room("abc123", 1..=3)]);
    h.server().data.lock().unwrap().chat.invitations.push(Invitation {
        id: 3,
        server: "https://other.example".into(),
        room: "Plans".into(),
        inviter: "dora".into(),
        remote_token: "remote1".into(),
    });
    h.settle();
    let events = h.take();
    let invitations: Vec<TalkInvitation> =
        events.iter().find_map(|e| if let Event::Rooms { invitations, .. } = e { Some(invitations.clone()) } else { None }).unwrap();
    assert_eq!(invitations.len(), 1);
    h.job(Job::Invitation { account: ACCOUNT.into(), id: 3, accept: true });
    assert!(h.take().iter().any(|e| matches!(e, Event::Answered { id: 3, error: None, .. })));
    h.settle();
    let events = h.take();
    assert!(events.iter().any(|e| matches!(e, Event::Rooms { invitations, .. } if invitations.is_empty())), "{events:?}");
    // A room made.
    h.job(Job::Create { account: ACCOUNT.into(), ask: 7, name: "Plan B".into() });
    assert!(h.take().iter().any(|e| matches!(e, Event::Created { ask: 7, created: Ok(c), .. } if !c.token.is_empty())));
}

/// What the thread of a transfer says, waited for (it runs on its own thread).
fn heard(h: &Harness, wanted: impl Fn(&Event) -> bool) -> Event {
    for _ in 0..500 {
        let mut events = h.events.lock().unwrap();
        if let Some(i) = events.iter().position(&wanted) {
            return events.remove(i);
        }
        drop(events);
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the transfer never ended");
}

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("quatrelle-talk-files-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn with_files(token: &str) -> Harness {
    let server = Arc::new(fake_nextcloud::serve(Data {
        chat: Chat { caps: true, rooms: vec![ChatRoom::new(token, "Budget", 2)], ..Chat::default() },
        ..Data::default()
    }));
    {
        let mut data = server.data.lock().unwrap();
        data.dav.folders.insert("/Talk".into());
        data.dav.files.insert("/Talk/plan.txt".into(), "the plan".into());
    }
    let connect = connecting(&server);
    let base = server.base.clone();
    let mut h = harness_with(Store::memory(), Some(server), connect, Moved::new(), &base, "ana");
    h.settle();
    h.take();
    h
}

#[test]
fn a_shared_file_is_saved_where_asked_or_in_the_folder_for_other_apps() {
    let mut h = with_files("abc123");
    let dir = temp("download");
    h.w.d.files_dir = Some(dir.clone());
    let asked = |ask, room: &str, to: Option<String>, size| Job::Download {
        account: ACCOUNT.into(),
        ask,
        room: room.into(),
        path: "/Talk/plan.txt".into(),
        name: "../plan.txt".into(),
        to,
        size,
    };
    let download = |ask, to: Option<String>, _: &str| asked(ask, "abc123", to, Some(8));
    h.job(download(1, None, "../plan.txt"));
    let Event::Downloaded { result: Ok(at), .. } = heard(&h, |e| matches!(e, Event::Downloaded { ask: 1, .. })) else { panic!("saved") };
    assert_eq!(std::path::Path::new(&at), dir.join("plan.txt"));
    assert_eq!(std::fs::read_to_string(&at).unwrap(), "the plan");
    // Where the user chose, as it is; a place that isn't a full path is refused.
    let chosen = dir.join("mine.txt");
    h.job(download(2, Some(chosen.to_string_lossy().into_owned()), "x"));
    let Event::Downloaded { result: Ok(at), .. } = heard(&h, |e| matches!(e, Event::Downloaded { ask: 2, .. })) else { panic!("saved") };
    assert_eq!(std::path::Path::new(&at), chosen);
    h.job(download(3, Some("relative.txt".into()), "x"));
    assert!(h.take().iter().any(|e| matches!(e, Event::Downloaded { ask: 3, result: Err(_), .. })));
    // A size said past the cap isn't asked for; a room not listed is gone.
    h.job(asked(4, "abc123", None, Some(MAX_DOWNLOAD + 1)));
    assert!(h.take().iter().any(|e| matches!(e, Event::Downloaded { ask: 4, result: Err(w), .. } if w.contains("bigger"))));
    h.job(asked(5, "nope1234", None, None));
    assert!(h.take().iter().any(|e| matches!(e, Event::Downloaded { ask: 5, result: Err(_), .. })));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_local_file_is_put_and_shared_through_the_worker() {
    let mut h = with_files("abc123");
    let dir = temp("attach");
    let file = dir.join("notes.txt");
    std::fs::write(&file, "notes").unwrap();
    h.job(Job::Attach { account: ACCOUNT.into(), room: "abc123".into(), ask: 9, file: file.to_string_lossy().into_owned(), place: Place::default() });
    let Event::Attached { error, .. } = heard(&h, |e| matches!(e, Event::Attached { ask: 9, .. })) else { panic!("attached") };
    assert_eq!(error, None);
    // In the room's own folder, which its server keeps.
    assert_eq!(h.server().data.lock().unwrap().dav.files.get("/Talk/Budget-abc123/notes.txt").map(String::as_str), Some("notes"));
    // Shared again without notifying anyone, as an answer.
    h.server().data.lock().unwrap().chat.rooms[0].messages.insert(0, Message::said(2, "bob", "Where are they?"));
    let place = Place { silent: true, ..Place::answering(Some(2)) };
    h.job(Job::Attach { account: ACCOUNT.into(), room: "abc123".into(), ask: 12, file: file.to_string_lossy().into_owned(), place });
    let Event::Attached { error, .. } = heard(&h, |e| matches!(e, Event::Attached { ask: 12, .. })) else { panic!("attached") };
    assert_eq!(error, None);
    let said: Vec<(bool, serde_json::Value)> = {
        let data = h.server().data.lock().unwrap();
        data.chat.rooms[0].messages.iter().rev().take(2).map(|m| (m.silent, m.parent["id"].clone())).collect()
    };
    assert_eq!(said, [(true, serde_json::json!(2)), (false, serde_json::Value::Null)]);
    // A file that isn't there is said, and a room that isn't listed is gone.
    h.job(Job::Attach {
        account: ACCOUNT.into(),
        room: "abc123".into(),
        ask: 10,
        file: dir.join("none").to_string_lossy().into_owned(),
        place: Place::default(),
    });
    let Event::Attached { error, .. } = heard(&h, |e| matches!(e, Event::Attached { ask: 10, .. })) else { panic!("attached") };
    assert!(error.is_some());
    h.job(Job::Attach {
        account: ACCOUNT.into(),
        room: "nope1234".into(),
        ask: 11,
        file: file.to_string_lossy().into_owned(),
        place: Place::default(),
    });
    assert!(h.take().iter().any(|e| matches!(e, Event::Attached { ask: 11, error: Some(_), .. })));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_worker_tells_the_users_own_id_and_uses_it() {
    let server = Arc::new(fake_nextcloud::serve(Data {
        chat: Chat { caps: true, rooms: vec![ChatRoom::new("abcd1234", "Budget", 2)], ..Chat::default() },
        user_id: Some("5f3a9c".into()),
        ..Data::default()
    }));
    let connect = connecting(&server);
    let base = server.base.clone();
    let mut h = harness_with(Store::memory(), Some(server), connect, Moved::new(), &base, "ana");
    h.settle();
    let told: Vec<String> = h.take().into_iter().filter_map(|e| if let Event::UserId { id, .. } = e { Some(id) } else { None }).collect();
    assert_eq!(told, ["5f3a9c"]);
    assert_eq!(h.w.user_id.as_deref(), Some("5f3a9c"));
    assert_eq!(h.w.client().and_then(|n| n.dav_exists("/Talk").ok()), Some(false));
    assert!(h.server().calls().last().is_some_and(|c| c.target.starts_with("/remote.php/dav/files/5f3a9c/")));
}

#[test]
fn a_server_that_says_nothing_of_the_user_leaves_the_login() {
    let mut h = harness(Vec::new());
    h.server().data.lock().unwrap().next.push_back((200, "{}".into()));
    h.settle();
    assert!(h.take().iter().all(|e| !matches!(e, Event::UserId { .. })));
    assert_eq!(h.w.user_id, None);
}

#[test]
fn the_worker_answers_a_search_for_people_and_a_mention_is_sent_in_the_servers_form() {
    let mut h = harness(vec![room("abc123", 1..=3)]);
    h.settle();
    h.take();
    h.server().data.lock().unwrap().chat.mentionable = vec![
        serde_json::json!({"id": "alice", "label": "Alice", "source": "users", "mentionId": "alice"}),
        serde_json::json!({"id": "bob", "label": "Bob", "source": "users"}),
    ];
    h.job(Job::Mentions { account: ACCOUNT.into(), room: "abc123".into(), ask: 4, search: "al".into() });
    let events = h.take();
    let Some(Event::Mentions { ask: 4, list, .. }) = events.iter().find(|e| matches!(e, Event::Mentions { .. })) else { panic!("{events:?}") };
    assert_eq!(list.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["alice"]);
    // A room that isn't a token: no list, no request.
    h.job(Job::Mentions { account: ACCOUNT.into(), room: "../x".into(), ask: 5, search: "al".into() });
    assert!(h.take().iter().any(|e| matches!(e, Event::Mentions { ask: 5, list, .. } if list.is_empty())));
    // The message goes as written; the pending one shows `@alice`, without the quotes.
    h.job(Job::Send {
        account: ACCOUNT.into(),
        room: "abc123".into(),
        local: "l-1".into(),
        text: "@\"alice\" hi, @\"bob\"!".into(),
        place: Place::default(),
    });
    let events = h.take();
    let shown = events.iter().find_map(|e| if let Event::Outbox { outgoing, .. } = e { outgoing.first().map(|o| o.body.plain()) } else { None });
    assert_eq!(shown.as_deref(), Some("@alice hi, @bob!"));
    h.w.work();
    let said = h.server().data.lock().unwrap().chat.rooms[0].messages.iter().any(|m| m.text == "@\"alice\" hi, @\"bob\"!");
    assert!(said);
}
