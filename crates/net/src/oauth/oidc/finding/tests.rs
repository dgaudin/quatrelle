// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The search for an organisation's sign-in page, against a mail server that announces one: what
//! it finds, whom it asks and with what, and each hostile answer, which finds nothing.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use super::*;
use crate::ews::TEST_BASES;
use crate::fakes::fake_oidc::announcing::{Announced, BASIC, Doc, Front, SERVERS_CLIENT_ID, bearer, document};
use crate::fakes::logs::tap;

/// The issuer the mail servers here announce, never asked anything by a search.
const ISSUER: &str = "https://auth.example.org/realms/exemple";
/// The names the mail server is reached under; each serves on this computer.
const FRONT: &str = "autodiscover.page.example.org";
const MAIL: &str = "mail.page.example.org";
/// One on another site.
const ELSEWHERE: &str = "mail.page.example.net";

/// An address of its own for each search: where the search asks about it is set by address.
fn address() -> String {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    format!("ana{}@page.example.org", NEXT.fetch_add(1, Ordering::Relaxed))
}

/// The authority of a mail server on `port`, as its challenge says it.
fn authority(port: u16) -> String {
    format!("http://{MAIL}:{port}/adfs")
}

/// A mail server that announces its own authority, whose document is `doc`.
fn announces(doc: Doc) -> Front {
    Front::start(|port| Announced::new(vec![bearer(&format!("{}/oauth2/authorize", authority(port))), BASIC.into()], doc))
}

/// The issuer a search finds for an address whose Autodiscover hosts are these servers', in turn.
fn search(fronts: &[&Front], within: Duration) -> Option<String> {
    searched(fronts, within).map(|p| p.issuer)
}

fn searched(fronts: &[&Front], within: Duration) -> Option<Found> {
    crate::stream::test_loopback(&[FRONT, MAIL, ELSEWHERE]);
    let email = address();
    let urls = fronts.iter().map(|f| f.autodiscover(FRONT)).collect();
    TEST_BASES.lock().unwrap().push((email.clone(), urls));
    find_page_within(&email, &|| true, within)
}

fn find(front: &Front) -> Option<String> {
    search(&[front], Duration::from_secs(10))
}

/// The challenges in either order, in one header or two, `Bearer` alone; the authority's
/// address with and without `v2.0`, with and without a last slash.
#[test]
fn the_page_is_found_from_the_challenge() {
    for (what, end) in [
        ("plain", "/oauth2/authorize"),
        ("a last slash", "/oauth2/authorize/"),
        ("v2.0", "/oauth2/v2.0/authorize"),
        ("v2.0, a last slash", "/oauth2/v2.0/authorize/"),
    ] {
        for order in 0..4 {
            let front = Front::start(|port| {
                let page = bearer(&format!("{}{end}", authority(port)));
                let challenges = match order {
                    0 => vec![page, BASIC.into()],
                    1 => vec![BASIC.into(), page],
                    2 => vec![format!("{BASIC}, {page}")],
                    _ => vec![page],
                };
                Announced::new(challenges, document(ISSUER))
            });
            assert_eq!(find(&front).as_deref(), Some(ISSUER), "{what}, order {order}");
            assert_eq!(front.documents(), ["/adfs/.well-known/openid-configuration"], "{what}, order {order}: one document, the authority's");
        }
    }
}

/// Whether the server takes a password too is told with its page: any sign-in a password makes,
/// however it's written; one Quatrelle doesn't know isn't.
#[test]
fn a_page_says_whether_a_password_is_taken_too() {
    for (beside, password) in [
        (vec![], false),
        (vec!["NTLM"], true),
        (vec!["negotiate"], true),
        (vec!["NTLM", "Negotiate"], true),
        (vec![BASIC], true),
        (vec!["Digest realm=\"mail\""], false),
    ] {
        let front = Front::start(|port| {
            let mut all = vec![bearer(&format!("{}/oauth2/authorize", authority(port)))];
            all.extend(beside.iter().map(ToString::to_string));
            Announced::new(all, document(ISSUER))
        });
        assert_eq!(searched(&[&front], Duration::from_secs(10)), Some(Found { issuer: ISSUER.into(), password }), "{beside:?}");
    }
}

