// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Autodiscover asks before another domain: a `RedirectAddr` or an `EwsUrl` on a site the account
//! doesn't trust is `Untrusted`, and the account waits for the answer (`NeedsTrust`), its Outbox
//! with it. `127.0.0.1` and `localhost` reach the same fake server as two sites; the address's
//! own domain (`contoso.example`) is stood for by the fake's address (`base`).

use super::*;
use crate::NetError;

fn untrusted(r: crate::Result<String>) -> String {
    match r {
        Err(NetError::Untrusted { site }) => site,
        other => panic!("not Untrusted: {other:?}"),
    }
}

/// The requests the server saw on a host (`localhost`, `127.0.0.1`).
fn seen_on(data: &Arc<Mutex<Data>>, host: &str) -> usize {
    data.lock().unwrap().hosts.iter().filter(|h| h.split(':').next() == Some(host)).count()
}

fn ask(server: &super::server::Server, trust: &quatrelle_model::addr::trust::Trust) -> crate::Result<String> {
    crate::ews::autodiscover("riley@contoso.example", &format!("{DOMAIN}\\{USER}"), PASSWORD, Some(&server.url), trust)
}

/// A `RedirectAddr` to an address on another domain: not followed. Nothing at all goes there,
/// not even a request without the password.
#[test]
fn a_redirect_addr_to_another_domain_is_not_followed() {
    let d = Data { redirect_addr: vec![("riley@contoso.example".into(), "riley@localhost".into())], ..Default::default() };
    let server = serve(d);
    assert_eq!(untrusted(ask(&server, &trusting(&["127.0.0.1"]))), "localhost");
    assert!(seen_on(&server.data, "127.0.0.1") > 0, "the address's own Autodiscover was asked");
    assert_eq!(seen_on(&server.data, "localhost"), 0, "nothing went to the other domain");
}

/// An `EwsUrl` on a site the account doesn't trust is not used.
#[test]
fn an_ews_url_on_another_site_is_untrusted() {
    let server = serve(Data::default());
    assert_eq!(untrusted(ask(&server, &trusting(&[]))), "127.0.0.1");
}

/// An Exchange's answer naming another site stands, as Outlook takes it: the domain's other
/// address isn't asked. (Its web server's 401 read as a wrong password: the password was asked
/// again and again, and the question never came.)
#[test]
fn an_untrusted_answer_isnt_overruled_by_the_domains_web_server() {
    let server = serve(Data::default());
    // The domain's second address: a web server that refuses everyone, counting who came.
    let web = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let web_url = format!("http://127.0.0.1:{}/autodiscover/autodiscover.xml", web.local_addr().unwrap().port());
    let came = Arc::new(Mutex::new(0usize));
    let counted = came.clone();
    std::thread::spawn(move || {
        for mut s in web.incoming().flatten() {
            *counted.lock().unwrap() += 1;
            let mut buf = [0u8; 4096];
            let _ = std::io::Read::read(&mut s, &mut buf);
            let _ = std::io::Write::write_all(&mut s, b"HTTP/1.1 401 X\r\nWWW-Authenticate: Basic realm=\"x\"\r\nContent-Length: 0\r\n\r\n");
        }
    });
    let email = "web@contoso.example";
    crate::ews::TEST_BASES.lock().unwrap().push((email.into(), vec![server.url.clone(), web_url]));
    let r = crate::ews::autodiscover(email, &format!("{DOMAIN}\\{USER}"), PASSWORD, None, &trusting(&[]));
    assert_eq!(untrusted(r), "127.0.0.1");
    assert_eq!(*came.lock().unwrap(), 0, "the web server wasn't asked");
}

/// Allowed, each is followed or used.
#[test]
fn both_work_once_trusted() {
    let server = serve(Data::default());
    assert_eq!(ask(&server, &trusting(&["127.0.0.1"])).unwrap(), server.url);
    server.data.lock().unwrap().redirect_addr = vec![("riley@contoso.example".into(), "riley@localhost".into())];
    assert_eq!(ask(&server, &trusting(&["localhost", "127.0.0.1"])).unwrap(), server.url);
    assert!(seen_on(&server.data, "localhost") > 0, "the redirect was followed, to the other domain's host");
}

/// Exchange hybrid: a `RedirectAddr` to the cloud's domain, then an `EwsUrl` on a third site.
/// Two questions, one after the other, then it works.
#[test]
fn the_hybrid_chain_asks_twice_then_works() {
    let d = Data { redirect_addr: vec![("riley@contoso.example".into(), "riley@localhost".into())], ..Default::default() };
    let server = serve(d);
    let mut allowed: Vec<&str> = Vec::new();
    let mut asked = Vec::new();
    let found = loop {
        match ask(&server, &trusting(&allowed)) {
            Err(NetError::Untrusted { site }) => {
                assert!(asked.len() < 3, "asked again and again: {asked:?}");
                if site == "localhost" {
                    assert_eq!(seen_on(&server.data, "localhost"), 0, "nothing went there before it was allowed");
                }
                asked.push(site.clone());
                allowed.push(if site == "localhost" { "localhost" } else { "127.0.0.1" });
            }
            other => break other.unwrap(),
        }
    };
    assert_eq!(asked, ["localhost", "127.0.0.1"]);
    assert_eq!(found, server.url);
}

