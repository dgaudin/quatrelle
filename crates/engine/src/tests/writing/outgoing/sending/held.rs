// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a message sent and kept back a few seconds, for its Send to be undone. It goes
//! once and only once its time is over, or comes back as it was; whatever happens meanwhile,
//! it's never lost, and never both.

use super::*;
use crate::Compose;

/// An account that sends through its server, and Sends kept back ten seconds.
fn undoing(name: &str) -> (Session, String) {
    let (mut s, id) = server_session(name);
    s.interactive = true;
    s.run("options.undoSend", &json!({"seconds": 10})).unwrap();
    (s, id)
}

/// A message written and sent from the window: its id.
fn send(s: &mut Session, account: &str, subject: &str) -> u64 {
    s.run("mail.new", &json!({"account": account})).unwrap();
    s.run("compose.update", &json!({"to": "ben@studio.example", "subject": subject, "body": "hi"})).unwrap();
    s.run("compose.send", &json!({"undoable": true})).unwrap()["held"].as_u64().unwrap()
}

/// `secs` go by, then the window draws a frame: the messages handed over to be sent.
fn after(s: &mut Session, secs: i64) -> Vec<u64> {
    s.set_clock(s.clock.now + secs, 0);
    s.tick();
    went(&s.take_jobs())
}

fn went(jobs: &[Job]) -> Vec<u64> {
    jobs.iter().filter_map(|j| if let Job::Send { id, .. } = j { Some(*id) } else { None }).collect()
}

/// What `jobs` are, in their order.
fn kinds(jobs: &[Job]) -> Vec<String> {
    jobs.iter().map(|j| format!("{j:?}").split([' ', '(', '{']).next().unwrap_or_default().to_string()).collect()
}

/// Until its time, all that's asked of the network is its copy in Drafts; then it goes, once, and
/// that copy goes with it when the server took it.
#[test]
fn it_goes_once_its_time_is_over() {
    let (mut s, id) = undoing("held-goes");
    let sent = send(&mut s, &id, "Plans");
    assert!(s.all_composes().next().is_none(), "off the screen");
    assert_eq!(s.held_sends().iter().map(|c| s.held_for(c)).collect::<Vec<_>>(), [10]);
    let jobs = s.take_jobs();
    assert_eq!(kinds(&jobs), ["SaveDraft"], "kept in Drafts, nothing else");
    assert_eq!(after(&mut s, 9), [0; 0]);
    assert_eq!(s.still_sending(), 0, "not on its way yet");
    assert_eq!(after(&mut s, 1), [sent]);
    assert_eq!((after(&mut s, 0), after(&mut s, 60)), (vec![], vec![]), "once");
    assert_eq!(s.still_sending(), 1);
    assert!(!s.notices.iter().any(|n| n.text == "Message sent"));
    s.apply(Event::Sent { account: id.clone(), id: sent });
    assert_eq!(s.notices.last().unwrap().text, "Message sent");
    assert!(s.drafts_done.iter().any(|(a, _)| *a == id), "its copy in Drafts goes once it's listed");
    assert!(s.held_sends().is_empty() && s.all_composes().next().is_none());
    done(s);
}

