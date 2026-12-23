// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: nothing is lost between a conversation and its threads. What the server says of them
//! changes what the open conversation shows, which its worker is then asked to say again; a message that
//! wasn't sent is always somewhere the user can reach; an answer to a thread's first message is in that
//! thread; and what isn't drawn isn't seen.

use quatrelle_model::pim::teams::{Fresh, Unsent};

use super::*;
use crate::TalkUnsent;

fn retell(from: Option<i64>) -> talk::Job {
    talk::Job::Retell { account: "sample".into(), room: "r1".into(), from }
}

fn retold(s: &mut Session, messages: Vec<ChatMessage>, more_before: bool) {
    s.apply(event(talk::Event::Retold { account: "sample".into(), room: "r1".into(), messages, more_before }));
}

fn plain(id: i64) -> ChatMessage {
    ChatMessage { replyable: true, ..message("r1", id, user("bob", "Bob")) }
}

fn read_to(s: &mut Session) -> Vec<i64> {
    talk_jobs(s).into_iter().filter_map(|j| if let talk::Job::MarkRead { last, .. } = j { Some(last) } else { None }).collect()
}

/// `beside`, looked at, its thread closed.
fn alone(name: &str) -> Session {
    let mut s = beside(name);
    s.run("talk.closeThread", &json!({"chat": r1()})).unwrap();
    s.module = Module::Talk;
    s.talk_focus(true);
    s.take_jobs();
    s
}

/// A thread that is known no more has its replies nowhere: the conversation is asked for again, from
/// where it is, and isn't marked read meanwhile. What comes takes the place of what it showed.
#[test]
fn a_thread_known_no_more_has_its_conversation_said_again() {
    let mut s = alone("talk-kept-lost");
    say(&mut s, vec![summary(5, "Roof", 2)]);
    assert_eq!(talk_jobs(&mut s), [], "nothing changed");
    say(&mut s, vec![]);
    assert_eq!(talk_jobs(&mut s), [retell(Some(1))]);
    news(&mut s, "r1", plain(12));
    assert_eq!(read_to(&mut s), Vec::<i64>::new(), "not up to what isn't shown");
    retold(&mut s, vec![plain(4), plain(5), in_thread(6, 5, "bob"), in_thread(7, 5, "ana"), plain(12)], true);
    assert_eq!((ids(&s.talk_chats.window), s.talk_chats.more_before), (vec!["4", "5", "6", "7", "12"], true));
    assert_eq!(read_to(&mut s), [12]);
    // The page before is asked for again from there.
    assert_eq!(s.run("talk.older", &json!({})).unwrap(), json!({"asked": true}));
    // Of another conversation, or with nothing at all to say: what is shown stays.
    s.apply(event(talk::Event::Retold { account: "sample".into(), room: "r2".into(), messages: vec![], more_before: true }));
    retold(&mut s, vec![], false);
    assert_eq!(s.talk_chats.window.len(), 5);
    done(s);
}

/// The one that is open keeps its replies in sight: they come back to the conversation as it closes,
/// by the user or because it is gone.
#[test]
fn an_open_thread_known_no_more_gives_back_as_it_closes() {
    let mut s = beside("talk-kept-closes");
    say(&mut s, vec![summary(3, "Doors", 1)]);
    assert_eq!((talk_jobs(&mut s), ids(&thread(&s).window)), (vec![], vec!["6", "7"]));
    s.run("talk.closeThread", &json!({"chat": r1()})).unwrap();
    assert_eq!(talk_jobs(&mut s), [open_job("r1", None, None), retell(Some(1))]);
    // Another opened in its place.
    let mut s2 = beside("talk-kept-closes-2");
    say(&mut s2, vec![summary(3, "Doors", 1)]);
    s2.run("talk.openThread", &json!({"chat": r1(), "thread": "3"})).unwrap();
    assert_eq!(talk_jobs(&mut s2), [open_job("r1", Some(3), None), retell(Some(1))]);
    s2.run("talk.closeThread", &json!({"chat": r1()})).unwrap();
    assert_eq!(talk_jobs(&mut s2), [open_job("r1", None, None)], "one that is listed takes nothing with it");
    // Gone from the server.
    let mut s3 = beside("talk-kept-closes-3");
    s3.apply(event(talk::Event::Thread { account: "sample".into(), room: "r1".into(), thread: 5, page: Err(THREAD_GONE.into()) }));
    assert_eq!(talk_jobs(&mut s3), [retell(Some(1))]);
    for s in [s, s2, s3] {
        done(s);
    }
}

