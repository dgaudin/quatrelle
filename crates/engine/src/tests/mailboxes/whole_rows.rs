// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a conversation folded to its row is acted on whole (moved, copied, dragged,
//! deleted, archived), its messages of the folder shown alone; one of its messages chosen by
//! itself is acted on alone.

use quatrelle_model::job::transfer;
use quatrelle_model::{Folder, FolderRole};

use super::archive::{imap, keep};
use super::*;
use crate::RowAction;
use crate::session::Arrange;

/// Two IMAP accounts. `a1`'s Inbox: a conversation of three (1, 2 and 4) and a message by itself
/// (3); an answer to it filed in Work.
fn talked(name: &str) -> Session {
    let store = temp(name);
    store.save_accounts(&[imap("a1", "Studio", "me@studio.example"), imap("a2", "Home", "me@home.example")]).unwrap();
    keep(&store, "a1", "INBOX", &["Rushes", "Re: Rushes", "Budget", "Re: Rushes"]);
    keep(&store, "a1", "Work", &["Re: Rushes"]);
    keep(&store, "a2", "INBOX", &["Recipes"]);
    keep(&store, "a2", "Work", &[]);
    let mut folders = store.load_folders("a1").unwrap();
    for (path, role) in [("Trash", FolderRole::Trash), ("Archive", FolderRole::Archive)] {
        folders.push(Folder { account: "a1".into(), path: path.into(), delimiter: Some('/'), selectable: true, role, ..Default::default() });
    }
    store.save_folders("a1", &folders).unwrap();
    let first = {
        let mut inbox = store.load_folder("a1", "INBOX").unwrap();
        let first = inbox.messages[0].message_id.clone();
        for (i, m) in inbox.messages.iter_mut().enumerate() {
            m.date = NOW - 1000 + i64::try_from(i).unwrap();
            if m.subject.starts_with("Re: ") {
                m.in_reply_to = first.clone();
                m.references = vec![first.clone()];
            }
        }
        store.save_folder("a1", "INBOX", &inbox).unwrap();
        first
    };
    let mut work = store.load_folder("a1", "Work").unwrap();
    work.messages[0].in_reply_to = first.clone();
    work.messages[0].references = vec![first];
    store.save_folder("a1", "Work", &work).unwrap();
    store.write_body(&at(4), b"From: Zoe <zoe@studio.example>\r\nSubject: Re: Rushes\r\n\r\nSeen.\r\n").unwrap();
    let mut s = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW, 0));
    s.prefs.conversations = true;
    s.take_jobs();
    s.run("folder.open", &json!({"account": "a1", "folder": "INBOX"})).unwrap();
    s.take_jobs();
    assert_eq!(s.row_keys(), [at(4), at(3)], "a row for the conversation, one for the message by itself");
    s
}

fn at(uid: u32) -> MessageKey {
    MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid }
}

fn open(s: &mut Session, uid: u32) {
    s.run("list.open", &json!({"key": at(uid).to_id()})).unwrap();
}

/// The list, by number.
fn shown(s: &Session) -> Vec<u32> {
    let mut shown: Vec<u32> = s.list.iter().map(|m| m.key.uid).collect();
    shown.sort_unstable();
    shown
}

/// The messages of the operations asked for on the server, by number.
fn asked(s: &mut Session) -> Vec<u32> {
    let mut n: Vec<u32> = Vec::new();
    for j in s.take_jobs() {
        match j {
            Job::Apply { op: Op::Move { keys, .. } | Op::Copy { keys, .. } | Op::Expunge { keys, .. }, .. } => n.extend(keys.iter().map(|k| k.uid)),
            Job::Transfer { job: transfer::Job::Read { lot, .. } } => {
                let lot = s.store.as_ref().unwrap().transfer_lot("a1", lot).unwrap().unwrap();
                n.extend(lot.entries.iter().map(|e| e.key.uid));
            }
            _ => {}
        }
    }
    n.sort_unstable();
    n
}

#[test]
fn a_folded_conversation_moves_whole() {
    let mut s = talked("rows-move");
    open(&mut s, 4);
    s.run("mail.move", &json!({"folder": "Work"})).unwrap();
    assert_eq!(asked(&mut s), [1, 2, 4]);
    assert_eq!(shown(&s), [3]);
    assert_eq!(s.selection, [at(3)], "the next row is shown");
    // One gesture, one Undo.
    assert_eq!(s.undo.len(), 1);
    done(s);
}