/// Undone, it's written again as it was and where it was (the reading pane, or its own window),
/// beside the message begun meanwhile; sent again, it goes once.
#[test]
fn undone_it_is_as_it_was() {
    for window in [false, true] {
        let (mut s, id) = undoing(if window { "held-undone-window" } else { "held-undone-pane" });
        s.run("mail.new", &json!({"account": id})).unwrap();
        s.run(
            "compose.update",
            &json!({"to": "ben@studio.example", "cc": "ann@studio.example", "bcc": "zoe@studio.example", "subject": "Plans",
            "body": "**See** you\n- one\n- two", "marks": true, "importance": "high", "readReceipt": true, "sensitivity": "private",
            "replyTo": "desk@studio.example", "voting": "Yes;No"}),
        )
        .unwrap();
        s.run("compose.pasteHtml", &json!({"html": "<table><tr><td>1</td><td>2</td></tr></table>"})).unwrap();
        s.run("compose.attach", &json!({"name": "plan.txt", "data": [104, 105]})).unwrap();
        s.compose.as_mut().unwrap().window = window;
        let before = s.compose.clone().unwrap();
        s.run("compose.send", &json!({"undoable": true})).unwrap();
        // Another one begun meanwhile, beside the list.
        s.run("mail.new", &json!({"account": id})).unwrap();
        s.run("compose.update", &json!({"subject": "Another"})).unwrap();
        s.compose.as_mut().unwrap().window = false;
        let other = s.compose.as_ref().unwrap().id;
        s.take_jobs();
        s.run("compose.undoSend", &json!({})).unwrap();
        let back = s.compose.clone().unwrap();
        // (Its copy in Drafts is what it gained.)
        let same = Compose { saved_id: String::new(), saved_at: None, unlisted: false, ..back.clone() };
        assert_eq!(same, before, "window {window}");
        assert!(!back.saved_id.is_empty());
        let aside = s.composes.iter().find(|c| c.id == other).unwrap();
        assert_eq!((aside.subject.as_str(), aside.window), ("Another", !window), "the other keeps the pane, or makes room there");
        assert_eq!(after(&mut s, 60), [0; 0], "undone, it doesn't go");
        s.run("compose.send", &json!({"undoable": true})).unwrap();
        assert_eq!(after(&mut s, 10), [before.id]);
        assert_eq!(after(&mut s, 10), [0; 0]);
        assert_eq!(s.compose.as_ref().or(s.composes.first()).map(|c| c.id), Some(other), "the other one is still written");
        done(s);
    }
}

/// Undo and the end of its time in the same frame: whichever comes first, and that alone.
#[test]
fn undo_and_the_end_of_its_time_never_both() {
    let (mut s, id) = undoing("held-race");
    let sent = send(&mut s, &id, "Undone first");
    s.set_clock(s.clock.now + 10, 0);
    s.run("compose.undoSend", &json!({"id": sent})).unwrap();
    s.tick();
    assert_eq!(went(&s.take_jobs()), [0; 0]);
    assert_eq!(s.compose.take().map(|c| c.id), Some(sent));

    let sent = send(&mut s, &id, "Gone first");
    s.set_clock(s.clock.now + 10, 0);
    s.tick();
    assert!(s.run("compose.undoSend", &json!({"id": sent})).is_err());
    assert!(matches!(s.undo_send(Some(sent)), Err(CmdError::Disabled(m)) if m == "the message has gone already"));
    assert_eq!(went(&s.take_jobs()), [sent]);
    assert!(s.all_composes().next().is_none(), "it doesn't come back");
    done(s);
}

/// Quatrelle closing: they go at once, in the order they were sent, and count as on their way
/// until the server has them, or the Outbox offline.
#[test]
fn closing_sends_them_now() {
    let (mut s, id) = undoing("held-closing");
    let (one, two) = (send(&mut s, &id, "One"), send(&mut s, &id, "Two"));
    assert_eq!(s.send_held_now(), 2);
    assert_eq!(went(&s.take_jobs()), [one, two]);
    assert_eq!((s.still_sending(), s.send_held_now()), (2, 0));
    s.apply(Event::Sent { account: id.clone(), id: one });
    s.apply(Event::Queued { account: id.clone(), id: two, error: "offline".into() });
    assert_eq!(s.still_sending(), 0);
    done(s);
}

