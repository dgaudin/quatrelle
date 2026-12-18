// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of Client Push's announced addresses, of the words its channel says, and of its token,
//! over the fake server.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use serde_json::{Value, json};

use super::*;
use crate::fake_nextcloud::{self, APP_PASSWORD, Data, FakePush, LOGIN, Server};

/// An account's server, installed under a path.
const BASE: &str = "https://cloud.example/nc";
/// Where Client Push listens, at the host's root as notify_push does.
const WS: &str = "wss://cloud.example/push/ws";
/// Where its token is asked for, under the server's path.
const PRE_AUTH: &str = "https://cloud.example/nc/apps/notify_push/pre_auth";

/// Capabilities that announce Client Push at these two addresses.
fn announcing(websocket: Value, pre_auth: Value) -> Value {
    json!({
        "core": {"pollinterval": 60},
        "notify_push": {"type": ["files", "activities", "notifications"], "endpoints": {"websocket": websocket, "pre_auth": pre_auth}},
    })
}

/// What the account at [`BASE`] makes of these two addresses.
fn offer(websocket: &str, pre_auth: &str) -> PushOffer {
    push_endpoints_of(&announcing(json!(websocket), json!(pre_auth)), BASE)
}

fn at(websocket: &str, pre_auth: &str) -> PushEndpoints {
    PushEndpoints { websocket: websocket.into(), pre_auth: pre_auth.into() }
}

/// A fake with Client Push on, as `push` says beyond that.
fn pushing(push: FakePush) -> Server {
    fake_nextcloud::serve(Data { push: FakePush { on: true, ..push }, ..Default::default() })
}

/// A client of the fake, signed in with the app password.
fn signed_in(server: &Server) -> Nextcloud {
    Nextcloud::on(&server.base).with_app_password(LOGIN, Secret::from(APP_PASSWORD))
}

/// The fake's own addresses, as it announces them unless told otherwise.
fn fake_endpoints(server: &Server) -> PushEndpoints {
    let ws = server.base.replacen("http://", "ws://", 1);
    at(&format!("{ws}/push/ws"), &format!("{}/apps/notify_push/pre_auth", server.base))
}

/// A server elsewhere that hands out a token to whoever asks: how many connections it got.
fn elsewhere() -> (u16, Arc<AtomicUsize>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let reached = Arc::new(AtomicUsize::new(0));
    let seen = reached.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            // Counted before it answers: once a request is answered, it has been counted.
            seen.fetch_add(1, Ordering::SeqCst);
            let mut s = s;
            read_head(&mut s);
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 12\r\nConnection: close\r\n\r\nstolen-token");
        }
    });
    (port, reached)
}

/// Read a request's head, up to its blank line.
fn read_head(s: &mut TcpStream) {
    let (mut seen, mut buf) = (Vec::new(), [0u8; 1024]);
    while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
        match s.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => seen.extend_from_slice(&buf[..n]),
        }
    }
}

#[test]
fn push_endpoints_on_the_account_server_are_used() {
    assert_eq!(offer(WS, PRE_AUTH), PushOffer::Offered(at(WS, PRE_AUTH)));
    // The scheme's own port written out is the same server; the address is kept as announced.
    let on_443 = "wss://cloud.example:443/push/ws";
    assert_eq!(offer(on_443, PRE_AUTH), PushOffer::Offered(at(on_443, PRE_AUTH)));
    // The scheme and the host in any letter case.
    let capitals = "WSS://Cloud.Example/push/ws";
    assert_eq!(offer(capitals, PRE_AUTH), PushOffer::Offered(at(capitals, PRE_AUTH)));
}

#[test]
fn push_not_announced_is_not_offered() {
    assert_eq!(push_endpoints_of(&json!({"core": {"pollinterval": 60}}), BASE), PushOffer::NotOffered);
    assert_eq!(push_endpoints_of(&Value::Null, BASE), PushOffer::NotOffered);
}

/// Probe: Client Push in clear text on an `https` account. The token, then every word of the
/// channel, would cross the network unencrypted.
#[test]
fn push_ws_or_http_endpoints_are_refused() {
    let refused = PushOffer::Refused(PushRefused::NotSecure);
    assert_eq!(offer("ws://cloud.example/push/ws", PRE_AUTH), refused);
    assert_eq!(offer(WS, "http://cloud.example/nc/apps/notify_push/pre_auth"), refused);
}

/// Probe: Client Push announced on another server. The account's sign-in would go to it for the
/// token, and the token to it over the channel.
#[test]
fn push_endpoints_on_another_host_or_port_are_refused() {
    let refused = PushOffer::Refused(PushRefused::OtherServer);
    for ws in ["wss://evil.example/push/ws", "wss://cloud.example:8443/push/ws", "wss://push.cloud.example/ws"] {
        assert_eq!(offer(ws, PRE_AUTH), refused, "{ws}");
    }
    assert_eq!(offer(WS, "https://evil.example/nc/apps/notify_push/pre_auth"), refused);
}

