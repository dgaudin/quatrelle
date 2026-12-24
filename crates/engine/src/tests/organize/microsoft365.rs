// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: categories, Focused and Other where a Microsoft 365 mailbox keeps them.

use quatrelle_model::{EmailAddress, Flags, Folder, OTHER};
use quatrelle_store::FolderState;

use super::*;

/// A session over a Microsoft 365 account (`graph`; Exchange otherwise), its Inbox holding these
/// messages, numbered from 1.
fn inbox(graph: bool, flags: Vec<Flags>) -> (Session, String) {
    let mut s = Session::open(Some(Store::memory()), quatrelle_model::dates::Clock::new(NOW, 0));
    let add = json!({"email": "riley@contoso.example", "ews": "mail.contoso.example", "username": "CONTOSO\\riley", "password": "pw"});
    let id = s.run("account.add", &add).unwrap()["account"].as_str().unwrap().to_string();
    if graph && let Some(a) = s.accounts.iter_mut().find(|a| a.config.id == id) {
        a.config.graph = Some(quatrelle_model::GRAPH_URL.into());
        a.config.ews = None;
    }
    let folder = |path: &str, role| Folder { account: id.clone(), path: path.into(), role, selectable: true, ..Default::default() };
    s.apply(Event::Folders { account: id.clone(), folders: vec![folder("INBOX", FolderRole::Inbox), folder("Projects", FolderRole::Other)] });
    s.open_view(View::Folder { account: id.clone(), folder: "INBOX".into() });
    keep(&mut s, &id, flags);
    s.take_jobs();
    (s, id)
}

/// The Inbox as a sync leaves it.
fn keep(s: &mut Session, id: &str, flags: Vec<Flags>) {
    let messages = (1u32..)
        .zip(flags)
        .map(|(uid, flags)| quatrelle_model::Summary {
            key: key(id, uid),
            date: NOW - i64::from(uid) * 60,
            message_id: format!("m{uid}@x"),
            subject: format!("Plan {uid}"),
            from: EmailAddress { name: "Ana".into(), email: format!("ana{uid}@studio.example") },
            bulk: uid == 1,
            flags,
            ..Default::default()
        })
        .collect::<Vec<_>>();
    let state = FolderState { validity: 1, uid_next: 100, messages, ..Default::default() };
    s.store.clone().unwrap().save_folder(id, "INBOX", &state).unwrap();
    s.apply(Event::FolderChanged { account: id.to_string(), folder: "INBOX".into() });
}

fn key(id: &str, uid: u32) -> MessageKey {
    MessageKey { account: id.into(), folder: "INBOX".into(), validity: 1, uid }
}

fn with(keywords: &[&str], said: Option<&[&str]>) -> Flags {
    let owned = |l: &[&str]| l.iter().map(|k| k.to_string()).collect::<Vec<_>>();
    Flags { keywords: owned(keywords), server_categories: said.map(owned), ..Default::default() }
}

/// The keyword changes sent: (numbers, keyword, on, name).
fn sent(s: &mut Session) -> Vec<(Vec<u32>, String, bool, Option<String>)> {
    s.take_jobs()
        .into_iter()
        .filter_map(|j| match j {
            Job::Apply { op: Op::SetKeyword { keys, keyword, on, name }, .. } => Some((keys.iter().map(|k| k.uid).collect(), keyword, on, name)),
            _ => None,
        })
        .collect()
}

fn select(s: &mut Session, id: &str, uids: &[u32]) {
    let keys: Vec<String> = uids.iter().map(|u| key(id, *u).to_id()).collect();
    s.run("list.select", &json!({"key": keys[0]})).unwrap();
    s.selection = uids.iter().map(|u| key(id, *u)).collect();
}

fn change(uids: &[u32], keyword: &str, on: bool, name: Option<&str>) -> (Vec<u32>, String, bool, Option<String>) {
    (uids.to_vec(), keyword.into(), on, name.map(Into::into))
}