/// `Basic` alone announces no page, and nothing more is asked; nor does an answer that isn't a
/// `401`, whatever it says.
#[test]
fn a_server_that_announces_no_page_has_none() {
    let front = Front::start(|_| Announced::new(vec![BASIC.into()], document(ISSUER)));
    let page = announces(document(ISSUER));
    assert_eq!(search(&[&front, &page], Duration::from_secs(10)), None);
    assert_eq!(front.seen().len(), 1);
    assert!(page.seen().is_empty(), "the domain's Exchange server answered: its word stands");
    let front = Front::start(|port| Announced {
        status: 200,
        ..Announced::new(vec![bearer(&format!("{}/oauth2/authorize", authority(port)))], document(ISSUER))
    });
    assert_eq!(find(&front), None);
    assert_eq!(front.documents(), [""; 0]);
}

/// The domain's second host is asked when the first isn't an Exchange server or doesn't answer.
#[test]
fn the_second_host_is_asked_when_the_first_says_nothing() {
    let site = Front::start(|_| Announced { status: 404, ..Announced::new(vec![], Doc::Status(404)) });
    let page = announces(document(ISSUER));
    assert_eq!(search(&[&site, &page], Duration::from_secs(10)).as_deref(), Some(ISSUER));
}

/// An issuer on the address's domain or on another is found alike (the window says which).
#[test]
fn an_issuer_on_another_domain_is_found_too() {
    for issuer in
        [ISSUER, "https://login.example.net/realms/exemple", "https://login.example.net:8443", "https://auth.xn--exmple-cua.example/realms/exemple"]
    {
        assert_eq!(find(&announces(document(issuer))).as_deref(), Some(issuer));
    }
}

/// No request of a search carries a credential, a cookie, or the person's address; and
/// at most three hosts are asked.
#[test]
fn a_search_says_neither_who_asks_nor_any_credential() {
    let site = Front::start(|_| Announced { status: 404, ..Announced::new(vec![], Doc::Status(404)) });
    let page = announces(document(ISSUER));
    assert_eq!(search(&[&site, &page], Duration::from_secs(10)).as_deref(), Some(ISSUER));
    let seen: Vec<String> = site.seen().into_iter().chain(page.seen()).collect();
    assert_eq!(seen.len(), 3, "{seen:?}");
    for request in &seen {
        let low = request.to_ascii_lowercase();
        for carried in ["authorization", "cookie", "ana", "@", "login_hint"] {
            assert!(!low.contains(carried), "{carried} in {request}");
        }
        assert!(
            low.starts_with("post /autodiscover/autodiscover.xml ") || low.starts_with("get /adfs/.well-known/openid-configuration "),
            "{request}"
        );
    }
    assert!(site.hosts().len() + page.hosts().len() <= 3);
}

