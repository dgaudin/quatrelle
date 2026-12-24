// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What goes wrong on the way: an answer lost, a cut, Quatrelle ended, a space gone. Nothing written is lost
//! without a word, nor goes twice.

use super::*;

fn not_sent(reason: Unsent) -> OutState {
    OutState::NotSent { reason, code: None }
}

/// The answer to a message is lost, or the message is: it is there once in the end, and nothing on screen
/// says otherwise. Where a listing doesn't prove what isn't there, one that was lost is said not to be
/// confirmed, and goes on its writer's word.
#[test]
fn an_answer_lost_makes_neither_two_nor_none() {
    for (follows, proves) in [(true, true), (true, false), (false, true), (false, false)] {
        for arrived in [true, false] {
            let mut w = Whole::begun(&format!("lost-{follows}-{proves}-{arrived}"), follows).supposing(proves);
            w.open("s0");
            w.fake(|c| if arrived { c.lost = Some("send") } else { c.cut = 1 });
            w.say("s0", "ok");
            w.settle();
            assert_eq!(w.on_screen().1, [("ok".to_string(), OutState::Sending)]);
            assert!(w.s.run("webex.discard", &json!({"local": w.s.webex_chats.outgoing[0].local})).is_err(), "it may be there");
            // The same words, written meanwhile, are another message.
            w.say("s0", "ok");
            w.during(180);
            if !arrived && !proves {
                assert_eq!((w.posted_by("ana").len(), w.on_screen().1), (1, vec![("ok".to_string(), not_sent(Unsent::Unconfirmed))]));
                w.run("webex.retry", json!({"local": w.s.webex_chats.outgoing[0].local}));
                w.during(60);
            }
            assert_eq!(w.posted_by("ana"), ["ok", "ok"], "{follows} {proves} {arrived}");
            let (words, going) = w.on_screen();
            assert_eq!((words.iter().filter(|t| *t == "ok").count(), going), (2, vec![]), "{follows} {proves} {arrived}");
        }
    }
}

/// Quatrelle ends while a message goes, whose answer never came: the next start looks for it first, and it
/// isn't sent again unasked where a listing doesn't prove that it isn't there. Written offline, it goes at
/// the next start; the list is there before Webex is.
#[test]
fn a_restart_neither_loses_nor_doubles() {
    for (arrived, proves) in [(true, true), (true, false), (false, true), (false, false)] {
        let mut w = Whole::begun(&format!("restart-{arrived}-{proves}"), true).supposing(proves);
        w.open("s0");
        w.fake(|c| if arrived { c.lost = Some("send") } else { c.cut = 1 });
        w.say("s0", "one");
        w.settle();
        w.offline(true);
        w.say("s1", "two");
        w.settle();
        assert_eq!((w.s.still_sending(), w.s.webex_unsent()), (0, 2), "both are on the disk");
        let mut w = w.restarted();
        let before = w.posts();
        w.settle();
        assert_eq!((w.s.webex_chats.rows.len(), w.s.webex_unsent() <= 2), (3, true));
        assert_eq!(w.posts() - before, 1, "the first is looked for before anything is sent of it");
        w.during(180);
        if !arrived && !proves {
            assert_eq!((w.posted_by("ana"), w.on_screen().1), (vec!["two".to_string()], vec![]));
            w.open("s0");
            assert_eq!(w.on_screen().1, [("one".to_string(), not_sent(Unsent::Unconfirmed))]);
            w.run("webex.retry", json!({"local": w.s.webex_chats.outgoing[0].local}));
            w.during(60);
        }
        let mut posted = w.posted_by("ana");
        posted.sort();
        assert_eq!((posted, w.s.webex_unsent()), (vec!["one".to_string(), "two".to_string()], 0), "{arrived} {proves}");
    }
}

/// Written offline, and Quatrelle closed for two days: the next start says that it didn't go and since when,
/// and leaves it to its writer. Said once.
#[test]
fn what_waited_for_days_is_said_and_left() {
    let mut w = Whole::begun("days", true);
    w.open("s0");
    w.offline(true);
    let made = w.ms();
    w.say("s0", "See you tomorrow");
    w.settle();
    w.clock.advance(Duration::from_secs(2 * 86_400));
    let said = |w: &Whole| w.s.notices.iter().filter(|n| n.text == "A message to Space s0 wasn't sent").count();
    for told in [1, 0] {
        w = w.restarted();
        w.during(300);
        assert_eq!((w.posted_by("ana").len(), w.s.webex_unsent(), said(&w)), (0, 1, told), "{:?}", w.s.notices);
    }
    w.open("s0");
    assert_eq!(w.on_screen().1, [("See you tomorrow".to_string(), not_sent(Unsent::Old { made }))]);
    w.run("webex.retry", json!({"local": w.s.webex_chats.outgoing[0].local}));
    w.during(60);
    assert_eq!((w.posted_by("ana"), w.s.webex_unsent()), (vec!["See you tomorrow".to_string()], 0));
}

