// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the threads of Talk's conversations. Until they are written whole, a server that has
//! them is as one that hasn't; kept apart, a thread is a second window beside the conversation's, and
//! everything done to a message is done to one it alone holds; what is written in it is shown there,
//! and goes nowhere else.

use quatrelle_model::pim::talk::{NOT_YET, Place, THREAD_GONE, THREAD_LONG_TITLE, THREAD_UNTITLED, THREADS_KEPT, ThreadPage};
use quatrelle_model::pim::teams::{OutKind, ThreadMark, ThreadSummary};

use super::*;
use crate::OpenThread;

fn caps(threads: bool) -> NextcloudCaps {
    NextcloudCaps {
        threads,
        reactions: true,
        edit_messages: true,
        delete_messages: true,
        polls: true,
        voice: true,
        captions: true,
        silent: true,
        later: true,
        remind_me_later: true,
        pinned_messages: true,
        ..super::caps(true)
    }
}

fn checked(s: &mut Session, threads: bool) {
    s.apply(Event::NextcloudChecked { account: "sample".into(), caps: Some(caps(threads)), error: None, token_user: None });
}

fn r1() -> String {
    row_id("sample", "r1")
}

fn in_thread(id: i64, root: i64, from: &str) -> ChatMessage {
    let thread = Some(ThreadMark { root: root.to_string(), title: None, replies: None });
    ChatMessage { thread, replyable: true, ..message("r1", id, user(from, from)) }
}

fn summary(root: i64, title: &str, replies: u32) -> ThreadSummary {
    ThreadSummary { root: root.to_string(), title: Some(title.into()), replies, last_at: NOW * 1000 + root, ..Default::default() }
}

fn say(s: &mut Session, threads: Vec<ThreadSummary>) {
    s.apply(event(talk::Event::Threads { account: "sample".into(), room: "r1".into(), threads, up_to: 9 }));
}

fn page(s: &mut Session, page: ThreadPage) {
    s.apply(event(talk::Event::Thread { account: "sample".into(), room: "r1".into(), thread: 5, page: Ok(Box::new(page)) }));
}

/// `r1` open on messages 1 to 5, thread 5 ("Roof") open beside it on replies 6 and 7; the threads
/// kept apart. The user, `ana`, moderates `r1` and wrote message 7.
fn beside(name: &str) -> Session {
    let mut s = started(name);
    s.talk_chats.threads.apart = true;
    rooms(&mut s, "sample", vec![TalkRoom { participant_type: 1, ..room("r1", "Agenda", 100) }, room("r2", "Budget", 200)]);
    checked(&mut s, true);
    open(&mut s, "r1");
    say(&mut s, vec![summary(5, "Roof", 2)]);
    let messages = (1..=5).map(|id| ChatMessage { replyable: true, ..message("r1", id, user("bob", "Bob")) }).collect();
    s.apply(event(talk::Event::Messages { account: "sample".into(), room: "r1".into(), messages, older: false, more_before: false }));
    let mut t = OpenThread::default();
    (t.root, t.loading) = (5, true);
    s.talk_chats.thread = Some(t);
    let head = Some(in_thread(5, 5, "bob"));
    page(
        &mut s,
        ThreadPage { summary: summary(5, "Roof", 2), head, messages: vec![in_thread(6, 5, "bob"), in_thread(7, 5, "ana")], ..Default::default() },
    );
    s.take_jobs();
    s
}

fn thread(s: &Session) -> &OpenThread {
    s.talk_chats.thread.as_ref().expect("a thread open")
}

fn ids<'a>(messages: impl IntoIterator<Item = &'a ChatMessage>) -> Vec<&'a str> {
    messages.into_iter().map(|m| m.id.as_str()).collect()
}

fn started_with(s: &mut Session) -> Vec<bool> {
    talk_jobs(s).into_iter().filter_map(|j| if let talk::Job::Start { threads, .. } = j { Some(threads) } else { None }).collect()
}