/// A common case: an on-premises Exchange that Autodiscover found before, on another domain
/// than the user's address, kept in `ews.json`. It is in service: the account connects, asking nothing.
#[test]
fn an_exchange_account_found_by_autodiscover_before_keeps_working_unasked() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.deliver(&inbox, &mail("Storyboard", "m1"), false, "2024-05-06T09:00:00Z");
    let server = serve(d);
    let store = crate::fake::tests_store("ews-kept-trusted");
    store.save_account_doc("a1", "ews.json", &server.url).unwrap();
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        email: "riley@contoso.example".into(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(crate::ews::AUTODISCOVER.into()),
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from(PASSWORD)) });
    let seen = until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    assert!(!seen.iter().any(|e| matches!(e, Event::Status { status: SyncStatus::NeedsTrust { .. }, .. })), "{seen:?}");
    assert_eq!(store.load_folder("a1", "INBOX").unwrap().messages.len(), 1);
}

/// A server the user removed: its address is forgotten (the engine empties `ews.json`), and even
/// if a connection already on its way saved it again afterwards it isn't used. Autodiscover runs,
/// its answer asks the question again, and nothing but Autodiscover reaches the server.
#[test]
fn a_removed_server_is_not_used_and_is_asked_about_again() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.deliver(&inbox, &mail("Storyboard", "m1"), false, "2024-05-06T09:00:00Z");
    let server = serve(d);
    let email = "removed@contoso.example";
    crate::ews::TEST_BASES.lock().unwrap().push((email.into(), vec![server.url.clone()]));
    let store = crate::fake::tests_store("ews-removed");
    // The save that came after the removal.
    store.save_account_doc("a1", quatrelle_model::EWS_FOUND_DOC, &server.url).unwrap();
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        email: email.into(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(crate::ews::AUTODISCOVER.into()),
        withdrawn_domains: vec!["127.0.0.1".into()],
        ..Default::default()
    };
    pool.submit(Job::Start { account: account.clone(), password: Some(Secret::from(PASSWORD)) });
    let seen = until(&pool, "the question", |e| matches!(e, Event::Status { status: SyncStatus::NeedsTrust { site }, .. } if site == "127.0.0.1"));
    assert!(!seen.iter().any(|e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. })), "{seen:?}");
    assert!(store.load_folder("a1", "INBOX").map_or(true, |f| f.messages.is_empty()), "no mail read from the server removed");

    // Allowed again (the command takes it off the list): the same address works.
    let again = AccountConfig { trusted_domains: vec!["127.0.0.1".into()], withdrawn_domains: Vec::new(), ..account };
    pool.submit(Job::Start { account: again, password: Some(Secret::from(PASSWORD)) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
}

/// A message sent while the account waits for the answer stays in the Outbox: it is neither
/// failed nor dropped, and nothing is sent. Allowed, the account starts again and it goes.
#[test]
fn a_message_waits_in_the_outbox_for_the_answer() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.folder("Sent Items", None, Some("sentitems"), "IPF.Note");
    let server = serve(d);
    let email = "waits@contoso.example";
    crate::ews::TEST_BASES.lock().unwrap().push((email.into(), vec![server.url.clone()]));
    let store = crate::fake::tests_store("ews-outbox-trust");
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        email: email.into(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(crate::ews::AUTODISCOVER.into()),
        ..Default::default()
    };
    pool.submit(Job::Start { account: account.clone(), password: Some(Secret::from(PASSWORD)) });
    until(&pool, "the question", |e| matches!(e, Event::Status { status: SyncStatus::NeedsTrust { site }, .. } if site == "127.0.0.1"));
    let raw = format!("From: {email}\r\nTo: zoe@contoso.example\r\nSubject: waits\r\nMessage-ID: <w@x>\r\n\r\nhi\r\n").into_bytes();
    pool.submit(Job::Send {
        options: Default::default(),
        account: "a1".into(),
        id: 7,
        raw,
        from: email.into(),
        recipients: vec!["zoe@contoso.example".into()],
        sent_folder: Some("Sent Items".into()),
    });
    let seen = until(&pool, "queued", |e| matches!(e, Event::Queued { id: 7, .. }));
    assert!(!seen.iter().any(|e| matches!(e, Event::SendFailed { .. })), "{seen:?}");
    assert_eq!(store.outbox("a1").iter().map(|i| i.id).collect::<Vec<_>>(), [7], "it waits in the Outbox");
    assert!(server.data.lock().unwrap().sent.is_empty());
    assert!(store.load_account_doc::<String>("a1", "ews.json").unwrap_or_default().is_empty(), "nothing untrusted kept");

    // Allowed: the account starts again, finds its server and sends what waited.
    pool.submit(Job::Start {
        account: AccountConfig { trusted_domains: vec!["127.0.0.1".into()], ..account },
        password: Some(Secret::from(PASSWORD)),
    });
    until(&pool, "sent", |e| matches!(e, Event::Sent { id: 7, .. }));
    assert!(server.data.lock().unwrap().sent.iter().any(|m| String::from_utf8_lossy(m).contains("Subject: waits")));
    eventually("out of the Outbox", || store.outbox("a1").is_empty());
    assert_eq!(store.load_account_doc::<String>("a1", "ews.json").unwrap(), server.url, "the server found is kept");
}

