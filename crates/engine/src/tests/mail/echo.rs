// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a read mark or category changed on a server account's mail, said back by the
//! pool once the cache on disk has it (`FolderChanged`), keeps the folder in memory and the list;
//! so does a message downloaded, its summary filled from it (`Filled`).

use quatrelle_model::{Folder, MessageKey, Summary};
use quatrelle_store::FolderState;

use super::*;

/// A session over a server account (an Exchange one) whose Inbox of `n` unread
/// messages is on disk and shown.
fn server_inbox(n: u32) -> (Session, String) {
    let mut s = Session::open(Some(Store::memory()), quatrelle_model::dates::Clock::new(NOW, 0));
    let add = json!({"email": "riley@contoso.example", "ews": "mail.contoso.example", "username": "CONTOSO\\riley", "password": "pw"});
    let id = s.run("account.add", &add).unwrap()["account"].as_str().unwrap().to_string();
    assert!(!s.account(&id).unwrap().is_local());
    let messages = (1..=n)
        .map(|uid| Summary {
            key: MessageKey { account: id.clone(), folder: "INBOX".into(), validity: 1, uid },
            date: NOW - i64::from(uid) * 37,
            message_id: format!("<m{uid}@x>"),
            subject: format!("Plan {}", uid / 3),
            ..Default::default()
        })
        .collect();
    let store = s.store.clone().unwrap();
    store.save_folder(&id, "INBOX", &FolderState { validity: 1, uid_next: n + 1, messages, ..Default::default() }).unwrap();
    let inbox = Folder { account: id.clone(), path: "INBOX".into(), role: FolderRole::Inbox, selectable: true, ..Default::default() };
    s.apply(Event::Folders { account: id.clone(), folders: vec![inbox] });
    s.open_view(View::Folder { account: id.clone(), folder: "INBOX".into() });
    // Read from disk (the account, added, showed it empty).
    inbox_changed(&mut s, &id);
    s.take_jobs();
    (s, id)
}

/// The changes the session sent, made in the cache on disk as the pool makes them; not yet said.
fn made_on_disk(s: &mut Session) -> Vec<Op> {
    let store = s.store.clone().unwrap();
    s.take_jobs()
        .into_iter()
        .filter_map(|j| match j {
            Job::Apply { account, op } => {
                store.apply_op(&account, &op).unwrap();
                Some(op)
            }
            _ => None,
        })
        .collect()
}

fn inbox_changed(s: &mut Session, id: &str) {
    s.apply(Event::FolderChanged { account: id.to_string(), folder: "INBOX".into() });
}

/// Down after Down on a big server folder: each read mark's echo keeps the folder in memory and
/// the list (each read all of the folder from disk again and built the list again).
#[test]
fn a_read_marks_echo_keeps_the_folder_and_the_list() {
    let (mut s, id) = server_inbox(10_941);
    let keys: Vec<MessageKey> = s.row_keys().into_iter().take(50).collect();
    let (built, threadings) = (s.nav_structure(), s.nav.threadings());
    let started = std::time::Instant::now();
    for k in &keys {
        s.open_message(k);
        assert_eq!(made_on_disk(&mut s).len(), 1);
        inbox_changed(&mut s, &id);
    }
    eprintln!("50 opened, marked read and said back in {:?}", started.elapsed());
    assert!(keys.iter().all(|k| s.summary(k).is_some_and(|m| m.flags.seen)), "read");
    assert_eq!(s.nav_structure(), built, "no rows built");
    assert_eq!(s.nav.threadings(), threadings, "no conversations worked out");
    assert_eq!(s.echoes.waiting(&id), 0);
    // What memory holds is what disk holds.
    let shown: Vec<std::sync::Arc<Summary>> = s.list.clone();
    s.cache.remove(&(id.clone(), "INBOX".to_string()));
    s.refresh_list();
    assert_eq!(s.list, shown);
}

/// `key`'s summary as the pool says it once its source is downloaded: filled from it (a preview,
/// a file) and saved in the folder on disk, as `keep_source` does.
fn downloaded(s: &Session, key: &MessageKey) -> Option<Summary> {
    let store = s.store.clone()?;
    let mut st = store.load_folder(&key.account, &key.folder).ok()?;
    let m = st.find_mut(key.uid)?;
    m.preview = format!("First take of the mix, number {}", key.uid);
    m.has_attachments = true;
    let filled = m.clone();
    store.save_folder(&key.account, &key.folder, &st).ok()?;
    Some(filled)
}