/// Nothing is offered, asked nor hidden of threads before all of them is written, on a server that
/// has them; nor on one that hasn't, once they are.
#[test]
fn threads_change_nothing_before_they_are_written_nor_without_them() {
    for (written, has) in [(false, true), (true, false)] {
        let mut s = started("talk-threads-off");
        assert!(!crate::OpenThread::default().alone && !talk::threads_written(), "each part turns its own on, then this test says so");
        s.talk_chats.threads.apart = written;
        checked(&mut s, has);
        assert!(started_with(&mut s).is_empty(), "the worker isn't told again");
        open(&mut s, "r1");
        say(&mut s, vec![summary(5, "Roof", 2)]);
        assert!(s.talk_chats.threads_of(&r1()).is_empty() && !s.talk_can_threads(&r1()) && !s.talk_has_threads());
        let place = Place { thread: Some(5), ..Place::default() };
        let going = Outgoing { seq: 1, local: "l1".into(), chat: r1(), thread: Some("5".into()), ..Outgoing::default() };
        s.apply(event(talk::Event::Outbox { account: "sample".into(), outgoing: vec![going] }));
        assert_eq!(s.talk_chats.outgoing.len(), 1, "written in a thread, it is shown all the same");
        s.take_jobs();
        for (id, v) in [
            ("talk.threads", json!({"chat": r1()})),
            ("talk.followedThreads", json!({"show": true})),
            ("talk.openThread", json!({"chat": r1(), "thread": "5"})),
            ("talk.startThread", json!({"chat": r1(), "title": "Roof", "text": "Who comes?"})),
            ("talk.renameThread", json!({"chat": r1(), "thread": "5", "title": "Tiles"})),
            ("talk.notifyThread", json!({"chat": r1(), "thread": "5", "level": "all"})),
            ("talk.send", json!({"text": "Hello", "thread": "5"})),
            ("talk.attach", json!({"chat": r1(), "path": "/home/ana/a", "title": "Roof"})),
            ("talk.createPoll", json!({"chat": r1(), "question": "When?", "options": ["Monday", "Friday"], "thread": "5"})),
        ] {
            assert!(matches!(s.run(id, &v), Err(CmdError::Disabled(_))), "{id}");
        }
        assert!(talk_jobs(&mut s).is_empty(), "nothing was asked");
        assert_eq!(s.talk_in_thread(&r1(), place, None, None).unwrap().thread, Some(5), "what goes in none is as it was");
        done(s);
    }
}

/// The worker keeps them apart from its start where they are, and is told when its server changes.
#[test]
fn the_worker_is_told_whether_threads_are_kept_apart() {
    let mut s = sample_session("talk-threads-told");
    s.talk_chats.threads.apart = true;
    nextcloud(&mut s, "sample", true);
    assert_eq!(started_with(&mut s), [false], "nobody said its server has them");
    checked(&mut s, true);
    assert_eq!(started_with(&mut s), [true]);
    checked(&mut s, true);
    assert_eq!(started_with(&mut s), Vec::<bool>::new(), "once");
    checked(&mut s, false);
    assert_eq!(started_with(&mut s), [false]);
    done(s);
}

#[test]
fn the_threads_of_a_conversation_are_the_servers_within_bounds() {
    let mut s = beside("talk-threads-said");
    let known = |s: &Session| s.talk_chats.threads_of(&r1()).iter().map(|t| t.root.clone()).collect::<Vec<_>>();
    assert_eq!((known(&s), s.talk_chats.thread_known(&r1(), 5).map(|t| t.replies)), (vec!["5".to_string()], Some(2)));
    let mut many: Vec<ThreadSummary> = (1..=600).map(|n| summary(n, "One", 0)).collect();
    many.push(ThreadSummary { root: "../5".into(), ..Default::default() });
    many.insert(0, ThreadSummary { root: "-3".into(), last_at: i64::MAX, ..Default::default() });
    say(&mut s, many);
    assert_eq!(known(&s).len(), THREADS_KEPT);
    assert!(!known(&s).iter().any(|r| r == "-3" || r == "../5"));
    // Another conversation's are kept too: its news say its threads. One that isn't listed isn't.
    s.apply(event(talk::Event::Threads { account: "sample".into(), room: "r2".into(), threads: vec![summary(3, "Bills", 1)], up_to: 3 }));
    s.apply(event(talk::Event::Threads { account: "sample".into(), room: "zz".into(), threads: vec![summary(3, "Bills", 1)], up_to: 3 }));
    assert_eq!(s.talk_chats.threads_of(&row_id("sample", "r2")).len(), 1);
    assert!(s.talk_chats.threads_of(&row_id("sample", "zz")).is_empty());
    // They go with their conversation, and with its history.
    s.apply(event(talk::Event::Gone { account: "sample".into(), room: "r2".into() }));
    assert!(s.talk_chats.threads_of(&row_id("sample", "r2")).is_empty());
    let what = quatrelle_model::pim::teams::Removal::ClearHistory;
    let outcome = quatrelle_model::pim::teams::Outcome::Done;
    s.apply(event(talk::Event::RemovalDone { account: "sample".into(), room: "r1".into(), what, outcome }));
    assert!(known(&s).is_empty() && s.talk_chats.thread.is_none());
    done(s);
}

