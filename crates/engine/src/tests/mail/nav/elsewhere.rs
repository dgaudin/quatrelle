// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the open conversation's messages in the account's other folders, shown with it
//! and counted nowhere in the folder open.

use quatrelle_model::Folder;
use quatrelle_store::FolderState;

use super::*;

/// An IMAP account's mail kept here, as (folder, role, its messages).
struct Mail(Vec<(&'static str, FolderRole, Vec<Summary>)>);

fn msg(uid: u32, id: &str, refs: &[&str], subject: &str, at: i64) -> Summary {
    Summary {
        key: MessageKey { validity: 1, uid, ..Default::default() },
        message_id: format!("<{id}@x>"),
        in_reply_to: refs.last().map(|r| format!("<{r}@x>")).unwrap_or_default(),
        references: refs.iter().map(|r| format!("<{r}@x>")).collect(),
        subject: subject.into(),
        date: NOW - 10_000 + at,
        ..Default::default()
    }
}

/// Zoe's question and her last word in the Inbox; the user's answer in Sent Items; another filed
/// in Projects, unread; one deleted and one junked.
fn mail() -> Mail {
    Mail(vec![
        ("INBOX", FolderRole::Inbox, vec![msg(1, "a", &[], "Plan", 1), msg(2, "e", &["a", "b", "d"], "Re: Plan", 9), msg(3, "z", &[], "Other", 5)]),
        ("Sent", FolderRole::Sent, vec![msg(1, "b", &["a"], "Re: Plan", 2), msg(2, "y", &["w"], "Re: Something else", 3)]),
        ("Projects", FolderRole::Other, vec![msg(1, "d", &["a", "b"], "Re: Plan", 4)]),
        ("Trash", FolderRole::Trash, vec![msg(1, "t", &["a"], "Re: Plan", 5)]),
        ("Trash/Old", FolderRole::Other, vec![msg(1, "u", &["a"], "Re: Plan", 6)]),
        ("Junk", FolderRole::Junk, vec![msg(1, "j", &["a"], "Re: Plan", 7)]),
    ])
}

fn save(store: &Store, id: &str, folder: &str, messages: &[Summary]) {
    let mut messages = messages.to_vec();
    messages.iter_mut().for_each(|m| (m.key.account, m.key.folder) = (id.into(), folder.into()));
    quatrelle_model::sort_newest_first(&mut messages);
    store.save_folder(id, folder, &FolderState { validity: 1, uid_next: 100_000, messages, ..Default::default() }).unwrap();
}

/// A session on that mail, its Inbox open, by conversation.
fn session(mail: Mail) -> (Session, String, Store) {
    let store = Store::memory();
    let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
    let add = json!({"email": "riley@example.org", "imap": "imap.example.org", "smtp": "smtp.example.org", "username": "riley", "password": "pw"});
    let id = s.run("account.add", &add).unwrap()["account"].as_str().unwrap().to_string();
    let mut folders = Vec::new();
    for (path, role, messages) in &mail.0 {
        save(&store, &id, path, messages);
        let unread = messages.iter().filter(|m| !m.flags.seen).count() as u32;
        folders.push(Folder {
            account: id.clone(),
            path: (*path).into(),
            delimiter: Some('/'),
            role: *role,
            selectable: true,
            unread,
            total: messages.len() as u32,
            ..Default::default()
        });
    }
    s.apply(Event::Folders { account: id.clone(), folders });
    s.run("view.conversations", &json!({"on": true})).unwrap();
    s.open_view(View::Folder { account: id.clone(), folder: "INBOX".into() });
    s.apply(Event::FolderChanged { account: id.clone(), folder: "INBOX".into() });
    s.take_jobs();
    (s, id, store)
}

fn at(id: &str, folder: &str, uid: u32) -> MessageKey {
    MessageKey { account: id.into(), folder: folder.into(), validity: 1, uid }
}

/// The conversation shown, as folder:number.
fn shown(s: &Session) -> Vec<String> {
    s.reading.as_ref().unwrap().thread.iter().map(|k| format!("{}:{}", k.folder, k.uid)).collect()
}

fn open(s: &mut Session, key: &MessageKey) {
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    s.finish_elsewhere();
}

const WHOLE: [&str; 4] = ["INBOX:1", "Sent:1", "Projects:1", "INBOX:2"];

#[test]
fn a_conversation_shows_the_answers_in_sent_items_and_what_was_filed_away() {
    let (mut s, id, _) = session(mail());
    s.run("list.open", &json!({"key": at(&id, "INBOX", 2).to_id()})).unwrap();
    assert_eq!(shown(&s), ["INBOX:1", "INBOX:2"], "at once, the list's own");
    assert!(s.looking_elsewhere(), "nothing is read in the command");
    s.finish_elsewhere();
    assert!(!s.looking_elsewhere());
    assert_eq!(shown(&s), WHOLE, "not Deleted Items', a folder's in it, nor Junk's");
    assert_eq!(s.elsewhere_folder(&at(&id, "Sent", 1)).map(Folder::display_name).as_deref(), Some("Sent Items"));
    assert_eq!(s.elsewhere_folder(&at(&id, "Projects", 1)).map(Folder::display_name).as_deref(), Some("Projects"));
    assert!(s.elsewhere_folder(&at(&id, "INBOX", 1)).is_none());
    // No server is asked anything for it (the message opened is downloaded, as ever).
    assert!(
        s.take_jobs()
            .iter()
            .all(|j| matches!(j, Job::FetchBody { key } | Job::FetchTextFirst { key } if key.folder == "INBOX") || matches!(j, Job::Apply { .. }))
    );
    // A message alone in the list, its answer elsewhere; and one with nothing elsewhere.
    open(&mut s, &at(&id, "INBOX", 3));
    assert_eq!(shown(&s), ["INBOX:3"]);
}

#[test]
fn the_folder_open_counts_its_own_messages_alone() {
    let (mut s, id, _) = session(mail());
    let of = |s: &Session| {
        let f = s.folder(&id, "INBOX").unwrap();
        (s.list.len(), s.rows().to_vec(), f.unread, f.total)
    };
    s.prefs.mark_read_on_open = false;
    let before = of(&s);
    assert!(before.1.contains(&Row::Message { index: 0, count: 2, unread: 2 }), "{:?}", before.1);
    open(&mut s, &at(&id, "INBOX", 2));
    assert_eq!(shown(&s), WHOLE);
    assert_eq!(of(&s), before);
    s.refresh_list();
    assert_eq!(of(&s), before);
}

#[test]
fn turned_off_the_conversation_is_the_folders_own() {
    let (mut s, id, _) = session(mail());
    s.run("view.conversationFolders", &json!({"on": false})).unwrap();
    open(&mut s, &at(&id, "INBOX", 2));
    assert_eq!(shown(&s), ["INBOX:1", "INBOX:2"]);
    assert!(s.take_elsewhere_work().is_none());
    // On while it's read, then off while one of another folder is: back to the list's.
    s.run("view.conversationFolders", &json!({"on": true})).unwrap();
    s.finish_elsewhere();
    assert_eq!(shown(&s), WHOLE);
    open(&mut s, &at(&id, "Sent", 1));
    s.run("view.conversationFolders", &json!({"on": false})).unwrap();
    assert_eq!(s.reading.as_ref().map(|r| r.key.clone()), Some(at(&id, "INBOX", 2)));
    assert_eq!(shown(&s), ["INBOX:1", "INBOX:2"]);
    // Not grouped by conversation: none.
    s.run("view.conversationFolders", &json!({"on": true})).unwrap();
    s.run("view.conversations", &json!({"on": false})).unwrap();
    s.finish_elsewhere();
    assert!(shown(&s).is_empty());
}

#[test]
fn deleted_items_show_no_other_folders() {
    let (mut s, id, _) = session(mail());
    for folder in ["Trash", "Trash/Old", "Junk"] {
        s.open_view(View::Folder { account: id.clone(), folder: folder.into() });
        open(&mut s, &at(&id, folder, 1));
        assert_eq!(shown(&s), [format!("{folder}:1")]);
    }
}

#[test]
fn one_of_another_folder_is_read_and_acted_on_from_the_conversation() {
    let (mut s, id, _) = session(mail());
    open(&mut s, &at(&id, "INBOX", 2));
    let (rows, unread) = (s.rows().len(), s.folder(&id, "Projects").unwrap().unread);
    let filed = at(&id, "Projects", 1);
    open(&mut s, &filed);
    assert_eq!(s.reading.as_ref().map(|r| &r.key), Some(&filed));
    assert_eq!((shown(&s), s.rows().len()), (WHOLE.map(String::from).to_vec(), rows), "the list and the conversation stay");
    assert!(s.row_of_reading(&at(&id, "INBOX", 2), 2) && !s.row_of_reading(&at(&id, "INBOX", 3), 1), "its row is the conversation's");
    // Read as it opened, in its own folder.
    assert!(s.summary(&filed).unwrap().flags.seen);
    assert_eq!(s.folder(&id, "Projects").unwrap().unread, unread - 1);
    // The list made again doesn't close it; a filter leaves its conversation there.
    s.refresh_list();
    assert_eq!(s.selected().iter().map(|m| m.key.clone()).collect::<Vec<_>>(), std::slice::from_ref(&filed));
    // Down goes on from its conversation.
    s.run("list.next", &json!({})).unwrap();
    assert_eq!(s.focus, Some(at(&id, "INBOX", 3)));
    s.finish_elsewhere();
    // Deleted: that one alone, and back to the conversation in the list.
    open(&mut s, &at(&id, "INBOX", 2));
    open(&mut s, &filed);
    s.take_jobs();
    s.run("mail.delete", &json!({})).unwrap();
    let ops: Vec<Op> = s.take_jobs().into_iter().filter_map(|j| if let Job::Apply { op, .. } = j { Some(op) } else { None }).collect();
    assert!(matches!(ops.as_slice(), [Op::Move { keys, to }] if *keys == [filed.clone()] && to == "Trash"), "{ops:?}");
    assert_eq!(s.reading.as_ref().map(|r| r.key.clone()), Some(at(&id, "INBOX", 2)));
    assert_eq!(shown(&s), ["INBOX:1", "Sent:1", "INBOX:2"]);
}

/// Under Unread, the message whose conversation is read stays listed while one of another folder
/// is read from it (it went, and the conversation with it).
#[test]
fn a_filter_keeps_the_conversation_read() {
    let (mut s, id, _) = session(mail());
    s.run("list.filter", &json!({"value": "unread"})).unwrap();
    open(&mut s, &at(&id, "INBOX", 2));
    open(&mut s, &at(&id, "Sent", 1));
    s.refresh_list();
    assert!(s.index_of(&at(&id, "INBOX", 2)).is_some());
    assert_eq!(s.reading.as_ref().map(|r| r.key.clone()), Some(at(&id, "Sent", 1)));
}

/// What's done to the conversation from the list is done to the list's messages alone.
#[test]
fn acting_on_the_conversation_leaves_other_folders_alone() {
    let keys_of = |s: &mut Session| -> Vec<MessageKey> {
        s.take_jobs().into_iter().filter_map(|j| if let Job::Apply { op, .. } = j { Some(op.keys().to_vec()) } else { None }).flatten().collect()
    };
    for (cmd, params) in [
        ("mail.delete", json!({})),
        ("mail.move", json!({"folder": "Projects"})),
        ("mail.markRead", json!({})),
        ("mail.flag", json!({})),
        ("mail.ignore", json!({})),
    ] {
        let (mut s, id, _) = session(mail());
        s.prefs.mark_read_on_open = false;
        open(&mut s, &at(&id, "INBOX", 1));
        s.run("list.select", &json!({"key": at(&id, "INBOX", 2).to_id(), "add": true})).unwrap();
        s.take_jobs();
        s.run(cmd, &params).unwrap();
        let keys = keys_of(&mut s);
        assert!(!keys.is_empty() && keys.iter().all(|k| k.folder == "INBOX"), "{cmd}: {keys:?}");
    }
    // Ignore with the answer of Sent Items open: the conversation's in the list go, not it.
    let (mut s, id, _) = session(mail());
    open(&mut s, &at(&id, "INBOX", 2));
    open(&mut s, &at(&id, "Sent", 1));
    s.take_jobs();
    s.run("mail.ignore", &json!({})).unwrap();
    assert_eq!(keys_of(&mut s), [at(&id, "INBOX", 1), at(&id, "INBOX", 2)]);
}

/// Ctrl+click with one of another folder open: it isn't among those chosen, on no row.
#[test]
fn choosing_several_leaves_out_what_no_row_shows() {
    let (mut s, id, _) = session(mail());
    open(&mut s, &at(&id, "INBOX", 2));
    open(&mut s, &at(&id, "Sent", 1));
    s.run("list.select", &json!({"key": at(&id, "INBOX", 3).to_id(), "add": true})).unwrap();
    assert_eq!(s.selection, [at(&id, "INBOX", 3)]);
}

/// What was sent to the servers, as (folder, number) of the messages.
fn changed(s: &mut Session) -> Vec<(String, u32)> {
    let ops = s.take_jobs().into_iter().filter_map(|j| if let Job::Apply { op, .. } = j { Some(op.keys().to_vec()) } else { None });
    ops.flatten().map(|k| (k.folder, k.uid)).collect()
}

/// A row's own button (`list.rowAction`) while a message of another folder is read from its
/// conversation: done to the row's message, and the one read stays open, its conversation less
/// what went; with none of it left in the list, the next message is shown.
#[test]
fn a_rows_button_acts_on_its_message_while_another_folders_is_read() {
    let (mut s, id, _) = session(mail());
    let (row, read) = (at(&id, "INBOX", 2), at(&id, "Sent", 1));
    let act = |s: &mut Session, key: &MessageKey, action: &str| s.run("list.rowAction", &json!({"key": key.to_id(), "action": action})).unwrap();
    open(&mut s, &row);
    open(&mut s, &read);
    s.take_jobs();
    assert!(s.chosen_off_rows());
    for action in ["flag", "read", "pin", "delete"] {
        // (Its button deletes the whole conversation: here its message is named alone.)
        match action {
            "delete" => drop(s.run("mail.delete", &json!({"keys": [row.to_id()]})).unwrap()),
            _ => drop(act(&mut s, &row, action)),
        }
        assert_eq!(changed(&mut s), [("INBOX".to_string(), 2)], "{action}");
        assert_eq!((&s.selection, s.reading.as_ref().map(|r| &r.key)), (&vec![read.clone()], Some(&read)), "{action}: read on");
    }
    s.finish_elsewhere();
    assert_eq!(shown(&s), ["INBOX:1", "Sent:1", "Projects:1"], "less the one deleted");
    // The last of it in the list: nothing says what the answer belongs to any more.
    act(&mut s, &at(&id, "INBOX", 1), "delete");
    assert_eq!(changed(&mut s), [("INBOX".to_string(), 1)]);
    let next = at(&id, "INBOX", 3);
    assert_eq!((&s.selection, s.reading.as_ref().map(|r| &r.key)), (&vec![next.clone()], Some(&next)));
}

/// A command on messages it names, not done: they aren't left selected in place of the one read.
#[test]
fn a_command_refused_leaves_the_selection() {
    let (mut s, id, _) = session(mail());
    let read = at(&id, "INBOX", 3);
    open(&mut s, &read);
    assert!(s.run("mail.move", &json!({"keys": [at(&id, "INBOX", 2).to_id()], "folder": "Not there"})).is_err());
    assert_eq!(s.selection, [read]);
}

/// A message answered, its copy come into Sent Items: the conversation open shows it; moved from
/// there elsewhere, it goes.
#[test]
fn the_conversation_open_follows_the_other_folders() {
    let (mut s, id, store) = session(mail());
    open(&mut s, &at(&id, "INBOX", 2));
    let sent = [msg(1, "b", &["a"], "Re: Plan", 2), msg(3, "f", &["a", "b", "d", "e"], "Re: Plan", 20)];
    save(&store, &id, "Sent", &sent);
    s.apply(Event::FolderChanged { account: id.clone(), folder: "Sent".into() });
    s.finish_elsewhere();
    assert_eq!(shown(&s), ["INBOX:1", "Sent:1", "Projects:1", "INBOX:2", "Sent:3"]);
    // Read from it, and taken out of its folder on another device: closed.
    open(&mut s, &at(&id, "Projects", 1));
    save(&store, &id, "Projects", &[]);
    s.apply(Event::FolderChanged { account: id.clone(), folder: "Projects".into() });
    s.finish_elsewhere();
    assert!(s.reading.is_none() && s.selection.is_empty());
}

/// Microsoft 365 lists mail without its references: a reply is found by its subject, one from
/// before the conversation isn't; the same mail in two folders (All Mail) shows once.
#[test]
fn replies_without_references_and_copies() {
    let bare = |uid, id: &str, at| msg(uid, id, &[], "RE: Plan", at);
    let (mut s, id, _) = session(Mail(vec![
        ("INBOX", FolderRole::Inbox, vec![msg(1, "a", &[], "Plan", 10)]),
        ("All Mail", FolderRole::Archive, vec![msg(1, "a", &[], "Plan", 10), bare(2, "b", 12)]),
        ("Sent", FolderRole::Sent, vec![bare(1, "old", 1), bare(2, "b", 12), msg(3, "c", &[], "Plan", 13)]),
    ]));
    open(&mut s, &at(&id, "INBOX", 1));
    assert_eq!(shown(&s), ["INBOX:1", "Sent:2"]);
}

/// A folder of 50,000 messages costs a conversation what one of 100 does, once its ids are
/// known: the page its message is in, and no list.
#[test]
fn a_folder_of_fifty_thousand_costs_a_look_by_ids() {
    let cost = |n: u32| {
        let many = (1..=n).map(|uid| {
            if uid == n / 2 { msg(uid, "b", &["a"], "Re: Plan", 2) } else { msg(uid, &format!("s{uid}"), &[], &format!("Note {uid}"), 3) }
        });
        let (mut s, id, _) = session(Mail(vec![
            ("INBOX", FolderRole::Inbox, vec![msg(1, "a", &[], "Plan", 1), msg(2, "z", &[], "Other", 5)]),
            ("Sent", FolderRole::Sent, many.collect()),
        ]));
        open(&mut s, &at(&id, "INBOX", 2));
        let (indexed, opened) = s.elsewhere.pages_read();
        assert_eq!((opened, shown(&s)), (0, vec!["INBOX:2".to_string()]), "nothing names it: no page opened");
        let lists = s.lists_read();
        open(&mut s, &at(&id, "INBOX", 1));
        assert_eq!(shown(&s), ["INBOX:1".to_string(), format!("Sent:{}", n / 2)]);
        assert_eq!(s.lists_read(), lists, "no list read into memory");
        let now = s.elsewhere.pages_read();
        (now.0 - indexed, now.1 - opened)
    };
    assert_eq!(cost(100), (0, 1));
    assert_eq!(cost(50_000), (0, 1));
}

/// A stranger's thousands of messages naming one id: a bounded number show.
#[test]
fn thousands_naming_one_id_are_bounded() {
    let flood = (1..=5_000).map(|uid| msg(uid, &format!("f{uid}"), &["a"], "Re: Plan", 2)).collect();
    let (mut s, id, _) = session(Mail(vec![("INBOX", FolderRole::Inbox, vec![msg(1, "a", &[], "Plan", 1)]), ("Lists", FolderRole::Other, flood)]));
    open(&mut s, &at(&id, "INBOX", 1));
    assert_eq!(shown(&s).len(), 201);
}

#[test]
fn one_opened_from_the_conversation_leaves_the_folder_open() {
    let (mut s, id, _) = session(mail());
    open(&mut s, &at(&id, "INBOX", 2));
    // A click on its row.
    s.open_any(&at(&id, "Sent", 1));
    s.finish_elsewhere();
    assert_eq!(s.reading.as_ref().unwrap().key, at(&id, "Sent", 1));
    assert_eq!(s.view, View::Folder { account: id.clone(), folder: "INBOX".into() });
    assert_eq!(shown(&s), WHOLE);
    // One of no conversation open (a To-Do List row) takes the view to its folder.
    s.open_any(&at(&id, "Sent", 2));
    assert_eq!(s.view, View::Folder { account: id.clone(), folder: "Sent".into() });
}

/// Many folders, as (path, its messages) after the Inbox and Sent Items.
fn many_folders(n: u32) -> Mail {
    let names: Vec<&'static str> = (0..n).map(|i| &*Box::leak(format!("Folder {i}").into_boxed_str())).collect();
    let mut all = vec![
        ("INBOX", FolderRole::Inbox, vec![msg(1, "a", &[], "Plan", 1), msg(2, "z", &[], "Other", 5)]),
        ("Sent", FolderRole::Sent, vec![msg(1, "b", &["a"], "Re: Plan", 2), msg(2, "y", &["z"], "Re: Other", 6)]),
    ];
    let filed = |i: u32| msg(1, &format!("f{i}"), if i + 1 == n { &["a", "b"] } else { &[] }, if i + 1 == n { "Re: Plan" } else { "Note" }, 3);
    all.extend(names.into_iter().zip(0..n).map(|(name, i)| (name, FolderRole::Other, vec![filed(i)])));
    Mail(all)
}

/// One go of the window's lane, and its answer taken.
fn one_go(s: &mut Session) {
    s.take_elsewhere_work().expect("a go for the lane").run();
    s.elsewhere_found();
}

/// The work before the user's answers show, counted in pages: Sent Items' alone, however many
/// folders wait (110 of them, 550,000 messages, took two seconds). See `bench/conversations.rs`.
#[test]
fn sent_items_show_before_any_other_folder_is_read() {
    let (mut s, id, _) = session(many_folders(110));
    s.defer_index_reading(true);
    s.run("list.open", &json!({"key": at(&id, "INBOX", 1).to_id()})).unwrap();
    one_go(&mut s);
    assert_eq!((s.elsewhere.pages_read().0, shown(&s)), (1, vec!["INBOX:1".into(), "Sent:1".into()]));
    // The rest in short goes: another conversation opened meanwhile never waits long.
    let (mut goes, mut before) = (0, 1);
    while s.looking_elsewhere() {
        one_go(&mut s);
        let now = s.elsewhere.pages_read().0;
        assert!(now - before <= 16, "{} pages in a go", now - before);
        (goes, before) = (goes + 1, now);
    }
    assert!(goes < 12, "{goes}");
    assert_eq!((before, shown(&s)), (111, vec!["INBOX:1".into(), "Sent:1".into(), "Folder 109:1".into()]));
}

/// Conversations opened one after the other while the folders are read: each shows its answer at
/// its first go, and no page is read twice.
#[test]
fn conversations_opened_in_a_row_share_the_reading() {
    let (mut s, id, _) = session(many_folders(110));
    s.defer_index_reading(true);
    for n in 0..10u32 {
        let uid = n % 2 + 1;
        s.run("list.open", &json!({"key": at(&id, "INBOX", uid).to_id()})).unwrap();
        // The one before's go was out: let go of, or its own.
        one_go(&mut s);
        // (And what of it the folders read so far hold.)
        assert!(shown(&s).starts_with(&[format!("INBOX:{uid}"), format!("Sent:{uid}")]), "conversation {n}: {:?}", shown(&s));
        // A go out when the next one is opened.
        if let Some(work) = s.take_elsewhere_work() {
            work.run();
            let next = (n + 1) % 2 + 1;
            s.run("list.open", &json!({"key": at(&id, "INBOX", next).to_id()})).unwrap();
            s.elsewhere_found();
        }
    }
    s.run("list.open", &json!({"key": at(&id, "INBOX", 1).to_id()})).unwrap();
    s.finish_elsewhere();
    assert_eq!((s.elsewhere.pages_read().0, shown(&s).len()), (111, 3));
}

/// A big Sent Items: its newest messages show once their page is read, before the rest of it.
#[test]
fn the_newest_of_a_big_sent_items_show_first() {
    let n = 2 * quatrelle_store::PAGE_MESSAGES as u32 + 1;
    let sent = (1..=n).map(|uid| if uid == n { msg(uid, "b", &["a"], "Re: Plan", 2) } else { msg(uid, &format!("s{uid}"), &[], "Note", 3) });
    let (mut s, id, _) =
        session(Mail(vec![("INBOX", FolderRole::Inbox, vec![msg(1, "a", &[], "Plan", 1)]), ("Sent", FolderRole::Sent, sent.collect())]));
    // No lane: a page a frame.
    s.run("list.open", &json!({"key": at(&id, "INBOX", 1).to_id()})).unwrap();
    one_go(&mut s);
    assert_eq!((s.elsewhere.pages_read().0, shown(&s)), (1, vec!["INBOX:1".into(), format!("Sent:{n}")]));
    s.finish_elsewhere();
    assert_eq!((s.elsewhere.pages_read().0, shown(&s).len()), (3, 2));
}
