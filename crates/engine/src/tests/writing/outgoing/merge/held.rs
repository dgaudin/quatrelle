// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a mail merge just sent, kept back a few seconds as any message is: undone, none of
//! it was made; let be, what was agreed to goes, and only that.

use super::*;

/// The merge being written agreed to and sent, for its Send to be undone.
fn send_undoable(s: &mut Session) -> Value {
    let accept = summary(s).accept;
    s.run("compose.send", &json!({"allowEmptySubject": true, "merge": accept, "undoable": true})).unwrap()
}

/// A merge to two people, agreed to and kept back ten seconds.
fn held(name: &str) -> (Session, String) {
    let (mut s, id) = session(name, "imap");
    (s.prefs.undo_send, s.interactive) = (10, true);
    merge(&mut s, "claire@studio.example; bob@studio.example", "Hello «First name»", "Hi");
    let said = send_undoable(&mut s);
    assert_eq!(said["until"], NOW + 10, "{said}");
    (s, id)
}

fn later(s: &mut Session, secs: i64) {
    s.clock.now = NOW + secs;
    s.tick();
}

/// Nothing is made nor waits in the Outbox until its time is over; then the two messages go, once.
#[test]
fn it_waits_then_all_of_it_goes() {
    let (mut s, _) = held("merge-held");
    assert!(s.compose.is_none() && s.held_sends().len() == 1);
    later(&mut s, 9);
    assert!(s.outbox.is_empty() && s.outbox_merges().is_empty());
    later(&mut s, 10);
    assert!(s.held_sends().is_empty() && s.compose.is_none() && s.composes.is_empty());
    let to: Vec<Vec<String>> = waiting(&s).into_iter().map(|(to, _)| to).collect();
    assert_eq!(to, [["claire@studio.example"], ["bob@studio.example"]]);
    assert_eq!(read(&waiting(&s)[0].1).subject, "Hello Claire", "filled in for her");
    later(&mut s, 30);
    assert_eq!(waiting(&s).len(), 2, "once");
    done_with(s);
}

/// Undone, it's a mail merge being written again, as it was; sent again, its summary is read again.
#[test]
fn undone_none_of_it_is_made() {
    let (mut s, _) = held("merge-held-undone");
    s.run("compose.undoSend", &json!({})).unwrap();
    later(&mut s, 60);
    assert!(s.outbox.is_empty() && s.held_sends().is_empty());
    let c = s.compose.as_ref().unwrap();
    assert!(c.merge.is_some() && !c.sending && c.held_accept.is_none());
    assert_eq!(c.subject, "Hello «First name»");
    assert_eq!(summary(&mut s).count, 2);
    done_with(s);
}

/// A contact changed as it waited: what would go isn't what was agreed to any more, so none of it
/// does. The message is there again, with why.
#[test]
fn a_list_changed_meanwhile_is_looked_at_again() {
    let (mut s, _) = held("merge-held-changed");
    let uid = s.pim.values().flat_map(|p| &p.cards).find(|c| c.card.given == "Claire").map(|c| c.card.uid.clone()).unwrap();
    s.run("contact.update", &json!({"uid": uid, "given": "Clara"})).unwrap();
    later(&mut s, 10);
    assert!(s.outbox.is_empty() && s.held_sends().is_empty());
    let back = s.compose.iter().chain(&s.composes).find(|c| c.merge.is_some()).expect("written again");
    assert_eq!(back.error.as_deref(), Some(why("the mail merge's list changed")));
    done_with(s);
}

/// Quatrelle closing: it goes at once, whole.
#[test]
fn closing_sends_it() {
    let (mut s, _) = held("merge-held-closing");
    assert_eq!(s.send_held_now(), 1);
    assert_eq!(waiting(&s).len(), 2);
    done_with(s);
}

/// A list taken from a file waits with the message: its people get what the file says of them, or
/// are there again once it's undone.
#[test]
fn a_list_from_a_file_waits_with_it() {
    for undone in [false, true] {
        let (mut s, _) = session(&format!("merge-held-file-{undone}"), "imap");
        (s.prefs.undo_send, s.interactive) = (10, true);
        merge(&mut s, "", "Case «Case»", "Hi");
        let list = b"Mail,Case\nclaire@studio.example,12\nana@contoso.example,34\n".to_vec();
        s.run("compose.mergeFile", &json!({"name": "list.csv", "data": list})).unwrap();
        assert!(send_undoable(&mut s).get("held").is_some());
        if undone {
            s.run("compose.undoSend", &json!({})).unwrap();
            assert_eq!(summary(&mut s).count, 2);
        }
        later(&mut s, 10);
        let subjects: Vec<String> = waiting(&s).iter().map(|(_, raw)| read(raw).subject).collect();
        let whole = ["Case 12", "Case 34"].map(String::from);
        assert_eq!(subjects, if undone { &[][..] } else { &whole[..] });
        done_with(s);
    }
}

/// What doesn't wait: one with a time of its own, a script's, one sent with no window to undo it in,
/// and any of them with the setting off. An account gone meanwhile: it comes back, and none goes.
#[test]
fn what_doesnt_wait_and_an_account_gone() {
    let (mut s, id) = session("merge-held-not", "imap");
    let write = |s: &mut Session| merge(s, "claire@studio.example; bob@studio.example", "Hello", "Hi");
    (s.prefs.undo_send, s.interactive) = (10, true);
    write(&mut s);
    s.run("compose.update", &json!({"sendAfter": NOW + 3600})).unwrap();
    assert!(send_undoable(&mut s).get("merging").is_some(), "later");
    write(&mut s);
    assert!(send(&mut s).get("merging").is_some(), "a script's");
    s.interactive = false;
    write(&mut s);
    assert!(send_undoable(&mut s).get("merging").is_some(), "no window");
    (s.prefs.undo_send, s.interactive) = (0, true);
    write(&mut s);
    assert!(send_undoable(&mut s).get("merging").is_some(), "the setting off");
    let there = s.outbox.len();
    assert_eq!(there, 8);
    s.prefs.undo_send = 10;
    write(&mut s);
    assert!(send_undoable(&mut s).get("held").is_some());
    s.accounts.retain(|a| a.config.id != id);
    s.tick();
    assert_eq!((s.held_sends().len(), s.outbox.len()), (0, there));
    assert!(s.compose.iter().chain(&s.composes).any(|c| c.merge.is_some() && c.error.is_some()), "written again, with why");
    done_with(s);
}

/// One kept back with nothing agreed to isn't taken for one that went: it's there again.
#[test]
fn with_nothing_agreed_to_it_comes_back() {
    let (mut s, _) = held("merge-held-unagreed");
    s.held_sends[0].held_accept = None;
    later(&mut s, 10);
    assert!(s.outbox.is_empty() && s.held_sends().is_empty());
    let back = s.compose.iter().chain(&s.composes).find(|c| c.merge.is_some()).expect("written again");
    assert_eq!(back.error.as_deref(), Some(why("the mail merge's list changed")));
    done_with(s);
}