/// The server has threads no more, or since a moment: its worker is told first, then says the
/// conversation as it is now.
#[test]
fn a_conversation_is_said_again_when_its_server_changes() {
    let mut s = beside("talk-kept-server");
    for threads in [false, true] {
        checked(&mut s, threads);
        let jobs = talk_jobs(&mut s);
        assert!(matches!(&jobs[..], [talk::Job::Start { threads: t, .. }, last] if *t == threads && *last == retell(Some(1))), "{jobs:?}");
    }
    done(s);
}

/// Stopped at an old message, the window is asked for again around it, and isn't replaced by the last
/// messages.
#[test]
fn a_window_stopped_at_a_message_stays_there() {
    let mut s = alone("talk-kept-around");
    let at = |s: &mut Session, m: &str| s.run("talk.openAt", &json!({"chat": r1(), "message": m})).unwrap();
    at(&mut s, "3");
    around(&mut s, "3", vec![plain(2), plain(3), plain(4)]);
    // Another quote clicked from there: all that is around it, not its first message alone.
    at(&mut s, "4");
    around(&mut s, "4", vec![plain(3), plain(4), plain(5), in_thread(6, 5, "bob")]);
    assert_eq!(ids(&s.talk_chats.window), ["3", "4", "5"]);
    s.take_jobs();
    say(&mut s, vec![]);
    assert_eq!(talk_jobs(&mut s), [talk::Job::OpenAt { account: "sample".into(), room: "r1".into(), message: 4 }]);
    retold(&mut s, vec![plain(90)], true);
    assert_eq!(ids(&s.talk_chats.window), ["3", "4", "5"]);
    around(&mut s, "4", vec![plain(3), plain(4), plain(5), in_thread(6, 5, "bob")]);
    assert_eq!(ids(&s.talk_chats.window), ["3", "4", "5", "6"]);
    done(s);
}

/// Asked for again by the engine, what is around the message shown changes the window and nothing else:
/// that a thread is gone is still said, and the thread the user has open stays.
#[test]
fn what_is_asked_for_again_changes_the_window_alone() {
    let mut s = alone("talk-kept-quietly");
    let at = |s: &mut Session| s.run("talk.openAt", &json!({"chat": r1(), "message": "4"})).unwrap();
    let came = |s: &mut Session, found: bool| {
        let messages = if found { vec![plain(4), in_thread(6, 5, "bob")] } else { vec![] };
        s.apply(event(talk::Event::Around { account: "sample".into(), room: "r1".into(), messages, at: "4".into(), found }));
    };
    at(&mut s);
    around(&mut s, "4", vec![plain(4)]);
    for found in [true, false] {
        say(&mut s, vec![summary(5, "Roof", 2)]);
        s.run("talk.openThread", &json!({"chat": r1(), "thread": "5"})).unwrap();
        s.apply(event(talk::Event::Thread { account: "sample".into(), room: "r1".into(), thread: 5, page: Err(THREAD_GONE.into()) }));
        came(&mut s, found);
        assert_eq!((s.talk_chats.note.as_deref(), s.talk_chats.held("4").is_some()), (Some(THREAD_GONE), true), "{found}");
    }
    // Another thread has the conversation's place as this one goes.
    say(&mut s, vec![summary(5, "Roof", 2), summary(2, "Walls", 1)]);
    s.run("talk.openThread", &json!({"chat": r1(), "thread": "2"})).unwrap();
    s.talk_chats.thread.as_mut().unwrap().alone = true;
    say(&mut s, vec![summary(2, "Walls", 1)]);
    came(&mut s, true);
    assert_eq!((thread(&s).root, ids(&s.talk_chats.window)), (2, vec!["4", "6"]));
    // By the user, it does all the rest.
    at(&mut s);
    came(&mut s, true);
    assert!(s.talk_chats.note.is_none() && s.talk_chats.thread.is_none());
    done(s);
}

/// The conversation that is open, opened again ("Go to the newest messages"): its worker is told it was
/// left, or it would say nothing.
#[test]
fn the_open_conversation_opened_again_is_read_again() {
    let mut s = alone("talk-kept-again");
    let job = |room: Option<&str>| talk::Job::Open { account: "sample".into(), room: room.map(Into::into), focused: true };
    s.run("talk.open", &json!({"chat": r1()})).unwrap();
    assert_eq!(talk_jobs(&mut s), [job(None), job(Some("r1"))]);
    s.run("talk.open", &json!({"chat": row_id("sample", "r2")})).unwrap();
    assert_eq!(talk_jobs(&mut s), [job(Some("r2"))], "another of the same account takes its place by itself");
    done(s);
}

