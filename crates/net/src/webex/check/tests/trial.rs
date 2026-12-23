// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the check writes: in the one space given, taken back whatever happens.

use super::*;

fn writing() -> ChatCheck {
    ChatCheck { space: space_asked(TRIAL), write: true, ..asked() }
}

/// What was done, all of it in the space given; and how many of the check's messages are left there.
fn done(server: &Server) -> (Vec<&'static str>, usize) {
    let data = server.data.lock().unwrap();
    let chat = data.chat.as_ref().unwrap();
    assert!(chat.done.iter().all(|(_, space)| *space == id("ROOM", TRIAL)), "{:?}", chat.done);
    let left = chat.spaces.iter().flat_map(|s| &s.messages).filter(|m| m["text"].as_str().is_some_and(|t| t.starts_with("Quatrelle check"))).count();
    (chat.done.iter().map(|(gesture, _)| *gesture).collect(), left)
}

const ALL: [&str; 5] = ["send", "edit", "reply", "delete", "delete"];

#[test]
fn it_writes_two_messages_and_takes_them_back() {
    let server = serving(|_| {});
    let (lines, _) = run(&server, &writing());
    assert_eq!(done(&server), (ALL.to_vec(), 0));
    for said in [
        "message sent: yes in N ms; read back: after N ms; lastActivity: moved, seen after N ms",
        "message changed: yes in N ms; read back: after N ms; lastActivity: not moved within 8 s",
        "reply sent: yes in N ms; read back: after N ms; lastActivity: moved, seen after N ms",
        "reply deleted: yes in N ms; read back: after N ms; lastActivity: not moved within 8 s",
        "message deleted: yes in N ms; read back: after N ms; lastActivity: not moved within 8 s",
        "someone else wrote in the space meanwhile (lastActivity may have moved for it): no",
        "left in the space: nothing",
    ] {
        assert_eq!(line(&lines, said.split(':').next().unwrap()), said);
    }
    let bodies = server.data.lock().unwrap().calls.iter().filter(|c| !c.starts_with("GET")).count();
    assert_eq!(bodies, 5);
    assert!(calls(&server).len() < 60, "{}", calls(&server).len());
}

/// Without `--say`, or without a space given, nothing is written.
#[test]
fn nothing_is_written_unasked() {
    for check in [
        ChatCheck { write: false, ..writing() },
        ChatCheck { space: None, ..writing() },
        ChatCheck { space: space_asked("00000000-93a1-11f0-a6d5-0123456789ab"), ..writing() },
    ] {
        let server = serving(|_| {});
        run(&server, &check);
        assert_eq!(done(&server), (vec![], 0));
    }
}

/// In a space read in full too, the whole check keeps to its requests, and takes its messages back.
#[test]
fn a_busy_space_that_never_moves_stays_within_the_limit() {
    let server = serving(|chat| {
        chat.moves.clear();
        chat.rooms_cap = 1;
        chat.spaces[2].messages[0]["parentId"] = json!(id("MESSAGE", "gone-1"));
        chat.spaces[2].messages[1]["parentId"] = json!(id("MESSAGE", "gone-2"));
        // Nothing posted ever shows.
        chat.instead = vec![("GET /v1/messages?roomId=never", 500, Value::Null)];
    });
    let check = ChatCheck { space: space_asked(GUILD), ..writing() };
    let (lines, _) = run(&server, &check);
    let data = server.data.lock().unwrap();
    assert!(data.calls.len() < 60, "{}", data.calls.len());
    assert_eq!(data.chat.as_ref().unwrap().done.iter().map(|(g, _)| *g).collect::<Vec<_>>(), ALL);
    assert_eq!(lines.iter().filter(|l| l.starts_with("left in the space: nothing")).count(), 1);
}

/// Whichever answer is lost, nothing is sent twice and nothing is left.
#[test]
fn a_lost_answer_leaves_nothing_behind() {
    for lost in ["send", "reply", "edit", "delete"] {
        let server = serving(|chat| chat.lost = Some(lost));
        let (lines, _) = run(&server, &writing());
        let (gestures, left) = done(&server);
        assert_eq!(left, 0, "{lost}: {lines:#?}");
        assert_eq!(gestures.iter().filter(|g| **g == "send").count(), 1, "{lost}: {gestures:?}");
        assert!(gestures.iter().filter(|g| **g == "reply").count() <= 1, "{lost}: {gestures:?}");
        assert!(lines.iter().any(|l| l.contains(": no (no answer)")), "{lost}: {lines:#?}");
        assert_eq!(line(&lines, "left in the space"), "left in the space: nothing", "{lost}");
    }
}

/// A message of the check's that still shows once deleted isn't someone else's.
#[test]
fn a_deletion_slow_to_show_is_waited_for() {
    let server = serving(|chat| chat.lingers = true);
    let (lines, _) = run(&server, &writing());
    assert_eq!(done(&server), (ALL.to_vec(), 0));
    assert_eq!(line(&lines, "message deleted"), "message deleted: yes in N ms; read back: after N ms; lastActivity: not moved within 8 s");
    assert!(line(&lines, "someone else wrote").ends_with(": no"), "{lines:#?}");
}