#[test]
fn an_open_thread_is_a_window_of_its_own() {
    let mut s = beside("talk-threads-window");
    assert_eq!((ids(&s.talk_chats.window), ids(&thread(&s).window)), (vec!["1", "2", "3", "4", "5"], vec!["6", "7"]));
    assert!(!thread(&s).loading && thread(&s).head.as_ref().is_some_and(|m| m.id == "5"));
    // The page before it, asked once.
    let older = json!({"chat": r1(), "thread": "5"});
    assert_eq!(s.run("talk.olderInThread", &older).unwrap(), json!({"asked": true}));
    assert_eq!(s.run("talk.olderInThread", &older).unwrap(), json!({"asked": false}));
    let asked = talk::Job::ThreadOlder { account: "sample".into(), room: "r1".into(), thread: 5, before: 6 };
    assert_eq!(talk_jobs(&mut s), [asked]);
    assert!(s.run("talk.olderInThread", &json!({"chat": r1(), "thread": "4"})).is_err());
    // Opened at a reply in the middle: the newest are left out, and what comes after isn't taken.
    let messages = vec![in_thread(8, 5, "bob"), in_thread(9, 5, "bob"), in_thread(10, 5, "bob")];
    page(
        &mut s,
        ThreadPage { summary: summary(5, "Roof", 9), at: Some("9".into()), messages, more_before: true, newer_left: true, ..Default::default() },
    );
    assert_eq!((ids(&thread(&s).window), thread(&s).focus.as_deref()), (vec!["8", "9", "10"], Some("9")));
    assert!(thread(&s).newer_left_out && thread(&s).more_before && thread(&s).head.is_none() && thread(&s).summary.replies == 9);
    page(&mut s, ThreadPage { summary: summary(5, "Roof", 9), messages: vec![in_thread(7, 5, "bob")], older: true, ..Default::default() });
    assert_eq!((ids(&thread(&s).window), thread(&s).more_before, thread(&s).newer_left_out), (vec!["7", "8", "9", "10"], false, true));
    // Of another room, another thread, or a stranger's room in the page: nothing.
    let other =
        ThreadPage { messages: vec![in_thread(20, 5, "bob"), ChatMessage { chat: "r2".into(), ..in_thread(21, 5, "bob") }], ..Default::default() };
    s.apply(event(talk::Event::Thread { account: "sample".into(), room: "r1".into(), thread: 4, page: Ok(Box::new(other.clone())) }));
    s.apply(event(talk::Event::Thread { account: "sample".into(), room: "r2".into(), thread: 5, page: Ok(Box::new(other.clone())) }));
    assert_eq!(ids(&thread(&s).window).len(), 4);
    page(&mut s, other);
    assert_eq!(ids(&thread(&s).window), ["20"]);
    // Why it can't be read is said in it, with what it had; one that is gone is put away.
    let refused = |why: &str| event(talk::Event::Thread { account: "sample".into(), room: "r1".into(), thread: 5, page: Err(why.into()) });
    s.apply(refused("Nextcloud answered 500: x"));
    assert_eq!((thread(&s).note.as_deref(), ids(&thread(&s).window)), (Some("Nextcloud answered 500: x"), vec!["20"]));
    s.apply(refused(THREAD_GONE));
    assert!(s.talk_chats.thread.is_none() && s.talk_chats.threads_of(&r1()).is_empty());
    assert_eq!((s.talk_chats.note.as_deref(), s.talk_chats.window.len()), (Some(THREAD_GONE), 5), "the conversation stays, and says so");
    done(s);
}

