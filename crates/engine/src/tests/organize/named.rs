// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a command on messages it names (an agent's `keys`, a row dragged, a row's own
//! button) acts on them; what the user has chosen and reads stays, and is what the next Delete
//! takes.

use super::*;

use quatrelle_model::MessageKey;

/// The Inbox open, its row `read` read; the rows' messages.
fn reading(name: &str, read: usize) -> (Session, Vec<MessageKey>) {
    let mut s = sample_session(name);
    s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    let rows = s.row_keys();
    assert!(rows.len() > 5);
    s.run("list.open", &json!({"key": rows[read].to_id()})).unwrap();
    (s, rows)
}

fn open(s: &Session) -> Option<MessageKey> {
    s.reading.as_ref().map(|r| r.key.clone())
}

/// The message chosen and read is `key`, whole.
fn reads(s: &Session, key: &MessageKey, what: &str) {
    assert_eq!(s.selection, std::slice::from_ref(key), "{what}: selected");
    assert_eq!(open(s).as_ref(), Some(key), "{what}: read");
    assert_eq!((s.focus.as_ref(), s.anchor.as_ref()), (Some(key), Some(key)), "{what}: where the keys start from");
    assert!(s.reading.as_ref().is_some_and(|r| r.parsed.is_some()), "{what}: its text shown");
}

fn in_inbox(s: &mut Session, id: &str) -> bool {
    s.folder_state("sample", "INBOX").messages.iter().any(|m| m.message_id == id)
}

/// Every command that takes the messages it acts on: done, the one read is still the one read,
/// Undo puts back what it did, and Delete takes the one read.
#[test]
fn a_command_on_messages_named_leaves_the_one_read() {
    let commands = [
        ("mail.delete", json!({})),
        ("mail.deleteForGood", json!({})),
        ("mail.archive", json!({})),
        ("mail.move", json!({"folder": "Archive"})),
        ("mail.copy", json!({"folder": "Archive"})),
        ("mail.junk", json!({})),
        ("mail.ignore", json!({})),
        ("mail.cleanUp", json!({})),
        ("junk.blockSender", json!({})),
        ("junk.neverBlockSender", json!({})),
        ("mail.snooze", json!({"preset": "tomorrow"})),
        ("mail.markRead", json!({})),
        ("mail.markUnread", json!({})),
        ("mail.toggleRead", json!({})),
        ("mail.pin", json!({})),
        ("mail.moveToOther", json!({})),
        ("quickStep.run", json!({"name": "File"})),
    ];
    for (id, params) in commands {
        let (mut s, rows) = reading("named-each", 1);
        s.run("quickStep.create", &json!({"name": "File", "actions": [{"do": "markRead"}, {"do": "moveTo", "value": "Archive"}]})).unwrap();
        let (read, named) = (rows[1].clone(), rows[3].clone());
        let (mine, theirs) = (s.summary(&read).unwrap().message_id.clone(), s.summary(&named).unwrap().message_id.clone());
        let flags = |s: &Session, k: &MessageKey| s.summary(k).map(|m| m.flags.clone());
        let was = (flags(&s, &read), flags(&s, &named));
        let mut params = params;
        params["keys"] = json!([named.to_id()]);
        s.run(id, &params).unwrap_or_else(|e| panic!("{id}: {e:?}"));
        reads(&s, &read, id);
        assert_eq!(flags(&s, &read), was.0, "{id}: the one read isn't marked");
        if matches!(id, "mail.toggleRead" | "mail.pin") {
            assert_ne!(flags(&s, &named), was.1, "{id}: the one named is");
        }
        let left = !in_inbox(&mut s, &theirs);
        if left && id != "mail.deleteForGood" && id != "mail.snooze" {
            s.run("edit.undo", &json!({})).unwrap_or_else(|e| panic!("{id}, undone: {e:?}"));
            assert!(in_inbox(&mut s, &theirs), "{id}: undone");
            reads(&s, &read, "undone");
        }
        let there = in_inbox(&mut s, &theirs);
        s.run("mail.delete", &json!({})).unwrap();
        assert!(!in_inbox(&mut s, &mine), "{id}: then Delete takes the message read");
        assert_eq!(in_inbox(&mut s, &theirs), there, "{id}: and not the one named");
        done(s);
    }
}