/// A message downloaded on a big server folder: its summary filled from it comes to the window
/// (`Filled`), which puts it in the folder it holds and in the list's entry, keeping the read
/// mark it made meanwhile; no rows built, no conversations worked out, nothing read from disk.
/// What memory holds is then what disk holds. It read all of the folder again and built the list
/// (24 ms on 10,941 messages).
#[test]
fn a_message_downloaded_fills_its_entry_without_reading_the_folder() {
    let (mut s, id) = server_inbox(10_941);
    let key = s.row_keys()[3].clone();
    let filled = downloaded(&s, &key).unwrap();
    s.open_message(&key);
    assert_eq!(made_on_disk(&mut s).len(), 1);
    inbox_changed(&mut s, &id);
    let (built, threadings) = (s.nav_structure(), s.nav.threadings());
    // A change on disk the window doesn't know of: read again, the folder would show it.
    let store = s.store.clone().unwrap();
    let other = s.row_keys()[7].clone();
    let mut st = store.load_folder(&id, "INBOX").unwrap();
    let was = st.find(other.uid).unwrap().subject.clone();
    st.find_mut(other.uid).unwrap().subject = "Changed on disk only".into();
    store.save_folder(&id, "INBOX", &st).unwrap();
    s.apply(Event::Filled { summary: Box::new(filled) });
    assert_eq!(s.summary(&other).unwrap().subject, was, "the folder not read again");
    st.find_mut(other.uid).unwrap().subject = was;
    st.find_mut(key.uid).unwrap().flags.seen = true;
    store.save_folder(&id, "INBOX", &st).unwrap();
    let m = s.summary(&key).unwrap();
    assert!(m.preview.starts_with("First take") && m.has_attachments && m.flags.seen, "{m:?}");
    assert!(s.list.iter().any(|x| x.key == key && x.has_attachments && x.flags.seen), "the list's entry too");
    assert_eq!(s.nav_structure(), built, "no rows built");
    assert_eq!(s.nav.threadings(), threadings, "no conversations worked out");
    let shown: Vec<std::sync::Arc<Summary>> = s.list.clone();
    s.cache.remove(&(id.clone(), "INBOX".to_string()));
    s.refresh_list();
    assert_eq!(s.list, shown, "memory as disk has it");
}

/// A summary filled that joins its message to a conversation (its references come with its
/// source): the list is built again with conversations on, so the message shows in its thread.
#[test]
fn a_message_filled_into_a_conversation_builds_the_list() {
    let (mut s, id) = server_inbox(30);
    s.run("view.conversations", &json!({"on": true})).unwrap();
    let keys = s.row_keys();
    let (parent, child) = (keys[0].clone(), keys[5].clone());
    let parent_id = s.summary(&parent).unwrap().message_id.clone();
    let store = s.store.clone().unwrap();
    let mut st = store.load_folder(&id, "INBOX").unwrap();
    let m = st.find_mut(child.uid).unwrap();
    m.subject = s.summary(&parent).unwrap().subject.clone();
    m.in_reply_to = parent_id.clone();
    m.references = vec![parent_id];
    let filled = m.clone();
    store.save_folder(&id, "INBOX", &st).unwrap();
    let rows = s.nav.rows.len();
    s.apply(Event::Filled { summary: Box::new(filled) });
    assert_eq!(s.nav.rows.len(), rows - 1, "one conversation where there were two rows");
}

/// A sync changing the folder on disk while read marks wait for their echo: one more change is
/// said than waited for, and the last is read from disk, the new mail with it.
#[test]
fn a_change_from_the_server_among_echoes_is_read() {
    let (mut s, id) = server_inbox(30);
    let keys: Vec<MessageKey> = s.row_keys().into_iter().take(2).collect();
    s.open_message(&keys[0]);
    s.open_message(&keys[1]);
    // New mail synced, and said, before the pool makes the read marks.
    let store = s.store.clone().unwrap();
    let mut st = store.load_folder(&id, "INBOX").unwrap();
    let new = MessageKey { account: id.clone(), folder: "INBOX".into(), validity: 1, uid: 31 };
    st.messages.insert(0, Summary { key: new.clone(), date: NOW, subject: "Arrived".into(), ..Default::default() });
    store.save_folder(&id, "INBOX", &st).unwrap();
    inbox_changed(&mut s, &id);
    assert_eq!(made_on_disk(&mut s).len(), 2);
    inbox_changed(&mut s, &id);
    assert!(s.index_of(&new).is_none(), "one echo still to come");
    inbox_changed(&mut s, &id);
    assert!(s.index_of(&new).is_some(), "read from disk");
    assert!(keys.iter().all(|k| s.summary(k).is_some_and(|m| m.flags.seen)));
}

