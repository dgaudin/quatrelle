// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is written in a thread, over the fake server: where each message goes, a thread begun once
//! whatever becomes of the answer, and nothing put in the conversation because its thread is gone;
//! then a thread renamed, and how it tells of its replies.

use std::sync::Arc;

use quatrelle_model::NextcloudError;
use quatrelle_model::job::Secret;
use quatrelle_model::pim::talk::{
    Event, Job, MAX_TEXT, POLL_CLOSED_ROOM, Place, THREAD_GONE, THREAD_LONG_TITLE, THREAD_NO_RENAME, THREAD_NOT_YOURS, THREAD_OFFLINE,
    THREAD_UNTITLED,
};
use quatrelle_model::pim::teams::{NotifyLevel, OutKind, OutState, Outgoing, Unsent};

use super::super::Nextcloud;
use super::super::worker_tests::{ACCOUNT, Harness, Moved, connecting, harness, harness_with, room};
use crate::fake_nextcloud::{APP_PASSWORD, Chat, ChatRoom, FakeThread, LOGIN, Message};

const ROOM: &str = "abc123";
const CHAT: &str = "/ocs/v2.php/apps/spreed/api/v1/chat/abc123";

/// `ROOM` with bob's thread `Roof` (5) and the user's `Walls` (6), each answered once (7, 8), open.
fn opened() -> Harness {
    opened_as(|_| {})
}

fn opened_as(set: impl FnOnce(&mut ChatRoom)) -> Harness {
    let mut r = room(ROOM, 1..=5);
    r.messages.push(Message::said(6, LOGIN, "Which colour?"));
    r.threads = vec![FakeThread::new(5, "Roof"), FakeThread::new(6, "Walls")];
    (r.messages[4].thread, r.messages[5].thread) = (5, 6);
    r.messages.push(Message { thread: 5, ..Message::said(7, "chloe", "Red") });
    r.messages.push(Message { thread: 6, ..Message::said(8, "bob", "White") });
    set(&mut r);
    let mut h = harness(vec![r]);
    h.w.threads_apart(true);
    h.settle();
    h.open(ROOM, true);
    h.settle();
    h.take();
    h
}

fn chat<T>(h: &Harness, f: impl FnOnce(&mut Chat) -> T) -> T {
    f(&mut h.server().data.lock().unwrap().chat)
}

fn inside(thread: i64) -> Place {
    Place { thread: Some(thread), ..Place::default() }
}

fn begins(title: &str) -> Place {
    Place { title: Some(title.into()), ..Place::default() }
}

fn send(h: &mut Harness, local: &str, place: Place) {
    h.job(Job::Send { account: ACCOUNT.into(), room: ROOM.into(), local: local.into(), text: format!("text {local}"), place });
}

/// The forms of the texts sent.
fn posts(h: &Harness) -> Vec<Vec<(String, String)>> {
    h.server().calls().into_iter().filter(|c| c.method == "POST" && c.target.contains("/v1/chat/abc123?")).map(|c| c.form).collect()
}

fn said<'a>(form: &'a [(String, String)], key: &str) -> Option<&'a str> {
    form.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

/// What the user wrote in the room since: its words, the thread it is in (0: none).
fn written(h: &Harness) -> Vec<(String, i64)> {
    chat(h, |c| {
        c.rooms[0]
            .messages
            .iter()
            .filter(|m| m.id > 1_000 && m.system.is_empty() && m.actor_id == LOGIN)
            .map(|m| (m.text.clone(), m.thread))
            .collect()
    })
}

/// The last the worker said of its outbox.
fn outbox(h: &Harness) -> Vec<Outgoing> {
    h.take().into_iter().rev().find_map(|e| if let Event::Outbox { outgoing, .. } = e { Some(outgoing) } else { None }).unwrap_or_default()
}

fn not_sent(reason: Unsent) -> OutState {
    OutState::NotSent { reason, code: None }
}