/// GHSA-fqq8 at a shared host: the account's mail server is `ssl0.hoster.example`, so the whole
/// `hoster.example` site is trusted, and its neighbour `vps123456.hoster.example`, which anyone
/// may rent, with it. `127.0.0.1` (the fake's address, standing for the address's own
/// Autodiscover) is allowed.
fn hosted() -> quatrelle_model::addr::trust::Trust {
    let acc = AccountConfig {
        email: "riley@contoso.example".into(),
        imap: quatrelle_model::ServerConfig { host: "ssl0.hoster.example".into(), ..Default::default() },
        ews: Some(crate::ews::AUTODISCOVER.into()),
        trusted_domains: vec!["127.0.0.1".into()],
        ..Default::default()
    };
    quatrelle_model::addr::trust::Trust::of(&acc, &[])
}

/// An `EwsUrl` Autodiscover names on a neighbour of the account's mail server is refused: the
/// password never goes there. One on a host of the account's (its address's domain, a server named
/// for its service beside its mail server) is taken as before.
#[test]
fn an_ews_url_on_a_neighbour_is_refused() {
    let at = |url: &str| {
        let server = serve(Data { ews_url_said: Some(url.into()), ..Default::default() });
        ask(&server, &hosted())
    };
    let neighbour = at("https://vps123456.hoster.example/EWS/Exchange.asmx");
    assert!(matches!(neighbour, Err(NetError::Refused(_))), "{neighbour:?}");
    for own in [
        "https://mail.contoso.example/EWS/Exchange.asmx",
        "https://mail.hoster.example/EWS/Exchange.asmx",
        "https://ssl0.hoster.example/EWS/Exchange.asmx",
    ] {
        assert_eq!(at(own).ok().as_deref(), Some(own));
    }
}

/// An address on a subdomain (a university's, a group's): the Exchange server of the domain above
/// it, named for its service, is the account's; another host there isn't, nor another service's.
#[test]
fn an_ews_url_on_the_domain_above_the_addresss_is_taken() {
    let at = |host: &str| {
        let url = format!("https://{host}/EWS/Exchange.asmx");
        let server = serve(Data { ews_url_said: Some(url.clone()), ..Default::default() });
        let user = format!("{DOMAIN}\\{USER}");
        let acc = AccountConfig { email: "riley@eu.contoso.example".into(), ews: Some(crate::ews::AUTODISCOVER.into()), ..Default::default() };
        let trust = quatrelle_model::addr::trust::Trust::of(&acc, &[]);
        (crate::ews::autodiscover(&acc.email, &user, PASSWORD, Some(&server.url), &trust), url)
    };
    for own in ["mail.contoso.example", "owa.contoso.example", "exch01.eu.contoso.example"] {
        let (found, url) = at(own);
        assert_eq!(found.ok(), Some(url));
    }
    for other in ["vps123456.contoso.example", "caldav.contoso.example"] {
        let (found, _) = at(other);
        assert!(matches!(found, Err(NetError::Refused(_))), "{other}: {found:?}");
    }
}

/// A `RedirectAddr` to an address on a neighbour's domain isn't followed: its Autodiscover would
/// be asked with the password.
#[test]
fn a_redirect_addr_to_a_neighbour_is_not_followed() {
    let d = Data { redirect_addr: vec![("riley@contoso.example".into(), "riley@vps123456.hoster.example".into())], ..Default::default() };
    let server = serve(d);
    let r = ask(&server, &hosted());
    assert!(matches!(r, Err(NetError::Refused(_))), "{r:?}");
    assert_eq!(seen_on(&server.data, "vps123456.hoster.example"), 0);
}