/// Each gesture on a message finds one that the open thread alone holds.
#[test]
fn what_is_done_to_a_message_is_done_to_one_of_the_thread() {
    let mut s = beside("talk-threads-held");
    let c = r1();
    let on = |m: &str| json!({"chat": c, "message": m});
    let with = |m: &str, k: &str, v: serde_json::Value| {
        let mut p = on(m);
        p[k] = v;
        p
    };
    for (id, v) in [
        ("talk.react", with("6", "emoji", json!("\u{1F44D}"))),
        ("talk.reactors", on("6")),
        ("talk.edit", with("7", "text", json!("Tiles"))),
        ("talk.delete", on("7")),
        ("talk.pin", with("6", "on", json!(true))),
        ("talk.remind", with("6", "at", json!(NOW + 3600))),
        ("talk.messageLink", on("6")),
    ] {
        s.run(id, &v).unwrap_or_else(|e| panic!("{id}: {e}"));
    }
    assert!(s.talk_chats.pinned.is_none(), "nothing said what is pinned");
    assert!(s.forward_text(crate::ChatService::Talk, &c, "6").is_some());
    let offered = s.message_actions(crate::ChatService::Talk, &c, "6");
    assert!(!offered.is_empty(), "its menu");
    // The reaction and the changes are shown on it, and not in the conversation.
    let shown = |s: &Session, id: &str| s.talk_chats.shown_reactions(s.talk_chats.held(id).unwrap()).len();
    assert_eq!((shown(&s, "6"), s.talk_chats.outgoing.len(), thread(&s).outgoing.len()), (1, 0, 3));
    assert!(s.run("talk.delete", &on("7")).is_err(), "it is being deleted");
    // One of neither is nowhere.
    assert!(s.talk_chats.held("99").is_none() && s.run("talk.react", &with("99", "emoji", json!("\u{1F44D}"))).is_err());
    // A change made elsewhere reaches it, and the quotes of it, without taking it out of its thread.
    let edited = ChatMessage { edited: Some(9), thread: None, ..message("r1", 6, user("bob", "Bob")) };
    s.apply(event(talk::Event::Changed { account: "sample".into(), room: "r1".into(), messages: vec![edited] }));
    let m = s.talk_chats.held("6").unwrap();
    assert_eq!((m.edited, m.thread.as_ref().map(|t| t.root.as_str())), (Some(9), Some("5")));
    done(s);
}

/// The files, sounds, polls and pictures of a thread's messages are those of a message shown.
#[test]
fn what_a_message_of_the_thread_carries_can_be_opened() {
    let mut s = beside("talk-threads-carried");
    let poll = quatrelle_model::pim::teams::Attachment::Poll { id: "7".into(), question: "When?".into() };
    page(&mut s, ThreadPage { messages: vec![ChatMessage { attachments: vec![poll], ..in_thread(8, 5, "bob") }], ..Default::default() });
    assert_eq!(s.run("talk.poll", &json!({"chat": r1(), "poll": "7"})).unwrap(), json!({"asked": true}));
    assert!(s.talk_chats.message_here("8").is_some());
    done(s);
}

/// What expires goes from the thread as from the conversation; its first message leaves it open.
#[test]
fn a_reply_expires_as_any_message() {
    let mut s = beside("talk-threads-expire");
    let over = |id: i64, secs: i64| ChatMessage { expires: Some((NOW + secs) * 1000), ..in_thread(id, 5, "bob") };
    let head = Some(over(5, 60));
    page(&mut s, ThreadPage { summary: summary(5, "Roof", 2), head, messages: vec![over(6, 30), over(7, 90)], ..Default::default() });
    assert_eq!(s.talk_next_expiry(), Some(NOW + 30));
    s.set_clock(NOW + 61, 0);
    s.tick();
    assert_eq!((ids(&thread(&s).window), thread(&s).head.is_none()), (vec!["7"], true));
    done(s);
}