/// The folder read from disk again before the pool made the change (let go of meanwhile): its
/// echo puts the change in it, as the list has it, without reading it again.
#[test]
fn an_echo_puts_the_change_in_a_folder_read_before_it() {
    let (mut s, id) = server_inbox(300);
    let k = s.row_keys()[3].clone();
    s.apply_op(&id, Op::SetFlag { keys: vec![k.clone()], flag: Flag::Flagged, on: true, all: false });
    assert!(s.summary(&k).unwrap().flags.flagged);
    // Read from disk again, where it isn't flagged yet.
    s.cache.remove(&(id.clone(), "INBOX".to_string()));
    s.refresh_list();
    assert!(!s.summary(&k).unwrap().flags.flagged);
    let (built, revision) = (s.nav_structure(), s.revision);
    made_on_disk(&mut s);
    inbox_changed(&mut s, &id);
    assert!(s.summary(&k).unwrap().flags.flagged, "the change, in memory");
    assert_eq!(s.nav_structure(), built, "patched, not built again");
    assert_ne!(s.revision, revision);
}

/// Two changes waiting and the folder read from disk again before the pool made either: each
/// echo puts its own change in (only the last one did, and the first was lost from memory).
#[test]
fn every_waiting_change_gets_into_a_folder_read_before_them() {
    let (mut s, id) = server_inbox(300);
    let rows = s.row_keys();
    let (a, b) = (rows[3].clone(), rows[5].clone());
    s.apply_op(&id, Op::SetFlag { keys: vec![a.clone()], flag: Flag::Flagged, on: true, all: false });
    s.apply_op(&id, Op::SetFlag { keys: vec![b.clone()], flag: Flag::Flagged, on: true, all: false });
    s.cache.remove(&(id.clone(), "INBOX".to_string()));
    s.refresh_list();
    let built = s.nav_structure();
    assert_eq!(made_on_disk(&mut s).len(), 2);
    inbox_changed(&mut s, &id);
    assert!(s.summary(&a).unwrap().flags.flagged, "the first, as its echo comes");
    inbox_changed(&mut s, &id);
    assert!(s.summary(&a).unwrap().flags.flagged && s.summary(&b).unwrap().flags.flagged);
    assert_eq!(s.nav_structure(), built, "patched, not built again");
    assert_eq!(s.echoes.waiting(&id), 0);
}

/// A message flagged, the folder read again, then unflagged: the first echo doesn't flag it
/// again, as the change after it says how it ends.
#[test]
fn a_later_waiting_change_says_how_it_ends() {
    let (mut s, id) = server_inbox(30);
    let k = s.row_keys()[2].clone();
    s.apply_op(&id, Op::SetFlag { keys: vec![k.clone()], flag: Flag::Flagged, on: true, all: false });
    s.cache.remove(&(id.clone(), "INBOX".to_string()));
    s.refresh_list();
    s.apply_op(&id, Op::SetFlag { keys: vec![k.clone()], flag: Flag::Flagged, on: false, all: false });
    made_on_disk(&mut s);
    inbox_changed(&mut s, &id);
    assert!(!s.summary(&k).unwrap().flags.flagged, "not flagged again on the way");
    inbox_changed(&mut s, &id);
    assert!(!s.summary(&k).unwrap().flags.flagged);
    let store = s.store.clone().unwrap();
    assert!(!store.load_folder(&id, "INBOX").unwrap().messages.iter().any(|m| m.key == k && m.flags.flagged), "as disk has it");
}