/// What can't be taken back is said.
#[test]
fn what_stays_is_said() {
    let server = serving(|chat| chat.instead = vec![("DELETE ", 403, json!({"message": "Quixote may not"}))]);
    let (lines, _) = run(&server, &writing());
    assert_eq!(done(&server).1, 2);
    assert_eq!(line(&lines, "message deleted"), "message deleted: no (HTTP 403)");
    assert!(line(&lines, "left in the space").starts_with("left in the space: 2 of the check's messages"));
    // A message perhaps sent, and the space that can't be read any more.
    let server = serving(|chat| {
        chat.lost = Some("send");
        chat.me["id"] = json!("not the author");
    });
    let (lines, _) = run(&server, &writing());
    assert!(line(&lines, "left in the space").starts_with("left in the space: perhaps a message"), "{lines:#?}");
}

/// Refused at once, nothing more is tried.
#[test]
fn a_refused_message_ends_the_writing() {
    let server = serving(|chat| chat.instead = vec![("POST ", 403, json!({}))]);
    let (lines, _) = run(&server, &writing());
    assert_eq!(line(&lines, "message sent"), "message sent: no (HTTP 403)");
    assert_eq!(line(&lines, "left in the space"), "left in the space: nothing");
    assert_eq!(done(&server), (vec![], 0));
}

/// Stopped by the person while it waits: what was posted is taken back, nothing more posted.
#[test]
fn stopped_it_takes_back_what_it_posted() {
    static STOP: std::sync::OnceLock<Arc<AtomicBool>> = std::sync::OnceLock::new();
    let stop = STOP.get_or_init(|| Arc::new(AtomicBool::new(false))).clone();
    let server = serving(|_| {});
    let check = ChatCheck { stop, sleep: |_| STOP.get().unwrap().store(true, Ordering::SeqCst), ..writing() };
    let (lines, _) = run(&server, &check);
    assert_eq!(done(&server), (vec!["send", "delete"], 0));
    assert!(lines.iter().any(|l| l == "stopped: by you; what isn't said above was not tried"), "{lines:#?}");
}

/// Stopped while it reads, it writes nothing.
#[test]
fn stopped_before_it_writes_nothing() {
    let server = serving(|_| {});
    let check = ChatCheck { stop: Arc::new(AtomicBool::new(true)), ..writing() };
    let (lines, _) = run(&server, &check);
    assert_eq!(done(&server), (vec![], 0));
    assert!(lines.iter().any(|l| l.starts_with("stopped: by you")), "{lines:#?}");
}

/// A 429 in the middle: only the taking back is asked after it, once its time has passed; never when
/// that is long.
#[test]
fn too_many_requests_while_writing_still_takes_back() {
    static WAITED: std::sync::Mutex<Vec<u64>> = std::sync::Mutex::new(Vec::new());
    // What comes before the first message, to have the 429 fall just after it.
    let server = serving(|chat| chat.instead = vec![("POST ", 403, json!({}))]);
    run(&server, &writing());
    let before = calls(&server).len();
    for (wait, back) in [("7", true), ("3600", false)] {
        WAITED.lock().unwrap().clear();
        let server = serving(|chat| {
            chat.limited = Some((before, Some(wait.into())));
            chat.limited_times = 1;
        });
        let check = ChatCheck { sleep: |d| WAITED.lock().unwrap().push(d.as_secs()), ..writing() };
        let (lines, _) = run(&server, &check);
        let after = calls(&server).split_off(before + 1);
        if back {
            assert!(after.len() == 1 && after[0].starts_with("DELETE "), "{after:?}");
            assert_eq!(*WAITED.lock().unwrap(), [1, 7]);
        } else {
            assert!(after.is_empty(), "{after:?}");
        }
        assert_eq!(done(&server).1, usize::from(!back));
        assert_eq!(line(&lines, "left in the space").starts_with("left in the space: nothing"), back, "{lines:#?}");
        assert!(lines.iter().any(|l| l.starts_with(&format!("stopped: Webex asks to wait {wait} s"))), "{lines:#?}");
    }
}

/// Someone writing in the space meanwhile is told, and theirs is never touched.
#[test]
fn someone_elses_messages_are_left_alone() {
    let theirs = json!({"id": id("MESSAGE", "theirs"), "text": "Quatrelle check, please ignore (1/2)", "personId": id("PEOPLE", "banana")});
    for lost in [None, Some("send")] {
        let server = serving(|chat| {
            chat.meanwhile = Some(theirs.clone());
            chat.lost = lost;
        });
        let (lines, _) = run(&server, &writing());
        assert_eq!(done(&server).1, 1, "theirs");
        assert_eq!(line(&lines, "someone else wrote").ends_with(": yes"), lost.is_none(), "{lines:#?}");
        assert_eq!(line(&lines, "left in the space"), "left in the space: nothing");
    }
}