/// The titles of the threads begun since.
fn begun(h: &Harness) -> Vec<String> {
    chat(h, |c| c.rooms[0].threads.iter().filter(|t| t.id > 1_000).map(|t| t.title.clone()).collect())
}

/// `n` messages of others, as when much is said while an answer is lost.
fn much_said(h: &Harness, n: usize) {
    chat(h, |c| (0..n).for_each(|i| c.rooms[0].messages.push(Message::said(2_000 + i64::try_from(i).unwrap(), "bob", "m"))));
}

// ---- where a message goes ----

/// A text says where it goes and nothing else: its thread, the message it answers (the thread is then
/// the message's), the title of the one it begins; one of the conversation says none of it.
#[test]
fn a_text_says_the_thread_it_goes_in() {
    let mut h = opened();
    send(&mut h, "in", inside(5));
    send(&mut h, "quoting", Place { reply_to: Some(7), ..inside(5) });
    send(&mut h, "begins", begins("Tiles"));
    send(&mut h, "plain", Place::default());
    h.settle();
    let forms = posts(&h);
    let places: Vec<_> = forms.iter().map(|f| (said(f, "replyTo"), said(f, "threadId"), said(f, "threadTitle"))).collect();
    assert_eq!(places, [(None, Some("5"), None), (Some("7"), None, None), (None, None, Some("Tiles")), (None, None, None)]);
    let there = written(&h);
    let id = chat(&h, |c| c.rooms[0].threads.last().unwrap().id);
    assert_eq!(there, [("text in".into(), 5), ("text quoting".into(), 5), ("text begins".into(), id), ("text plain".into(), 0)]);
    assert!(h.w.outbox.is_empty());
}

/// What waits for the network goes where it was written, the threads begun among it, in order.
#[test]
fn what_waited_offline_goes_in_its_thread() {
    let mut h = opened();
    h.w.set_offline(true);
    send(&mut h, "in", inside(6));
    send(&mut h, "begins", begins("Tiles"));
    h.settle();
    assert_eq!(
        outbox(&h).iter().map(|o| (o.thread.clone(), o.title.clone())).collect::<Vec<_>>(),
        [(Some("6".to_string()), None), (None, Some("Tiles".to_string()))]
    );
    // The program ends meanwhile: the next reads it from the disk.
    let (server, store) = (h.server.clone().unwrap(), h.store.clone());
    drop(h);
    let mut h = harness_with(store, Some(server.clone()), connecting(&server), Moved::new(), &server.base, "ana");
    h.settle();
    assert_eq!(written(&h).iter().map(|(text, _)| text.as_str()).collect::<Vec<_>>(), ["text in", "text begins"]);
    assert_eq!((written(&h)[0].1, begun(&h)), (6, vec!["Tiles".to_string()]));
}

// ---- an answer lost ----

/// The answer to what begins a thread is lost: the message is found again by its reference, however
/// much was said since, and sent once. The fake would give the first one back: a server that doesn't
/// would have two threads.
#[test]
fn a_thread_whose_beginning_got_no_answer_is_begun_once() {
    for since in [0, 5, 250] {
        let mut h = opened();
        chat(&h, |c| c.lose_next_send = true);
        send(&mut h, "l1", begins("Tiles"));
        h.w.work();
        assert_eq!(h.w.outbox[0].state, OutState::Sending);
        much_said(&h, since);
        h.advance(31);
        h.settle();
        assert_eq!((posts(&h).len(), begun(&h)), (1, vec!["Tiles".to_string()]), "{since} messages later");
        assert!(h.w.outbox.is_empty(), "{:?}", h.w.outbox);
    }
}

/// The thread is only made after its message: found again without it, the message is sent all the same.
#[test]
fn a_beginning_found_before_its_thread_is_made_isnt_sent_again() {
    let mut h = opened();
    chat(&h, |c| (c.lose_next_send, c.threads.in_two_steps) = (true, true));
    send(&mut h, "l1", begins("Tiles"));
    h.w.work();
    h.advance(31);
    h.settle();
    chat(&h, |c| c.make_waiting_threads());
    h.advance(31);
    h.settle();
    assert_eq!((posts(&h).len(), begun(&h)), (1, vec!["Tiles".to_string()]));
}

