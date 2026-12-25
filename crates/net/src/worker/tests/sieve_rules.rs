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
    w.set_server_rules(vec![rule], Vec::new(), Vec::new(), 1);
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