/// Each hostile announcement finds nothing, and its authority is never asked: over
/// http, relative, without what makes it an authority, with a user name, with what two programs
/// read two ways, on another site, this computer, an address in figures.
#[test]
fn a_hostile_authority_is_never_asked() {
    // Reached in the clear, though nothing says a test may: on this thread the name leads here.
    crate::stream::resolve_in_test("plain.page.example.org", &[std::net::IpAddr::from([127, 0, 0, 1])]);
    let port_of = |port: u16| -> Vec<(&'static str, String)> {
        vec![
            ("http", format!("http://plain.page.example.org:{port}/adfs/oauth2/authorize")),
            ("relative", "/adfs/oauth2/authorize".into()),
            ("without a scheme", format!("//{MAIL}:{port}/adfs/oauth2/authorize")),
            ("not an authority", format!("http://{MAIL}:{port}/adfs")),
            ("a user name", format!("http://ana@{MAIL}:{port}/adfs/oauth2/authorize")),
            ("a backslash", format!("http://{MAIL}:{port}\\.example.net/adfs/oauth2/authorize")),
            ("a query", format!("http://{MAIL}:{port}/adfs/oauth2/authorize?next=/oauth2/authorize")),
            ("parent folders", format!("http://{MAIL}:{port}/adfs/../autodiscover/oauth2/authorize")),
            ("dots after a name", format!("http://{MAIL}:{port}/adfs..../oauth2/authorize")),
            ("a space", format!("http://{MAIL}:{port}/ad fs/oauth2/authorize")),
            ("another site", format!("http://{ELSEWHERE}:{port}/adfs/oauth2/authorize")),
            ("this computer", format!("http://localhost:{port}/adfs/oauth2/authorize")),
            ("this computer in figures", format!("http://127.0.0.1:{port}/adfs/oauth2/authorize")),
            ("empty", String::new()),
            ("too long", format!("http://{MAIL}:{port}/{}/oauth2/authorize", "a".repeat(1100))),
        ]
    };
    let mut taken = Vec::new();
    for i in 0..port_of(0).len() {
        let mut what = "";
        let front = Front::start(|port| {
            let (said, uri) = port_of(port).remove(i);
            what = said;
            Announced::new(vec![bearer(&uri), BASIC.into()], document(ISSUER))
        });
        if find(&front).is_some() || !front.documents().is_empty() {
            taken.push(what);
        }
    }
    assert!(taken.is_empty(), "taken, or asked for their document: {taken:?}");
}

/// What the `sign_in_page` fuzz target found (its seed `dots`): a name ending in dots was asked
/// for as it is, which a Windows server reads without them, and another as written. Any dot that
/// isn't inside a name is refused; one that is stays.
#[test]
fn a_path_two_servers_read_two_ways_is_no_authority() {
    let found = include_str!("../../../../../../fuzz/seeds/sign_in_page/dots");
    let uri = found.split('\u{c}').next().unwrap_or_default();
    assert!(uri.starts_with("https://example.org/adfs....") && uri.ends_with("/oauth2/authorize"), "the input as it was found");
    let of = |uri: &str| authority_of(uri, "example.org", &["example.org".to_string()]);
    assert_eq!(of(uri), None);
    for path in ["/.", "/..", "/...", "/adfs.", "/adfs..", "/a..b", "/../adfs", "/adfs/./x", "/adfs./x"] {
        assert_eq!(of(&format!("https://example.org{path}/oauth2/authorize")), None, "{path}");
    }
    for path in ["", "/adfs", "/adfs-3.0", "/a.b/c_d~e"] {
        assert_eq!(of(&format!("https://example.org{path}/oauth2/authorize")), Some(format!("https://example.org{path}")), "{path}");
    }
}

/// Two pages announced, in two challenges or in one, are none; the same one said twice is one.
#[test]
fn two_pages_announced_are_none() {
    let ways: [(&str, fn(String, String) -> Vec<String>); 3] = [
        ("two challenges", |a, b| vec![bearer(&a), bearer(&b)]),
        ("one header", |a, b| vec![format!("{}, {BASIC}, {}", bearer(&a), bearer(&b))]),
        ("one challenge", |a, b| vec![format!("Bearer authorization_uri=\"{a}\", authorization_uri=\"{b}\"")]),
    ];
    for (what, way) in ways {
        let front = Front::start(|port| {
            let one = format!("{}/oauth2/authorize", authority(port));
            let other = format!("http://{MAIL}:{port}/other/oauth2/authorize");
            Announced::new(way(one, other), document(ISSUER))
        });
        assert_eq!(find(&front), None, "{what}");
        assert_eq!(front.documents(), [""; 0], "{what}");
        let front = Front::start(|port| {
            let one = format!("{}/oauth2/authorize", authority(port));
            Announced::new(way(one.clone(), one), document(ISSUER))
        });
        assert_eq!(find(&front).as_deref(), Some(ISSUER), "{what}, the same twice");
    }
}

