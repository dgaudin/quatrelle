// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: an account's own name (upstream #450, Outlook's Account name).

use super::*;

/// The name `account.list` gives account `id`.
fn named(s: &mut Session, id: &str) -> String {
    let all = s.run("account.list", &json!({})).unwrap();
    let a = all.as_array().unwrap().iter().find(|a| a["account"] == id).cloned().expect("the account");
    a["accountName"].as_str().expect("a name, empty or not").to_string()
}

/// Named, an account keeps its name for the next start; its address, the name on its mail and its
/// connection are as they were. A name of a stranger's making (an agent's) is one short line.
/// Named nothing, it goes by its address again.
#[test]
fn an_account_takes_a_name_of_its_own() {
    let store = temp("account-named");
    let mut s = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s
        .run("account.add", &json!({"email": "zoe@example.org", "name": "Zoe Park", "password": "pw", "imapHost": "mail.example.org", "smtpHost": "mail.example.org"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    s.take_jobs();
    assert_eq!(named(&mut s, &id), "");
    let done_ = s.run("account.rename", &json!({"account": id, "name": "  Band\nmail\u{7} "})).unwrap();
    assert_eq!(done_["name"], "Band mail");
    assert_eq!(named(&mut s, &id), "Band mail");
    let c = s.account(&id).unwrap().config.clone();
    assert_eq!((c.name.as_str(), c.email.as_str()), ("Zoe Park", "zoe@example.org"));
    assert!(s.take_jobs().is_empty(), "nothing of how it connects");
    // Kept through a change of its settings, and for the next start.
    s.run("account.update", &json!({"account": id, "name": "Zoe P."})).unwrap();
    assert_eq!(named(&mut s, &id), "Band mail");
    let root = s.store.as_ref().unwrap().root().to_path_buf();
    drop(s);
    let mut s = Session::open(Some(Store::open(&root).unwrap()), quatrelle_model::dates::Clock::new(NOW, 0));
    assert_eq!(named(&mut s, &id), "Band mail", "kept");
    s.run("account.rename", &json!({"account": id, "name": "é".repeat(300)})).unwrap();
    assert_eq!(named(&mut s, &id).chars().count(), 100);
    s.run("account.rename", &json!({"account": id, "name": " \t"})).unwrap();
    assert_eq!(named(&mut s, &id), "");
    s.run("account.rename", &json!({"account": id, "name": "Band"})).unwrap();
    s.run("account.rename", &json!({"account": id})).unwrap();
    assert_eq!(named(&mut s, &id), "", "no name given: its address");
    assert!(s.run("account.rename", &json!({"account": "nobody", "name": "X"})).is_err());
    done(s);
}