fn sent(s: &mut Session, id: &str, v: &serde_json::Value) -> Place {
    s.run(id, v).unwrap_or_else(|e| panic!("{id}: {e}"));
    let place = talk_jobs(s).into_iter().find_map(|j| match j {
        talk::Job::Send { place, .. } | talk::Job::Attach { place, .. } | talk::Job::MakePoll { place, .. } => Some(place),
        talk::Job::Parcel { parcel, .. } => Some(parcel.place),
        _ => None,
    });
    place.unwrap_or_else(|| panic!("{id} sent nothing"))
}

/// Written in the thread, it goes there whatever it is; a thread that isn't the one open is refused:
/// never in the conversation instead.
#[test]
fn what_is_written_in_a_thread_goes_in_that_one_alone() {
    let mut s = beside("talk-threads-place");
    let c = r1();
    let file = std::env::temp_dir().join(format!("quatrelle-thread-{}.txt", std::process::id()));
    std::fs::write(&file, b"plan").unwrap();
    let path = file.to_str().unwrap();
    let there = Place { thread: Some(5), ..Place::default() };
    let poll = json!({"chat": c, "question": "When?", "options": ["Monday", "Friday"], "thread": "5"});
    for (id, v) in [
        ("talk.send", json!({"text": "Hello", "thread": "5", "chat": c})),
        ("talk.attach", json!({"chat": c, "path": path, "thread": "5"})),
        ("talk.sendFiles", json!({"chat": c, "paths": [path], "thread": "5"})),
        ("talk.createPoll", poll.clone()),
    ] {
        assert_eq!(sent(&mut s, id, &v), there, "{id}");
        let mut elsewhere = v.clone();
        elsewhere["thread"] = json!("4");
        assert!(matches!(s.run(id, &elsewhere), Err(CmdError::Disabled(_))), "{id}");
        for bad in [json!(5), json!("05"), json!("-5"), json!("0"), json!("five"), json!(["5"])] {
            elsewhere["thread"] = bad.clone();
            assert!(matches!(s.run(id, &elsewhere), Err(CmdError::Params(_))), "{id} {bad}");
        }
        assert!(talk_jobs(&mut s).is_empty(), "{id}: nothing went");
    }
    // An answer to what the thread alone shows is in it, named or not; one to what isn't in it isn't.
    let answer = Place { reply_to: Some(6), ..there.clone() };
    assert_eq!(sent(&mut s, "talk.send", &json!({"text": "Yes", "replyTo": "6"})), answer);
    assert_eq!(sent(&mut s, "talk.send", &json!({"text": "Yes", "replyTo": "6", "thread": "5"})), answer);
    assert_eq!(sent(&mut s, "talk.send", &json!({"text": "Yes", "replyTo": "5"})), Place::answering(Some(5)), "the conversation shows it too");
    assert!(s.run("talk.send", &json!({"text": "Yes", "replyTo": "3", "thread": "5"})).is_err());
    // A file can begin one, with its title; nothing else goes with a title, nor both.
    let begins = |title: &str| json!({"chat": c, "path": path, "title": title});
    assert_eq!(sent(&mut s, "talk.attach", &begins(" Ro\u{202E}of \n")), Place { title: Some("Roof".into()), ..Place::default() });
    for (title, why) in [(" \n".to_string(), THREAD_UNTITLED), ("é".repeat(201), THREAD_LONG_TITLE)] {
        assert_eq!(s.run("talk.attach", &begins(&title)), Err(CmdError::Params(why.into())));
    }
    assert!(s.run("talk.attach", &json!({"chat": c, "path": path, "title": "Roof", "thread": "5"})).is_err());
    let _ = std::fs::remove_file(file);
    done(s);
}

