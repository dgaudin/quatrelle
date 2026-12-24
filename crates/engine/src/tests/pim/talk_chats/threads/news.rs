// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: what comes in the threads. A reply is in its thread and nowhere else; it is new until
//! its thread is seen; the conversation is read up to it, but not while its thread hides it; it is
//! announced as its thread says, once whichever way it comes, and a mention always.

use quatrelle_model::pim::talk::{NoteActor, NoteKind, Noticed, TalkNote, TalkNotice};
use quatrelle_model::pim::teams::{Fresh, NotifyLevel};

use super::*;
use crate::Announced;

/// [`beside`], the Talk module looked at.
fn looked_at(name: &str) -> Session {
    let mut s = beside(name);
    s.module = Module::Talk;
    s.talk_focus(true);
    s.take_jobs();
    s
}

fn reply(id: i64, root: i64) -> ChatMessage {
    in_thread(id, root, "bob")
}

fn naming(m: ChatMessage) -> ChatMessage {
    ChatMessage { mentions: vec![Mention { user_id: Some("ana".into()), ..Mention::default() }], ..m }
}

fn level(root: i64, title: &str, level: NotifyLevel) -> ThreadSummary {
    ThreadSummary { level, ..summary(root, title, 1) }
}

fn mention(id: i64, message: i64, thread: Option<i64>) -> TalkNotice {
    let actor = Some(NoteActor { id: "bob".into(), name: "Bob".into(), guest: false, federated: None });
    let kind = NoteKind::Chat { message, thread };
    let note = TalkNote { id, token: "r1".into(), kind, at: NOW, actor, should_notify: true, room_name: String::new() };
    TalkNotice { note, what: Noticed::Mention { text: "hi".into() }, fresh: true }
}

fn notices(s: &mut Session, notices: Vec<TalkNotice>) {
    s.apply(event(talk::Event::Notices { account: "sample".into(), notices, first: false }));
}

/// What was announced: the message, and its thread's title.
fn told(s: &mut Session) -> Vec<(String, Option<String>)> {
    announced(s).into_iter().map(|a| (a.message, a.thread.map(|(_, title)| title))).collect()
}

fn one(id: &str, title: &str) -> Vec<(String, Option<String>)> {
    vec![(id.to_string(), Some(title.to_string()))]
}

fn read_jobs(s: &mut Session) -> Vec<(Option<i64>, i64)> {
    let of = |j| match j {
        talk::Job::MarkRead { last, .. } => Some((None, last)),
        talk::Job::ThreadSeen { thread, last, .. } => Some((Some(thread), last)),
        _ => None,
    };
    talk_jobs(s).into_iter().filter_map(of).collect()
}

/// The conversation of `beside`, elsewhere on screen; every setting at what announces most.
fn away(name: &str) -> Session {
    let mut s = looked_at(name);
    s.run("notify.source", &json!({"source": "talk", "of": "all"})).unwrap();
    say(&mut s, vec![summary(5, "Roof", 2), summary(2, "Walls", 1)]);
    s.talk_focus(false);
    s.take_jobs();
    s
}

#[test]
fn a_reply_goes_in_its_thread_and_nowhere_else() {
    let mut s = looked_at("talk-news-sort");
    say(&mut s, vec![summary(5, "Roof", 2), summary(2, "Walls", 1)]);
    for m in [reply(10, 5), reply(11, 2), reply(12, 3), message("r1", 13, user("bob", "Bob"))] {
        news(&mut s, "r1", m);
    }
    assert_eq!(ids(&s.talk_chats.window), ["1", "2", "3", "4", "5", "12", "13"], "3 begins no thread known: its answer stays");
    assert_eq!(ids(&thread(&s).window), ["6", "7", "10"]);
    // Its thread is said to be one: it goes there; the one open takes those of its own.
    say(&mut s, vec![summary(3, "Doors", 1), summary(5, "Roof", 2)]);
    assert_eq!(ids(&s.talk_chats.window), ["1", "2", "3", "4", "5", "13"]);
    done(s);
}

/// A thread is begun once its first message is sent: what answered meanwhile was in the conversation.
#[test]
fn a_conversation_left_empty_is_said_again() {
    let mut s = looked_at("talk-news-empty");
    open(&mut s, "r1");
    s.apply(event(talk::Event::Messages {
        account: "sample".into(),
        room: "r1".into(),
        messages: vec![reply(20, 9), reply(21, 9)],
        older: false,
        more_before: true,
    }));
    s.take_jobs();
    say(&mut s, vec![summary(9, "Doors", 2)]);
    assert!(s.talk_chats.window.is_empty());
    assert_eq!(talk_jobs(&mut s), [talk::Job::Retell { account: "sample".into(), room: "r1".into(), from: None }]);
    say(&mut s, vec![summary(9, "Doors", 2)]);
    assert!(talk_jobs(&mut s).is_empty(), "once");
    done(s);
}