/// Ended without a word (a power cut) while a message was kept back: it never goes, Drafts was
/// given it, and the next start says so, once. One Drafts couldn't keep isn't said to be there.
#[test]
fn ended_meanwhile_the_next_start_says_so_once() {
    let (mut s, id) = undoing("held-ended");
    send(&mut s, &id, "Plans");
    let jobs = s.take_jobs();
    assert!(matches!(&jobs[..], [Job::SaveDraft { raw, .. }] if String::from_utf8_lossy(raw).contains("Subject: Plans")), "{jobs:?}");
    let root = s.store.as_ref().unwrap().root().to_path_buf();
    let at = s.clock.now;
    drop(s);
    let start = || {
        let mut s = Session::open(Some(Store::open(&root).unwrap()), quatrelle_model::dates::Clock::new(at + 60, 0));
        s.tell_held_at_start();
        s
    };
    let mut s = start();
    assert_eq!(s.notices.iter().filter(|n| n.text == "A message hadn't gone yet: it's in Drafts").count(), 1);
    assert_eq!(after(&mut s, 60), [0; 0]);
    assert!(s.held_sends().is_empty());
    drop(s);
    let mut s = start();
    assert!(!s.notices.iter().any(|n| n.text.contains("hadn't gone yet")), "said once");
    s.interactive = true;
    // The server and the disk both refused its draft: said now, and not that it's in Drafts.
    s.run("options.undoSend", &json!({"seconds": 10})).unwrap();
    send(&mut s, &id, "Refused");
    let raw = s.take_jobs().into_iter().find_map(|j| if let Job::SaveDraft { raw, .. } = j { Some(raw) } else { None }).unwrap();
    s.apply(Event::DraftReturned { account: id.clone(), raw, error: "the disk is full".into(), encrypt: false });
    assert!(s.all_composes().next().is_none() && s.held_sends().len() == 1, "no second copy of it opens");
    drop(s);
    let s = start();
    assert!(!s.notices.iter().any(|n| n.text.contains("hadn't gone yet")));
    done(s);
}

/// Several one after the other: each has its own time, and undoing one leaves the others.
#[test]
fn each_goes_by_itself() {
    let (mut s, id) = undoing("held-several");
    let one = send(&mut s, &id, "One");
    s.set_clock(s.clock.now + 2, 0);
    let two = send(&mut s, &id, "Two");
    let three = send(&mut s, &id, "Three");
    assert_eq!(s.held_sends().iter().map(|c| s.held_for(c)).collect::<Vec<_>>(), [8, 10, 10]);
    s.run("compose.undoSend", &json!({"id": two})).unwrap();
    s.take_jobs();
    assert_eq!(after(&mut s, 8), [one]);
    assert_eq!(after(&mut s, 2), [three]);
    assert_eq!(s.compose.as_ref().map(|c| c.id), Some(two), "left as it is by the others going");
    // The clock put back an hour: not kept back an hour more.
    let four = send(&mut s, &id, "Four");
    assert_eq!(after(&mut s, -3600), [0; 0]);
    assert_eq!(after(&mut s, 10), [four]);
    done(s);
}

