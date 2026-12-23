// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Files shared in a thread, or that begin one: each where it was sent, and nowhere when its thread is
//! gone. The server says nothing of a thread that isn't there as a file is shared: the file would be
//! in the conversation, for all to see.

use quatrelle_model::NextcloudError;
use quatrelle_model::pim::talk::THREAD_GONE;
use serde_json::{Value, json};

use super::super::Nextcloud;
use super::super::parcel::sharing::{Item, Places, Unshared};
use super::super::tries::{Given, Going, Sending, Spot, Tries};
use super::turns::{job, one_after_the_other, until};
use super::*;
use crate::fake_nextcloud::{FakeThread, LOGIN, Message};

/// The room with the thread `Roof` (3), answered once (4).
fn roofed(set: impl FnOnce(&mut Data)) -> Harness {
    let mut r = room("abc123", 1..=3);
    r.messages[2].thread = 3;
    r.messages.push(Message { thread: 3, ..Message::said(4, "chloe", "Red") });
    r.threads.push(FakeThread::new(3, "Roof"));
    talking(r, set)
}

fn inside(thread: i64) -> Place {
    Place { thread: Some(thread), ..Place::default() }
}

fn begins(title: &str) -> Place {
    Place { title: Some(title.into()), ..Place::default() }
}

fn at(place: Place, files: &[String], caption: &str) -> NewParcel {
    NewParcel { place, ..parcel(files, caption) }
}

/// What each share said of its message, whichever way it was asked.
fn metas(h: &Harness) -> Vec<Value> {
    with(h, |d| {
        let published = d.bodies.iter().filter_map(|b| b.get("talkMetaData").and_then(Value::as_str).map(str::to_string));
        let shared = d.calls.iter().filter_map(|c| c.form.iter().find(|(k, _)| k == "talkMetaData").map(|(_, v)| v.clone()));
        published.chain(shared).map(|m| serde_json::from_str(&m).unwrap()).collect()
    })
}

/// The thread each message sent since is in (0: none).
fn places(h: &Harness) -> Vec<i64> {
    with(h, |d| d.chat.rooms[0].messages.iter().filter(|m| m.id > 1_000 && m.system.is_empty()).map(|m| m.thread).collect())
}

fn forget_the_thread(d: &mut Data) {
    d.chat.rooms[0].threads.clear();
    d.chat.rooms[0].messages.retain(|m| m.thread != 3);
}

fn attach(h: &mut Harness, ask: u64, file: &str, place: Place) -> Option<String> {
    h.job(Job::Attach { account: ACCOUNT.into(), room: "abc123".into(), ask, file: file.into(), place });
    let told = h.hear_until(|e| matches!(e, Event::Attached { ask: a, .. } if *a == ask));
    let Event::Attached { error, .. } = told else { panic!("{told:?}") };
    error
}

#[test]
fn files_go_in_their_thread_their_words_with_them() {
    let dir = Dir::new("in-thread", &["a.txt", "b.txt"]);
    let both = dir.all(&["a.txt", "b.txt"]);
    for flat in [false, true] {
        let mut h = roofed(|d| d.chat.no_subfolders = flat);
        assert_eq!(shared(&mut h, 1, at(Place { silent: true, ..inside(3) }, &both, "The plan")), all_gone());
        assert_eq!(metas(&h), [json!({"threadId": 3, "silent": true}), json!({"threadId": 3, "caption": "The plan", "silent": true})]);
        assert_eq!(places(&h), [3, 3]);
        // An answer is where its message is; the files before the last name the thread.
        with(&h, |d| (d.bodies.clear(), d.calls.clear()));
        assert_eq!(shared(&mut h, 2, at(Place { reply_to: Some(4), ..inside(3) }, &both, "")), all_gone());
        assert_eq!(metas(&h), [json!({"threadId": 3}), json!({"replyTo": 4})]);
        assert_eq!(places(&h), [3; 4]);
    }
}

/// On a server where a file carries no words they are a message, of the same thread.
#[test]
fn words_that_go_alone_go_in_the_thread_too() {
    let dir = Dir::new("words-in-thread", &["a.txt"]);
    let mut h = roofed(|d| d.chat.features_off = vec!["media-caption"]);
    assert_eq!(shared(&mut h, 1, at(inside(3), &dir.all(&["a.txt"]), "The plan")), all_gone());
    h.settle();
    assert_eq!((places(&h), said(&h).len()), (vec![3, 3], 2));
}

/// Nothing is put on the server, let alone shared: the files and their words are given back, with why.
#[test]
fn files_whose_thread_is_gone_go_nowhere() {
    let dir = Dir::new("gone-thread", &["a.txt", "b.txt"]);
    for flat in [false, true] {
        for place in [inside(3), Place { reply_to: Some(4), ..inside(3) }] {
            let mut h = roofed(|d| (d.chat.no_subfolders = flat, forget_the_thread(d)).1);
            let (left, words) = shared(&mut h, 1, at(place.clone(), &dir.all(&["a.txt", "b.txt"]), "The plan"));
            assert_eq!(left, [(0, THREAD_GONE.to_string()), (1, THREAD_GONE.to_string())], "{place:?}");
            assert!(words && said(&h).is_empty() && puts(&h) == 0, "{place:?}: {:?}", said(&h));
            assert_eq!(attach(&mut h, 2, &dir.all(&["a.txt"])[0], place).as_deref(), Some(THREAD_GONE));
            h.settle();
            assert!(said(&h).is_empty());
        }
    }
}

