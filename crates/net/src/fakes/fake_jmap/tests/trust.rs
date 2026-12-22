// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The session's URLs are the server's to give: the account's credentials go only to the sites it
//! trusts. `127.0.0.1` and `localhost` reach the same fake server as two sites.

use super::*;
use crate::NetError;

/// The trust of an account whose user allowed these sites.
fn allowing(sites: &[&str]) -> quatrelle_model::addr::trust::Trust {
    let acc = quatrelle_model::AccountConfig { trusted_domains: sites.iter().map(|s| s.to_string()).collect(), ..Default::default() };
    quatrelle_model::addr::trust::Trust::of(&acc, &[])
}

/// The requests the server saw on a host.
fn seen_on(server: &Server, host: &str) -> Vec<String> {
    server.data.lock().unwrap().requests.iter().filter(|r| r.split(' ').next() == Some(host)).cloned().collect()
}

fn untrusted(r: crate::Result<crate::jmap::Client>) -> String {
    match r {
        Err(NetError::Untrusted { site }) => site,
        Err(e) => panic!("not Untrusted: {e:?}"),
        Ok(_) => panic!("connected"),
    }
}

/// A well-known address that redirects within its site, as a provider's does: the credentials go
/// along and the session's relative URLs resolve against where it ended.
#[test]
fn a_session_within_the_site_connects() {
    let mut d = Data::default();
    d.mailbox("Inbox", None, Some("inbox"));
    d.redirect_session = Some("127.0.0.1".into());
    let server = serve(d);
    let c = crate::jmap::Client::connect(&server.base, USER, PASSWORD, false, &quatrelle_model::addr::trust::Trust::default()).unwrap();
    let mut st = crate::jmap::State::on_its_own();
    assert_eq!(crate::jmap::list_folders(&c, &mut st, "a1").unwrap().len(), 1);
    let seen = seen_on(&server, "127.0.0.1");
    assert!(seen.iter().any(|r| r.ends_with(" /session")), "{seen:?}");
    assert!(seen_on(&server, "localhost").is_empty());
}

/// An `apiUrl` on a site the account doesn't trust: refused at connect, before the token or the
/// password goes there (the server saw nothing on that site, and no method call).
#[test]
fn a_session_url_on_another_site_is_refused_before_anything_is_sent() {
    let mut d = Data::default();
    d.mailbox("Inbox", None, Some("inbox"));
    d.elsewhere = vec!["apiUrl"];
    let server = serve(d);
    assert_eq!(
        untrusted(crate::jmap::Client::connect(&server.base, USER, PASSWORD, false, &quatrelle_model::addr::trust::Trust::default())),
        "localhost"
    );
    assert!(seen_on(&server, "localhost").is_empty());
    assert!(server.data.lock().unwrap().calls.is_empty());
    // The same for the push address.
    server.data.lock().unwrap().elsewhere = vec!["eventSourceUrl"];
    assert_eq!(
        untrusted(crate::jmap::Client::connect(&server.base, USER, PASSWORD, false, &quatrelle_model::addr::trust::Trust::default())),
        "localhost"
    );
    // And a well-known address redirected to another site: the credentials stay behind, and the
    // refusal it gets there says which site, not "wrong password".
    let server = serve(Data { redirect_session: Some("localhost".into()), ..Default::default() });
    assert_eq!(
        untrusted(crate::jmap::Client::connect(&server.base, USER, PASSWORD, false, &quatrelle_model::addr::trust::Trust::default())),
        "localhost"
    );
    // Trusted, it goes on with them.
    assert!(crate::jmap::Client::connect(&server.base, USER, PASSWORD, false, &allowing(&["localhost"])).is_ok());
}