/// Its account removed meanwhile: it comes back at once with why, beside the one being written.
#[test]
fn it_comes_back_if_its_account_goes() {
    let (mut s, id) = undoing("held-account-gone");
    let other = s.run("account.add", &json!({"email": "zoe@example.org", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    let sent = send(&mut s, &id, "Plans");
    s.run("mail.new", &json!({"account": other})).unwrap();
    s.run("compose.update", &json!({"subject": "Still writing"})).unwrap();
    let writing = s.compose.as_ref().unwrap().id;
    s.run("account.remove", &json!({"account": id})).unwrap();
    assert_eq!(after(&mut s, 1), [0; 0]);
    let back = s.composes.iter().find(|c| c.id == sent).unwrap();
    assert_eq!((back.error.as_deref(), back.window, back.sending), (Some("the sending account is gone"), true, false));
    assert_eq!(s.compose.as_ref().map(|c| c.id), Some(writing));
    assert!(s.held_sends().is_empty());
    done(s);
}

/// A reply: the message it answers is marked once the reply has gone, not before; undone, never.
/// Opened from Drafts while it's kept back, its Send is undone: it isn't written twice.
#[test]
fn a_reply_marks_its_original_once_gone() {
    let (mut s, id) = undoing("held-reply");
    put_in_inbox(
        &mut s,
        &id,
        7,
        b"From: ann@studio.example\r\nTo: riley@studio.example\r\nSubject: Hello\r\nMessage-ID: <h@studio.example>\r\n\r\nHi\r\n",
    );
    let marked = |jobs: &[Job]| jobs.iter().any(|j| matches!(j, Job::Apply { op: Op::SetFlag { flag: Flag::Answered, on: true, .. }, .. }));
    s.run("mail.reply", &json!({})).unwrap();
    s.run("compose.update", &json!({"body": "Yes"})).unwrap();
    let sent = s.run("compose.send", &json!({"undoable": true})).unwrap()["held"].as_u64().unwrap();
    s.run("compose.undoSend", &json!({})).unwrap();
    s.set_clock(s.clock.now + 20, 0);
    s.tick();
    assert!(!marked(&s.take_jobs()), "undone");
    s.run("compose.send", &json!({"undoable": true})).unwrap();
    let draft = MessageKey { account: id.clone(), folder: "Drafts".into(), validity: 1, uid: 3 };
    s.held_sends[0].draft = Some(draft.clone());
    assert_eq!(s.edit_draft(&draft).unwrap()["compose"], sent);
    assert!(s.held_sends().is_empty() && s.composes.is_empty(), "taken back, not a second one");
    s.run("compose.send", &json!({"undoable": true})).unwrap();
    s.set_clock(s.clock.now + 10, 0);
    s.tick();
    let jobs = s.take_jobs();
    assert!(went(&jobs) == [sent] && !marked(&jobs), "gone, not taken by the server yet");
    s.apply(Event::Sent { account: id.clone(), id: sent });
    assert!(marked(&s.take_jobs()));
    done(s);
}

/// What never waits: a message with a time of its own, an AI agent's, a script's, a mail merge,
/// a meeting's invitations. And with the setting off, as at first, a Send is what it was, down to
/// the order of what's asked of the network.
#[test]
fn the_rest_goes_as_before() {
    let (mut s, id) = undoing("held-rest");
    let write = |s: &mut Session, more: Value| {
        s.run("mail.new", &json!({"account": id})).unwrap();
        s.run("compose.update", &json!({"to": "ben@studio.example", "subject": "Plans", "body": "hi"})).unwrap();
        s.run("compose.update", &more).unwrap();
    };
    write(&mut s, json!({"sendAfter": NOW + 3600}));
    assert!(s.run("compose.send", &json!({"undoable": true})).unwrap().get("sendAfter").is_some());
    write(&mut s, json!({}));
    s.interactive = false;
    assert!(s.run("compose.send", &json!({"undoable": true})).unwrap().get("sending").is_some(), "no window to undo it in");
    s.interactive = true;
    s.compose = None;
    write(&mut s, json!({}));
    assert!(s.run_for_agent("compose.send", &json!({"undoable": true})).unwrap().get("sending").is_some());
    s.compose = None;
    write(&mut s, json!({}));
    assert!(s.run("compose.send", &json!({})).unwrap().get("sending").is_some());
    s.compose = None;
    write(&mut s, json!({}));
    s.compose.as_mut().unwrap().merge = Some(Default::default());
    let _ = s.run("compose.send", &json!({"undoable": true}));
    s.compose = None;
    s.take_jobs();
    let invite =
        json!({"account": id, "summary": "Review", "start": "2026-12-20T10:00", "end": "2026-12-20T11:00", "attendees": "ben@studio.example"});
    s.run("event.create", &invite).unwrap();
    let with = kinds(&s.take_jobs());
    assert!(with.iter().any(|k| k == "Send"), "invited at once: {with:?}");
    s.run("options.undoSend", &json!({"seconds": 0})).unwrap();
    s.run("event.create", &invite).unwrap();
    assert_eq!(with, kinds(&s.take_jobs()));
    assert!(s.held_sends().is_empty());

    let mut asked = Vec::new();
    for undoable in [json!({}), json!({"undoable": true})] {
        write(&mut s, json!({}));
        s.run("compose.saveDraft", &json!({})).unwrap();
        let answer = s.run("compose.send", &undoable).unwrap();
        let sent = answer["sending"].as_u64().unwrap();
        assert!(s.compose.as_ref().is_some_and(|c| c.sending), "in sight while it goes");
        let mut jobs = kinds(&s.take_jobs());
        s.apply(Event::Sent { account: id.clone(), id: sent });
        jobs.extend(kinds(&s.take_jobs()));
        asked.push((jobs, s.notices.last().unwrap().text.clone()));
    }
    assert_eq!(asked[0], asked[1]);
    assert!(s.held_sends().is_empty());
    assert_eq!(crate::Prefs::default().undo_send, 0);
    assert!(matches!(s.run("options.undoSend", &json!({"seconds": 7})), Err(CmdError::Params(_))));
    done(s);
}