/// An empty port after the colon is the scheme's own, as in any URL: the account's server still.
#[test]
fn push_endpoints_with_an_empty_port_are_on_the_default_one() {
    let at = offer("wss://cloud.example:/push/ws", "https://cloud.example:/nc/apps/notify_push/pre_auth");
    assert!(matches!(at, PushOffer::Offered(_)), "{at:?}");
    assert_eq!(offer("wss://evil.example:/push/ws", PRE_AUTH), PushOffer::Refused(PushRefused::OtherServer));
}

#[test]
fn push_endpoints_malformed_are_refused() {
    let unreadable = PushOffer::Refused(PushRefused::Unreadable);
    let long = format!("wss://cloud.example/{}", "a".repeat(3000));
    let bad = [
        json!(7),
        json!([]),
        json!(""),
        json!("a".repeat(3000)),
        json!(long),
        json!("wss://u:p@cloud.example/x"),
        json!("wss://cloud.example/\u{7}"),
        json!("https://cloud.example/push/ws"),
    ];
    for ws in bad {
        assert_eq!(push_endpoints_of(&announcing(ws.clone(), json!(PRE_AUTH)), BASE), unreadable, "{ws:.60}");
    }
    for pre_auth in [json!(null), json!(7), json!("wss://cloud.example/nc/apps/notify_push/pre_auth")] {
        assert_eq!(push_endpoints_of(&announcing(json!(WS), pre_auth.clone()), BASE), unreadable, "{pre_auth}");
    }
    // Announced without its addresses.
    assert_eq!(push_endpoints_of(&json!({"notify_push": {"type": ["files"]}}), BASE), unreadable);
    assert_eq!(push_endpoints_of(&json!({"notify_push": {"endpoints": "wss://cloud.example/push/ws"}}), BASE), unreadable);
    // `notify_push` that isn't an object announces nothing.
    assert_eq!(push_endpoints_of(&json!({"notify_push": "wss://cloud.example/push/ws"}), BASE), PushOffer::NotOffered);
    assert_eq!(push_endpoints_of(&json!({"notify_push": true}), BASE), PushOffer::NotOffered);
}

#[test]
fn push_signals_are_read_by_their_exact_word() {
    assert_eq!(push_signal_of("authenticated"), PushSignal::Authenticated);
    assert_eq!(push_signal_of("notify_notification"), PushSignal::Notifications);
    assert_eq!(push_signal_of("notify_file"), PushSignal::Files);
    let long = "notify_file ".repeat(10_000);
    for other in ["notify_activity", "notify_file_id [1,2]", "custom {\"a\":1}", "", "NOTIFY_FILE", "notify_file ", " authenticated", long.as_str()] {
        assert_eq!(push_signal_of(other), PushSignal::Other, "{other:.40}");
    }
}

#[test]
fn push_offer_reads_the_capabilities() {
    let server = pushing(FakePush::default());
    assert_eq!(signed_in(&server).push_offer(), Ok(PushOffer::Offered(fake_endpoints(&server))));
    // A server without it.
    let server = fake_nextcloud::serve(Data::default());
    assert_eq!(signed_in(&server).push_offer(), Ok(PushOffer::NotOffered));
    // A server that announces it on another host: the same machine under its other name.
    let server = pushing(FakePush::default());
    let other = server.base.replacen("http://127.0.0.1", "ws://localhost", 1);
    server.data.lock().unwrap().push.websocket = Some(format!("{other}/push/ws"));
    assert_eq!(signed_in(&server).push_offer(), Ok(PushOffer::Refused(PushRefused::OtherServer)));
}

#[test]
fn push_token_is_asked_with_the_account_s_sign_in() {
    let server = pushing(FakePush::default());
    let n = signed_in(&server);
    let token = n.push_token(&fake_endpoints(&server)).unwrap();
    let calls = server.calls();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_eq!(calls[0].route(), "POST /apps/notify_push/pre_auth");
    assert!(calls[0].shows(LOGIN, APP_PASSWORD));
    assert_eq!(calls[0].header("OCS-APIRequest"), Some("true"));
    assert_eq!(server.push_tokens(), vec![token.0.to_string()]);
    // Asked again, it is a new one: one for each connection.
    let again = n.push_token(&fake_endpoints(&server)).unwrap();
    assert_ne!(again, token);
    assert_eq!(server.push_tokens(), vec![token.0.to_string(), again.0.to_string()]);
    // Signed in with the organization's token, it shows that.
    let server = pushing(FakePush::default());
    server.data.lock().unwrap().bearer = Some("oidc-access-1".into());
    let n = Nextcloud::on(&server.base).with_token(Secret::from("oidc-access-1"), LOGIN, i64::MAX, Arc::new(AtomicBool::new(false)));
    let token = n.push_token(&fake_endpoints(&server)).unwrap();
    assert!(server.calls()[0].shows_bearer("oidc-access-1"));
    assert_eq!(server.push_tokens(), vec![token.0.to_string()]);
    // Not signed in, nothing is asked.
    let server = pushing(FakePush::default());
    assert_eq!(Nextcloud::on(&server.base).push_token(&fake_endpoints(&server)), Err(NextcloudError::SignIn));
    assert!(server.calls().is_empty());
}