/// The program ends before the answer: the next one looks first too.
#[test]
fn a_beginning_that_was_going_as_the_program_ended_isnt_sent_again() {
    let mut h = opened();
    chat(&h, |c| c.lose_next_send = true);
    send(&mut h, "l1", begins("Tiles"));
    h.w.work();
    much_said(&h, 150);
    let (server, store) = (h.server.clone().unwrap(), h.store.clone());
    drop(h);
    let mut h = harness_with(store, Some(server.clone()), connecting(&server), Moved::new(), &server.base, "ana");
    h.settle();
    assert_eq!((posts(&h).len(), begun(&h)), (1, vec!["Tiles".to_string()]));
}

/// A request that never got there is made again, and what it begins is begun.
#[test]
fn a_beginning_that_never_got_there_is_sent_again() {
    let mut h = opened();
    chat(&h, |c| c.busy = 1);
    send(&mut h, "l1", begins("Tiles"));
    h.settle();
    h.advance(121);
    h.settle();
    assert_eq!(begun(&h), ["Tiles"]);
    assert!(h.w.outbox.is_empty());
}

/// What can't be known isn't tried: too much was said since, or the room keeps its messages. It stays,
/// said not to be confirmed, for the user to look; asked again it is looked for again, not sent.
#[test]
fn a_beginning_that_cant_be_looked_for_is_never_sent_twice() {
    for lobby in [false, true] {
        let mut h = opened();
        chat(&h, |c| c.lose_next_send = true);
        send(&mut h, "l1", begins("Tiles"));
        h.w.work();
        if lobby {
            chat(&h, |c| c.rooms[0].lobby = true);
        } else {
            much_said(&h, 1_200);
        }
        h.advance(31);
        h.settle();
        for _ in 0..2 {
            let shown = outbox(&h);
            assert_eq!((shown.len(), &shown[0].state, shown[0].title.as_deref()), (1, &not_sent(Unsent::Unconfirmed), Some("Tiles")));
            h.job(Job::Retry { account: ACCOUNT.into(), local: "l1".into() });
            h.settle();
        }
        assert_eq!((posts(&h).len(), begun(&h).len()), (1, 1), "lobby: {lobby}");
        // Once it can be read, it is found.
        chat(&h, |c| (c.rooms[0].lobby = false, c.rooms[0].messages.retain(|m| m.id < 2_000)));
        h.job(Job::Retry { account: ACCOUNT.into(), local: "l1".into() });
        h.settle();
        assert!(h.w.outbox.is_empty() && posts(&h).len() == 1);
    }
}

/// A message of the conversation is looked for as it always was: one page.
#[test]
fn a_message_of_the_conversation_is_looked_for_as_before() {
    let mut h = opened();
    chat(&h, |c| c.lose_next_send = true);
    send(&mut h, "l1", Place::default());
    h.w.work();
    h.server().data.lock().unwrap().calls.clear();
    let before = h.w.client().unwrap().talk_sent(ROOM, "none", 0);
    assert_eq!((before, h.server().calls().len()), (Ok(None), 1));
    h.advance(31);
    h.settle();
    assert!(h.w.outbox.is_empty() && posts(&h).is_empty(), "found");
}

// ---- a thread that is gone ----

/// Its thread is gone: the message stays there, not sent, and says why; never in the conversation,
/// nor when sent again. A message quoted has gone with the thread: nothing tells the server that the
/// answer had one, so the thread is looked for first.
#[test]
fn a_message_whose_thread_is_gone_goes_nowhere_else() {
    for place in [inside(5), Place { reply_to: Some(7), ..inside(5) }] {
        let mut h = opened();
        chat(&h, |c| (c.rooms[0].threads.remove(0), c.rooms[0].messages.retain(|m| m.thread != 5)));
        send(&mut h, "l1", place.clone());
        for _ in 0..2 {
            h.settle();
            let shown = outbox(&h);
            assert_eq!((shown[0].thread.as_deref(), &shown[0].state), (Some("5"), &not_sent(Unsent::ThreadGone)), "{place:?}");
            assert!(written(&h).is_empty(), "{place:?}");
            h.job(Job::Retry { account: ACCOUNT.into(), local: "l1".into() });
        }
        assert!(h.w.rooms.contains_key(ROOM), "the conversation is still there");
    }
}