#[test]
fn the_conversation_is_read_up_to_the_last_reply_of_its_threads() {
    let mut s = looked_at("talk-news-read");
    news(&mut s, "r1", reply(10, 5));
    assert_eq!(read_jobs(&mut s), [(None, 10)], "past the last line it shows");
    // Hidden by its thread, it isn't read; seen again, it is.
    s.talk_chats.thread.as_mut().unwrap().alone = true;
    s.talk_focus(true);
    s.take_jobs();
    news(&mut s, "r1", reply(11, 5));
    news(&mut s, "r1", message("r1", 12, user("bob", "Bob")));
    s.talk_focus(true);
    assert_eq!(read_jobs(&mut s), [(Some(5), 11)]);
    s.run("talk.closeThread", &json!({"chat": r1()})).unwrap();
    s.talk_focus(true);
    assert_eq!(read_jobs(&mut s), [(None, 12)]);
    // The next one opened begins hidden too, until the window says: nothing is read in between.
    s.run("talk.openThread", &json!({"chat": r1(), "thread": "5"})).unwrap();
    assert!(thread(&s).alone);
    done(s);
}

#[test]
fn a_thread_is_new_until_it_is_seen() {
    let mut s = looked_at("talk-news-fresh");
    let fresh = |s: &Session| s.talk_chats.threads_of(&r1()).iter().map(|t| (t.root.clone(), t.fresh.any())).collect::<Vec<_>>();
    let new = |root: i64, title: &str| ThreadSummary { fresh: Fresh::Some, ..summary(root, title, 3) };
    say(&mut s, vec![new(5, "Roof"), new(2, "Walls")]);
    let still = |roof: bool, walls: bool| vec![("5".to_string(), roof), ("2".to_string(), walls)];
    news(&mut s, "r1", reply(10, 5));
    assert_eq!(fresh(&s), still(true, true), "the conversation seen isn't its threads seen");
    s.talk_focus(false);
    s.take_jobs();
    s.talk_focus(false);
    assert_eq!((read_jobs(&mut s), fresh(&s)), (vec![], still(true, true)), "nobody looks");
    s.talk_focus(true);
    s.talk_focus(true);
    let seen: Vec<_> = read_jobs(&mut s).into_iter().filter(|(t, _)| t.is_some()).collect();
    assert_eq!((seen, fresh(&s)), (vec![(Some(5), 10)], still(false, true)), "once, and that one alone");
    assert!(!thread(&s).summary.fresh.any());
    // "Mark as read" on the conversation is all of them, up to the last message known.
    s.run("talk.setRead", &json!({"chat": r1(), "read": true})).unwrap();
    let seen: Vec<_> = read_jobs(&mut s).into_iter().filter(|(t, _)| t.is_some()).collect();
    assert_eq!((seen, fresh(&s)), (vec![(Some(2), 10)], still(false, false)));
    // Opened further up, its end isn't seen.
    let messages = vec![reply(6, 5)];
    page(&mut s, ThreadPage { summary: summary(5, "Roof", 9), messages, newer_left: true, ..Default::default() });
    s.talk_focus(true);
    assert!(read_jobs(&mut s).is_empty());
    done(s);
}

#[test]
fn a_reply_is_announced_with_its_thread_as_the_thread_says() {
    let mut s = away("talk-news-told");
    news(&mut s, "r1", reply(10, 2));
    assert_eq!(told(&mut s), one("10", "Walls"));
    // Its own level before its conversation's, both ways; the conversation's mute before all.
    let room_at = |notification_level: u8, muted_until: i64| TalkRoom { notification_level, muted_until, ..room("r1", "Agenda", 100) };
    let mut id = 20;
    for (of_room, muted, of_thread, says) in [
        (3, 0, NotifyLevel::All, true),
        (3, 0, NotifyLevel::Default, false),
        (1, 0, NotifyLevel::Never, false),
        (1, 0, NotifyLevel::Mentions, false),
        (1, 0, NotifyLevel::Default, true),
        (1, NOW + 9_000, NotifyLevel::All, false),
    ] {
        id += 1;
        s.set_clock(NOW + id * 10, 0);
        rooms(&mut s, "sample", vec![room_at(of_room, muted)]);
        say(&mut s, vec![level(2, "Walls", of_thread)]);
        news(&mut s, "r1", reply(id, 2));
        assert_eq!(told(&mut s).len(), usize::from(says), "{of_room} {muted} {of_thread:?}");
    }
    done(s);
}