/// A row's own button, the same.
#[test]
fn a_rows_button_leaves_the_one_read() {
    for action in ["delete", "archive", "flag", "read", "pin"] {
        let (mut s, rows) = reading("named-row", 1);
        let (read, named) = (rows[1].clone(), rows[3].clone());
        s.run("list.rowAction", &json!({"key": named.to_id(), "action": action})).unwrap();
        reads(&s, &read, action);
        s.run("edit.undo", &json!({})).unwrap();
        reads(&s, &read, action);
        s.run("mail.delete", &json!({})).unwrap();
        assert!(!s.list.iter().any(|m| m.key == read), "{action}: Delete takes the message read");
        assert_eq!(s.selection, std::slice::from_ref(&rows[2]), "{action}: and the next one shows");
        done(s);
    }
}

/// The message read among those that go: the next one shows, as when the user deletes it, alone
/// or with others; one of a row's own buttons does the same.
#[test]
fn the_next_message_shows_when_the_one_read_goes() {
    let (mut s, rows) = reading("named-read", 1);
    s.run("mail.delete", &json!({"keys": [rows[1].to_id()]})).unwrap();
    reads(&s, &rows[2], "alone");
    s.run("mail.archive", &json!({"keys": [rows[2].to_id(), rows[3].to_id()]})).unwrap();
    reads(&s, &rows[4], "with the next");
    s.run("list.rowAction", &json!({"key": rows[4].to_id(), "action": "delete"})).unwrap();
    reads(&s, &rows[5], "its row's button");
    done(s);
}

/// Several chosen: those named that go leave the others chosen; all of them gone, the next one
/// shows. With nothing chosen, nothing is after.
#[test]
fn what_is_chosen_keeps_what_stays() {
    let (mut s, rows) = reading("named-several", 1);
    s.run("list.select", &json!({"key": rows[2].to_id(), "add": true})).unwrap();
    let both = s.selection.clone();
    assert_eq!((both.len(), open(&s)), (2, None));
    s.run("mail.delete", &json!({"keys": [rows[4].to_id()]})).unwrap();
    assert_eq!((&s.selection, open(&s)), (&both, None), "neither named");
    s.run("mail.delete", &json!({"keys": [rows[2].to_id()]})).unwrap();
    assert_eq!(s.selection, std::slice::from_ref(&rows[1]), "one of the two");
    s.run("mail.delete", &json!({"keys": [rows[1].to_id()]})).unwrap();
    reads(&s, &rows[3], "the last chosen");
    s.run("list.selectNone", &json!({})).unwrap();
    s.run("mail.delete", &json!({"keys": [rows[3].to_id()]})).unwrap();
    assert_eq!((s.selection.len(), open(&s)), (0, None), "nothing was chosen");
    done(s);
}

/// What the reading pane is busy with stays: a reply being written there, and a message whose
/// text is still being got ready on another thread, shown once it is.
#[test]
fn the_reading_pane_goes_on_with_what_it_does() {
    let (mut s, rows) = reading("named-pane", 1);
    s.run("mail.reply", &json!({})).unwrap();
    let writing = s.compose.as_ref().map(|c| c.id).expect("a reply in the reading pane");
    s.run("mail.delete", &json!({"keys": [rows[3].to_id()]})).unwrap();
    assert_eq!(s.compose.as_ref().map(|c| (c.id, c.window)), Some((writing, false)), "still being written there");
    s.run("compose.discard", &json!({})).unwrap();

    s.defer_bodies(true);
    s.run("list.open", &json!({"key": rows[2].to_id()})).unwrap();
    let work = s.take_body_work().expect("read on another thread");
    s.run("mail.markRead", &json!({"keys": [rows[4].to_id()]})).unwrap();
    assert!(s.body_waiting(&rows[2]), "still waited for");
    s.finish_body(work.run());
    reads(&s, &rows[2], "once it's ready");
    done(s);
}