/// To another account, moved or copied: each of its messages is in the carnet.
#[test]
fn a_folded_conversation_goes_whole_to_another_account() {
    for command in ["mail.move", "mail.copy"] {
        let mut s = talked("rows-across");
        open(&mut s, 4);
        s.run(command, &json!({"account": "a2", "folder": "Work"})).unwrap();
        assert_eq!(asked(&mut s), [1, 2, 4], "{command}");
        done(s);
    }
}

/// Copied, it stays, and what was selected with it: its row, not each of its messages.
#[test]
fn a_folded_conversation_copies_whole_and_its_row_stays_selected() {
    let mut s = talked("rows-copy");
    open(&mut s, 4);
    s.run("mail.copy", &json!({"folder": "Work"})).unwrap();
    assert_eq!(asked(&mut s), [1, 2, 4]);
    assert_eq!(s.selection, [at(4)]);
    assert_eq!(s.reading.as_ref().map(|r| r.key.clone()), Some(at(4)), "read on");
    done(s);
}

#[test]
fn a_folded_conversation_is_deleted_and_archived_whole() {
    for command in ["mail.delete", "mail.deleteForGood", "mail.archive"] {
        let mut s = talked("rows-delete");
        open(&mut s, 4);
        s.run(command, &json!({})).unwrap();
        assert_eq!(asked(&mut s), [1, 2, 4], "{command}");
        assert_eq!(shown(&s), [3], "{command}");
        done(s);
    }
}

/// Its row's own buttons too, whatever is selected and read, which stay.
#[test]
fn a_rows_own_button_takes_the_conversation() {
    for action in [RowAction::Delete, RowAction::Archive] {
        let mut s = talked("rows-button");
        open(&mut s, 3);
        s.take_jobs();
        s.run("list.rowAction", &json!({"key": at(4).to_id(), "action": action.code()})).unwrap();
        assert_eq!(asked(&mut s), [1, 2, 4], "{action:?}");
        assert_eq!(s.selection, [at(3)]);
        assert_eq!(s.reading.as_ref().map(|r| r.key.clone()), Some(at(3)));
        done(s);
    }
}

/// Several rows: each stands for its messages, none twice.
#[test]
fn rows_selected_together_go_whole() {
    let mut s = talked("rows-several");
    open(&mut s, 4);
    s.run("list.select", &json!({"key": at(3).to_id(), "add": true})).unwrap();
    assert_eq!(s.acted_on().len(), 4);
    s.run("mail.delete", &json!({})).unwrap();
    assert_eq!(asked(&mut s), [1, 2, 3, 4]);
    done(s);
}

/// A Quick Step does what it does to the whole conversation; one that writes answers its newest
/// message, and moves them all.
#[test]
fn a_quick_step_takes_the_conversation() {
    let mut s = talked("rows-step");
    s.run("quickStep.create", &json!({"name": "File", "actions": [{"do": "moveTo", "value": "Work"}]})).unwrap();
    open(&mut s, 4);
    s.run("quickStep.run", &json!({"name": "File"})).unwrap();
    assert_eq!(asked(&mut s), [1, 2, 4]);
    done(s);

    let mut s = talked("rows-step-answer");
    s.run("quickStep.create", &json!({"name": "Answer", "actions": [{"do": "delete"}], "write": "reply"})).unwrap();
    open(&mut s, 4);
    s.run("quickStep.run", &json!({"name": "Answer"})).unwrap();
    assert_eq!(asked(&mut s), [1, 2, 4]);
    assert!(s.compose.as_ref().is_some_and(|c| c.to.contains("zoe@studio.example")), "its newest is answered");
    done(s);
}

/// One of its messages chosen by itself: an older one, or its newest from the conversation's
/// list above the message read; a message a command names; one in a window of its own.
#[test]
fn a_message_chosen_by_itself_goes_alone() {
    let mut s = talked("rows-alone");
    open(&mut s, 2);
    s.run("mail.delete", &json!({})).unwrap();
    assert_eq!(asked(&mut s), [2], "an older one, read from the conversation");
    done(s);

    let mut s = talked("rows-alone-newest");
    s.open_alone(&at(4));
    assert_eq!(s.acted_on(), [at(4)]);
    assert_eq!(s.row_acts_on(&at(4)).len(), 3, "its row, dragged, is still the conversation's");
    s.run("mail.delete", &json!({})).unwrap();
    assert_eq!(asked(&mut s), [4], "its newest, chosen by itself");
    done(s);

    let mut s = talked("rows-alone-row");
    s.open_alone(&at(4));
    open(&mut s, 4);
    assert_eq!(s.acted_on().len(), 3, "its row clicked since");
    s.open_alone(&at(4));
    s.run("list.select", &json!({"key": at(4).to_id()})).unwrap();
    assert_eq!(s.acted_on().len(), 3, "its row selected since");
    done(s);

    let mut s = talked("rows-alone-named");
    open(&mut s, 3);
    s.run("mail.delete", &json!({"keys": [at(4).to_id()]})).unwrap();
    assert_eq!(asked(&mut s), [4], "named by the command");
    done(s);

    let mut s = talked("rows-alone-window");
    open(&mut s, 3);
    s.run("message.popOut", &json!({"key": at(4).to_id()})).unwrap();
    s.take_jobs();
    s.run_in_window(&at(4), "mail.delete", &json!({})).unwrap();
    assert_eq!(asked(&mut s), [4], "in its own window");
    done(s);
}