/// A document that is too big, unreadable, or says no issuer that can be one, finds
/// nothing: over http, with a user name, not a name, this computer, not ASCII, Microsoft's.
#[test]
fn a_hostile_document_finds_nothing() {
    let big = format!("{{\"issuer\": \"{ISSUER}\", \"pad\": \"{}\"}}", "a".repeat(70 * 1024));
    let mut taken = Vec::new();
    for (what, doc) in [
        ("too big", Doc::Says(big)),
        ("not JSON", Doc::Says("<html>Sign in</html>".into())),
        ("not an object", Doc::Says(format!("\"{ISSUER}\""))),
        ("without an issuer", Doc::Says("{\"authorization_endpoint\": \"https://auth.example.org/auth\"}".into())),
        ("an issuer that is no text", Doc::Says(format!("{{\"issuer\": [\"{ISSUER}\"]}}"))),
        ("not found", Doc::Status(404)),
        ("an error", Doc::Status(500)),
    ] {
        if find(&announces(doc)).is_some() {
            taken.push(what);
        }
    }
    for issuer in [
        "",
        "http://auth.example.org/realms/exemple",
        "https://ana@auth.example.org/realms/exemple",
        "https://auth.example.org:secret@login.example.net/realms/exemple",
        "https://auth.example.org\\.example.net/realms/exemple",
        "https://auth.example.org/realms/exemple?next=1",
        "https://auth.example.org/realms/\u{202e}exemple",
        "https://auth.example.org/realms/ex emple",
        "https://auth.ex\u{430}mple.example/realms/exemple",
        "https://localhost/realms/exemple",
        "https://192.0.2.7/realms/exemple",
        "https://[::1]/realms/exemple",
        "https://0x7f.1/realms/exemple",
        "https://login.microsoftonline.com/common/v2.0",
        "https://sts.windows.net/11111111-2222-3333-4444-555555555555",
        "ftp://auth.example.org/realms/exemple",
        // One slash too many to be kept with an account as it is said: signing in there would fail.
        "https://auth.example.org/realms/exemple/",
    ] {
        if find(&announces(document(issuer))).is_some() {
            taken.push(issuer);
        }
    }
    assert!(taken.is_empty(), "{taken:?}");
}

/// A redirect is never followed, from the mail server or from its authority.
#[test]
fn a_redirect_is_never_followed() {
    let other = announces(document(ISSUER));
    let to = format!("{}/.well-known/openid-configuration", other.autodiscover(ELSEWHERE).replace("/autodiscover/autodiscover.xml", "/adfs"));
    let front = announces(Doc::To(to));
    assert_eq!(find(&front), None);
    assert_eq!(front.documents().len(), 1);
    let away = other.autodiscover(ELSEWHERE);
    let front = Front::start(|_| Announced { moved: Some(away), ..Announced::new(vec![], Doc::Status(404)) });
    assert_eq!(find(&front), None);
    assert!(other.seen().is_empty(), "{:?}", other.seen());
}