/// Each place has its own: a thread's news aren't added to its conversation's.
#[test]
fn announcements_are_grouped_by_thread() {
    let mut s = away("talk-news-grouped");
    for m in [message("r1", 10, user("bob", "Bob")), reply(11, 2), reply(12, 5)] {
        news(&mut s, "r1", m);
    }
    assert_eq!(told(&mut s).len(), 3);
    news(&mut s, "r1", reply(13, 2));
    news(&mut s, "r1", reply(14, 2));
    news(&mut s, "r1", message("r1", 15, user("bob", "Bob")));
    s.set_clock(NOW + 6, 0);
    let a = announced(&mut s);
    assert_eq!(a.iter().map(|a| (a.message.as_str(), a.count)).collect::<Vec<_>>(), [("14", 2), ("15", 1)]);
    done(s);
}

/// The conversation is on screen and the thread isn't: its "new replies" says enough, but of what
/// names the user, and of a thread they want everything of.
#[test]
fn a_mention_in_a_closed_thread_is_announced_beside_its_conversation() {
    let mut s = looked_at("talk-news-mention");
    s.run("notify.source", &json!({"source": "talk", "of": "all"})).unwrap();
    say(&mut s, vec![summary(5, "Roof", 2), summary(2, "Walls", 1), level(3, "Doors", NotifyLevel::All)]);
    news(&mut s, "r1", reply(10, 2));
    news(&mut s, "r1", naming(reply(11, 5)));
    news(&mut s, "r1", naming(message("r1", 12, user("bob", "Bob"))));
    assert_eq!(told(&mut s), [], "a thread closed, the thread open, the conversation");
    news(&mut s, "r1", naming(reply(13, 2)));
    assert_eq!(told(&mut s), one("13", "Walls"));
    news(&mut s, "r1", reply(14, 3));
    assert_eq!(told(&mut s), one("14", "Doors"));
    // Hidden by the thread, the conversation is one that isn't looked at.
    s.set_clock(NOW + 60, 0);
    s.talk_chats.thread.as_mut().unwrap().alone = true;
    s.talk_focus(true);
    news(&mut s, "r1", message("r1", 15, user("bob", "Bob")));
    assert_eq!(told(&mut s), [("15".to_string(), None)]);
    news(&mut s, "r1", naming(reply(16, 5)));
    assert_eq!(told(&mut s), [], "the thread is seen");
    done(s);
}

#[test]
fn a_mention_said_twice_is_announced_once() {
    // By the server's notification, then by the message.
    let mut s = looked_at("talk-news-once");
    say(&mut s, vec![summary(5, "Roof", 2), summary(2, "Walls", 1)]);
    notices(&mut s, vec![mention(1, 10, Some(2))]);
    news(&mut s, "r1", naming(reply(10, 2)));
    assert_eq!(told(&mut s), one("10", "Walls"));
    s.set_clock(NOW + 60, 0);
    // The other way round, the notification naming the thread or not.
    for (note, message, thread) in [(2, 11, Some(2)), (3, 12, None)] {
        s.talk_focus(false);
        news(&mut s, "r1", naming(reply(message, 2)));
        notices(&mut s, vec![mention(note, message, thread)]);
        assert_eq!(told(&mut s), one(&message.to_string(), "Walls"), "{thread:?}");
        s.set_clock(NOW + 60 * i64::from(note as i32), 0);
        assert_eq!(told(&mut s), []);
    }
    // One of the thread on screen isn't.
    s.talk_focus(true);
    notices(&mut s, vec![mention(4, 13, Some(5))]);
    assert_eq!(told(&mut s), []);
    // Held behind another of its thread, it still gets the notification's word.
    s.talk_focus(false);
    s.set_clock(NOW + 600, 0);
    news(&mut s, "r1", naming(reply(20, 2)));
    news(&mut s, "r1", naming(reply(21, 2)));
    let answer = TalkNotice { what: Noticed::Reply { text: "hi".into() }, ..mention(5, 21, Some(2)) };
    notices(&mut s, vec![answer]);
    s.set_clock(NOW + 610, 0);
    let a = announced(&mut s);
    assert_eq!(a.iter().map(|a| (a.message.as_str(), a.kind)).collect::<Vec<_>>(), [("20", Announced::Message), ("21", Announced::Reply)]);
    done(s);
}