/// The list not grouped by conversation: each row is its message.
#[test]
fn a_list_without_conversations_has_a_row_for_each() {
    let mut s = talked("rows-flat");
    s.run("view.conversations", &json!({"on": false})).unwrap();
    open(&mut s, 4);
    assert_eq!(s.acted_on(), [at(4)]);
    s.run("mail.delete", &json!({})).unwrap();
    assert_eq!(asked(&mut s), [4]);
    done(s);
}

/// Conversations on, the list arranged otherwise than by date: it folds none, each row is a message
/// and goes alone, whatever takes it. What the reading pane knows of the conversation is no reason
/// to take the others, rows away.
#[test]
fn a_list_arranged_otherwise_has_a_row_for_each() {
    for by in Arrange::ALL.into_iter().filter(|a| *a != Arrange::Date) {
        let mut s = talked("rows-arranged");
        s.run("view.arrange", &json!({"by": by.code()})).unwrap();
        s.take_jobs();
        assert_eq!(s.row_keys().len(), 4, "{by:?}: a row for each");
        open(&mut s, 4);
        s.take_jobs();
        assert_eq!((s.acted_on(), s.row_acts_on(&at(4))), (vec![at(4)], vec![at(4)]), "{by:?}: deleted, moved, dragged");
        assert_eq!(s.row_acts_on(&at(1)), [at(1)], "{by:?}: another's own button");
        s.run("mail.delete", &json!({})).unwrap();
        assert_eq!(asked(&mut s), [4], "{by:?}");
        assert_eq!(shown(&s), [1, 2, 3], "{by:?}");
        // All but one, as its row is unticked.
        s.run("list.selectAll", &json!({})).unwrap();
        s.run("list.select", &json!({"key": at(2).to_id(), "add": true})).unwrap();
        s.run("mail.delete", &json!({})).unwrap();
        assert_eq!(asked(&mut s), [1, 3], "{by:?}");
        done(s);
    }
}

/// Only what the row counts: with the unread shown alone, the read ones stay.
#[test]
fn what_a_filter_leaves_out_stays() {
    let mut s = talked("rows-filter");
    s.apply_op("a1", Op::SetFlag { keys: vec![at(1)], flag: Flag::Seen, on: true, all: false });
    s.run("list.filter", &json!({"value": "unread"})).unwrap();
    s.take_jobs();
    s.run("list.select", &json!({"key": at(4).to_id()})).unwrap();
    s.run("mail.delete", &json!({})).unwrap();
    assert_eq!(asked(&mut s), [2, 4]);
    done(s);
}

/// All selected, then a conversation's row taken out: none of its messages goes.
#[test]
fn a_conversation_unticked_stays_whole() {
    let mut s = talked("rows-untick");
    s.run("list.selectAll", &json!({})).unwrap();
    s.run("list.select", &json!({"key": at(4).to_id(), "add": true})).unwrap();
    s.run("mail.delete", &json!({})).unwrap();
    assert_eq!(asked(&mut s), [3]);
    done(s);
}

/// An answer to the conversation of 1, 2 and 4 come in as message `uid`, as a sync brings it.
fn answered(s: &mut Session, uid: u32) {
    let store = s.store.clone().unwrap();
    let mut inbox = store.load_folder("a1", "INBOX").unwrap();
    let like = inbox.messages.iter().find(|m| m.key.uid == 4).unwrap().clone();
    let date = NOW - 900 + i64::from(uid);
    let message_id = format!("answer{uid}@studio.example");
    inbox.messages.push(quatrelle_model::Summary { key: at(uid), date, message_id, ..like });
    store.save_folder("a1", "INBOX", &inbox).unwrap();
    // The first ones can be the echo of a change made here (the message read).
    for _ in 0..4 {
        s.apply(Event::FolderChanged { account: "a1".into(), folder: "INBOX".into() });
    }
    s.take_jobs();
    assert!(s.list.iter().any(|m| m.key.uid == uid));
}