/// A change the cache on disk couldn't take comes with a notice: the account's echoes are let go
/// of, and what it says changed is read from disk (the read mark there isn't). So is an echo
/// waited for too long (a front end that never says).
#[test]
fn a_notice_or_a_long_wait_lets_go_of_echoes() {
    let (mut s, id) = server_inbox(30);
    let keys: Vec<MessageKey> = s.row_keys().into_iter().take(2).collect();
    s.open_message(&keys[0]);
    s.take_jobs();
    assert_eq!(s.echoes.waiting(&id), 1);
    s.apply(Event::Notice { account: id.clone(), message: "the list couldn't be saved".into() });
    assert_eq!(s.echoes.waiting(&id), 0);
    inbox_changed(&mut s, &id);
    assert!(!s.summary(&keys[0]).unwrap().flags.seen, "as disk has it");

    s.open_message(&keys[1]);
    s.take_jobs();
    s.clock.now += 61;
    inbox_changed(&mut s, &id);
    assert!(!s.summary(&keys[1]).unwrap().flags.seen, "as disk has it");
    assert_eq!(s.echoes.waiting(&id), 0);
}

/// Found testing #51 on GreenMail: the pool lists the folders again now and then (Drafts made, a
/// draft's folder synced) with each folder's count from its last sync, from before the mail read
/// here since reached the server, and the Inbox said 3 unread with all of it read. A count
/// reported unchanged is no news, and the one counted here stands; one that changed is news, as
/// is any once the folder was synced.
#[test]
fn a_folder_count_reported_again_unchanged_keeps_the_one_counted_here() {
    let (mut s, id) = server_inbox(3);
    let inbox = |unread: u32| Folder {
        account: id.clone(),
        path: "INBOX".into(),
        role: FolderRole::Inbox,
        selectable: true,
        unread,
        total: 3,
        ..Default::default()
    };
    let count = |s: &Session| s.folder(&id, "INBOX").map(|f| f.unread);
    s.apply(Event::Folders { account: id.clone(), folders: vec![inbox(3)] });
    assert_eq!(count(&s), Some(3));
    let first = s.list[0].key.clone();
    s.run("list.select", &json!({"key": first.to_id()})).unwrap();
    s.run("mail.markRead", &json!({})).unwrap();
    assert_eq!(count(&s), Some(2), "counted here");
    // Listed again, the Inbox as it was last synced: no news.
    s.apply(Event::Folders { account: id.clone(), folders: vec![inbox(3)] });
    assert_eq!(count(&s), Some(2), "the count here stands");
    // The mark refused by the server, in the order the pool says so: its echo (made in the cache),
    // the refusal, then the folder synced as the server has it, with no count reported (it's the
    // pool's last, unchanged). The count is the server's (found in review: the folder pane said 2
    // while the list showed 3 unread, until the next full sync).
    let read = Op::SetFlag { keys: vec![first.clone()], flag: quatrelle_model::Flag::Seen, on: true, all: false };
    s.apply(Event::FolderChanged { account: id.clone(), folder: "INBOX".into() });
    // A change on disk of something else meanwhile doesn't lose the count to go back to.
    s.apply(Event::FolderChanged { account: id.clone(), folder: "INBOX".into() });
    s.apply(Event::OpFailed { account: id.clone(), op: read, error: "NO read-only".into() });
    s.apply(Event::FolderChanged { account: id.clone(), folder: "INBOX".into() });
    assert_eq!(count(&s), Some(3), "as the server has it");
    // Reported again unchanged after that: no news, and the count stands.
    s.apply(Event::Folders { account: id.clone(), folders: vec![inbox(3)] });
    assert_eq!(count(&s), Some(3));

    // Read here again, then marked unread on a phone before the read got to the server: the
    // folder synced (its mail changed), then its count said, unchanged for the pool (found in
    // review: the pane stayed at 2 until the next full sync).
    s.run("list.select", &json!({"key": first.to_id()})).unwrap();
    s.run("mail.markRead", &json!({})).unwrap();
    assert_eq!(count(&s), Some(2));
    s.apply(Event::FolderChanged { account: id.clone(), folder: "INBOX".into() });
    s.apply(Event::FolderChanged { account: id.clone(), folder: "INBOX".into() });
    s.apply(Event::Folders { account: id.clone(), folders: vec![inbox(3)] });
    assert_eq!(count(&s), Some(3), "as the phone left it");
    // Synced since: the server's count, whatever it is.
    s.apply(Event::Folders { account: id.clone(), folders: vec![inbox(2)] });
    assert_eq!(count(&s), Some(2));
    s.apply(Event::Folders { account: id.clone(), folders: vec![inbox(4)] });
    assert_eq!(count(&s), Some(4), "new mail on the server");
}