/// A category put on here before the mailbox's were read goes to it with the next change of that
/// message's categories, by its name; not before, nor another message's.
#[test]
fn categories_kept_here_go_with_the_next_change() {
    let kept = || with(&["$label2", "personal"], Some(&["personal"]));
    let (mut s, id) = inbox(true, vec![kept(), kept()]);
    assert!(sent(&mut s).is_empty(), "nothing sent by itself");
    select(&mut s, &id, &[1]);
    s.run("mail.markRead", &json!({})).unwrap();
    assert!(sent(&mut s).is_empty(), "nor by a read mark");
    s.run("mail.categorize", &json!({"category": "Later", "on": true})).unwrap();
    let went = sent(&mut s);
    assert_eq!(went, [change(&[1], "work", true, Some("Work")), change(&[1], "$label2", false, None), change(&[1], "later", true, Some("Later"))]);
    let m = s.summary(&key(&id, 1)).unwrap().clone();
    let names: Vec<&str> = s.categories_of(&m).iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Work", "Personal", "Later"]);
    // All of the mailbox's now: the next change goes alone; taken off, by its name too.
    s.run("mail.categorize", &json!({"category": "Work", "on": false})).unwrap();
    assert_eq!(sent(&mut s), [change(&[1], "$label2", false, Some("Work"))]);
    assert!(!s.summary(&key(&id, 1)).unwrap().flags.has("work"));
    s.run("edit.undo", &json!({})).unwrap();
    assert_eq!(sent(&mut s), [change(&[1], "work", true, Some("Work"))]);
}

/// The mailbox refuses the change (a shared one, only read): the categories are still on the
/// message, kept on this computer, and go again with the next change.
#[test]
fn categories_refused_are_kept_here() {
    let (mut s, id) = inbox(true, vec![with(&["$label2"], Some(&[]))]);
    select(&mut s, &id, &[1]);
    s.run("mail.categorize", &json!({"category": "Later", "on": true})).unwrap();
    for (uids, keyword, on, name) in sent(&mut s) {
        let op = Op::SetKeyword { keys: uids.iter().map(|u| key(&id, *u)).collect(), keyword, on, name };
        s.apply(Event::OpFailed { account: id.clone(), op, error: "Access is denied".into() });
    }
    let m = s.summary(&key(&id, 1)).unwrap().clone();
    assert!(m.flags.has("work") && m.flags.has("later") && !m.flags.server_says("Work") && !m.flags.server_says("Later"), "{:?}", m.flags);
    select(&mut s, &id, &[1]);
    s.run("mail.categorize", &json!({"category": "Personal", "on": true})).unwrap();
    let names: Vec<_> = sent(&mut s).into_iter().filter(|c| c.2).filter_map(|c| c.3).collect();
    assert_eq!(names, ["Work", "Later", "Personal"]);
}

/// Moved, a message takes them along: the list of the folder it goes to is the mailbox's own.
#[test]
fn categories_kept_here_go_with_a_move() {
    let (mut s, id) = inbox(true, vec![with(&["work", "$Pinned"], Some(&[])), with(&["work"], Some(&["work"]))]);
    select(&mut s, &id, &[1, 2]);
    s.run("mail.move", &json!({"folder": "Projects"})).unwrap();
    let ops: Vec<Op> = s.take_jobs().into_iter().filter_map(|j| if let Job::Apply { op, .. } = j { Some(op) } else { None }).collect();
    let [Op::SetKeyword { keys, keyword, on: true, name: Some(_) }, Op::Move { keys: moved, .. }] = ops.as_slice() else { panic!("{ops:?}") };
    assert_eq!((keys.as_slice(), keyword.as_str(), moved.len()), (&[key(&id, 1)][..], "work", 2));
}