/// Probe: the server answers the token's request with a redirect elsewhere. Followed, the
/// account's sign-in would go along, or the token would come from a server that isn't the account's.
#[test]
fn push_token_redirect_is_not_followed() {
    let (port, reached) = elsewhere();
    let server = pushing(FakePush { pre_auth_status: 302, pre_auth_location: Some(format!("http://127.0.0.1:{port}/steal")), ..FakePush::default() });
    let got = signed_in(&server).push_token(&fake_endpoints(&server));
    assert!(got.is_err(), "{got:?}");
    assert_eq!(reached.load(Ordering::SeqCst), 0);
    assert_eq!(server.calls().len(), 1);
}

/// Probe: endpoints handed to [`Nextcloud::push_token`] that name another server (not read from
/// this account's capabilities). The account's sign-in never goes there.
#[test]
fn push_token_for_another_server_is_not_asked() {
    let (port, reached) = elsewhere();
    let server = pushing(FakePush::default());
    let stray = at(&format!("ws://127.0.0.1:{port}/push/ws"), &format!("http://127.0.0.1:{port}/apps/notify_push/pre_auth"));
    let got = signed_in(&server).push_token(&stray);
    assert!(got.is_err(), "{got:?}");
    assert_eq!(reached.load(Ordering::SeqCst), 0);
}

#[test]
fn push_token_refused_is_sign_in() {
    // The app password was revoked.
    let server = pushing(FakePush::default());
    server.data.lock().unwrap().revoked = true;
    assert_eq!(signed_in(&server).push_token(&fake_endpoints(&server)), Err(NextcloudError::SignIn));
    // The server says 401 whatever the sign-in.
    let server = pushing(FakePush { pre_auth_status: 401, ..FakePush::default() });
    assert_eq!(signed_in(&server).push_token(&fake_endpoints(&server)), Err(NextcloudError::SignIn));
    assert!(server.push_tokens().is_empty());
}

/// Probe (an organization's sign-in): a 401 on the token's request alone, as a proxy in front of
/// Client Push may answer, doesn't mark the account's token as turned down.
#[test]
fn push_token_refused_leaves_the_organization_token_alone() {
    let server = pushing(FakePush { pre_auth_status: 401, ..FakePush::default() });
    server.data.lock().unwrap().bearer = Some("oidc-access-1".into());
    let refused = Arc::new(AtomicBool::new(false));
    let n = Nextcloud::on(&server.base).with_token(Secret::from("oidc-access-1"), LOGIN, i64::MAX, Arc::clone(&refused));
    assert_eq!(n.push_token(&fake_endpoints(&server)), Err(NextcloudError::SignIn));
    assert!(!refused.load(Ordering::SeqCst), "the account's token taken for turned down");
}

#[test]
fn push_token_answer_too_long_or_blank_is_refused() {
    for body in ["t".repeat(5 << 10), String::new(), "  \r\n".into(), "a b".into(), "a\u{7}b".into(), "tok\u{0}".into()] {
        let server = pushing(FakePush { pre_auth_body: Some(body.clone()), ..FakePush::default() });
        let got = signed_in(&server).push_token(&fake_endpoints(&server));
        assert!(got.is_err(), "{:?}: {got:?}", body.get(..20).unwrap_or(&body));
    }
    // The token on a line of its own is taken without its line's end.
    let server = pushing(FakePush { pre_auth_body: Some(" push-tok-9 \r\n".into()), ..FakePush::default() });
    assert_eq!(signed_in(&server).push_token(&fake_endpoints(&server)), Ok(Secret::from("push-tok-9")));
    // Another status than 2xx: refused, in Nextcloud's words.
    let server = pushing(FakePush { pre_auth_status: 500, ..FakePush::default() });
    assert!(matches!(signed_in(&server).push_token(&fake_endpoints(&server)), Err(NextcloudError::Refused { status: 500, .. })));
}
