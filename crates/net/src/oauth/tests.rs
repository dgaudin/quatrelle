// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The OAuth sign-in's tests.

use super::*;

#[cfg(target_os = "linux")]
mod secrets;

/// A provider whose endpoints are local test servers.
pub(crate) fn local(token_url: &str) -> Provider {
    Provider {
        id: "test".into(),
        name: "Test".into(),
        auth_url: "http://127.0.0.1:9/auth".into(),
        token_url: token_url.into(),
        scope: "mail".into(),
        client_id: "quatrelle-test".into(),
        client_secret: None,
    }
}

#[test]
fn pkce_and_helpers() {
    let (v, c) = pkce().unwrap();
    assert!(v.len() >= 43 && !v.contains(['+', '/', '=']));
    assert_eq!(c, b64url(ring::digest::digest(&ring::digest::SHA256, v.as_bytes()).as_ref()));
    // RFC 7636 appendix B.
    assert_eq!(
        b64url(ring::digest::digest(&ring::digest::SHA256, b"dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk").as_ref()),
        "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
    );
    assert_eq!(*xoauth2("a@b.c", "tok"), crate::imap::base64(b"user=a@b.c\x01auth=Bearer tok\x01\x01"));
    assert_eq!(query_params("/?code=4%2F0A&state=s+1"), vec![("code".to_string(), "4/0A".to_string()), ("state".into(), "s 1".into())]);
    assert_eq!(provider_for_host("IMAP.gmail.com"), Some("google"));
    assert_eq!(provider_for_host("outlook.office365.com"), Some("microsoft"));
    assert_eq!(provider_for_host("mail.example.org"), None);
    assert!(provider("nope").is_none());
    // Who signed in, from an ID token's claims.
    let token = |claims: &str| format!("e30.{}.sig", b64url(claims.as_bytes()));
    assert_eq!(
        id_token_user(&token(r#"{"preferred_username":"Zoe@Live.example","email":"zoe@outlook.example"}"#)).as_deref(),
        Some("zoe@outlook.example")
    );
    assert_eq!(id_token_user(&token(r#"{"preferred_username":"zoe@live.example"}"#)).as_deref(), Some("zoe@live.example"));
    assert_eq!(id_token_user(&token(r#"{"name":"Zoe"}"#)), None);
    for junk in ["", "a", "a.b.c", "a.!!!.c", "a.e30"] {
        assert_eq!(id_token_user(junk), None, "{junk}");
    }
}

/// An organisation's own Microsoft registration goes with the account: its client id, at
/// its tenant, in place of the built-in one and `common`; Graph asks for the shared
/// mailboxes' permissions too. A tenant or client id that couldn't be one is ignored.
#[test]
fn an_account_brings_its_own_microsoft_registration() {
    let mut a = quatrelle_model::AccountConfig::guess("zoe@contoso.example");
    a.oauth = Some("microsoft".into());
    a.oauth_client_id = Some(" 11111111-2222-3333-4444-555555555555 ".into());
    a.oauth_tenant = Some("contoso.onmicrosoft.com".into());
    let p = provider_for_account(&a).unwrap();
    assert_eq!(p.client_id, "11111111-2222-3333-4444-555555555555");
    assert_eq!(p.auth_url, "https://login.microsoftonline.com/contoso.onmicrosoft.com/oauth2/v2.0/authorize");
    assert_eq!(p.token_url, "https://login.microsoftonline.com/contoso.onmicrosoft.com/oauth2/v2.0/token");
    assert!(p.scope.contains("IMAP.AccessAsUser.All") && p.client_secret.is_none());
    a.graph = Some(quatrelle_model::GRAPH_URL.into());
    let p = provider_for_account(&a).unwrap();
    for s in ["Mail.ReadWrite ", "Mail.ReadWrite.Shared", "Mail.Send ", "Mail.Send.Shared", "Calendars.ReadWrite.Shared", "offline_access"] {
        assert!(p.scope.contains(s), "{s}: {}", p.scope);
    }
    a.oauth_tenant = Some("not a tenant".into());
    assert!(provider_for_account(&a).unwrap().auth_url.contains("/common/"), "a tenant that couldn't be one: common");
    a.oauth_client_id = Some("not a client id!".into());
    assert_eq!(provider_for_account(&a).is_some(), provider("microsoft").is_some(), "a client id that couldn't be one: the built-in");
    a.oauth = Some("google".into());
    assert_eq!(provider_for_account(&a).is_some(), provider("google").is_some(), "Google takes no registration from the account");
}

/// Teams signs in with the organisation's own registration, at its tenant, for Teams'
/// Graph permissions (the id stays `microsoft`: the ID token is asked for too).
#[test]
fn teams_provider_signs_in_at_the_tenant_with_teams_scopes() {
    let p = teams_provider("11111111-2222-3333-4444-555555555555", "contoso.onmicrosoft.com", false).unwrap();
    assert_eq!(p.auth_url, "https://login.microsoftonline.com/contoso.onmicrosoft.com/oauth2/v2.0/authorize");
    assert_eq!(p.token_url, "https://login.microsoftonline.com/contoso.onmicrosoft.com/oauth2/v2.0/token");
    assert_eq!(p.scope, TEAMS_SCOPE);
    assert_eq!(p.client_secret, None);
    assert_eq!(p.id, "microsoft");
    assert_eq!(p.name, "Microsoft Teams");
    assert_eq!(p.client_id, "11111111-2222-3333-4444-555555555555");
    assert_eq!(identity_scope(&p), " openid email");
    // Surrounding blanks (a pasted value) are not part of the id.
    assert!(teams_provider(" 11111111-2222-3333-4444-555555555555 ", " contoso.com ", false).unwrap().auth_url.contains("/contoso.com/"));
}

#[test]
fn teams_provider_refuses_what_cant_be_an_id() {
    let valid = "11111111-2222-3333-4444-555555555555";
    assert_eq!(teams_provider("not a guid", "contoso.com", false), None);
    assert_eq!(teams_provider(valid, "a/b", false), None);
    assert_eq!(teams_provider(valid, "", false), None);
}

/// The permission to make Teams meetings is asked for apart, only when the user wants meetings:
/// never part of the chats' own permissions, which a refresh token without it would otherwise
/// fail every request of until a new sign-in.
#[test]
fn the_meetings_permission_is_asked_only_when_wanted() {
    let (id, tenant) = ("11111111-2222-3333-4444-555555555555", "contoso.onmicrosoft.com");
    assert!(!TEAMS_SCOPE.contains("OnlineMeetings"), "{TEAMS_SCOPE}");
    assert_eq!(teams_provider(id, tenant, false).unwrap().scope, TEAMS_SCOPE);
    let wide = teams_provider(id, tenant, true).unwrap();
    assert_eq!(wide.scope, format!("{TEAMS_SCOPE} https://graph.microsoft.com/OnlineMeetings.ReadWrite"));
    assert_eq!(TEAMS_MEETINGS_SCOPE, "https://graph.microsoft.com/OnlineMeetings.ReadWrite");
    // Everything else is the chats' sign-in, unchanged.
    assert_eq!(Provider { scope: TEAMS_SCOPE.into(), ..wide }, teams_provider(id, tenant, false).unwrap());
    assert_eq!(teams_provider("not a guid", tenant, true), None, "ids that can't be ones: refused all the same");
}

#[test]
fn id_token_claim_reads_tid_and_survives_junk() {
    let token = |claims: &str| format!("e30.{}.sig", b64url(claims.as_bytes()));
    let t = token(r#"{"tid":"t-1","email":"a@b.example"}"#);
    assert_eq!(id_token_claim(&t, "tid").as_deref(), Some("t-1"));
    assert_eq!(id_token_claim(&t, "email").as_deref(), Some("a@b.example"));
    assert_eq!(id_token_claim(&t, "oid"), None);
    assert_eq!(id_token_claim(&token(r#"{"tid":42}"#), "tid"), None, "a number is not a string claim");
    assert_eq!(id_token_claim(&token(r#"[1,2]"#), "tid"), None, "a payload that isn't an object");
    for junk in ["", "x", "a.b.c", "a.!!!.c", "a.e30"] {
        assert_eq!(id_token_claim(junk, "tid"), None, "{junk}");
    }
}

#[test]
fn browser_sign_in_then_refresh() {
    let json = |status: &str, body: &str| {
        format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).into_bytes()
    };
    let (base, seen) = crate::http::tests::serve(vec![
        json(
            "200 OK",
            &format!(
                r#"{{"access_token":"good-token","refresh_token":"r1","expires_in":3600,"id_token":"e30.{}.sig"}}"#,
                b64url(br#"{"tid":"tenant-1","email":"zoe@x.example"}"#)
            ),
        ),
        json("200 OK", r#"{"access_token":"fresh","expires_in":3600}"#),
        json("400 Bad Request", r#"{"error":"invalid_grant"}"#),
    ]);
    let p = local(&format!("{base}/token"));
    // The "browser": follow the redirect with a code, after a stray request.
    let mut opened = String::new();
    let mut browser = |url: &str| -> std::result::Result<(), String> {
        opened = url.to_string();
        let params = query_params(url);
        let get = |k: &str| params.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap_or_default();
        let redirect = get("redirect_uri");
        let state = get("state");
        std::thread::spawn(move || {
            let _ = crate::http::get(&format!("{redirect}favicon.ico"), 100);
            let _ = crate::http::get(&format!("{redirect}?code=the-code&state={state}"), 10_000);
        });
        Ok(())
    };
    let t = authorize(&p, "zoe@x.example", &mut browser, Duration::from_secs(10)).unwrap();
    assert_eq!((&**clear(&t.access), t.refresh.as_ref().map(clear).as_deref().map(String::as_str)), ("good-token", Some("r1")));
    // The tenant and the address come from the ID token (the refresh below carries none).
    assert_eq!((t.tenant.as_deref(), t.user.as_deref()), (Some("tenant-1"), Some("zoe@x.example")));
    assert!(opened.contains("code_challenge_method=S256") && opened.contains("login_hint=zoe%40x.example"), "{opened}");
    let t = refresh(&p, "r1").unwrap();
    // Expiry is wall-clock time (it goes on while the computer sleeps), a minute early.
    assert!((now_unix() + 3500..=now_unix() + 3540).contains(&t.expires_at), "{}", t.expires_at);
    assert!(!t.expired() && Tokens { expires_at: now_unix() - 1, ..t.clone() }.expired());
    assert_eq!((&**clear(&t.access), t.refresh, t.tenant), ("fresh", None, None));
    assert!(matches!(refresh(&p, "revoked"), Err(NetError::Auth(m)) if m.contains("invalid_grant")));
    let seen = seen.join().unwrap();
    assert!(
        seen[0].contains("grant_type=authorization_code") && seen[0].contains("code=the-code") && seen[0].contains("code_verifier="),
        "{}",
        seen[0]
    );
    assert!(seen[1].contains("grant_type=refresh_token&refresh_token=r1"));
    // Both ask for the permissions again (a Microsoft token for IMAP alone can't send).
    assert!(seen[0].contains("scope=mail") && seen[1].contains("scope=mail"), "{}", seen[1]);
    // A denied sign-in is an error, not a hang.
    let mut deny = |url: &str| -> std::result::Result<(), String> {
        let params = query_params(url);
        let get = |k: &str| params.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap_or_default();
        let (redirect, state) = (get("redirect_uri"), get("state"));
        std::thread::spawn(move || {
            let _ = crate::http::get(&format!("{redirect}?error=access_denied&state={state}"), 10_000);
        });
        Ok(())
    };
    assert!(matches!(authorize(&p, "", &mut deny, Duration::from_secs(10)), Err(NetError::Auth(m)) if m.contains("access_denied")));
}

/// Final review I3: the sign-in service busy or failing (429, 5xx, `temporarily_unavailable`,
/// `server_error`) is the connection's failure, tried again: never a refusal that asks to sign
/// in again.
#[test]
fn a_sign_in_service_busy_or_failing_is_not_a_refusal() {
    let json = |status: &str, kind: &str, body: &str| {
        format!("HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\r\n{body}", body.len()).into_bytes()
    };
    let (base, seen) = crate::http::tests::serve(vec![
        json("503 Service Unavailable", "application/json", r#"{"error":"temporarily_unavailable","error_description":"AADSTS90033: busy"}"#),
        json("500 Internal Server Error", "application/json", r#"{"error":"server_error"}"#),
        json("429 Too Many Requests", "application/json", r#"{"error":"invalid_request"}"#),
        json("400 Bad Request", "application/json", r#"{"error":"temporarily_unavailable"}"#),
        json("502 Bad Gateway", "text/html", "<html>down</html>"),
        json("200 OK", "application/json", r#"{"access_token":"fresh","expires_in":3600}"#),
    ]);
    let p = local(&format!("{base}/token"));
    for want in ["HTTP 503", "HTTP 500", "HTTP 429", "HTTP 400", "HTTP 502"] {
        match refresh(&p, "r1") {
            Err(NetError::Closed(m)) => assert_eq!(m, want),
            other => panic!("{want}: {other:?}"),
        }
    }
    assert_eq!(*clear(&refresh(&p, "r1").unwrap().access), "fresh", "then renewed");
    seen.join().unwrap();
}

/// The address a sign-in's redirect listens on, from the URL the browser is sent to.
fn listening_on(url: &str) -> String {
    let params = query_params(url);
    let redirect = params.iter().find(|(n, _)| n == "redirect_uri").map(|(_, v)| v.clone()).unwrap_or_default();
    redirect.trim_start_matches("http://").split('/').next().unwrap_or("").to_string()
}

/// A connection that sends nothing readable (a browser's early one) doesn't end the sign-in:
/// the redirect behind it still counts.
#[test]
fn a_connection_that_says_nothing_readable_is_skipped() {
    let (base, _seen) = crate::http::tests::serve(vec![
        b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 45\r\n\r\n{\"access_token\":\"good\",\"expires_in\":3600}      "
            .to_vec(),
    ]);
    let p = local(&format!("{base}/token"));
    let mut browser = |url: &str| -> std::result::Result<(), String> {
        let params = query_params(url);
        let get = |k: &str| params.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap_or_default();
        let (redirect, state, at) = (get("redirect_uri"), get("state"), listening_on(url));
        std::thread::spawn(move || {
            if let Ok(mut junk) = std::net::TcpStream::connect(&at) {
                let _ = junk.write_all(b"\xff\xfe\n");
            }
            let _ = crate::http::get(&format!("{redirect}?code=the-code&state={state}"), 10_000);
        });
        Ok(())
    };
    assert!(authorize(&p, "", &mut browser, Duration::from_secs(10)).is_ok());
}

/// Connections that stay silent can't hold the wait past its timeout.
#[test]
fn silent_connections_cannot_outlast_the_timeout() {
    let p = local("http://127.0.0.1:9/token");
    let held = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let keep = held.clone();
    let mut browser = move |url: &str| -> std::result::Result<(), String> {
        let at = listening_on(url);
        for _ in 0..3 {
            if let Ok(c) = std::net::TcpStream::connect(&at)
                && let Ok(mut h) = keep.lock()
            {
                h.push(c);
            }
        }
        Ok(())
    };
    let started = Instant::now();
    // A page never finished is a timeout, not the provider's refusal (which is Auth).
    assert!(matches!(authorize(&p, "", &mut browser, Duration::from_secs(1)), Err(NetError::Refused(m)) if m.contains("in time")));
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    drop(held);
}

#[test]
fn a_refused_redirect_keeps_its_aadsts_code_only() {
    // A tenant that forbids user consent: `access_denied`, the reason in the description,
    // which also names the account. The code is kept; Microsoft's words aren't.
    let p = local("http://127.0.0.1:9/token");
    let mut deny = |url: &str| -> std::result::Result<(), String> {
        let params = query_params(url);
        let get = |k: &str| params.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap_or_default();
        let (redirect, state) = (get("redirect_uri"), get("state"));
        std::thread::spawn(move || {
            let description = "AADSTS65004%3A+User+ana%40contoso.example+declined+to+consent+to+access+the+app.+Trace+ID%3A+x";
            let _ = crate::http::get(&format!("{redirect}?error=access_denied&error_description={description}&state={state}"), 10_000);
        });
        Ok(())
    };
    match authorize(&p, "", &mut deny, Duration::from_secs(10)) {
        Err(NetError::Auth(m)) => assert_eq!(m, format!("{} sign-in was cancelled (access_denied, AADSTS65004)", p.name)),
        other => panic!("{:?}", other.map(|t| t.access)),
    }
}

#[test]
fn webexs_token_request_carries_the_secret_and_no_scope() {
    let body = r#"{"access_token":"fresh","expires_in":3600}"#;
    let answer = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len());
    let (base, seen) = crate::http::tests::serve(vec![answer.into_bytes()]);
    let mut p = crate::webex::provider("C1", "s3").unwrap();
    p.token_url = format!("{base}/token");
    assert_eq!(*clear(&refresh(&p, "r1").unwrap().access), "fresh");
    let seen = seen.join().unwrap();
    assert!(seen[0].contains("client_secret=s3") && seen[0].contains("client_id=C1"), "{}", seen[0]);
    assert!(!seen[0].contains("scope"), "{}", seen[0]);
}

/// How long the tokens last is kept as it was said, though none is trusted beyond a day.
#[test]
fn the_lifetimes_said_are_kept() {
    let of = |body: &str| tokens_of_answer(200, body.as_bytes(), "Webex").unwrap();
    let t = of(r#"{"access_token":"a","expires_in":1209600,"refresh_token":"r","refresh_token_expires_in":7775999}"#);
    assert_eq!(t.said, Lifetimes { access: Some(1_209_600), refresh: Some(7_775_999) });
    assert!(t.expires_at <= now_unix() + 86_400);
    assert_eq!(of(r#"{"access_token":"a","expires_in":"soon"}"#).said, Lifetimes::default());
}

#[test]
fn the_browsers_error_is_the_pages_own() {
    let auth = |t: &str| NetError::Auth(t.into());
    assert_eq!(browser_error(&auth("Webex sign-in was cancelled (policy_denied)")), Some("policy_denied"));
    assert_eq!(browser_error(&auth("Webex sign-in was cancelled ()")), Some(""));
    assert_eq!(browser_error(&auth("Webex sign-in was cancelled (a (b) c)")), Some("a (b) c"));
    for other in [auth("Webex: refused"), auth("port 53683 is in use"), NetError::Refused("the sign-in wasn't finished in time".into())] {
        assert_eq!(browser_error(&other), None);
    }
}

/// Webex's client secret is a real one: a provider in a log or a panic doesn't show it.
#[test]
fn a_providers_debug_hides_its_secret() {
    let mut p = crate::webex::provider("C1", "s3").unwrap();
    let shown = format!("{p:?}");
    assert!(!shown.contains("s3"), "{shown}");
    assert!(shown.contains("webex") && shown.contains("C1") && shown.contains("client_secret: Some(\"<redacted>\")"), "{shown}");
    p.client_secret = None;
    assert!(format!("{p:?}").contains("client_secret: None"));
}

#[test]
fn sign_in_listens_on_the_port_asked_for() {
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut opened = String::new();
    // The address it hands the browser, and something there to answer: then no further.
    let mut browser = |url: &str| -> std::result::Result<(), String> {
        opened = url.to_string();
        std::net::TcpStream::connect(("127.0.0.1", port)).map_err(|e| e.to_string())?;
        Err("no browser here".into())
    };
    let r = authorize_on(&local("http://127.0.0.1:9/token"), port, "", None, &mut browser, Duration::from_secs(1));
    assert!(matches!(r, Err(NetError::Protocol(m)) if m.contains("no browser here")), "the listener was there");
    assert!(opened.contains(&format!("redirect_uri=http%3A%2F%2F127.0.0.1%3A{port}%2F")), "{opened}");
}

#[test]
fn a_port_in_use_says_so() {
    let held = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = held.local_addr().unwrap().port();
    let mut browser = |_: &str| -> std::result::Result<(), String> { panic!("nothing to open a browser for") };
    match authorize_on(&local("http://127.0.0.1:9/token"), port, "", None, &mut browser, Duration::from_secs(1)) {
        Err(NetError::Auth(m)) => assert_eq!(m, format!("port {port} is in use: a sign-in may still be waiting in the browser")),
        other => panic!("{:?}", other.map(|t| t.access)),
    }
}

/// A browser's request is read to the end of its headers before it is answered (they come in
/// more than one read): answered and closed with part of it unread, the connection can be reset
/// and the page lost. Headers that never end don't hold the answer back for good.
#[test]
fn a_request_is_read_to_the_end_of_its_headers() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let serve = |wait: Duration| {
        let listener = listener.try_clone().unwrap();
        std::thread::spawn(move || {
            let (sock, _) = listener.accept().unwrap();
            let line = request_line(&sock, wait);
            (&sock).write_all(b"answered").unwrap();
            line
        })
    };
    let server = serve(Duration::from_secs(30));
    let mut browser = TcpStream::connect(addr).unwrap();
    browser.write_all(b"GET /?code=c&state=s HTTP/1.1\r\nHost: 127.0.0.1\r\n").unwrap();
    // Nothing is answered while headers are still to come.
    browser.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
    let mut early = [0u8; 8];
    let e = browser.read(&mut early).unwrap_err();
    assert!(matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut), "{e}");
    // The rest, several reads long, its empty line split in two.
    browser.write_all(format!("Cookie: {}\r\n\r", "c".repeat(5000)).as_bytes()).unwrap();
    browser.write_all(b"\n").unwrap();
    browser.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let mut answer = String::new();
    browser.read_to_string(&mut answer).unwrap();
    assert_eq!(answer, "answered");
    assert_eq!(server.join().unwrap().as_deref(), Some("GET /?code=c&state=s HTTP/1.1\r"));
    // Headers with no end: the line still counts, at the cap or when the time is up.
    for (wait, headers) in [(Duration::from_secs(30), "h".repeat(REQUEST_MAX)), (Duration::from_millis(200), "Host: x\r\n".to_string())] {
        let server = serve(wait);
        let mut browser = TcpStream::connect(addr).unwrap();
        browser.write_all(format!("GET / HTTP/1.1\n{headers}").as_bytes()).unwrap();
        assert_eq!(server.join().unwrap().as_deref(), Some("GET / HTTP/1.1"));
    }
    // And a line that is too long, or never whole, is still no request.
    for sent in ["G".repeat(REQUEST_LINE_MAX + 2) + "\n\n", "GET /?code=c".to_string()] {
        let server = serve(Duration::from_millis(200));
        let mut browser = TcpStream::connect(addr).unwrap();
        let _ = browser.write_all(sent.as_bytes());
        assert_eq!(server.join().unwrap(), None);
    }
}

/// An account set to sign in through the fake's OpenID Connect issuer.
fn oidc_account(f: &crate::fakes::fake_oidc::FakeOidc) -> quatrelle_model::AccountConfig {
    use crate::fakes::fake_oidc::CLIENT;
    let mut a = quatrelle_model::AccountConfig::guess("ana@example.org");
    a.oauth = Some("oidc".into());
    a.oidc_issuer = Some(format!("{}/realms/demo", f.base));
    a.oidc_client_id = Some(CLIENT.into());
    a
}

/// A browser that opens the sign-in page and follows its redirect to the loopback, like the
/// system's.
fn browser() -> impl FnMut(&str) -> std::result::Result<(), String> {
    move |url: &str| -> std::result::Result<(), String> {
        let u = url.to_string();
        std::thread::spawn(move || {
            let _ = crate::http::get(&u, 64 * 1024);
        });
        Ok(())
    }
}

/// How many times the fake's authorization page was asked for.
fn authorizations(f: &crate::fakes::fake_oidc::FakeOidc) -> usize {
    f.seen().iter().filter(|l| *l == "GET /realms/demo/auth").count()
}

/// A refresh of an OIDC token asks for no scope at all (RFC 6749 §6: not one the sign-in
/// wasn't granted). The scenario: the sign-in fell back to non-lasting (`offline_access`
/// refused) yet still got a refresh token; the worker builds the provider as lasting, so
/// without the omission the refresh would ask for `offline_access` and a strict provider
/// would answer `invalid_scope`.
#[test]
fn a_refresh_of_an_oidc_token_asks_for_no_scope() {
    use crate::fakes::fake_oidc::{Knobs, start};
    let f = start(Knobs { refuse_offline: Some("invalid_scope"), refuse_refresh_offline: true, ..Default::default() });
    let acc = oidc_account(&f);
    let mut b = browser();
    let s = oidc::oidc_sign_in(&acc, &mut b, Duration::from_secs(20)).unwrap();
    assert!(!s.lasting, "the fallback sign-in after the refusal");
    let kept = s.tokens.refresh.clone().expect("the fake hands a refresh token even so");
    // The refresh, with the provider built as the worker builds it for a connection (lasting):
    // no scope may go, so the strict fake accepts it.
    let d = oidc::discover(&format!("{}/realms/demo", f.base)).unwrap();
    let p = oidc::oidc_provider(&d, crate::fakes::fake_oidc::CLIENT, true);
    let t = refresh(&p, &clear(&kept)).expect("accepted: no scope asked, no invalid_scope");
    assert!(!t.access.is_empty() && t.access != s.tokens.access, "a fresh access token");
}

#[test]
fn an_oidc_sign_in_keeps_a_lasting_refresh_token() {
    use crate::fakes::fake_oidc::{Knobs, start};
    let f = start(Knobs::default());
    let acc = oidc_account(&f);
    let mut b = browser();
    let s = oidc::oidc_sign_in(&acc, &mut b, Duration::from_secs(10)).unwrap();
    assert!(s.lasting);
    assert_eq!(s.tokens.refresh.as_ref().map(|r| clear(r).to_string()), Some(f.refresh_token()));
    assert_eq!(s.tokens.user.as_deref(), Some("ana@example.org"));
    assert!(s.tokens.id_token.is_some());
    assert_eq!(authorizations(&f), 1);
}

#[test]
fn a_sign_in_as_someone_else_is_refused() {
    use crate::fakes::fake_oidc::{Knobs, start};
    let f = start(Knobs { email: "bob@example.org".into(), ..Default::default() });
    let acc = oidc_account(&f);
    let mut b = browser();
    match oidc::oidc_sign_in(&acc, &mut b, Duration::from_secs(10)) {
        Err(NetError::Auth(m)) => assert!(m.contains("bob@example.org"), "{m}"),
        other => panic!("expected a refusal in words, got {other:?}"),
    }
}

#[test]
fn a_wrong_nonce_is_refused() {
    use crate::fakes::fake_oidc::{Knobs, start};
    let f = start(Knobs { nonce_wrong: true, ..Default::default() });
    let acc = oidc_account(&f);
    let mut b = browser();
    match oidc::oidc_sign_in(&acc, &mut b, Duration::from_secs(10)) {
        Err(NetError::Auth(m)) => assert!(m.contains("nonce"), "{m}"),
        other => panic!("expected a refusal in words, got {other:?}"),
    }
}

#[test]
fn a_refused_offline_access_is_asked_once_without_it() {
    use crate::fakes::fake_oidc::{Knobs, start};
    for err in ["invalid_scope", "access_denied"] {
        let f = start(Knobs { refuse_offline: Some(err), ..Default::default() });
        let acc = oidc_account(&f);
        let mut b = browser();
        let s = oidc::oidc_sign_in(&acc, &mut b, Duration::from_secs(10)).unwrap();
        assert!(!s.lasting, "{err}");
        assert_eq!(authorizations(&f), 2, "{err}: asked once with offline_access, once without: {:?}", f.seen());
    }
}

#[test]
fn a_sign_in_page_never_finished_is_not_tried_again() {
    use crate::fakes::fake_oidc::{Knobs, start};
    let f = start(Knobs::default());
    let acc = oidc_account(&f);
    // A browser that loads the page (its 302 is read, not followed): no code ever comes back.
    let mut open = |url: &str| -> std::result::Result<(), String> {
        let u = url.to_string();
        std::thread::spawn(move || {
            let _ = crate::http::send_once(&crate::http::Request::get(&u, 64 * 1024));
        });
        Ok(())
    };
    let started = Instant::now();
    let e = oidc::oidc_sign_in(&acc, &mut open, Duration::from_secs(1)).unwrap_err();
    assert!(matches!(e, NetError::Refused(_)), "a timeout isn't a provider's refusal: {e}");
    assert!(started.elapsed() < Duration::from_secs(10), "{:?}", started.elapsed());
    assert_eq!(authorizations(&f), 1, "one authorization, no retry without offline_access: {:?}", f.seen());
}

#[test]
fn an_id_token_is_needed() {
    use crate::fakes::fake_oidc::{Knobs, start};
    let f = start(Knobs { no_id_token: true, ..Default::default() });
    let acc = oidc_account(&f);
    let mut b = browser();
    match oidc::oidc_sign_in(&acc, &mut b, Duration::from_secs(10)) {
        Err(NetError::Auth(m)) => assert!(m.contains("ID token"), "{m}"),
        other => panic!("expected a refusal in words, got {other:?}"),
    }
    // The check itself, on claims read as hostile.
    let now = 1_800_000_000i64;
    let jwt = |claims: &str| format!("e30.{}.sig", b64url(claims.as_bytes()));
    let iss = "https://auth.example.org/realms/demo";
    let good = jwt(&format!(r#"{{"iss":"{iss}","aud":"quatrelle","exp":{},"nonce":"n1","email":"Ana@Example.org"}}"#, now + 60));
    oidc::id_token_checked(&good, iss, "quatrelle", Some("n1"), "ana@example.org", now).unwrap();
    let listed_no_email = jwt(&format!(r#"{{"iss":"{iss}","aud":["other","quatrelle"],"exp":{}}}"#, now + 60));
    assert!(
        oidc::id_token_checked(&listed_no_email, iss, "quatrelle", None, "ana@example.org", now).is_err(),
        "aud list without email: refused for the missing address"
    );
    let listed_ok = jwt(&format!(r#"{{"iss":"{iss}","aud":["other","quatrelle"],"exp":{},"email":"ana@example.org"}}"#, now + 60));
    oidc::id_token_checked(&listed_ok, iss, "quatrelle", None, "ana@example.org", now).unwrap();
    let cases: Vec<(String, &str)> = vec![
        (jwt(&format!(r#"{{"iss":"https://elsewhere.example","aud":"quatrelle","exp":{},"email":"ana@example.org"}}"#, now + 60)), "issuer"),
        (jwt(&format!(r#"{{"iss":"{iss}","aud":"other-app","exp":{},"email":"ana@example.org"}}"#, now + 60)), "application"),
        (jwt(&format!(r#"{{"iss":"{iss}","aud":"quatrelle","exp":{}}}"#, now - 1)), "run out"),
        (jwt(&format!(r#"{{"iss":"{iss}","aud":"quatrelle","exp":{},"nonce":"n2","email":"ana@example.org"}}"#, now + 60)), "nonce"),
        (jwt(&format!(r#"{{"iss":"{iss}","aud":"quatrelle","exp":{},"nonce":"n1","email":"bob@example.org"}}"#, now + 60)), "bob@example.org"),
        (jwt(&format!(r#"{{"iss":"{iss}","aud":"quatrelle","exp":{},"nonce":"n1"}}"#, now + 60)), "address"),
    ];
    for (token, want) in cases {
        match oidc::id_token_checked(&token, iss, "quatrelle", Some("n1"), "ana@example.org", now) {
            Err(NetError::Auth(m)) => assert!(m.contains(want), "{want}: {m}"),
            other => panic!("{want}: expected a refusal, got {other:?}"),
        }
    }
    for junk in ["", "a", "a.b.c", "a.!!!.c", "a.e30"] {
        assert!(oidc::id_token_checked(junk, iss, "quatrelle", None, "ana@example.org", now).is_err(), "{junk}");
    }
    // The address the provider wrote is shown on one line, cut short: a line break in it
    // can't forge a line of the log, nor 10 000 characters fill the account's status.
    let forged = format!("bob@example.org\\nwarn: forged{}", "x".repeat(10_000));
    let token = jwt(&format!(r#"{{"iss":"{iss}","aud":"quatrelle","exp":{},"nonce":"n1","email":"{forged}"}}"#, now + 60));
    match oidc::id_token_checked(&token, iss, "quatrelle", Some("n1"), "ana@example.org", now) {
        Err(NetError::Auth(m)) => {
            assert!(!m.chars().any(char::is_control), "{m:?}");
            assert!(m.chars().count() < 300, "{} characters", m.chars().count());
            assert!(m.contains("bob@example.org"), "{m}");
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
}

/// A Graph account signed in before Microsoft To Do was asked for keeps its mail: its refresh,
/// refused with To Do's permission, is asked again without it; a refresh token refused both ways is
/// refused as before, and a provider that asks for no To Do (another account's, a generic OIDC
/// sign-in's) is asked once.
#[test]
fn a_sign_in_from_before_to_do_still_refreshes() {
    assert!(GRAPH_SCOPE.split(' ').any(|s| s == TASKS_PERMISSION), "{GRAPH_SCOPE}");
    let json = |status: &str, body: &str| {
        format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).into_bytes()
    };
    let not_consented = r#"{"error":"invalid_grant","error_description":"AADSTS65001: The user or administrator has not consented"}"#;
    let (base, seen) = crate::http::tests::serve(vec![
        json("400 Bad Request", not_consented),
        json("200 OK", r#"{"access_token":"mail-only","expires_in":3600}"#),
        json("400 Bad Request", not_consented),
        json("400 Bad Request", r#"{"error":"invalid_grant","error_description":"AADSTS70008: expired"}"#),
        json("400 Bad Request", r#"{"error":"invalid_grant"}"#),
    ]);
    let graph = Provider { scope: GRAPH_SCOPE.into(), ..local(&format!("{base}/token")) };
    assert_eq!(*clear(&refresh(&graph, "r1").unwrap().access), "mail-only");
    assert!(matches!(refresh(&graph, "r2"), Err(NetError::Auth(m)) if m.contains("AADSTS65001")));
    assert!(matches!(refresh(&local(&format!("{base}/token")), "r3"), Err(NetError::Auth(_))));
    let seen = seen.join().unwrap();
    let tasks = crate::http::pct(TASKS_PERMISSION);
    let asked: Vec<bool> = seen.iter().map(|r| r.contains(&tasks)).collect();
    assert_eq!(asked, [true, false, true, false, false], "{seen:?}");
    assert!(seen[1].contains(&crate::http::pct("https://graph.microsoft.com/Mail.ReadWrite")), "{}", seen[1]);
}

/// A Graph sign-in refused for lack of consent — an organisation that approved Quatrelle before
/// To Do was asked for and lets no one else approve it (AADSTS 65001) — is asked again without
/// To Do's permission, and signs in. A refusal that isn't about consent (a plain `access_denied`,
/// the person choosing not to sign in) opens one page only: asking again wouldn't change the
/// answer. A sign-in that asks for no To Do is asked once — never in a loop.
#[test]
fn a_sign_in_refused_with_to_do_is_asked_again_without_it() {
    let json = |body: &str| format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).into_bytes();
    let (base, seen) = crate::http::tests::serve(vec![json(r#"{"access_token":"mail-only","refresh_token":"r1","expires_in":3600}"#)]);
    let graph = Provider { scope: GRAPH_SCOPE.into(), ..local(&format!("{base}/token")) };
    let tasks = crate::http::pct(TASKS_PERMISSION);
    // The "browser": refused while To Do is asked for (or always), signed in otherwise. The
    // refusal's answer is `refusal`.
    fn browser<'a>(opened: &'a mut Vec<String>, always: bool, refusal: &'static str) -> impl FnMut(&str) -> std::result::Result<(), String> + 'a {
        move |url: &str| {
            opened.push(url.to_string());
            let params = query_params(url);
            let get = |k: &str| params.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap_or_default();
            let (redirect, state) = (get("redirect_uri"), get("state"));
            let refused = always || url.contains(&crate::http::pct(TASKS_PERMISSION));
            let answer = if refused { refusal } else { "code=the-code" };
            std::thread::spawn(move || {
                let _ = crate::http::get(&format!("{redirect}?{answer}&state={state}"), 10_000);
            });
            Ok(())
        }
    }
    // Consent refused (AADSTS 65001, in the description's words): asked again without To Do.
    let mut opened = Vec::new();
    let t = authorize(
        &graph,
        "",
        &mut browser(&mut opened, false, "error=access_denied&error_description=AADSTS65001%3A+The+user+or+administrator+has+not+consented"),
        Duration::from_secs(10),
    )
    .unwrap();
    assert_eq!(*clear(&t.access), "mail-only");
    assert_eq!(opened.iter().map(|u| u.contains(&tasks)).collect::<Vec<_>>(), [true, false], "{opened:?}");
    assert!(opened[1].contains(&crate::http::pct("https://graph.microsoft.com/Mail.ReadWrite")), "{}", opened[1]);
    // Consent refused on both: refused as before, asked twice at most — never in a loop.
    let mut opened = Vec::new();
    assert!(
        matches!(authorize(&graph, "", &mut browser(&mut opened, true, "error=access_denied&error_description=AADSTS65001%3A+no+consent"), Duration::from_secs(10)), Err(NetError::Auth(m)) if m.contains("AADSTS65001"))
    );
    assert_eq!(opened.len(), 2, "asked again once, not in a loop: {opened:?}");
    // A plain refusal (the person chose not to): one page only, no second asking.
    let mut opened = Vec::new();
    assert!(
        matches!(authorize(&graph, "", &mut browser(&mut opened, true, "error=access_denied"), Duration::from_secs(10)), Err(NetError::Auth(m)) if m.contains("access_denied"))
    );
    assert_eq!(opened.len(), 1, "a voluntary refusal opens one page only: {opened:?}");
    let mut opened = Vec::new();
    assert!(
        authorize(&local(&format!("{base}/token")), "", &mut browser(&mut opened, true, "error=access_denied"), Duration::from_secs(10)).is_err()
    );
    assert_eq!(opened.len(), 1);
    assert_eq!(seen.join().unwrap().len(), 1);
}

/// What a token answer hands over is kept sealed: it reads back as what the service said, and
/// nothing printed (the tokens, one field, one `Sealed`) shows it.
#[test]
fn tokens_seal_what_they_keep() {
    let payload = b64url(r#"{"email":"zoe@example.org","tid":"tenant-1"}"#.as_bytes());
    let id_token = format!("hdr.{payload}.sig-1");
    let body = format!(r#"{{"access_token":"at-1","refresh_token":"rt-1","id_token":"{id_token}","expires_in":3600,"scope":"mail"}}"#);
    let t = tokens_of_answer(200, body.as_bytes(), "Example").unwrap();
    assert_eq!(*clear(&t.access), "at-1");
    assert_eq!(t.refresh.as_ref().map(|r| clear(r).to_string()).as_deref(), Some("rt-1"));
    assert_eq!(t.id_token.as_ref().map(|r| clear(r).to_string()), Some(id_token.clone()));
    // Who signed in was read before the ID token was sealed.
    assert_eq!((t.user.as_deref(), t.tenant.as_deref()), (Some("zoe@example.org"), Some("tenant-1")));
    assert_eq!(*t.bearer().unwrap(), "Bearer at-1");
    assert_eq!(t.bearer().unwrap().capacity(), "Bearer at-1".len(), "the header is made in a buffer of its exact size");
    let shown = [format!("{t:?}"), format!("{:?}", t.access), format!("{:?}", t.refresh), format!("{:?}", t.id_token)];
    for text in shown {
        for secret in ["at-1", "rt-1", "sig-1", payload.as_str()] {
            assert!(!text.contains(secret), "{text} shows {secret}");
        }
    }
    // An empty access token is no token; the others stay as the answer had them.
    assert!(tokens_of_answer(200, br#"{"access_token":""}"#, "Example").is_err());
    let bare = tokens_of_answer(200, br#"{"access_token":"at-2"}"#, "Example").unwrap();
    assert!(bare.refresh.is_none() && bare.id_token.is_none() && bare.user.is_none());
}

/// A sealed token that can't be opened is an error, never an empty token; a token that is
/// empty is still one.
#[test]
fn a_token_that_cant_be_read_is_an_error_never_an_empty_one() {
    assert!(matches!(unsealed(&Sealed::damaged(12)), Err(NetError::No(_))));
    assert_eq!(unsealed(&Sealed::default()).unwrap().as_str(), "");
    assert_eq!(unsealed(&Sealed::new(b"tok")).unwrap().as_str(), "tok");
    let mut t = Tokens {
        access: Sealed::damaged(12),
        refresh: None,
        expires_at: 0,
        granted: String::new(),
        user: None,
        tenant: None,
        id_token: None,
        said: Default::default(),
    };
    assert!(matches!(t.bearer(), Err(NetError::No(_))));
    t.access = Sealed::new(b"tok");
    assert_eq!(t.bearer().unwrap().as_str(), "Bearer tok");
}