/// Found in review: a move or delete made here had no echo, so the pool saying the folder changed
/// as it made it on disk was taken for a sync, and the next count reported (a draft saved, its
/// folder synced and the folders listed again) brought back the count from before: three read,
/// one deleted, a draft saved, and the Inbox said 3 unread of 3 again. Its echo is no sync now.
#[test]
fn mail_read_and_deleted_keeps_its_count_as_the_folders_are_listed_again() {
    let (mut s, id) = server_inbox(3);
    let folder = |path: &str, role: FolderRole, unread: u32, total: u32| Folder {
        account: id.clone(),
        path: path.into(),
        role,
        selectable: true,
        unread,
        total,
        ..Default::default()
    };
    let listed = |unread: u32, total: u32| {
        vec![folder("INBOX", FolderRole::Inbox, unread, total), folder("Drafts", FolderRole::Drafts, 0, 0), folder("Trash", FolderRole::Trash, 0, 0)]
    };
    s.apply(Event::Folders { account: id.clone(), folders: listed(3, 3) });
    let count = |s: &Session| s.folder(&id, "INBOX").map(|f| (f.unread, f.total));
    for k in s.row_keys() {
        s.open_message(&k);
    }
    let first = s.list[0].key.clone();
    s.run("list.select", &json!({"key": first.to_id()})).unwrap();
    s.run("mail.delete", &json!({})).unwrap();
    let made = made_on_disk(&mut s);
    assert_eq!(made.len(), 4, "{made:?}");
    for _ in &made {
        inbox_changed(&mut s, &id);
    }
    // Read and one gone: both counted here, ahead of the server's at the next sync.
    assert_eq!(count(&s), Some((0, 2)), "counted here");
    assert_eq!(s.echoes.waiting(&id), 0);
    // A draft saved: Drafts synced, and the folders listed again with the Inbox as last synced.
    s.apply(Event::FolderChanged { account: id.clone(), folder: "Drafts".into() });
    s.apply(Event::Folders { account: id.clone(), folders: listed(3, 3) });
    assert_eq!(count(&s), Some((0, 2)), "the count here stands");
    // The Inbox synced: the server's count.
    inbox_changed(&mut s, &id);
    s.apply(Event::Folders { account: id.clone(), folders: listed(0, 2) });
    assert_eq!(count(&s), Some((0, 2)));
}

/// A mark read here undone on a phone before it got to the server: the folder synced as the sync
/// found mail changed (`FolderSynced`, not `FolderChanged`), the next count reported is news even
/// though the pool reports it as before.
#[test]
fn a_folder_synced_makes_the_next_count_reported_news() {
    let (mut s, id) = server_inbox(3);
    let inbox = |unread: u32| Folder {
        account: id.clone(),
        path: "INBOX".into(),
        role: FolderRole::Inbox,
        selectable: true,
        unread,
        total: 3,
        ..Default::default()
    };
    let count = |s: &Session| s.folder(&id, "INBOX").map(|f| f.unread);
    s.apply(Event::Folders { account: id.clone(), folders: vec![inbox(3)] });
    let first = s.list[0].key.clone();
    s.run("list.select", &json!({"key": first.to_id()})).unwrap();
    s.run("mail.markRead", &json!({})).unwrap();
    assert_eq!(count(&s), Some(2), "counted here");
    let change = quatrelle_model::ListChange { validity: 1, count: 3, print: quatrelle_model::ListChange::print([1, 2, 3]), ..Default::default() };
    s.apply(Event::FolderSynced { account: id.clone(), folder: "INBOX".into(), change: Box::new(change) });
    s.apply(Event::Folders { account: id.clone(), folders: vec![inbox(3)] });
    assert_eq!(count(&s), Some(3), "as the server has it");
}