/// An answer whose thread is there goes, asked for once more than another.
#[test]
fn an_answer_in_a_thread_looks_that_it_is_there() {
    let mut h = opened();
    send(&mut h, "l1", Place { reply_to: Some(7), ..inside(5) });
    h.settle();
    assert_eq!(h.routes_matching("/threads/5"), [format!("GET {CHAT}/threads/5")]);
    assert_eq!(written(&h), [("text l1".to_string(), 5)]);
}

/// A 404 to an answer in a thread is never read as the conversation being gone, which takes its copy.
#[test]
fn a_404_to_an_answer_in_a_thread_is_the_threads() {
    let h = opened();
    let n = Nextcloud::on(&h.server().base).with_app_password(LOGIN, Secret::from(APP_PASSWORD));
    let place = Place { reply_to: Some(7), ..inside(5) };
    assert_eq!(n.talk_send("none123", "Hello", "ref", &place).unwrap_err(), NextcloudError::ThreadGone);
}

/// Refused before it goes, a message is still that of its thread, or of the one it was to begin.
#[test]
fn a_message_refused_at_once_stays_in_its_thread() {
    let mut h = opened();
    let long = "é".repeat(MAX_TEXT + 1);
    for (place, thread, title) in [(inside(5), Some("5"), None), (begins("Tiles"), None, Some("Tiles"))] {
        h.job(Job::Send { account: ACCOUNT.into(), room: ROOM.into(), local: "l1".into(), text: long.clone(), place });
        let shown = outbox(&h);
        assert_eq!((shown[0].thread.as_deref(), shown[0].title.as_deref(), &shown[0].state), (thread, title, &not_sent(Unsent::TooLong)));
    }
}

/// A thread that can't be one, a title that says nothing: refused, not sent to the conversation.
#[test]
fn a_place_that_cant_be_isnt_taken_for_the_conversation() {
    let mut h = opened();
    for place in [inside(0), inside(-5), begins(" \n\u{200B} ")] {
        send(&mut h, "l1", place.clone());
        h.settle();
        let shown = outbox(&h);
        assert!(shown.iter().any(|o| o.state == not_sent(Unsent::Refused)), "{place:?}: {shown:?}");
    }
    assert!(posts(&h).is_empty() && h.w.outbox.is_empty());
}

/// An edit of a message that begins a thread, made while its answer is lost, follows it however far.
#[test]
fn a_gesture_finds_the_beginning_it_is_on() {
    let mut h = opened();
    chat(&h, |c| c.lose_next_send = true);
    send(&mut h, "l1", begins("Tiles"));
    h.w.work();
    much_said(&h, 150);
    let what = OutKind::Edit { message: "local:l1".into(), created: 0 };
    h.job(Job::Change { account: ACCOUNT.into(), room: ROOM.into(), local: "g1".into(), what, text: "Better".into() });
    h.advance(31);
    h.settle();
    assert!(h.w.outbox.is_empty(), "{:?}", h.w.outbox);
    assert_eq!(written(&h).iter().map(|(text, _)| text.as_str()).collect::<Vec<_>>(), ["Better"]);
}

// ---- a thread's name, and how it tells of its replies ----