fn going(seq: u64, local: &str, thread: Option<&str>, state: OutState) -> Outgoing {
    Outgoing { seq, local: local.into(), chat: r1(), thread: thread.map(Into::into), state, ..Outgoing::default() }
}

fn not_sent(reason: Unsent) -> OutState {
    OutState::NotSent { reason, code: None }
}

fn outbox(s: &mut Session, outgoing: Vec<Outgoing>) {
    s.apply(event(talk::Event::Outbox { account: "sample".into(), outgoing }));
}

fn told(s: &mut Session) -> Vec<Option<String>> {
    std::iter::from_fn(|| s.take_talk_unsent()).map(|TalkUnsent { thread, .. }| thread).collect()
}

/// A message that wasn't sent is in its thread while that is open, else in the conversation: whether its
/// thread is closed, gone, or of a server that has none any more, it can be sent again or deleted.
#[test]
fn a_message_that_wasnt_sent_is_always_within_reach() {
    let mut s = beside("talk-kept-unsent");
    let of = |s: &Session| {
        let locals = |l: &[Outgoing]| l.iter().map(|o| o.local.clone()).collect::<Vec<_>>();
        (locals(&s.talk_chats.outgoing), s.talk_chats.thread.as_ref().map(|t| locals(&t.outgoing)).unwrap_or_default())
    };
    let all = || {
        vec![
            going(1, "waits", Some("5"), OutState::Waiting),
            going(2, "here", Some("5"), not_sent(Unsent::Refused)),
            going(3, "gone", Some("4"), not_sent(Unsent::ThreadGone)),
            Outgoing { what: OutKind::Edit { message: "local:gone".into(), created: 0 }, ..going(4, "of-gone", None, OutState::Waiting) },
        ]
    };
    outbox(&mut s, all());
    assert_eq!(of(&s), (vec!["gone".to_string(), "of-gone".into()], vec!["waits".to_string(), "here".into()]));
    s.run("talk.closeThread", &json!({"chat": r1()})).unwrap();
    assert_eq!(of(&s).0, ["here", "gone", "of-gone"]);
    say(&mut s, vec![]);
    assert_eq!(of(&s).0, ["here", "gone", "of-gone"]);
    s.take_jobs();
    s.run("talk.retry", &json!({"local": "gone"})).unwrap();
    s.run("talk.discard", &json!({"local": "here"})).unwrap();
    assert_eq!(talk_jobs(&mut s).len(), 2);
    done(s);
}

/// It is told when it was thought to be on its way, once each time, and by its place; not what the last
/// start had told already, nor a gesture.
#[test]
fn a_message_refused_later_is_told_once_with_its_place() {
    let mut s = beside("talk-kept-late");
    outbox(&mut s, vec![going(1, "old", Some("4"), not_sent(Unsent::ThreadGone))]);
    assert_eq!(told(&mut s), Vec::<Option<String>>::new(), "it wasn't sent before this start either");
    let old = || going(1, "old", Some("4"), not_sent(Unsent::ThreadGone));
    let edit = |state| Outgoing { what: OutKind::Edit { message: "1".into(), created: 0 }, ..going(4, "edit", None, state) };
    let waits = |l: &str, seq, t: Option<&str>| going(seq, l, t, OutState::Waiting);
    outbox(&mut s, vec![old(), waits("a", 2, Some("5")), waits("b", 3, None), edit(OutState::Waiting)]);
    assert_eq!(told(&mut s), Vec::<Option<String>>::new());
    let refused = |l: &str, seq, t: Option<&str>| going(seq, l, t, not_sent(Unsent::Refused));
    let after = || vec![old(), refused("a", 2, Some("5")), refused("b", 3, None), edit(not_sent(Unsent::Refused))];
    outbox(&mut s, after());
    assert_eq!(told(&mut s), [Some("5".to_string()), None]);
    outbox(&mut s, after());
    assert_eq!(told(&mut s), Vec::<Option<String>>::new(), "once");
    // Refused as it came (the outbox had no room for it), and sent again in vain.
    let mut more = after();
    more.push(refused("c", 0, Some("9")));
    outbox(&mut s, more);
    assert_eq!(told(&mut s), [Some("9".to_string())]);
    outbox(&mut s, vec![waits("b", 3, None)]);
    outbox(&mut s, vec![refused("b", 3, None)]);
    assert_eq!(told(&mut s), [None]);
    // A conversation left with a hundred of them is told of once.
    outbox(&mut s, (1..=100).map(|n| waits(&format!("n{n}"), n, None)).collect());
    outbox(&mut s, (1..=100).map(|n| refused(&format!("n{n}"), n, None)).collect());
    assert_eq!(told(&mut s), [None]);
    done(s);
}