/// The message names everyone, which only the notification says, and that one doesn't say the thread:
/// the conversation on screen doesn't show it, so it is announced.
#[test]
fn a_mention_of_everyone_in_a_closed_thread_is_not_lost() {
    let mut s = looked_at("talk-news-everyone");
    say(&mut s, vec![summary(5, "Roof", 2), summary(2, "Walls", 1)]);
    for m in [reply(10, 2), reply(11, 5), message("r1", 12, user("bob", "Bob"))] {
        news(&mut s, "r1", m);
    }
    assert_eq!(told(&mut s), []);
    // The closed thread's; then the open one's, the conversation's, one from before what is shown and
    // one that hasn't come yet.
    s.talk_chats.window.pop_front();
    notices(&mut s, vec![mention(1, 10, None), mention(2, 11, None), mention(3, 12, None), mention(4, 1, None), mention(5, 40, None)]);
    assert_eq!(told(&mut s), [("10".to_string(), None)]);
    done(s);
}

/// News that waited their turn aren't told once looked at.
#[test]
fn what_waited_is_not_announced_once_its_thread_is_seen() {
    let mut s = away("talk-news-waited");
    for id in [10, 11] {
        news(&mut s, "r1", reply(id, 5));
        news(&mut s, "r1", reply(id + 10, 2));
        news(&mut s, "r1", naming(reply(id + 20, 2)));
    }
    assert_eq!(told(&mut s).len(), 2);
    s.talk_focus(true);
    s.set_clock(NOW + 6, 0);
    let a = announced(&mut s);
    assert_eq!(a.iter().map(|a| (a.message.as_str(), a.mentioned)).collect::<Vec<_>>(), [("31", true)], "the mention in the closed one alone");
    done(s);
}

/// The settings of the notifications and Do not disturb are the threads' too.
#[test]
fn the_notification_settings_hold_for_threads() {
    let mut s = away("talk-news-settings");
    say(&mut s, vec![summary(2, "Walls", 1)]);
    let both = |s: &mut Session, id: i64| {
        news(s, "r1", naming(reply(id, 2)));
        notices(s, vec![mention(id, id, Some(2))]);
        told(s)
    };
    s.run("notify.source", &json!({"source": "talk", "of": "none"})).unwrap();
    assert_eq!(both(&mut s, 10), [], "none");
    s.run("notify.source", &json!({"source": "talk", "of": "direct"})).unwrap();
    news(&mut s, "r1", reply(11, 2));
    assert_eq!(told(&mut s), [], "not said to the user");
    assert_eq!(both(&mut s, 12), one("12", "Walls"));
    s.set_clock(NOW + 60, 0);
    say(&mut s, vec![level(2, "Walls", NotifyLevel::Never)]);
    assert_eq!(both(&mut s, 13), [], "a thread the user silenced");
    say(&mut s, vec![level(2, "Walls", NotifyLevel::All)]);
    s.run("notify.silence", &json!({"for": "1h"})).unwrap();
    assert_eq!(both(&mut s, 14), []);
    s.run("notify.silence", &json!({"for": "end"})).unwrap();
    s.set_clock(NOW + 120, 0);
    assert_eq!(both(&mut s, 14), [], "nor after");
    s.run("notify.source", &json!({"source": "talk", "show": false})).unwrap();
    assert_eq!(both(&mut s, 15), []);
    done(s);
}

/// Scrolled up in the conversation, its last messages aren't on screen: what comes is announced and isn't
/// read, until the window says that its end is there.
#[test]
fn the_conversation_scrolled_up_isnt_read() {
    let mut s = looked_at("talk-news-scrolled");
    s.run("notify.source", &json!({"source": "talk", "of": "all"})).unwrap();
    s.chat_end_shown(crate::ChatService::Talk, None);
    s.talk_focus(true);
    news(&mut s, "r1", message("r1", 12, user("bob", "Bob")));
    s.talk_focus(true);
    assert_eq!((read_jobs(&mut s), told(&mut s).len()), (vec![], 1));
    s.chat_end_shown(crate::ChatService::Talk, Some(&r1()));
    s.talk_focus(true);
    assert_eq!(read_jobs(&mut s), [(None, 12)]);
    done(s);
}