/// Two follow-up changes on the same message that name different fields are not the same
/// change: read from disk before the second arrives, the first's field is still applied — the
/// second doesn't stand in for it.
#[test]
fn a_follow_up_field_is_not_superseded_by_a_change_naming_another() {
    let (mut s, id) = server_inbox(5);
    let key = s.row_keys()[0].clone();
    let day = quatrelle_model::dates::days_from_civil(2026, 12, 1);
    // Two follow-up changes sent: one naming the start, one naming the due.
    let at = day.saturating_mul(86_400);
    s.apply_op(
        &id,
        Op::SetFollowUp { keys: vec![key.clone()], start: Some(quatrelle_model::FieldChange::Set(at)), due: None, reminder: None, title: None },
    );
    s.apply_op(
        &id,
        Op::SetFollowUp { keys: vec![key.clone()], start: None, due: Some(quatrelle_model::FieldChange::Set(at)), reminder: None, title: None },
    );
    s.take_jobs(); // sent; the echoes are waited for, the disk not written yet
    // The folder read from disk before the first echo arrives: memory rebuilt without the changes.
    s.cache.remove(&(id.clone(), "INBOX".into()));
    s.refresh_list();
    assert_eq!(s.summary(&key).unwrap().flags.follow_up.start, 0, "the disk doesn't have the change yet");
    inbox_changed(&mut s, &id);
    let m = s.summary(&key).unwrap();
    assert_eq!(m.flags.follow_up.start, at, "the start-naming change was applied, not superseded by the due one: {m:?}");
    done(s);
}

/// A folder's total goes down as mail leaves it, and that of the folder it went to up, not at their
/// next sync; undone or refused by the server, both are as before.
#[test]
fn a_folders_total_follows_the_mail_that_leaves_it() {
    let (mut s, id) = server_inbox(5);
    let folders = |total: u32| {
        let f = |path: &str, role, total| Folder { account: id.clone(), path: path.into(), role, selectable: true, total, ..Default::default() };
        vec![f("INBOX", FolderRole::Inbox, total), f("Deleted Items", FolderRole::Trash, 0)]
    };
    s.apply(Event::Folders { account: id.clone(), folders: folders(5) });
    let total = |s: &Session| s.folder(&id, "INBOX").map(|f| f.total);
    let deleted = |s: &Session| s.folder(&id, "Deleted Items").map(|f| f.total);
    assert_eq!(total(&s), Some(5));
    s.selection = s.list.iter().take(2).map(|m| m.key.clone()).collect();
    s.run("mail.delete", &json!({})).unwrap();
    assert_eq!((total(&s), deleted(&s)), (Some(3), Some(2)), "two gone from the count at once, and come to the other");
    // Read, one stays: the total isn't the unread count.
    s.selection = s.list.iter().take(1).map(|m| m.key.clone()).collect();
    s.run("mail.markRead", &json!({})).unwrap();
    assert_eq!(total(&s), Some(3));
    // Synced there, then undone.
    let store = s.store.clone().unwrap();
    let there = [1, 2].map(|uid| Summary {
        key: MessageKey { account: id.clone(), folder: "Deleted Items".into(), validity: 1, uid },
        message_id: format!("<m{uid}@x>"),
        ..Default::default()
    });
    store.save_folder(&id, "Deleted Items", &FolderState { validity: 1, uid_next: 3, messages: there.into(), ..Default::default() }).unwrap();
    s.apply(Event::FolderChanged { account: id.clone(), folder: "Deleted Items".into() });
    s.run("edit.undo", &json!({})).unwrap();
    assert_eq!(total(&s), Some(3), "the read mark first");
    s.run("edit.undo", &json!({})).unwrap();
    assert_eq!((total(&s), deleted(&s)), (Some(5), Some(0)), "undone");
    // Refused by the server: as it said last.
    s.selection = s.list.iter().take(1).map(|m| m.key.clone()).collect();
    s.take_jobs();
    s.run("mail.delete", &json!({})).unwrap();
    assert_eq!((total(&s), deleted(&s)), (Some(4), Some(1)));
    let refused = s.take_jobs().into_iter().find_map(|j| if let Job::Apply { op: op @ Op::Move { .. }, .. } = j { Some(op) } else { None }).unwrap();
    s.apply(Event::OpFailed { account: id.clone(), op: refused, error: "NO read-only".into() });
    assert_eq!((total(&s), deleted(&s)), (Some(5), Some(0)));
}