/// A thread that can't be one isn't let go for the conversation.
#[test]
fn files_for_a_thread_that_cant_be_go_nowhere() {
    let dir = Dir::new("no-thread", &["a.txt"]);
    let mut h = roofed(|_| {});
    for (ask, place) in [(1, inside(0)), (3, inside(-3)), (5, begins(" \n"))] {
        let (left, words) = shared(&mut h, ask, at(place.clone(), &dir.all(&["a.txt"]), "The plan"));
        assert!(left.len() == 1 && words, "{place:?}");
        assert!(attach(&mut h, ask + 1, &dir.all(&["a.txt"])[0], place).is_some());
    }
    assert!(said(&h).is_empty() && puts(&h) == 0);
}

/// The thread goes while its file goes up: the file isn't shared, and one that waited unseen isn't
/// left there.
#[test]
fn a_thread_that_goes_while_its_file_goes_up_takes_it_nowhere() {
    for flat in [false, true] {
        let mut h = roofed(|d| d.chat.no_subfolders = flat);
        let n = h.w.client().unwrap();
        let caps = n.capabilities().unwrap();
        let place = inside(3);
        let by = Sending {
            who: "ana".into(),
            token: "abc123".into(),
            spot: Spot::of(&place),
            since: 4,
            worker: std::sync::Weak::new(),
            clock: h.clock.clone(),
        };
        let mut going = Going::begin(&Tries::default(), &by, [1; 32], Given::Anew, "").unwrap();
        let mut put = |n: &Nextcloud, to: &str| n.dav_put_from(to, b"in a".as_slice(), 4, 100);
        let mut item = Item { name: "a.txt", put: &mut put };
        let mut places = Places::new(&n, &caps, ("abc123", Some(3)), false, vec!["a.txt".into()]);
        places.put(&mut going, &mut item).unwrap();
        assert_eq!(puts(&h), 1);
        with(&h, forget_the_thread);
        let meta = ShareMeta { place, ..ShareMeta::default() };
        assert_eq!(places.share(&mut going, &mut item, &meta), Err(Unshared::Refused(NextcloudError::ThreadGone)));
        assert!(said(&h).is_empty() && !going.made.shared);
        assert_eq!(files(&h).len(), usize::from(flat), "{:?}", files(&h));
    }
}

/// A file alone begins a thread by its title. Its answer lost, it is looked for; sent again by the
/// user, even under another title, it is found: one thread.
#[test]
fn a_file_begins_one_thread_whatever_becomes_of_the_answer() {
    let dir = Dir::new("begins", &["a.txt"]);
    let file = &dir.all(&["a.txt"])[0];
    let threads = |h: &Harness| with(h, |d| d.chat.rooms[0].threads.iter().map(|t| t.title.clone()).collect::<Vec<_>>());
    for flat in [false, true] {
        let mut h = roofed(|d| d.chat.no_subfolders = flat);
        with(&h, |d| if flat { d.dav.lose_next_share = true } else { d.dav.attachments.lose_next = true });
        assert_eq!(attach(&mut h, 1, file, begins("Tiles")), None);
        assert_eq!((metas(&h), threads(&h)), (vec![json!({"threadTitle": "Tiles"})], vec!["Roof".into(), "Tiles".into()]));
    }
    // The room can't be read to know: it isn't said to be there, and is found when it can.
    let mut h = roofed(|d| (d.dav.attachments.lose_next, d.chat.rooms[0].lobby) = (true, true));
    assert!(attach(&mut h, 1, file, begins("Tiles")).is_some());
    with(&h, |d| d.chat.rooms[0].lobby = false);
    assert_eq!(attach(&mut h, 2, file, begins("The tiles")), None);
    assert_eq!((threads(&h).len(), published(&h)), (2, 1), "{:?}", threads(&h));
}

/// So much was said since that it can't be known whether the file is there: a second thread isn't
/// begun to find out.
#[test]
fn a_file_that_cant_be_looked_for_doesnt_begin_a_second_thread() {
    let dir = Dir::new("begins-unknown", &["a.txt"]);
    let file = &dir.all(&["a.txt"])[0];
    let mut h = roofed(|d| d.dav.attachments.refuse_publish = [0].into());
    assert!(attach(&mut h, 1, file, begins("Tiles")).is_some());
    with(&h, |d| (0..1_200).for_each(|i| d.chat.rooms[0].messages.push(Message::said(2_000 + i, "bob", "m"))));
    let asked = published(&h);
    assert!(attach(&mut h, 2, file, begins("Tiles")).is_some());
    assert_eq!(published(&h), asked, "nothing more was asked");
}