/// A plain HTTP redirect of the Exchange server, or of Autodiscover, to a neighbour isn't
/// followed: neither has any of its requests sent on, with the password or without.
#[test]
fn an_exchange_servers_http_redirect_to_a_neighbour_is_not_followed() {
    const SERVER: &str = "ssl0.hoster.example";
    const NEIGHBOUR: &str = "vps123456.hoster.example";
    crate::stream::test_loopback(&[SERVER, NEIGHBOUR]);
    let there = serve(Data::default());
    let to = there.url.replace("127.0.0.1", NEIGHBOUR);
    for basic in [true, false] {
        let server = serve(Data { redirect_302: Some(to.clone()), basic, ..Default::default() });
        let url = server.url.replace("127.0.0.1", SERVER);
        let user = format!("{DOMAIN}\\{USER}");
        assert!(crate::ews::Client::connect_as(&url, &user, PASSWORD, "riley@contoso.example", None).is_err());
        assert!(crate::ews::autodiscover("riley@contoso.example", &user, PASSWORD, Some(&url), &hosted()).is_err());
        assert!(seen_on(&server.data, SERVER) >= 2, "both asked");
    }
    assert!(there.data.lock().unwrap().hosts.is_empty(), "nothing went to the neighbour");
}

/// An address of a domain that takes the connection and never answers: its Autodiscover address.
/// Its connections are held open (closed, they'd be an answer).
fn mute() -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}/autodiscover/autodiscover.xml", l.local_addr().unwrap().port());
    std::thread::spawn(move || {
        let mut held = Vec::new();
        for s in l.incoming().flatten() {
            held.push(s);
        }
    });
    url
}

/// The first address takes the connection and never answers (as a host whose packets are lost):
/// the next one is asked within seconds, where a whole connection's delays were waited for. What
/// each try took is in the log, with nothing of the account in it.
#[test]
fn an_address_that_never_answers_is_left_within_seconds() {
    let server = serve(Data::default());
    let email = "mute-first@contoso.example";
    crate::ews::TEST_BASES.lock().unwrap().push((email.into(), vec![mute(), server.url.clone()]));
    let log = crate::fakes::logs::tap(|l| l.starts_with("autodiscover: address "));
    let (done, came) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let r = crate::ews::autodiscover(email, &format!("{DOMAIN}\\{USER}"), PASSWORD, None, &trusting(&["127.0.0.1"]));
        let _ = done.send(r);
    });
    let found = came.recv_timeout(std::time::Duration::from_secs(12)).expect("still waiting on the address that never answers");
    assert_eq!(found.unwrap(), server.url);
    let lines = log.lines();
    assert!(lines.iter().any(|l| l.starts_with("autodiscover: address 1 of 2: no answer in time, ") && l.ends_with(" s")), "{lines:?}");
    assert!(lines.iter().any(|l| l.starts_with("autodiscover: address 2 of 2: ")), "{lines:?}");
    for told in [email, "contoso", USER, DOMAIN, "127.0.0.1"] {
        assert!(!lines.iter().any(|l| l.contains(told)), "{told}: {lines:?}");
    }
}

/// The delay is for the first word of an answer: an address slow over the sign-in that follows
/// (a loaded server) isn't cut off, though another could be asked after it.
#[test]
fn an_address_that_answers_has_the_usual_delays_for_the_rest() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}/autodiscover/autodiscover.xml", l.local_addr().unwrap().port());
    std::thread::spawn(move || {
        let ews = "https://mail.contoso.example/EWS/Exchange.asmx";
        let found = format!(
            "<Autodiscover><Response><Account><Protocol><Type>EXPR</Type><EwsUrl>{ews}</EwsUrl></Protocol></Account></Response></Autodiscover>"
        );
        let Ok((mut s, _)) = l.accept() else { return };
        let mut buf = [0u8; 8192];
        let _ = std::io::Read::read(&mut s, &mut buf);
        let _ = std::io::Write::write_all(&mut s, b"HTTP/1.1 401 X\r\nWWW-Authenticate: Basic realm=\"x\"\r\nContent-Length: 0\r\n\r\n");
        let _ = std::io::Read::read(&mut s, &mut buf);
        std::thread::sleep(crate::ews::FIRST_ANSWER + std::time::Duration::from_millis(500));
        let _ = std::io::Write::write_all(&mut s, format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{found}", found.len()).as_bytes());
    });
    let email = "slow-sign-in@contoso.example";
    crate::ews::TEST_BASES.lock().unwrap().push((email.into(), vec![url, "http://127.0.0.1:1/autodiscover/autodiscover.xml".into()]));
    let found = crate::ews::autodiscover(email, &format!("{DOMAIN}\\{USER}"), PASSWORD, None, &trusting(&[]));
    assert_eq!(found.unwrap(), "https://mail.contoso.example/EWS/Exchange.asmx");
}
