// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The Exchange address kept from before (`ews.json`).

use quatrelle_model::{AccountConfig, EWS_FOUND_DOC, ServerConfig};

use super::*;
use crate::fakes::fake_ews::{DOMAIN, Data, PASSWORD, USER, serve};

/// GHSA-fqq8: an Exchange address an earlier version took on a neighbour of the account's mail
/// server at a shared host (`vps123456.hoster.example` beside `ssl0.hoster.example`) and kept is
/// not used: the password would go there at each connection. Autodiscover looks again, and what
/// it finds is kept in its place.
#[test]
fn an_exchange_address_kept_on_a_neighbour_is_looked_for_again() {
    let server = serve(Data::default());
    let acc = AccountConfig {
        id: "a1".into(),
        email: "riley@kept-neighbour.example".into(),
        imap: ServerConfig { host: "ssl0.hoster.example".into(), ..Default::default() },
        ews: Some(crate::ews::AUTODISCOVER.into()),
        trusted_domains: vec!["127.0.0.1".into()],
        ..Default::default()
    };
    crate::ews::TEST_BASES.lock().unwrap().push((acc.email.clone(), vec![server.url.clone()]));
    let store = crate::fake::tests_store("ews-kept-neighbour");
    store.save_account_doc("a1", EWS_FOUND_DOC, "https://vps123456.hoster.example/EWS/Exchange.asmx").unwrap();

    let url = ews_url(&acc, &store, &format!("{DOMAIN}\\{USER}"), PASSWORD, 0).unwrap();
    assert_eq!(url, server.url, "found again");
    assert_eq!(store.load_account_doc::<String>("a1", EWS_FOUND_DOC).unwrap(), server.url, "and kept");

    // Kept on the account's own server, it is used as it is, asking nothing.
    let own = "https://ssl0.hoster.example/EWS/Exchange.asmx";
    store.save_account_doc("a1", EWS_FOUND_DOC, own).unwrap();
    let asked = server.data.lock().unwrap().hosts.len();
    assert_eq!(ews_url(&acc, &store, &format!("{DOMAIN}\\{USER}"), PASSWORD, 0).unwrap(), own);
    assert_eq!(server.data.lock().unwrap().hosts.len(), asked, "Autodiscover wasn't asked");
}

/// An account the wizard of 1.11 added for an address on a subdomain (`ana@eu.corp.example`), as
/// that version kept it: no mail server set, the Exchange server Autodiscover found
/// (`exch01.corp.example`, a name of the organisation's own) in `ews.json`, and the folders it
/// has read there since. Started by this version it connects there, asking nothing. The same
/// address kept with no folder ever read there is looked for again: nothing says it took the
/// user's sign-in.
#[test]
fn an_exchange_account_kept_by_1_11_on_the_domain_above_goes_on_unasked() {
    const HOST: &str = "exch01.corp.example";
    let email = "ana@eu.corp.example";
    crate::stream::test_loopback(&[HOST]);
    let server = serve(Data::default());
    let kept = server.url.replace("127.0.0.1", HOST);
    // The same Autodiscover as ever: it names the same server.
    let mut said = Data::default();
    said.ews_url_said = Some(format!("https://{HOST}/EWS/Exchange.asmx"));
    let autodiscover = serve(said);
    crate::ews::TEST_BASES.lock().unwrap().push((email.into(), vec![autodiscover.url.clone()]));
    let acc: AccountConfig = serde_json::from_value(serde_json::json!({
        "id": "a1", "name": "Ana", "email": email, "username": format!("{DOMAIN}\\{USER}"),
        "imap": {"host": "", "port": 0, "security": "tls"}, "smtp": {"host": "", "port": 0, "security": "tls"},
        "signature": "", "color": 0, "ews": "autodiscover", "pop_keep_days": 14
    }))
    .unwrap();
    let store = crate::fake::tests_store("ews-kept-by-1-11");
    store.save_account_doc("a1", EWS_FOUND_DOC, &kept).unwrap();
    let user = format!("{DOMAIN}\\{USER}");
    let never_read = ews_url(&acc, &store, &user, PASSWORD, 0);
    assert!(matches!(&never_read, Err(NetError::Refused(m)) if m.contains(HOST)), "{never_read:?}");

    let inbox = quatrelle_model::Folder { path: "INBOX".into(), ..Default::default() };
    store.save_folders("a1", &[inbox]).unwrap();
    assert_eq!(ews_url(&acc, &store, &user, PASSWORD, 0).unwrap(), kept, "used as it is");
    let mut pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    pool.submit(Job::Start { account: acc, password: Some(Secret::from(PASSWORD)) });
    let end = Instant::now() + Duration::from_secs(20);
    let mut seen = Vec::new();
    while !seen.iter().any(|e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. })) {
        assert!(Instant::now() < end, "never online: {seen:?}");
        seen.extend(pool.wait(Duration::from_millis(100)));
    }
    assert!(!seen.iter().any(|e| matches!(e, Event::Status { status: SyncStatus::NeedsTrust { .. } | SyncStatus::Error { .. }, .. })), "{seen:?}");
}