/// What goes out in the thread is shown there and not in the conversation, not sent too; what begins
/// one is in the conversation, and what goes in a thread that isn't open is in neither.
#[test]
fn what_goes_out_is_shown_where_it_was_written() {
    let mut s = beside("talk-threads-outgoing");
    let going = |local: &str, thread: Option<&str>, title: Option<&str>| Outgoing {
        seq: 1,
        local: local.into(),
        chat: r1(),
        thread: thread.map(Into::into),
        title: title.map(Into::into),
        ..Outgoing::default()
    };
    let edit = |local: &str, message: &str| Outgoing { what: OutKind::Edit { message: message.into(), created: 0 }, ..going(local, None, None) };
    let outgoing = vec![
        going("in", Some("5"), None),
        going("out", None, None),
        going("begins", None, Some("Walls")),
        going("other", Some("4"), None),
        edit("of-7", "7"),
        edit("of-5", "5"),
        edit("of-1", "1"),
        edit("of-in", "local:in"),
        edit("of-99", "99"),
    ];
    s.apply(event(talk::Event::Outbox { account: "sample".into(), outgoing }));
    let locals = |l: &[Outgoing]| l.iter().map(|o| o.local.clone()).collect::<Vec<_>>();
    assert_eq!(locals(&s.talk_chats.outgoing), ["out", "begins", "of-5", "of-1", "of-99"]);
    assert_eq!(locals(&thread(&s).outgoing), ["in", "of-7", "of-5", "of-in"]);
    assert_eq!(s.talk_chats.unsent, 9);
    // A message going out in the thread takes a new text there.
    assert!(s.run("talk.edit", &json!({"chat": r1(), "local": "in", "text": "Tiles"})).is_ok());
    done(s);
}

/// The commands of threads check what they are given, whatever is written of them.
#[test]
fn the_commands_of_threads_check_their_params() {
    let mut s = beside("talk-threads-params");
    let c = r1();
    let long = "é".repeat(201);
    for (id, v) in [
        ("talk.threads", json!({})),
        ("talk.threads", json!({"chat": 7})),
        ("talk.followedThreads", json!({"show": "yes"})),
        ("talk.openThread", json!({"chat": c})),
        ("talk.openThread", json!({"chat": c, "thread": 5})),
        ("talk.openThread", json!({"chat": c, "thread": "5", "message": "x"})),
        ("talk.openThread", json!({"chat": "zz@sample", "thread": "5"})),
        ("talk.olderInThread", json!({"chat": c, "thread": "0"})),
        ("talk.startThread", json!({"chat": c, "title": "Roof", "text": " "})),
        ("talk.startThread", json!({"chat": c, "title": " ", "text": "Hello"})),
        ("talk.startThread", json!({"chat": c, "title": long, "text": "Hello"})),
        ("talk.startThread", json!({"chat": c, "title": "Roof", "text": "Hello", "mentions": [[0, 99, "bob"]]})),
        ("talk.renameThread", json!({"chat": c, "thread": "5", "title": long})),
        ("talk.renameThread", json!({"chat": "zz@sample", "thread": "5", "title": "Tiles"})),
        ("talk.notifyThread", json!({"chat": c, "thread": "5", "level": 1})),
        ("talk.notifyThread", json!({"chat": c, "thread": "5", "level": "loud"})),
    ] {
        assert!(matches!(s.run(id, &v), Err(CmdError::Params(_))), "{id} {v}: {:?}", s.run(id, &v));
    }
    // Another conversation than the open one has no thread beside it.
    for (id, v) in [
        ("talk.closeThread", json!({"chat": row_id("sample", "r2")})),
        ("talk.startThread", json!({"chat": row_id("sample", "r2"), "title": "Roof", "text": "Hello"})),
    ] {
        assert!(matches!(s.run(id, &v), Err(CmdError::Disabled(_))), "{id}");
    }
    // What isn't written yet says so.
    for (id, v) in [
        ("talk.threads", json!({"chat": c})),
        ("talk.followedThreads", json!({})),
        ("talk.openThread", json!({"chat": c, "thread": "5"})),
        ("talk.closeThread", json!({"chat": c})),
        ("talk.startThread", json!({"chat": c, "title": "Walls", "text": "Hello"})),
        ("talk.renameThread", json!({"chat": c, "thread": "5", "title": "Tiles"})),
        ("talk.notifyThread", json!({"chat": c, "thread": "5", "level": "never"})),
    ] {
        assert_eq!(s.run(id, &v), Err(CmdError::Disabled(NOT_YET.into())), "{id}");
    }
    assert!(talk_jobs(&mut s).is_empty());
    done(s);
}
