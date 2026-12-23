// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the threads of Talk's conversations. Until they are written whole, a server that has
//! them is as one that hasn't; kept apart, a thread is a second window beside the conversation's, and
//! everything done to a message is done to one it alone holds; what is written in it is shown there,
//! and goes nowhere else.

use quatrelle_model::pim::talk::{
    Place, THREAD_GONE, THREAD_LONG_TITLE, THREAD_NOT_YOURS, THREAD_OFFLINE, THREAD_UNTITLED, THREADS_KEPT, ThreadPage,
};
use quatrelle_model::pim::teams::{NotifyLevel, OutKind, ThreadMark, ThreadSummary};

use super::*;
use crate::OpenThread;

/// Nothing is lost between the two: said again, not sent, answered, not drawn.
mod kept;
/// What comes in the threads: sorted, new, read, announced.
mod news;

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

/// Nothing is offered, asked nor hidden of threads on a server that has none; nor on one that has some,
/// where they aren't kept apart.
#[test]
fn threads_change_nothing_where_they_are_not() {
    for (apart, has) in [(false, true), (true, false)] {
        let mut s = started("talk-threads-off");
        assert!(talk::threads_written() && s.talk_chats.threads.apart, "they are kept apart unless a test says otherwise");
        s.talk_chats.threads.apart = apart;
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
    let first = Place { reply_to: Some(5), ..there.clone() };
    assert_eq!(sent(&mut s, "talk.send", &json!({"text": "Yes", "replyTo": "5"})), first, "the conversation shows it too");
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

/// Each of the two boxes loads for an edit what is shown over it alone: its message, or the words that
/// go out for it, or a message of its own still going out.
#[test]
fn an_edit_loads_what_is_shown_over_its_box() {
    let mut s = beside("talk-threads-typed");
    let here = |s: &Session, id: &str| s.chat_typed(crate::ChatService::Talk, id).map(|t| t.text);
    let there = |s: &Session, id: &str| s.talk_thread_typed(id).map(|t| t.text);
    let words = s.talk_chats.held("7").unwrap().body.plain();
    assert_eq!((here(&s, "7"), there(&s, "7")), (None, Some(words)), "the thread alone holds it");
    assert_eq!((there(&s, "6"), there(&s, "99")), (None, None), "another's, and none");
    let body = |text: &str| crate::mime::teams_compose(text, &[], &[]);
    let going = |local: &str, thread: Option<&str>| Outgoing {
        local: local.into(),
        chat: r1(),
        thread: thread.map(Into::into),
        body: body(local),
        ..Outgoing::default()
    };
    let what = OutKind::Edit { message: "7".into(), created: 0 };
    let outgoing = vec![going("in", Some("5")), going("out", None), Outgoing { what, body: body("Tiles"), ..going("of-7", None) }];
    s.apply(event(talk::Event::Outbox { account: "sample".into(), outgoing }));
    assert_eq!((here(&s, "7"), there(&s, "7").as_deref()), (None, Some("Tiles")));
    assert_eq!((here(&s, "local:in"), there(&s, "local:in").as_deref()), (None, Some("in")));
    assert_eq!((here(&s, "local:out").as_deref(), there(&s, "local:out")), (Some("out"), None));
    assert!(s.chat_change_of(crate::ChatService::Talk, "7").is_none(), "nor is it a change of the conversation's");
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
    assert!(talk_jobs(&mut s).is_empty());
    done(s);
}

fn open_job(room: &str, thread: Option<i64>, at: Option<i64>) -> talk::Job {
    talk::Job::OpenThread { account: "sample".into(), room: room.into(), thread, at }
}

fn around(s: &mut Session, at: &str, messages: Vec<ChatMessage>) {
    s.apply(event(talk::Event::Around { account: "sample".into(), room: "r1".into(), messages, at: at.into(), found: true }));
}

#[test]
fn a_thread_is_opened_and_put_away() {
    let mut s = beside("talk-threads-open");
    let c = r1();
    let of = |chat: &str, thread: &str| json!({"chat": chat, "thread": thread});
    say(&mut s, vec![summary(5, "Roof", 2), summary(2, "Walls", 1)]);
    assert_eq!(s.run("talk.threads", &json!({"chat": c})).unwrap(), json!({"asked": true}));
    assert_eq!(talk_jobs(&mut s), [talk::Job::Threads { account: "sample".into(), room: "r1".into() }]);
    // Another one: its title and its first message are here already.
    s.run("talk.openThread", &json!({"chat": c, "thread": "2", "message": "8"})).unwrap();
    assert_eq!(talk_jobs(&mut s), [open_job("r1", Some(2), Some(8))]);
    assert_eq!((thread(&s).root, thread(&s).summary.title.as_deref(), thread(&s).loading), (2, Some("Walls"), true));
    assert!(thread(&s).head.as_ref().is_some_and(|m| m.id == "2") && thread(&s).window.is_empty());
    // The same again, for its newest: what it shows stays until they come.
    s.run("talk.openThread", &of(&c, "5")).unwrap();
    page(&mut s, ThreadPage { summary: summary(5, "Roof", 2), messages: vec![in_thread(6, 5, "bob")], ..Default::default() });
    s.take_jobs();
    s.run("talk.openThread", &of(&c, "5")).unwrap();
    assert_eq!((ids(&thread(&s).window), thread(&s).loading), (vec!["6"], true));
    assert_eq!(talk_jobs(&mut s), [open_job("r1", Some(5), None)]);
    s.run("talk.closeThread", &json!({"chat": c})).unwrap();
    assert!(s.talk_chats.thread.is_none() && s.talk_chats.window.len() == 5);
    assert_eq!(talk_jobs(&mut s), [open_job("r1", None, None)]);
    assert!(matches!(s.run("talk.closeThread", &json!({"chat": c})), Err(CmdError::Disabled(_))), "none is open");
    // Of another conversation: that one first, then its thread, known here or not.
    s.run("talk.openThread", &of(&row_id("sample", "r2"), "77")).unwrap();
    assert_eq!(s.talk_chats.open.as_deref(), Some(row_id("sample", "r2").as_str()));
    let jobs = talk_jobs(&mut s);
    assert!(matches!(&jobs[..], [talk::Job::Open { room: Some(r), .. }, last] if r == "r2" && *last == open_job("r2", Some(77), None)), "{jobs:?}");
    // It is known once the server showed it, and then has its line.
    assert!(s.talk_chats.thread_known(&row_id("sample", "r2"), 77).is_none());
    let bills = ThreadPage { summary: summary(77, "Bills", 0), ..Default::default() };
    s.apply(event(talk::Event::Thread { account: "sample".into(), room: "r2".into(), thread: 77, page: Ok(Box::new(bills)) }));
    assert_eq!(s.talk_chats.threads_of(&row_id("sample", "r2")).len(), 1);
    s.run("talk.open", &json!({"chat": c})).unwrap();
    assert!(s.talk_chats.thread.is_none(), "it goes with its conversation");
    done(s);
}

/// A reply that came while its thread was being read is in neither page: it is kept.
#[test]
fn a_reply_that_comes_while_the_thread_is_read_is_not_lost() {
    let mut s = beside("talk-threads-race");
    s.run("talk.openThread", &json!({"chat": r1(), "thread": "5"})).unwrap();
    s.talk_chats.thread.as_mut().unwrap().window.push_back(in_thread(9, 5, "bob"));
    page(&mut s, ThreadPage { summary: summary(5, "Roof", 2), messages: vec![in_thread(7, 5, "ana")], more_before: true, ..Default::default() });
    assert_eq!(ids(&thread(&s).window), ["7", "9"]);
    let messages = vec![in_thread(6, 5, "bob")];
    page(&mut s, ThreadPage { summary: summary(5, "Roof", 2), messages, newer_left: true, ..Default::default() });
    assert_eq!(ids(&thread(&s).window), ["6"], "opened further up, there would be a hole between them");
    done(s);
}

/// Whatever leads to a message (a quote, a pin, a result, a reminder) leads to a thread's reply there.
#[test]
fn what_leads_to_a_reply_opens_its_thread_at_it() {
    let mut s = beside("talk-threads-around");
    let at = |m: &str| json!({"chat": r1(), "message": m});
    // Shown by the open thread: nothing is looked for.
    s.run("talk.openAt", &at("6")).unwrap();
    assert_eq!(talk_jobs(&mut s), [open_job("r1", Some(5), Some(6))]);
    s.run("talk.closeThread", &json!({"chat": r1()})).unwrap();
    s.run("talk.openHit", &at("6")).unwrap();
    s.take_jobs();
    around(&mut s, "6", vec![message("r1", 4, user("bob", "Bob")), in_thread(6, 5, "bob")]);
    assert_eq!((thread(&s).root, talk_jobs(&mut s)), (5, vec![open_job("r1", Some(5), Some(6))]));
    assert_eq!((ids(&s.talk_chats.window).len(), s.talk_chats.newer_left_out), (5, false), "the conversation is where it was");
    // One of the conversation comes without the replies around it, and takes the place of a thread
    // that hid it.
    s.talk_chats.thread.as_mut().unwrap().alone = true;
    s.run("talk.openAt", &at("4")).unwrap();
    s.take_jobs();
    around(&mut s, "4", vec![message("r1", 4, user("bob", "Bob")), in_thread(6, 5, "bob"), in_thread(8, 3, "bob")]);
    assert_eq!(ids(&s.talk_chats.window), ["4", "8"], "the answer to 3, which begins no thread known, stays");
    assert!(s.talk_chats.thread.is_none() && s.talk_chats.focus.as_deref() == Some("4"));
    assert_eq!(talk_jobs(&mut s), [open_job("r1", None, None)]);
    done(s);
}

#[test]
fn a_thread_begins_with_its_title_and_waits_as_any_message() {
    let mut s = beside("talk-threads-start");
    s.apply(event(talk::Event::Status { account: "sample".into(), status: Status::Offline }));
    let v = json!({"chat": r1(), "title": " Wa\u{202E}lls\n", "text": "Who comes?"});
    let local = s.run("talk.startThread", &v).unwrap()["local"].as_str().unwrap().to_string();
    let place = Place { title: Some("Walls".into()), ..Place::default() };
    let sent = talk::Job::Send { account: "sample".into(), room: "r1".into(), local, text: "Who comes?".into(), place };
    assert_eq!(talk_jobs(&mut s), [sent]);
    done(s);
}

fn thread_done(s: &mut Session, ask: u64, error: Option<&str>) {
    s.apply(event(talk::Event::ThreadDone { account: "sample".into(), room: "r1".into(), ask, error: error.map(Into::into) }));
}

#[test]
fn a_thread_is_renamed_by_who_may_online_one_change_at_a_time() {
    let mut s = beside("talk-threads-rename");
    let rename = json!({"chat": r1(), "thread": "5", "title": " Tiles "});
    let ask = s.run("talk.renameThread", &rename).unwrap()["ask"].as_u64().unwrap();
    let title = "Tiles".to_string();
    assert_eq!(talk_jobs(&mut s), [talk::Job::RenameThread { account: "sample".into(), room: "r1".into(), ask, thread: 5, title }]);
    assert_eq!(thread(&s).summary.title.as_deref(), Some("Roof"), "not before the server says so");
    assert!(matches!(s.run("talk.renameThread", &rename), Err(CmdError::Disabled(_))), "one at a time");
    thread_done(&mut s, ask + 1, None);
    assert!(s.talk_chats.threads.going.is_some(), "the answer to another ask");
    thread_done(&mut s, ask, Some(THREAD_NOT_YOURS));
    assert_eq!((s.talk_chats.threads.going.clone(), s.talk_chats.threads.refused.clone()), (None, Some((r1(), 5, THREAD_NOT_YOURS.into()))));
    // How it tells of its replies: anyone's to say.
    let ask = s.run("talk.notifyThread", &json!({"chat": r1(), "thread": "5", "level": "all"})).unwrap()["ask"].as_u64().unwrap();
    let level = NotifyLevel::All;
    assert_eq!(talk_jobs(&mut s), [talk::Job::ThreadLevel { account: "sample".into(), room: "r1".into(), ask, thread: 5, level }]);
    assert!(s.talk_chats.threads.refused.is_none(), "another was asked");
    thread_done(&mut s, ask, None);
    let why = |s: &mut Session, v: &serde_json::Value| match s.run("talk.renameThread", v) {
        Err(CmdError::Disabled(why)) => why,
        other => panic!("{other:?}"),
    };
    why(&mut s, &json!({"chat": r1(), "thread": "4", "title": "Tiles"}));
    // Neither a moderator nor who began it.
    let plain = TalkRoom { participant_type: 3, ..room("r1", "Agenda", 100) };
    rooms(&mut s, "sample", vec![plain.clone()]);
    assert_eq!(why(&mut s, &rename), THREAD_NOT_YOURS);
    say(&mut s, vec![ThreadSummary { own: true, ..summary(5, "Roof", 2) }]);
    s.apply(event(talk::Event::Status { account: "sample".into(), status: Status::Offline }));
    assert_eq!(why(&mut s, &rename), THREAD_OFFLINE);
    up_to_date(&mut s, "sample");
    rooms(&mut s, "sample", vec![TalkRoom { read_only: true, ..plain.clone() }]);
    why(&mut s, &rename);
    rooms(&mut s, "sample", vec![plain]);
    assert!(talk_jobs(&mut s).iter().all(|j| !matches!(j, talk::Job::RenameThread { .. })));
    s.run("talk.renameThread", &rename).unwrap();
    done(s);
}

#[test]
fn the_threads_followed_are_one_list_of_every_account() {
    let mut s = beside("talk-threads-followed");
    let said = |s: &mut Session, threads: Vec<(&str, ThreadSummary)>, more: bool, error: Option<&str>| {
        let threads = threads.into_iter().map(|(t, x)| (t.to_string(), x)).collect();
        s.apply(event(talk::Event::Followed { account: "sample".into(), threads, more, error: error.map(Into::into) }));
    };
    let listed = |s: &Session| s.talk_chats.followed.list.iter().map(|(r, t)| (r.clone(), t.root.clone())).collect::<Vec<_>>();
    let ask = |s: &mut Session, v: serde_json::Value| s.run("talk.followedThreads", &v).unwrap()["asked"].as_bool().unwrap();
    assert!(ask(&mut s, json!({"show": true})) && s.talk_chats.followed.shown);
    assert_eq!(talk_jobs(&mut s), [talk::Job::Followed { account: "sample".into() }]);
    assert!(!ask(&mut s, json!({})), "asked already");
    let odd = ThreadSummary { root: "../5".into(), ..Default::default() };
    said(&mut s, vec![("r1", summary(5, "Roof", 2)), ("r2", summary(9, "Bills", 1)), ("zz", summary(3, "Gone", 1)), ("r1", odd)], true, None);
    let both = vec![(row_id("sample", "r2"), "9".to_string()), (r1(), "5".to_string())];
    assert_eq!((listed(&s), s.talk_chats.followed.more), (both.clone(), true));
    assert!(s.talk_chats.followed.waiting.is_empty() && s.talk_chats.followed.list.iter().all(|(_, t)| t.followed));
    // One that couldn't be read says why; those told stay.
    assert!(ask(&mut s, json!({})));
    said(&mut s, vec![], false, Some("Nextcloud answered 500: x"));
    assert_eq!((listed(&s), s.talk_chats.followed.more), (both, true));
    assert_eq!(s.talk_chats.followed.error.as_deref(), Some("Nextcloud answered 500: x"));
    // What its conversation says of one is said here too.
    say(&mut s, vec![ThreadSummary { last_at: i64::MAX, ..summary(5, "Tiles", 3) }]);
    let (_, first) = &s.talk_chats.followed.list[0];
    assert_eq!((first.title.as_deref(), first.replies, first.followed), (Some("Tiles"), 3, true));
    // Put away, nothing is asked; and they go when their server has threads no more.
    s.take_jobs();
    assert!(!ask(&mut s, json!({"show": false})) && !s.talk_chats.followed.shown && talk_jobs(&mut s).is_empty());
    s.talk_chats.followed.shown = true;
    checked(&mut s, false);
    assert!(s.talk_chats.followed.list.is_empty() && !s.talk_chats.followed.shown && s.talk_chats.followed.error.is_none());
    assert!(s.talk_chats.thread.is_none() && s.talk_chats.threads_of(&r1()).is_empty());
    done(s);
}