/// A server whose certificate no authority vouches for, or is made out to another name, is asked
/// nothing: the connection ends there, and not a word of the question goes.
#[test]
fn a_certificate_that_doesnt_check_finds_nothing() {
    use crate::stream::trust::test_certs::{server, server_key};
    const NAMES: [&str; 2] = ["unknown.tls.example.org", "misnamed.tls.example.org"];
    crate::stream::test_loopback(&NAMES);
    // The second's authority is known; its name still isn't the certificate's.
    crate::stream::TEST_CA_FOR.lock().unwrap().push(NAMES[1].to_string());
    let config = rustls::ServerConfig::builder_with_provider(crate::stream::kx::provider())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![server()], server_key())
        .unwrap();
    let config = std::sync::Arc::new(config);
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let (said, heard) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for mut sock in l.incoming().map_while(Result::ok) {
            let mut conn = rustls::ServerConnection::new(config.clone()).unwrap();
            while conn.is_handshaking() && conn.complete_io(&mut sock).is_ok() {}
            let _ = said.send(!conn.is_handshaking());
        }
    });
    for name in NAMES {
        let (email, url) = (address(), format!("https://{name}:{port}/autodiscover/autodiscover.xml"));
        TEST_BASES.lock().unwrap().push((email.clone(), vec![url.clone()]));
        assert_eq!(find_page_within(&email, &|| true, Duration::from_secs(10)), None, "{name}");
        assert_eq!(heard.recv_timeout(Duration::from_secs(10)), Ok(false), "{name}: reached, and its certificate taken");
        // What stopped it is the certificate, not the server.
        let e = send_within_unfollowed(&Request::get(&url, 1000), Duration::from_secs(10)).unwrap_err();
        assert!(matches!(&e, crate::NetError::Tls(m) if m.contains("certificate")), "{name}: {e}");
        let _ = heard.recv_timeout(Duration::from_secs(10));
    }
}

/// A document that comes a byte at a time is given up when the search's time is.
#[test]
fn a_search_ends_with_its_time() {
    let front = announces(Doc::Trickles);
    let began = Instant::now();
    let (done, came) = std::sync::mpsc::channel();
    std::thread::spawn(move || drop(done.send(search(&[&front], Duration::from_secs(1)))));
    assert_eq!(came.recv_timeout(Duration::from_secs(8)), Ok(None), "the search still waits on the trickle");
    assert!(began.elapsed() < Duration::from_secs(4), "{:?}", began.elapsed());
    assert_eq!(SEARCH_DEADLINE, Duration::from_secs(15));
}

/// Another address typed: what is left to ask for the one before isn't asked.
#[test]
fn a_search_left_asks_nothing_more() {
    crate::stream::test_loopback(&[FRONT, MAIL]);
    let front = announces(document(ISSUER));
    let email = address();
    TEST_BASES.lock().unwrap().push((email.clone(), vec![front.autodiscover(FRONT)]));
    let asked = AtomicUsize::new(0);
    assert_eq!(find_page_within(&email, &|| asked.fetch_add(1, Ordering::Relaxed) == 0, Duration::from_secs(10)), None);
    assert_eq!(front.seen().len(), 1, "its document was asked for: {:?}", front.seen());
    assert_eq!(find_page_within("no address", &|| true, Duration::from_secs(10)), None);
}

/// An authority at Microsoft is never asked: those accounts go through Graph. On a
/// domain that isn't Microsoft's it would be off the address's site as well; here the address is
/// on the very site.
#[test]
fn an_authority_at_microsoft_finds_nothing() {
    for uri in ["https://login.windows.net/common/oauth2/authorize", "https://login.microsoftonline.com/common/oauth2/v2.0/authorize"] {
        let said = [bearer(uri)];
        assert_eq!(authority_announced(&said), Some(uri.to_string()));
        for domain in ["page.example.org", "windows.net", "microsoftonline.com"] {
            assert_eq!(authority_of(uri, domain, &[]), None, "{uri} for {domain}");
        }
    }
}

/// The log names the page's host, and nothing of whom it was looked for.
#[test]
fn the_log_names_the_page_and_nobody() {
    let lines = tap(|l| l.contains("sign-in page") || l.contains("page.example.org") || l.contains(SERVERS_CLIENT_ID));
    let front = announces(document("https://auth.logged.example.org/realms/exemple"));
    assert!(find(&front).is_some());
    let said = lines.lines();
    assert!(said.iter().any(|l| l.contains("auth.logged.example.org")), "{said:?}");
    assert!(!said.iter().any(|l| l.contains("@page.example.org") || l.contains(SERVERS_CLIENT_ID) || l.contains("realms")), "{said:?}");
}