/// What `job` answers, said once: nothing (it was done), or why not.
fn asked(h: &mut Harness, job: impl FnOnce(u64) -> Job) -> Option<String> {
    h.job(job(9));
    let told: Vec<_> = h
        .take()
        .into_iter()
        .filter_map(|e| if let Event::ThreadDone { room, ask, error, .. } = e { Some((room, ask, error)) } else { None })
        .collect();
    let [(room, 9, error)] = told.as_slice() else { panic!("{told:?}") };
    assert_eq!(room, ROOM);
    error.clone()
}

fn rename(h: &mut Harness, thread: i64, title: &str) -> Option<String> {
    asked(h, |ask| Job::RenameThread { account: ACCOUNT.into(), room: ROOM.into(), ask, thread, title: title.into() })
}

fn tell(h: &mut Harness, thread: i64, level: NotifyLevel) -> Option<String> {
    asked(h, |ask| Job::ThreadLevel { account: ACCOUNT.into(), room: ROOM.into(), ask, thread, level })
}

fn refused(status: u16) -> String {
    NextcloudError::Refused { status, message: status.to_string() }.to_string()
}

fn title(h: &Harness, at: usize) -> String {
    chat(h, |c| c.rooms[0].threads[at].title.clone())
}

#[test]
fn a_thread_is_renamed_for_everyone() {
    let mut h = opened();
    assert_eq!(rename(&mut h, 6, "  Walls\nand doors "), None);
    assert_eq!(title(&h, 1), "Walls and doors");
    let call = h.server().calls().into_iter().find(|c| c.method == "PUT" && c.target.contains("/chat/")).unwrap();
    assert!(call.target.starts_with(&format!("{CHAT}/threads/6?")), "{}", call.target);
    assert_eq!(call.form, [("threadTitle".to_string(), "Walls and doors".to_string())]);
    // Its row's id names the room as its token does.
    let row = quatrelle_model::pim::talk::row_id(ACCOUNT, ROOM);
    assert_eq!(asked(&mut h, |ask| Job::RenameThread { account: ACCOUNT.into(), room: row, ask, thread: 6, title: "Doors".into() }), None);
    assert_eq!(title(&h, 1), "Doors");
}

/// Each refusal in its own words, the thread as it was; none stops the rest of the conversations.
#[test]
fn a_thread_not_renamed_says_why() {
    let mut h = opened();
    assert_eq!(rename(&mut h, 5, "Tiles").as_deref(), Some(THREAD_NOT_YOURS));
    assert_eq!(rename(&mut h, 4, "Tiles").as_deref(), Some(THREAD_GONE));
    chat(&h, |c| c.threads.bridged = true);
    assert_eq!(rename(&mut h, 6, "Tiles").as_deref(), Some(THREAD_NO_RENAME));
    chat(&h, |c| (c.threads.bridged, c.threads.refuse_next) = (false, Some((400, "title"))));
    assert_eq!(rename(&mut h, 6, "Tiles"), Some(refused(400)), "the server's words aren't shown");
    // The waiting room is an answer to a read, a refusal of this.
    chat(&h, |c| c.rooms[0].lobby = true);
    assert_eq!(rename(&mut h, 6, "Tiles").as_deref(), Some(POLL_CLOSED_ROOM));
    assert_eq!(tell(&mut h, 6, NotifyLevel::All).as_deref(), Some(POLL_CLOSED_ROOM));
    assert_eq!((title(&h, 0), title(&h, 1)), ("Roof".into(), "Walls".into()));
    assert!(!h.w.blocked() && h.w.rooms.contains_key(ROOM));
}

/// In a conversation where nothing can be written, its own author's refusal isn't said to be another's.
#[test]
fn a_thread_of_a_closed_conversation_says_that_it_is_closed() {
    let mut h = opened_as(|r| r.read_only = true);
    assert_eq!(rename(&mut h, 6, "Tiles").as_deref(), Some(POLL_CLOSED_ROOM));
}