/// A Quick Step that writes, on a message named: its reply opens in a window, on that message,
/// and the reading pane stays on its own.
#[test]
fn a_quick_step_that_writes_on_a_message_named_leaves_the_reading_pane() {
    let (mut s, rows) = reading("named-writes", 1);
    s.run("quickStep.create", &json!({"name": "Answer", "actions": [{"do": "delete"}], "write": "reply"})).unwrap();
    let subject = s.summary(&rows[3]).unwrap().subject.clone();
    s.run("quickStep.run", &json!({"name": "Answer", "keys": [rows[3].to_id()]})).unwrap();
    let c = s.compose.as_ref().expect("a reply");
    assert!(c.window && c.source.as_ref() == Some(&rows[3]) && c.subject.ends_with(&subject), "{}: {:?}", c.subject, c.source);
    assert!(s.summary(&rows[3]).is_none(), "and its message deleted");
    reads(&s, &rows[1], "read on");
    done(s);
}

/// In the Outbox, whose keys count rows, what's chosen and open follows its message.
#[test]
fn messages_named_in_the_outbox_leave_the_one_open() {
    let mut s = sample_session("named-outbox");
    let store = s.store.clone().unwrap();
    for (id, name) in [(41u64, "One"), (42, "Two"), (43, "Three"), (44, "Four")] {
        let raw = format!("From: riley@studio.example\r\nTo: ann@example.org\r\nSubject: {name}\r\n\r\nSee you\r\n").into_bytes();
        let item = quatrelle_store::OutboxItem { id, from: "riley@studio.example".into(), queued: NOW + id as i64, ..Default::default() };
        store.outbox_add("sample", &item, &raw).unwrap();
        s.apply(Event::Queued { account: "sample".into(), id, error: "offline".into() });
    }
    s.run("folder.outbox", &json!({})).unwrap();
    s.run("list.open", &key_of(&s, "Three")).unwrap();
    s.run("mail.delete", &json!({"keys": [key_of(&s, "One")["key"]]})).unwrap();
    let left = |s: &Session| s.outbox.iter().map(|(_, i)| i.id).collect::<Vec<_>>();
    assert_eq!(left(&s), [42, 43, 44]);
    assert_eq!(s.selected().iter().map(|m| m.subject.clone()).collect::<Vec<_>>(), ["Three"], "still the one selected");
    s.run("mail.delete", &json!({})).unwrap();
    assert_eq!(left(&s), [42, 44], "Delete takes that one");
    done(s);
}

/// Under a filter, a message named that no longer passes it leaves the list; the one read stays.
#[test]
fn a_filter_keeps_the_one_read() {
    let mut s = sample_session("named-filter");
    s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    s.run("list.filter", &json!({"value": "unread"})).unwrap();
    let rows = s.row_keys();
    assert!(rows.len() > 2);
    s.run("list.open", &json!({"key": rows[0].to_id()})).unwrap();
    s.run("mail.markRead", &json!({"keys": [rows[1].to_id()]})).unwrap();
    assert!(!s.list.iter().any(|m| m.key == rows[1]), "read, it leaves the list");
    reads(&s, &rows[0], "read on");
    done(s);
}

/// A command that fails outright, its messages named, gives back what it put aside.
#[test]
fn a_command_that_breaks_gives_back_the_one_read() {
    let (mut s, rows) = reading("named-breaks", 1);
    let broke = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        s.on_named(vec![rows[3].clone()], |_| -> crate::CmdResult { std::panic::resume_unwind(Box::new("a command that breaks")) })
    }));
    assert!(broke.is_err() && s.acts_on_named());
    // As `Session::run` does once it has caught it.
    s.give_back_to(0);
    assert!(!s.acts_on_named());
    reads(&s, &rows[1], "given back");
    done(s);
}