/// Fastmail's case: the downloads are on another site (`fastmailusercontent.com`). Untrusted
/// until the account allows it, then the message sources come from there, signed in.
#[test]
fn a_download_url_on_another_site_is_untrusted_then_works_once_trusted() {
    let mut d = Data::default();
    let inbox = d.mailbox("Inbox", None, Some("inbox"));
    d.deliver(&inbox, &mail("Hello", "h1"), &[], "2024-05-01T09:00:00Z");
    d.elsewhere = vec!["downloadUrl"];
    let server = serve(d);
    assert_eq!(
        untrusted(crate::jmap::Client::connect(&server.base, USER, PASSWORD, false, &quatrelle_model::addr::trust::Trust::default())),
        "localhost"
    );
    assert!(seen_on(&server, "localhost").is_empty());

    let c = crate::jmap::Client::connect(&server.base, USER, PASSWORD, false, &allowing(&["localhost"])).unwrap();
    let dir = std::env::temp_dir().join(format!("quatrelle-jmap-trust-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    let mut st = crate::jmap::State::on_its_own();
    crate::jmap::list_folders(&c, &mut st, "a1").unwrap();
    let opts = crate::sync::SyncOptions { window: 100, prefetch: 0, ..Default::default() };
    crate::jmap::sync_folder(&c, &mut st, &store, "a1", "INBOX", &opts).unwrap();
    let key = store.load_folder("a1", "INBOX").unwrap().messages.first().unwrap().key.clone();
    let (raw, _) = crate::jmap::fetch_body(&c, &st, &store, &key).unwrap();
    assert!(String::from_utf8_lossy(&raw).contains("Subject: Hello"));
    let seen = seen_on(&server, "localhost");
    assert!(seen.iter().any(|r| r.contains(" /download/")), "{seen:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The desktop's HTTP client says where an answer came from once the redirects were followed.
#[test]
fn the_final_url_is_reported_natively() {
    use quatrelle_jmap::Http as _;
    let d = Data { redirect_session: Some("127.0.0.1".into()), ..Default::default() };
    let server = serve(d);
    let req = quatrelle_jmap::Request::get(&format!("{}/.well-known/jmap", server.base), 1 << 20);
    let resp = crate::jmap::block_on(crate::jmap::Blocking.send(req)).unwrap();
    assert_eq!(resp.status, 401);
    assert_eq!(resp.url.as_deref(), Some(format!("{}/session", server.base).as_str()));
}

/// At a shared host, the account's JMAP server is `ssl0.hoster.example`, and anyone may rent its
/// neighbour `vps123456.hoster.example`: a well-known address that redirects there leaves the
/// password behind, and the connection is refused, saying which host it was.
#[test]
fn a_session_redirected_to_a_neighbour_leaves_the_password_behind() {
    const SERVER: &str = "ssl0.hoster.example";
    const NEIGHBOUR: &str = "vps123456.hoster.example";
    const SERVICE: &str = "jmap.hoster.example";
    crate::stream::test_loopback(&[SERVER, NEIGHBOUR, SERVICE]);
    let mut d = Data::default();
    d.mailbox("Inbox", None, Some("inbox"));
    d.redirect_session = Some(NEIGHBOUR.into());
    let server = serve(d);
    let url = server.base.replace("127.0.0.1", SERVER);
    let account = |trusted: &[&str]| quatrelle_model::AccountConfig {
        email: "me@studio.example".into(),
        jmap: Some(url.clone()),
        trusted_domains: trusted.iter().map(|s| s.to_string()).collect(),
        ..Default::default()
    };
    let connect = |acc: &quatrelle_model::AccountConfig| {
        crate::jmap::Client::connect(&url, USER, PASSWORD, false, &quatrelle_model::addr::trust::Trust::of(acc, &[])).map(drop)
    };
    let signed = |host: &str| server.data.lock().unwrap().seen.iter().filter(|(h, signed)| h == host && *signed).count();
    let refused = connect(&account(&[]));
    assert_eq!(signed(NEIGHBOUR), 0, "the password went to the neighbour");
    assert!(matches!(&refused, Err(NetError::No(m) | NetError::Refused(m)) if m.contains(NEIGHBOUR)), "{refused:?}");
    // To a host of the account's own, or once the user allowed the site, it goes along.
    server.data.lock().unwrap().redirect_session = Some(SERVICE.into());
    connect(&account(&[])).unwrap();
    assert!(signed(SERVICE) > 0);
    server.data.lock().unwrap().redirect_session = Some(NEIGHBOUR.into());
    connect(&account(&["hoster.example"])).unwrap();
    assert!(signed(NEIGHBOUR) > 0);
}
