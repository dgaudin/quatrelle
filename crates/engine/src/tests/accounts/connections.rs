// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the connections to an account's servers showed of their encryption (File › Info): kept
//! with the account in memory, so many at most, never saved; forgotten when its servers change.

use super::*;
use quatrelle_model::job::{SERVERS_TOLD_MAX, ServerRole, ServerTls};

fn imap(port: u16, post_quantum: bool) -> ServerTls {
    let exchange = if post_quantum { "X25519MLKEM768" } else { "X25519" };
    ServerTls { role: ServerRole::Imap, host: "imap.example.org".into(), port, exchange: exchange.into(), post_quantum, p256_authority: false }
}

#[test]
fn what_the_connections_showed_is_kept_till_the_servers_change() {
    let mut s = Session::open(Some(temp("connections-kept")), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": "zoe@example.org", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    s.take_jobs();
    assert!(s.account(&id).unwrap().connections.is_empty());
    s.apply(Event::Connections { account: id.clone(), servers: vec![imap(993, true)] });
    assert_eq!(s.account(&id).unwrap().connections, [imap(993, true)]);
    // The list told replaces the one before; so many at most.
    s.apply(Event::Connections { account: id.clone(), servers: (1..40).map(|port| imap(port, false)).collect() });
    assert_eq!(s.account(&id).unwrap().connections.len(), SERVERS_TOLD_MAX);
    s.apply(Event::Connections { account: "nobody".into(), servers: vec![imap(993, true)] });
    // Never saved.
    let root = s.store.as_ref().unwrap().root().to_path_buf();
    let again = Session::open(Some(Store::open(&root).unwrap()), quatrelle_model::dates::Clock::new(NOW, 0));
    assert!(again.account(&id).unwrap().connections.is_empty());
    // Its name changed, its servers the same: kept.
    let mut config = s.account(&id).unwrap().config.clone();
    config.name = "Zoe".into();
    s.update_account(config.clone(), None).unwrap();
    assert_eq!(s.account(&id).unwrap().connections.len(), SERVERS_TOLD_MAX);
    // Another server: what the old one showed is no longer said.
    config.imap.host = format!("other.{}", config.imap.host);
    s.update_account(config, None).unwrap();
    assert!(s.account(&id).unwrap().connections.is_empty());
}
