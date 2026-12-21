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