#[test]
fn what_cant_be_asked_of_a_thread_isnt() {
    let mut h = opened();
    h.server().data.lock().unwrap().calls.clear();
    assert_eq!(rename(&mut h, 6, " \n").as_deref(), Some(THREAD_UNTITLED));
    assert_eq!(rename(&mut h, 6, &"é".repeat(201)).as_deref(), Some(THREAD_LONG_TITLE));
    for thread in [0, -6] {
        assert_eq!(rename(&mut h, thread, "Tiles").as_deref(), Some(THREAD_GONE));
        assert_eq!(tell(&mut h, thread, NotifyLevel::All).as_deref(), Some(THREAD_GONE));
    }
    h.w.set_offline(true);
    assert_eq!(rename(&mut h, 6, "Tiles").as_deref(), Some(THREAD_OFFLINE));
    assert_eq!(tell(&mut h, 6, NotifyLevel::All).as_deref(), Some(THREAD_OFFLINE));
    assert!(h.server().calls().is_empty(), "{:?}", h.server().routes());
    h.w.set_offline(false);
    h.settle();
    assert_eq!(title(&h, 1), "Walls", "nothing of it waited");
    h.job(Job::RenameThread { account: ACCOUNT.into(), room: "../x".into(), ask: 1, thread: 6, title: "Tiles".into() });
    assert!(h.take().iter().any(|e| matches!(e, Event::ThreadDone { ask: 1, error: Some(_), .. })));
}

/// A server that is away or busy: said to need the network, and waited for as after any request.
#[test]
fn a_thread_asked_of_a_server_that_is_busy_waits_like_the_rest() {
    let mut h = opened();
    chat(&h, |c| c.threads.refuse_next = Some((503, "busy")));
    assert_eq!(rename(&mut h, 6, "Tiles"), Some(NextcloudError::Busy { retry_after: None }.to_string()));
    assert!(h.w.blocked());
    let mut h = opened();
    let server = h.server.take().unwrap();
    drop(Arc::try_unwrap(server).ok().expect("the only hold on it"));
    assert_eq!(tell(&mut h, 6, NotifyLevel::All).as_deref(), Some(THREAD_OFFLINE));
}

#[test]
fn how_a_thread_tells_of_its_replies_is_set() {
    let mut h = opened();
    for (level, number) in [(NotifyLevel::All, 1), (NotifyLevel::Mentions, 2), (NotifyLevel::Never, 3), (NotifyLevel::Default, 0)] {
        assert_eq!(tell(&mut h, 5, level), None);
        assert_eq!(chat(&h, |c| c.rooms[0].threads[0].level), number);
        let call = h.server().calls().into_iter().rfind(|c| c.method == "POST").unwrap();
        assert!(call.target.starts_with(&format!("{CHAT}/threads/5/notify?")), "{}", call.target);
        assert_eq!(call.form, [("level".to_string(), number.to_string())]);
    }
    assert_eq!(tell(&mut h, 4, NotifyLevel::All).as_deref(), Some(THREAD_GONE));
}

/// Followed from here, or no longer, it is among those followed at once, not when they are next read.
#[test]
fn a_thread_followed_from_here_is_among_those_followed() {
    let mut h = opened();
    let followed = |h: &mut Harness| {
        h.w.work();
        let of = |e| if let Event::Followed { threads, .. } = e { Some(threads.into_iter().map(|(_, t)| t.root).collect::<Vec<_>>()) } else { None };
        h.take().into_iter().filter_map(of).next_back()
    };
    assert_eq!(tell(&mut h, 5, NotifyLevel::All), None);
    assert_eq!(followed(&mut h), Some(vec!["5".to_string()]));
    assert_eq!(tell(&mut h, 5, NotifyLevel::Never), None);
    assert_eq!(followed(&mut h), Some(vec![]));
}

/// The level is asked of a thread's first message. Expired, it is what isn't there: the thread is still
/// listed, so it isn't said to be gone.
#[test]
fn a_level_refused_for_its_first_message_doesnt_say_the_thread_is_gone() {
    let mut h = opened();
    chat(&h, |c| c.rooms[0].messages.retain(|m| m.id != 5));
    assert_eq!(tell(&mut h, 5, NotifyLevel::All), Some(refused(404)));
}
