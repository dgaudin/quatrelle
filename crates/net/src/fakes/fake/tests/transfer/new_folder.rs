// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A folder made in the choice window, and mail sent to it at once: the folder is on the server
//! before the mail, whatever the server.

use super::session::Played;
use super::*;

#[test]
fn mail_goes_to_a_folder_made_just_before() {
    SERVERS.into_iter().for_each(|kind| made_just_before(kind, "a2"));
}

/// The disk slow to write that the folder is made, as a loaded machine's is: the mail, which has
/// nothing to write, doesn't get ahead of it.
#[test]
fn mail_never_gets_ahead_of_the_folder_it_goes_to() {
    for kind in SERVERS {
        let account = format!("late-folder-{kind:?}");
        let made = crate::worker::count_journaled(&account, 1, Some((1, Duration::from_secs(2))));
        made_just_before(kind, &account);
        assert_eq!(made.load(std::sync::atomic::Ordering::SeqCst), 1, "{kind:?}: held back");
    }
}

/// Nor do message files dropped on it.
#[test]
fn files_never_get_ahead_of_the_folder_they_go_to() {
    for kind in SERVERS {
        let account = format!("late-files-{kind:?}");
        let store = store(&account);
        let to = Peer::new(kind, &account);
        let made = crate::worker::count_journaled(&account, 1, Some((1, Duration::from_secs(2))));
        let mut p = Played::open(&store, &[&to]);
        let file = store.root().join("one.eml");
        std::fs::write(&file, mail("one", "one")).unwrap();
        let created = p.session.run("folder.create", &serde_json::json!({"account": account, "parent": "Work", "name": "Clients"})).unwrap();
        let folder = created["created"].as_str().unwrap().to_string();
        p.session.run("file.addToFolder", &serde_json::json!({"account": account, "folder": folder, "paths": [file]})).unwrap();
        p.until(&format!("{kind:?}: listed there"), |_, _| keys(&store, &account, &folder).len() == 1);
        assert_eq!(made.load(std::sync::atomic::Ordering::SeqCst), 1, "{kind:?}: held back");
        drop(p);
        let _ = std::fs::remove_dir_all(store.root());
    }
}

fn made_just_before(kind: Kind, account: &str) {
    let store = store(&format!("new-folder-{account}-{kind:?}"));
    let (from, to) = (Peer::new(Kind::Imap, "a1"), Peer::new(kind, account));
    from.deliver(&store, "INBOX", &mail("one", "one"), false);
    let mut p = Played::open(&store, &[&from, &to]);
    let run = |p: &mut Played, id: &str, params: serde_json::Value| p.session.run(id, &params).unwrap();
    let made = run(&mut p, "folder.create", serde_json::json!({"account": account, "parent": "Work", "name": "Clients"}));
    let folder = made["created"].as_str().unwrap().to_string();
    run(&mut p, "folder.open", serde_json::json!({"account": "a1", "folder": "INBOX"}));
    run(&mut p, "list.selectAll", serde_json::json!({}));
    run(&mut p, "mail.move", serde_json::json!({"account": account, "folder": folder}));
    p.until(&format!("{kind:?}: gone there"), |_, _| from.held(&store, "INBOX").is_empty());
    p.until(&format!("{kind:?}: listed there"), |_, _| keys(&store, account, &folder).len() == 1);
    drop(p);
    let _ = std::fs::remove_dir_all(store.root());
}