/// A newer message joins the conversation whose row is selected: the row stays lit, counts it, and
/// what's done to it is done to all it counts. The message read is still the one opened.
#[test]
fn a_row_selected_stays_whole_when_a_newer_message_joins_it() {
    let mut s = talked("rows-grows");
    open(&mut s, 4);
    answered(&mut s, 5);
    answered(&mut s, 6);
    assert_eq!(s.row_keys(), [at(6), at(3)]);
    assert!(s.row_of_reading(&at(6), 5), "its row is lit");
    assert_eq!(s.reading.as_ref().map(|r| r.key.clone()), Some(at(4)), "read on");
    assert_eq!(s.acted_on().len(), 5);
    assert_eq!(s.row_acts_on(&at(6)).len(), 5, "dragged");
    // The marks are the message's own, still.
    s.run("mail.flag", &json!({})).unwrap();
    assert_eq!(s.list.iter().filter(|m| m.flags.flagged).map(|m| m.key.uid).collect::<Vec<_>>(), [4]);
    s.take_jobs();
    s.run("mail.delete", &json!({})).unwrap();
    assert_eq!(asked(&mut s), [1, 2, 4, 5, 6]);
    assert_eq!(shown(&s), [3]);
    done(s);
}

/// One of several rows selected: its new key is the one selected, so its row is drawn so; taken out
/// with Ctrl+click, none of it goes.
#[test]
fn a_row_among_several_selected_follows_its_newest_message() {
    let mut s = talked("rows-grows-several");
    open(&mut s, 4);
    s.run("list.select", &json!({"key": at(3).to_id(), "add": true})).unwrap();
    answered(&mut s, 5);
    let mut chosen = s.selection.clone();
    chosen.sort();
    assert_eq!(chosen, [at(3), at(5)]);
    assert_eq!(s.acted_on().len(), 5);
    s.run("list.select", &json!({"key": at(5).to_id(), "add": true})).unwrap();
    assert_eq!(s.acted_on(), [at(3)]);
    done(s);

    // Its row selected alone, grown, then another ticked with it: both.
    let mut s = talked("rows-grows-ticked");
    open(&mut s, 4);
    answered(&mut s, 5);
    assert!(!s.chosen_off_rows(), "it's on a row, to be ticked with others");
    s.run("list.select", &json!({"key": at(3).to_id(), "add": true})).unwrap();
    assert!(s.selection.contains(&at(5)) && !s.selection.contains(&at(4)), "{:?}", s.selection);
    assert_eq!(s.acted_on().len(), 5);
    done(s);

    // Or the keys, from it to the row under it.
    let mut s = talked("rows-grows-extended");
    open(&mut s, 4);
    answered(&mut s, 5);
    s.run("list.extendNext", &json!({})).unwrap();
    assert_eq!(s.selection, [at(5), at(3)]);
    done(s);
}

/// What was chosen by itself goes alone still, and a row of one message, where the list folds none.
#[test]
fn what_was_chosen_alone_stays_alone_when_its_conversation_grows() {
    let mut s = talked("rows-grows-alone");
    s.open_alone(&at(4));
    answered(&mut s, 5);
    assert_eq!(s.acted_on(), [at(4)], "its newest, chosen by itself");
    open(&mut s, 2);
    answered(&mut s, 6);
    assert_eq!(s.acted_on(), [at(2)], "an older one");
    done(s);

    let mut s = talked("rows-grows-arranged");
    s.run("view.arrange", &json!({"by": Arrange::Size.code()})).unwrap();
    open(&mut s, 4);
    answered(&mut s, 5);
    assert_eq!(s.acted_on(), [at(4)], "each row is a message");
    s.run("view.arrange", &json!({"by": Arrange::Date.code()})).unwrap();
    assert_eq!(s.acted_on(), [at(4)], "chosen as one, it isn't its conversation's row since folded");
    done(s);

    // Folded, then not: the row it is on now holds it alone.
    let mut s = talked("rows-grows-unfolded");
    open(&mut s, 4);
    answered(&mut s, 5);
    s.run("view.arrange", &json!({"by": Arrange::Size.code()})).unwrap();
    assert_eq!(s.acted_on(), [at(4)]);
    s.run("view.arrange", &json!({"by": Arrange::Date.code()})).unwrap();
    assert_eq!(s.acted_on(), [at(4)]);
    done(s);
}

