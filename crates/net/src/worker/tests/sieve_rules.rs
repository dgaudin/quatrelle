// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! An IMAP account's rules written to its Sieve script by the worker itself, on the fake IMAP
//! and ManageSieve servers.

use quatrelle_model::organize::{Condition, Rule, RuleAction};
use quatrelle_model::{FolderRole, Security, ServerConfig};

use super::*;

/// A rule filing mail by a folder's role, made before the account's folders were ever listed
/// (an account just added, nothing synced yet): written with the folder's path. It waited, the
/// account said to have no Archive folder.
#[test]
fn a_rule_by_a_folders_role_is_written_before_the_folders_are_listed() {
    let st = crate::fake::State::new();
    let port = crate::fake::serve_tcp(&st);
    let (sieve_port, sieve) =
        crate::sieve::tests::serve(crate::sieve::tests::Fake { sieve: "fileinto imap4flags vacation include", ..Default::default() });
    let store = crate::fake::store("sieve-unlisted");
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let acc = AccountConfig {
        id: "a1".into(),
        email: "me@studio.example".into(),
        username: "me@studio.example".into(),
        imap: ServerConfig { host: "127.0.0.1".into(), port, security: Security::None },
        ..Default::default()
    };
    let mut w = Worker::new(acc, Auth::held("pw", None), store.clone(), pool.sink.clone(), SyncOptions::default());
    w.sieve_port = sieve_port;
    assert!(w.folders.is_empty(), "nothing listed yet");
    let rule = Rule {
        name: "Old news".into(),
        enabled: true,
        account: Some("a1".into()),
        conditions: vec![Condition::Subject("newsletter".into())],
        match_all: true,
        actions: vec![RuleAction::MoveToRole(FolderRole::Archive)],
        stop: false,
        server: true,
        remote_id: None,
        priority: None,
        refused: None,
        ..Default::default()
    };
    w.set_server_rules(vec![rule], Vec::new(), Vec::new(), Vec::new(), 1);
    let seen = pool.poll();
    let ids = seen.iter().find_map(|e| match e {
        Event::ServerRules { ids, error: None, .. } => Some(ids.clone()),
        _ => None,
    });
    assert_eq!(ids, Some(vec![("Old news".to_string(), "sieve:Old news".to_string())]), "{seen:?}");
    let script = sieve.lock().unwrap().scripts.iter().find(|(n, _)| n == crate::sieve::SCRIPT).map(|(_, s)| s.clone()).unwrap_or_default();
    assert!(script.contains("fileinto \"Archive\";"), "{script}");
    let _ = std::fs::remove_dir_all(store.root());
}

/// A script written before the marks came first (RFC 5232 §5: `fileinto` takes the flags set
/// before it) is written again as the rules are read, asking nothing; one another program changed,
/// or that doesn't run, is left as it is.
#[test]
fn a_script_that_filed_before_it_marked_is_written_again() {
    let rule = Rule {
        name: "Invoices".into(),
        account: Some("a1".into()),
        conditions: vec![Condition::Subject("invoice".into())],
        actions: vec![RuleAction::MoveTo("Invoices".into()), RuleAction::MarkRead],
        server: true,
        remote_id: Some("sieve:Invoices".into()),
        ..Default::default()
    };
    let settings = crate::sieve::Settings { rules: vec![rule], ..Default::default() };
    let now = crate::sieve::script(&settings, None, &["me@studio.example".into()]);
    // As 1.0 to 1.14 wrote it, letter for letter: the rules in the order of their fields.
    let before = concat!(
        "# quatrelle-vacation {\"enabled\":false,\"subject\":\"\",\"text\":\"\"}\r\n",
        "# quatrelle-rules [{\"name\":\"Invoices\",\"enabled\":true,\"account\":\"a1\",",
        "\"conditions\":[{\"if\":\"subject\",\"value\":\"invoice\"}],\"matchAll\":true,",
        "\"actions\":[{\"do\":\"moveTo\",\"value\":\"Invoices\"},{\"do\":\"markRead\"}],",
        "\"stop\":false,\"server\":true,\"remoteId\":\"sieve:Invoices\"}]\r\n",
        "require [\"fileinto\", \"imap4flags\"];\r\n",
        "if header :contains \"subject\" \"invoice\" {\r\n",
        "    fileinto \"Invoices\";\r\n",
        "    addflag \"\\\\Seen\";\r\n",
        "}\r\n",
    )
    .to_string();
    let changed = format!("{before}discard;\r\n");
    // The rules it names are no longer those it runs.
    let renamed = before.replace("contains \"subject\" \"invoice\"", "contains \"subject\" \"in\"");
    for (body, active, written) in
        [(&before, true, true), (&before, false, false), (&changed, true, false), (&renamed, true, false), (&now, true, false)]
    {
        let st = crate::fake::State::new();
        let port = crate::fake::serve_tcp(&st);
        let (sieve_port, sieve) = crate::sieve::tests::serve(crate::sieve::tests::Fake {
            sieve: "fileinto imap4flags vacation include",
            scripts: vec![(crate::sieve::SCRIPT.into(), body.clone())],
            active: active.then(|| crate::sieve::SCRIPT.to_string()),
            ..Default::default()
        });
        let store = crate::fake::store("sieve-rewritten");
        let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
        let acc = AccountConfig {
            id: "a1".into(),
            email: "me@studio.example".into(),
            username: "me@studio.example".into(),
            imap: ServerConfig { host: "127.0.0.1".into(), port, security: Security::None },
            ..Default::default()
        };
        let mut w = Worker::new(acc, Auth::held("pw", None), store.clone(), pool.sink.clone(), SyncOptions::default());
        w.sieve_port = sieve_port;
        let (_, _, _, watch) = w.read_server_rules(vec!["sieve:Invoices".into()], &[]).unwrap();
        let there = sieve.lock().unwrap();
        assert_eq!(there.log.iter().any(|l| l.starts_with("PUTSCRIPT")), written, "{:?}", there.log);
        assert_eq!(there.scripts[0].1, if written { now.clone() } else { body.clone() });
        if *body != changed && *body != renamed {
            // The watch reads the same rule before and after: nothing to say.
            assert_eq!(watch.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["Invoices"], "{watch:?}");
        }
        let _ = std::fs::remove_dir_all(store.root());
    }
    assert!(now.find("addflag").unwrap() < now.find("fileinto \"Inv").unwrap(), "{now}");
}