/// A file whose answer was lost in one place isn't taken to be in another: what is asked for there is
/// done there.
#[test]
fn a_file_lost_in_a_thread_isnt_said_to_be_in_the_conversation() {
    let dir = Dir::new("another-place", &["a.txt"]);
    let file = &dir.all(&["a.txt"])[0];
    let mut h = roofed(|d| d.dav.attachments.refuse_publish = [0].into());
    assert!(attach(&mut h, 1, file, inside(3)).is_some(), "it isn't there");
    // It came late.
    let late = with(&h, |d| d.bodies.iter().rfind(|b| b.get("referenceId").is_some()).unwrap()["referenceId"].as_str().unwrap().to_string());
    with(&h, |d| d.chat.rooms[0].messages.push(Message { reference: late, thread: 3, ..Message::said(1_900, LOGIN, "{file}") }));
    assert_eq!(attach(&mut h, 2, file, Place::default()), None);
    assert_eq!(places(&h), [3, 0], "in both, as asked");
    assert_eq!(attach(&mut h, 3, file, inside(3)), None);
    assert_eq!(places(&h), [3, 0], "that one is there already");
}

/// Two workers of the account, the second after the first, over a room with the thread `Roof` (3).
fn roofed_twice(flat: bool) -> (Harness, Harness) {
    let (first, second) = one_after_the_other();
    with(&first, |d| {
        d.chat.no_subfolders = flat;
        d.chat.rooms[0].messages[2].thread = 3;
        d.chat.rooms[0].threads.push(FakeThread::new(3, "Roof"));
    });
    (first, second)
}

fn stopped(mut h: Harness) -> std::sync::Arc<std::sync::Mutex<Vec<Event>>> {
    assert!(!h.w.job(Job::Stop { account: ACCOUNT.into(), forget: false }));
    h.events.clone()
}

/// Shared in a thread as their account stopped, and given back: sent again there, hours later too, each
/// is in the thread once, and the words with it. Sent in the conversation, they are shared there; the thread
/// gone since, with what it had, they go nowhere.
#[test]
fn files_given_back_and_sent_again_in_their_thread_are_there_once() {
    let dir = Dir::new("thread-again", &["a.txt", "b.txt"]);
    let both = dir.all(&["a.txt", "b.txt"]);
    let again = |place: Place| NewParcel { again: both.clone(), ..at(place, &both, "The plan") };
    for flat in [false, true] {
        let (mut first, mut second) = roofed_twice(flat);
        first.job(job("abc123", 1, at(inside(3), &both, "The plan")));
        until(|| first.w.transfers.load(std::sync::atomic::Ordering::SeqCst) == 0);
        stopped(first);
        second.advance(4 * 3_600);
        let went = pairs(&[("a.txt", ""), ("b.txt", "The plan")]);
        for ask in [2, 3] {
            assert_eq!((said(&second), places(&second)), (went.clone(), vec![3, 3]), "{flat}");
            assert_eq!(shared(&mut second, ask, again(inside(3))), all_gone());
            second.settle();
        }
        assert_eq!((said(&second), places(&second), puts(&second)), (went, vec![3, 3], 2));
        assert_eq!(shared(&mut second, 4, again(Place::default())), all_gone());
        assert_eq!((places(&second), puts(&second)), (vec![3, 3, 0, 0], 4));
        with(&second, forget_the_thread);
        let gone = [(0, THREAD_GONE.to_string()), (1, THREAD_GONE.to_string())];
        assert_eq!(shared(&mut second, 5, again(inside(3))), (gone.to_vec(), true));
        second.settle();
        assert_eq!((places(&second), puts(&second)), (vec![0, 0], 4), "nor put for nothing");
    }
}

/// What began a thread as its account stopped isn't shared when asked for again, however long after and
/// under whatever title: another would begin a second thread. That is said, and then it is asked for on
/// purpose.
#[test]
fn a_file_that_began_a_thread_unheard_begins_no_other() {
    let dir = Dir::new("begins-unheard", &["a.txt"]);
    let file = &dir.all(&["a.txt"])[0];
    let threads = |h: &Harness| with(h, |d| d.chat.rooms[0].threads.len());
    let (mut first, mut second) = roofed_twice(false);
    let hold: std::sync::Arc<_> = std::sync::Arc::default();
    with(&first, |d| d.dav.hold_put = Some(std::sync::Arc::clone(&hold)));
    first.job(Job::Attach { account: ACCOUNT.into(), room: "abc123".into(), ask: 1, file: file.clone(), place: begins("Tiles") });
    hold.come();
    let events = stopped(first);
    hold.let_go();
    until(|| events.lock().unwrap().iter().any(|e| matches!(e, Event::Attached { ask: 1, error: None, .. })));
    second.advance(4 * 3_600);
    assert_eq!(attach(&mut second, 2, file, begins("The tiles")).as_deref(), Some(PARCEL_THERE));
    assert_eq!((threads(&second), published(&second)), (2, 1));
    assert_eq!(attach(&mut second, 3, file, begins("The tiles")), None);
    assert_eq!((threads(&second), published(&second)), (3, 2));
}