/// The server puts an answer to a thread's first message in that thread: so it is said, shown there, and
/// refused while another thread, or none, is open.
#[test]
fn an_answer_to_the_first_message_of_a_thread_is_in_it() {
    let mut s = beside("talk-kept-head");
    say(&mut s, vec![summary(5, "Roof", 2), summary(2, "Walls", 1)]);
    let answer = |m: &str| json!({"text": "Yes", "replyTo": m});
    assert_eq!(sent(&mut s, "talk.send", &answer("5")), Place { thread: Some(5), ..Place::answering(Some(5)) });
    assert!(matches!(s.run("talk.send", &answer("2")), Err(CmdError::Disabled(_))), "its thread isn't the one open");
    assert_eq!(sent(&mut s, "talk.send", &answer("3")), Place::answering(Some(3)), "it begins none");
    // Known by the message alone.
    let mark = Some(ThreadMark { root: "4".into(), title: Some("Doors".into()), replies: Some(0) });
    s.talk_chats.window.iter_mut().filter(|m| m.id == "4").for_each(|m| m.thread.clone_from(&mark));
    assert!(matches!(s.run("talk.send", &answer("4")), Err(CmdError::Disabled(_))));
    s.run("talk.closeThread", &json!({"chat": r1()})).unwrap();
    s.take_jobs();
    assert!(matches!(s.run("talk.send", &answer("5")), Err(CmdError::Disabled(_))));
    assert!(talk_jobs(&mut s).is_empty(), "nothing went");
    done(s);
}

/// Open and not drawn (the microphone of its conversation has the place), a thread isn't seen: what
/// comes in it stays new, and a mention is announced.
#[test]
fn a_thread_that_isnt_drawn_isnt_seen() {
    let mut s = beside("talk-kept-hidden");
    s.module = Module::Talk;
    s.run("notify.source", &json!({"source": "talk", "of": "all"})).unwrap();
    s.talk_focus(true);
    s.take_jobs();
    s.talk_chats.thread.as_mut().unwrap().hidden = true;
    let seen = |s: &mut Session| talk_jobs(s).iter().filter(|j| matches!(j, talk::Job::ThreadSeen { .. })).count();
    let naming = |id: i64| ChatMessage { mentions: vec![Mention { user_id: Some("ana".into()), ..Mention::default() }], ..in_thread(id, 5, "bob") };
    say(&mut s, vec![ThreadSummary { fresh: Fresh::Some, ..summary(5, "Roof", 3) }]);
    news(&mut s, "r1", naming(10));
    s.talk_focus(true);
    assert_eq!((announced(&mut s).len(), seen(&mut s)), (1, 0));
    assert!(s.talk_chats.threads_of(&r1())[0].fresh.any());
    // The next one opened isn't either, until the window says.
    s.run("talk.closeThread", &json!({"chat": r1()})).unwrap();
    s.run("talk.openThread", &json!({"chat": r1(), "thread": "5"})).unwrap();
    assert!(thread(&s).hidden);
    s.set_clock(NOW + 60, 0);
    let messages = vec![in_thread(6, 5, "bob"), naming(10)];
    page(&mut s, ThreadPage { summary: summary(5, "Roof", 3), messages, ..Default::default() });
    s.talk_chats.thread.as_mut().unwrap().hidden = false;
    s.talk_focus(true);
    news(&mut s, "r1", naming(11));
    s.talk_focus(true);
    assert_eq!((announced(&mut s).len(), seen(&mut s)), (0, 2), "drawn, it is");
    done(s);
}

/// What was kept here for a thread is the conversation's once that one can't be opened any more: when
/// its worker said so, not before it said anything.
#[test]
fn a_thread_is_left_once_its_worker_said_it_isnt_there() {
    let mut s = beside("talk-kept-left");
    let left = |s: &Session, chat: &str, root| s.talk_chats.thread_left(chat, root);
    assert!(!left(&s, &r1(), 5) && left(&s, &r1(), 4));
    say(&mut s, vec![]);
    assert!(!left(&s, &r1(), 5), "it is open");
    s.run("talk.closeThread", &json!({"chat": r1()})).unwrap();
    assert!(left(&s, &r1(), 5));
    let r2 = row_id("sample", "r2");
    assert!(!left(&s, &r2, 5), "nobody said which it has");
    checked(&mut s, false);
    assert!(left(&s, &r2, 5));
    done(s);
}
