// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: every account's Deleted Items emptied as Quatrelle quits (File › Options ›
//! General): what goes is what was said, message by message, and nothing that came after.

use super::*;
use quatrelle_model::{Folder, Job, MessageKey, Op, Summary, SyncStatus};

fn message(id: &str, folder: &str, uid: u32) -> Summary {
    let key = MessageKey { account: id.into(), folder: folder.into(), validity: 9, uid };
    Summary { key, subject: format!("Gone {uid}"), date: NOW - 60, ..Default::default() }
}

fn listed(s: &mut Session, id: &str, folder: &str, uids: &[u32]) {
    let messages = uids.iter().map(|u| message(id, folder, *u)).collect();
    let st = quatrelle_store::FolderState { validity: 9, uid_next: 99, highest_modseq: 0, messages, window: 0 };
    s.store.as_ref().unwrap().save_folder(id, folder, &st).unwrap();
    s.apply(Event::FolderChanged { account: id.into(), folder: folder.into() });
}

/// The sample mailbox (on this computer), an account whose Deleted Items holds three messages of
/// five on its server, with a folder in it and another mailbox's beside it, and one with none.
fn session(name: &str) -> (Session, String, String) {
    let mut s = sample_session(name);
    let two: Vec<String> = s.list.iter().take(2).map(|m| m.key.to_id()).collect();
    s.run("mail.delete", &json!({"keys": two})).unwrap();
    let add = |s: &mut Session, email: &str| {
        s.run("account.add", &json!({"email": email, "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string()
    };
    let (zoe, sam) = (add(&mut s, "zoe@example.org"), add(&mut s, "sam@example.net"));
    for (id, total) in [(&zoe, 5), (&sam, 0)] {
        let f = |path: &str, role: FolderRole, mailbox: Option<&str>, total: u32| Folder {
            account: id.to_string(),
            path: path.into(),
            delimiter: Some('/'),
            selectable: true,
            role,
            mailbox: mailbox.map(str::to_string),
            total,
            ..Default::default()
        };
        let help = Some("help@example.org");
        let folders = vec![
            f("INBOX", FolderRole::Inbox, None, 1),
            f("Trash", FolderRole::Trash, None, total),
            f("Trash/Kept", FolderRole::Other, None, 1),
            f("Help/Trash", FolderRole::Trash, help, 1),
        ];
        s.apply(Event::Folders { account: id.clone(), folders });
    }
    listed(&mut s, &zoe, "INBOX", &[1]);
    listed(&mut s, &zoe, "Trash", &[4, 3, 2]);
    listed(&mut s, &zoe, "Trash/Kept", &[7]);
    listed(&mut s, &zoe, "Help/Trash", &[8]);
    s.take_jobs();
    (s, zoe, sam)
}

fn ops(s: &mut Session) -> Vec<(String, Op)> {
    s.take_jobs().into_iter().filter_map(|j| if let Job::Apply { account, op } = j { Some((account, op)) } else { None }).collect()
}

/// What there is to delete: each account's own Deleted Items, how many messages, how many more its
/// server has, and whether it waits for a connection. Looking changes nothing.
#[test]
fn what_would_go_is_said_by_account() {
    let (mut s, zoe, _) = session("quit-said");
    let what = s.deleted_items();
    let said: Vec<_> = what.iter().map(|d| (d.account.as_str(), d.name.as_str(), d.keys.len(), d.more, d.later)).collect();
    let sample = s.account("sample").unwrap().shown_name().to_string();
    let here = s.folder_state("sample", "Trash").messages.len();
    assert_eq!(said, [("sample", sample.as_str(), here, 0, false), (zoe.as_str(), "zoe@example.org", 3, 2, true)]);
    s.apply(Event::Status { account: zoe.clone(), status: SyncStatus::Online { at: NOW } });
    assert!(!s.deleted_items()[1].later, "connected: it goes now");
    assert!(ops(&mut s).is_empty(), "only looked at");
    // Nothing kept here: the change would go with Quatrelle, so it isn't offered.
    s.accounts.iter_mut().filter(|a| a.config.id == zoe).for_each(|a| a.config.online_only = true);
    assert!(s.deleted_items().iter().all(|d| d.account != zoe));
    done(s);
}

/// What was said goes, by its keys: not what came into Deleted Items since, nor the folder within
/// it, nor another mailbox's; an account here loses its messages and their sources at once.
#[test]
fn only_what_was_said_is_deleted() {
    let (mut s, zoe, _) = session("quit-only");
    let what = s.deleted_items();
    let sample: Vec<MessageKey> = what[0].keys.clone();
    assert!(!sample.is_empty());
    // Another device deletes one more while the question is on screen.
    listed(&mut s, &zoe, "Trash", &[5, 4, 3, 2]);
    s.take_jobs();
    assert_eq!(s.folder_state(&zoe, "Trash").messages.len(), 4);
    assert_eq!(s.empty_deleted(&what), sample.len() + 3);
    let made = ops(&mut s);
    let keys: Vec<MessageKey> = [4, 3, 2].iter().map(|u| message(&zoe, "Trash", *u).key).collect();
    assert_eq!(made, [(zoe.clone(), Op::Expunge { keys, tidy: false })], "deleted for good, one by one, never the folder whole");
    let left = |s: &mut Session, a: &str, f: &str| s.folder_state(a, f).messages.iter().map(|m| m.key.uid).collect::<Vec<_>>();
    assert_eq!((left(&mut s, &zoe, "Trash"), left(&mut s, &zoe, "Trash/Kept"), left(&mut s, &zoe, "Help/Trash")), (vec![5], vec![7], vec![8]));
    assert!(left(&mut s, "sample", "Trash").is_empty());
    assert!(sample.iter().all(|k| s.store.as_ref().unwrap().read_body(k).is_none()));
    assert!(s.deleted_items().iter().all(|d| d.account == zoe && d.keys.len() == 1), "the one that came after is there to ask about");
    done(s);
}

/// The command does the same, for every account or those named; an account it doesn't know is
/// refused before anything goes. Agents are asked about it, and about the setting that leads to it.
#[test]
fn the_command_empties_the_accounts_named() {
    let (mut s, zoe, sam) = session("quit-command");
    for bad in [json!({"accounts": [zoe, "nobody"]}), json!({"accounts": "all"}), json!({"accounts": [1]})] {
        assert!(s.run("folder.emptyDeleted", &bad).is_err(), "{bad}");
    }
    assert!(ops(&mut s).is_empty());
    let out = s.run("folder.emptyDeleted", &json!({"accounts": [zoe, sam]})).unwrap();
    assert_eq!(out, json!({"emptied": [{"account": zoe, "messages": 3, "more": 2, "later": true}]}));
    assert_eq!(ops(&mut s).len(), 1);
    assert!(!s.folder_state("sample", "Trash").messages.is_empty());
    for id in ["folder.emptyDeleted", "options.emptyDeletedOnQuit"] {
        assert!(s.registry().get(id).and_then(|c| c.asks).is_some_and(|asks| asks(&s, &json!({}))), "{id}");
    }
    done(s);
}

/// Off unless turned on, whatever else a settings file says.
#[test]
fn quitting_deletes_nothing_unless_chosen() {
    let mut s = sample_session("quit-off");
    assert!(!s.prefs.defaults.empty_deleted);
    for odd in [json!("true"), json!(1), json!(null), json!([true])] {
        let (p, _) = crate::Prefs::from_saved(&json!({"defaults": {"emptyDeleted": odd}})).unwrap();
        assert!(!p.defaults.empty_deleted, "{odd}");
    }
    assert_eq!(s.run("options.emptyDeletedOnQuit", &json!({"on": true})).unwrap(), json!({"on": true}));
    let (p, _) = crate::Prefs::from_saved(&serde_json::to_value(&s.prefs).unwrap()).unwrap();
    assert!(p.defaults.empty_deleted);
    done(s);
}