/// Everything selected, then one more message: the ones selected still go, and the row that is lit
/// goes whole.
#[test]
fn everything_selected_then_one_more_loses_none_of_its_rows() {
    let mut s = talked("rows-grows-all");
    s.run("list.selectAll", &json!({})).unwrap();
    answered(&mut s, 5);
    assert!(s.selection.contains(&at(5)), "its row is lit: {:?}", s.selection);
    assert!((1..=4).all(|n| s.selection.contains(&at(n))), "none left out of what marks act on");
    s.run("mail.delete", &json!({})).unwrap();
    assert_eq!(asked(&mut s), [1, 2, 3, 4, 5]);
    done(s);
}

/// Several rows selected, a newer message joining one, whichever way they came to be: the marks go to
/// what was chosen, never to the one nobody has seen; what takes the row away takes it whole, still.
#[test]
fn a_message_come_since_is_marked_by_nothing_done_to_several_rows() {
    let several = |s: &mut Session, how: &str| match how {
        "ticked, then grown" => {
            open(s, 4);
            s.run("list.select", &json!({"key": at(3).to_id(), "add": true})).unwrap();
            answered(s, 5);
            answered(s, 6);
        }
        "grown, then ticked" => {
            open(s, 4);
            answered(s, 5);
            answered(s, 6);
            s.run("list.select", &json!({"key": at(3).to_id(), "add": true})).unwrap();
        }
        _ => {
            s.run("list.selectAll", &json!({})).unwrap();
            answered(s, 5);
            answered(s, 6);
        }
    };
    for how in ["ticked, then grown", "grown, then ticked", "everything"] {
        let chosen: &[u32] = if how == "everything" { &[1, 2, 3, 4] } else { &[3, 4] };
        let mut s = talked("rows-unseen");
        several(&mut s, how);
        let unread = |s: &mut Session| s.run("mail.markUnread", &json!({})).unwrap();
        unread(&mut s);
        s.take_jobs();
        s.run("mail.markRead", &json!({})).unwrap();
        s.run("mail.flag", &json!({})).unwrap();
        s.run("mail.pin", &json!({"on": true})).unwrap();
        let of = |s: &Session, is: &dyn Fn(&quatrelle_model::Summary) -> bool| {
            let mut v: Vec<u32> = s.list.iter().filter(|m| is(m)).map(|m| m.key.uid).collect();
            v.sort_unstable();
            v
        };
        assert_eq!(of(&s, &|m| m.flags.flagged), chosen, "{how}: flagged");
        assert!(of(&s, &|m| m.flags.seen).iter().all(|n| *n < 5), "{how}: read");
        assert_eq!(of(&s, &|m| m.flags.pinned()), chosen, "{how}: pinned");
        let mut own: Vec<u32> = s.selected().iter().map(|m| m.key.uid).collect();
        own.sort_unstable();
        assert_eq!(own, chosen, "{how}");
        // A Quick Step that only marks, too.
        s.run("quickStep.create", &json!({"name": "Read", "actions": [{"do": "markRead"}]})).unwrap();
        unread(&mut s);
        s.run("quickStep.run", &json!({"name": "Read"})).unwrap();
        assert!(of(&s, &|m| !m.flags.seen).ends_with(&[5, 6]), "{how}: {:?}", of(&s, &|m| !m.flags.seen));
        assert!(s.selection.contains(&at(6)) && s.selection.contains(&at(3)), "{how}: still selected, {:?}", s.selection);
        s.take_jobs();
        s.run("mail.delete", &json!({})).unwrap();
        assert_eq!(asked(&mut s), [1, 2, 3, 4, 5, 6], "{how}");
        done(s);
    }
    // Chosen anew, it is seen.
    let mut s = talked("rows-seen");
    several(&mut s, "ticked, then grown");
    for _ in 0..2 {
        s.run("list.select", &json!({"key": at(6).to_id(), "add": true})).unwrap();
    }
    assert_eq!(s.own_messages(), [at(3), at(6)]);
    // Named by the command, it is that one.
    let mut s = talked("rows-named");
    several(&mut s, "ticked, then grown");
    s.run("mail.flag", &json!({"key": at(6).to_id()})).unwrap();
    assert_eq!(s.list.iter().filter(|m| m.flags.flagged).map(|m| m.key.uid).collect::<Vec<_>>(), [6]);
    done(s);
}
