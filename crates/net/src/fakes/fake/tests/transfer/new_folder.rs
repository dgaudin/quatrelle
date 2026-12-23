// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A folder made in the choice window, and mail sent to it at once: the folder is on the server
//! before the mail, whatever the server.

use super::session::Played;
use super::*;

#[test]
fn mail_goes_to_a_folder_made_just_before() {
    for kind in SERVERS {
        let store = store(&format!("new-folder-{kind:?}"));
        let (from, to) = (Peer::new(Kind::Imap, "a1"), Peer::new(kind, "a2"));
        from.deliver(&store, "INBOX", &mail("one", "one"), false);
        let mut p = Played::open(&store, &[&from, &to]);
        let run = |p: &mut Played, id: &str, params: serde_json::Value| p.session.run(id, &params).unwrap();
        let made = run(&mut p, "folder.create", serde_json::json!({"account": "a2", "parent": "Work", "name": "Clients"}));
        let folder = made["created"].as_str().unwrap().to_string();
        run(&mut p, "folder.open", serde_json::json!({"account": "a1", "folder": "INBOX"}));
        run(&mut p, "list.selectAll", serde_json::json!({}));
        run(&mut p, "mail.move", serde_json::json!({"account": "a2", "folder": folder}));
        p.until(&format!("{kind:?}: gone there"), |_, _| from.held(&store, "INBOX").is_empty());
        p.until(&format!("{kind:?}: listed there"), |_, _| keys(&store, "a2", &folder).len() == 1);
        drop(p);
        let _ = std::fs::remove_dir_all(store.root());
    }
}