/// The first message of a conversation, its answer lost as Quatrelle ends. There: found, and its conversation
/// listed. Not there: shown over the list as not confirmed, for whom it is, and sent once more on the user's
/// word alone.
#[test]
fn a_first_message_survives_a_restart() {
    for arrived in [true, false] {
        let mut w = Whole::begun(&format!("first-{arrived}"), true);
        w.run("webex.people", json!({"query": "bruno@studio.example"}));
        w.settle();
        w.fake(|c| if arrived { c.lost = Some("send") } else { c.cut = 1 });
        w.run("webex.startWith", json!({"person": id("PEOPLE", "bruno"), "text": "Shall we meet?"}));
        w.settle();
        assert_eq!(w.s.still_sending(), 1, "closing now asks first");
        let mut w = w.restarted();
        w.during(600);
        let c = &w.s.webex_chats;
        if arrived {
            assert_eq!((c.adrift.len(), w.posted_by("ana").len()), (0, 1));
            assert!(c.rows.iter().any(|r| r.name == "Bruno Lemaire" && r.last_line == "Shall we meet?"), "{:?}", c.rows);
            continue;
        }
        let o = c.adrift[0].clone();
        let whom = c.first(&o.local).unwrap();
        assert_eq!((&o.state, whom.name.as_str(), whom.address.as_str()), (&not_sent(Unsent::Unconfirmed), "Bruno Lemaire", "bruno@studio.example"));
        assert_eq!(w.posted_by("ana").len(), 0, "never sent again unasked");
        w.run("webex.retry", json!({"local": o.local}));
        w.during(60);
        assert_eq!((w.s.webex_chats.adrift.len(), w.posted_by("ana").len(), w.s.webex_unsent()), (0, 1, 0));
    }
}

/// A conversation begun shows as soon as it is made, and a second message goes to it, not to another.
#[test]
fn a_conversation_begun_is_opened_and_goes_on() {
    let mut w = Whole::begun("begun", true);
    w.run("webex.startWith", json!({"address": "karim@fabrikam.example", "text": "Hello"}));
    w.settle();
    let made = w.s.take_webex_started().expect("it is made");
    assert!(w.s.webex_chats.row(&made).is_some(), "it is listed already");
    w.run("webex.open", json!({"chat": made}));
    w.during(6);
    assert_eq!(w.on_screen(), (vec!["Hello".to_string()], vec![]));
    // Someone the list has now: the same conversation.
    let said = w.run("webex.startWith", json!({"address": "Karim@fabrikam.example", "text": "Again"}));
    assert_eq!(said["chat"], json!(made));
    w.during(6);
    assert_eq!((w.on_screen().0, w.fake(|c| c.spaces.iter().filter(|s| s.kind == "direct").count())), (vec!["Hello".to_string(), "Again".into()], 1));
}

/// The user is taken out of a space while a message waits there: it isn't lost from sight, and goes nowhere.
#[test]
fn what_was_written_in_a_space_gone_is_shown() {
    let mut w = Whole::begun("gone", true);
    w.open("s1");
    w.offline(true);
    w.say("s1", "Too late");
    w.settle();
    w.fake(|c| c.spaces.retain(|s| s.id != space_id("s1")));
    w.offline(false);
    w.during(1_300);
    let c = &w.s.webex_chats;
    assert!(c.row(&space_id("s1")).is_none() && c.open.is_none());
    let left: Vec<(String, bool)> =
        c.adrift.iter().map(|o| (o.body.plain(), matches!(o.state, OutState::NotSent { reason: Unsent::Left, .. }))).collect();
    assert_eq!((left, w.s.webex_unsent(), w.posted_by("ana").len()), (vec![("Too late".to_string(), true)], 1, 0));
    let local = w.s.webex_chats.adrift[0].local.clone();
    w.run("webex.discard", json!({"local": local}));
    w.during(10);
    assert_eq!((w.s.webex_chats.adrift.len(), w.s.webex_unsent()), (0, 0));
}

/// Webex says to wait for ten minutes in the middle of it all: nothing is asked meanwhile, it is said, and
/// what was written goes once, in its order.
#[test]
fn a_wait_of_webexs_loses_nothing() {
    let mut w = Whole::begun("busy", true);
    w.open("s0");
    w.fake(|c| (c.limited, c.limited_times) = (Some((c.asked, Some("600".into()))), 1));
    w.say("s0", "one");
    w.say("s0", "two");
    w.settle();
    assert!(w.s.webex_chats.again.is_some_and(|at| at >= w.clock.unix() + 590), "{:?}", w.s.webex_chats.again);
    let before = w.calls().len();
    w.during(590);
    assert_eq!(w.calls().len(), before, "nothing is asked");
    w.during(60);
    assert_eq!((w.posted_by("ana"), w.s.webex_unsent(), w.s.webex_chats.again), (vec!["one".to_string(), "two".to_string()], 0, None));
}