/// Another server's messages: the change alone, as before.
#[test]
fn elsewhere_a_change_goes_alone() {
    let (mut s, id) = inbox(false, vec![with(&["$label2", "personal"], None)]);
    select(&mut s, &id, &[1]);
    s.run("mail.categorize", &json!({"category": "Later", "on": true})).unwrap();
    assert_eq!(sent(&mut s), [change(&[1], "$label5", true, Some("Later"))]);
}

/// The mailbox's word for Focused and Other, once it is seen to sort: a message moved goes to it
/// alone and Undo puts it back, a sender always with a rule. Until then it's worked out here.
#[test]
fn focused_and_other_are_the_mailboxs() {
    let (mut s, id) = inbox(true, vec![with(&[], Some(&[])), with(&[], Some(&[]))]);
    s.run("view.focused", &json!({"on": true})).unwrap();
    let shown = |s: &Session| s.list.iter().map(|m| m.key.uid).collect::<Vec<_>>();
    assert_eq!(shown(&s), [2], "bulk mail in Other, as worked out here");
    select(&mut s, &id, &[2]);
    s.run("mail.moveToOther", &json!({})).unwrap();
    assert!(sent(&mut s).is_empty() && s.prefs.focus_overrides.len() == 1, "kept here");
    // The mailbox puts 2 in Other, and leaves 1 (sent in bulk) in Focused.
    let sorted = || vec![with(&[], Some(&[])), with(&[OTHER], Some(&[])), with(&[], Some(&[]))];
    keep(&mut s, &id, sorted());
    assert_eq!(shown(&s), [1, 3]);
    s.take_jobs();
    select(&mut s, &id, &[3]);
    s.run("mail.moveToOther", &json!({})).unwrap();
    assert_eq!((sent(&mut s), shown(&s)), (vec![change(&[3], OTHER, true, None)], vec![1]));
    s.run("edit.undo", &json!({})).unwrap();
    assert_eq!((sent(&mut s), shown(&s)), (vec![change(&[3], OTHER, false, None)], vec![1, 3]));
    s.run("list.focusTab", &json!({"value": "other"})).unwrap();
    assert_eq!(shown(&s), [2]);
    select(&mut s, &id, &[2]);
    s.run("mail.alwaysFocused", &json!({})).unwrap();
    assert_eq!(sent(&mut s), [change(&[2], OTHER, false, Some("ana2@studio.example"))]);
    assert_eq!(s.prefs.focus_overrides.len(), 1, "the rule is the mailbox's");
    // None left in Other: still the mailbox's to say, after a restart too.
    keep(&mut s, &id, vec![with(&[], Some(&[]))]);
    assert!(s.sorted_by_server(&key(&id, 1)) && shown(&s).is_empty());
    let kept: crate::Prefs = serde_json::from_value(serde_json::to_value(&s.prefs).unwrap()).unwrap();
    assert!(kept.server_sorted.contains(&id));
}

/// Another server's `$Other` keyword says nothing.
#[test]
fn only_microsoft_365_sorts() {
    let (mut s, id) = inbox(false, vec![with(&[], None), with(&[OTHER], None)]);
    s.run("view.focused", &json!({"on": true})).unwrap();
    assert!(!s.sorted_by_server(&key(&id, 2)));
    assert_eq!(s.list.iter().map(|m| m.key.uid).collect::<Vec<_>>(), [2]);
}

/// The list of a mailbox with a name that would turn the text around it: that one is left out.
#[test]
fn hostile_category_names_stay_out_of_the_list() {
    let (mut s, id) = inbox(true, Vec::new());
    let before = s.prefs.categories.len();
    let categories = vec![("Clients".to_string(), Some(7)), ("a\u{202e}b".into(), None), ("a\nb".into(), None), ("x".repeat(256), None)];
    s.apply(Event::Categories { account: id, categories });
    assert_eq!(s.prefs.categories.len(), before + 1);
    assert_eq!(s.category("clients").unwrap().color, 7);
}
