// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! OpenID Connect: an organisation's sign-in page found by its discovery document, and held to
//! what it publishes (its issuer, https endpoints on its own host, PKCE S256).

use std::time::Duration;

use serde_json::Value;

use super::Provider;
use crate::http::{Request, Url, send_within};
use crate::{NetError, Result};

/// The largest discovery document read: 64 KiB.
const DISCOVERY_MAX: usize = 64 * 1024;

/// How long a discovery may take in all, its connection to the last byte of its answer.
const DISCOVERY_DEADLINE: Duration = Duration::from_secs(15);

/// A provider as its discovery document publishes it. Nothing secret in it: the endpoints are
/// public.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Discovery {
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
}

/// Whether a URL is one this code may talk to: `https` — except in tests, where the fakes on
/// 127.0.0.1 answer over plain HTTP.
fn scheme_allowed(url: &str) -> bool {
    #[cfg(test)]
    if url.starts_with("http://127.0.0.1:") {
        return true;
    }
    url.starts_with("https://")
}

/// Read the issuer's discovery document (`<issuer>/.well-known/openid-configuration`) and check
/// it against the issuer asked for.
pub fn discover(issuer: &str) -> Result<Discovery> {
    if !scheme_allowed(issuer) {
        return Err(NetError::Auth(format!("an OpenID Connect issuer is an https address, not {}", issuer.chars().take(80).collect::<String>())));
    }
    let url = format!("{issuer}/.well-known/openid-configuration");
    let resp = send_within(&Request::get(&url, DISCOVERY_MAX), DISCOVERY_DEADLINE)?;
    if !resp.ok() {
        return Err(NetError::Auth(format!(
            "{} answered {} to its discovery document, not one",
            issuer.chars().take(80).collect::<String>(),
            resp.status
        )));
    }
    let doc: Value = serde_json::from_slice(&resp.body)
        .map_err(|_| NetError::Auth(format!("{}'s discovery document isn't JSON", issuer.chars().take(80).collect::<String>())))?;
    checked(&doc, issuer)
}

/// Check a discovery document against the issuer it was asked for: the issuer it names, both
/// endpoints over `https` (the tests' loopback excepted), the token endpoint on the issuer's own
/// host, and PKCE S256 among the methods it supports when it says. Every refusal is said in
/// words.
pub(crate) fn checked(doc: &Value, issuer: &str) -> Result<Discovery> {
    let said = doc.get("issuer").and_then(Value::as_str).unwrap_or("");
    if said != issuer {
        return Err(NetError::Auth(format!(
            "the discovery document names another issuer ({}), not {issuer}",
            said.chars().take(80).collect::<String>()
        )));
    }
    let mut endpoints = Vec::new();
    for key in ["authorization_endpoint", "token_endpoint"] {
        let Some(v) = doc.get(key).and_then(Value::as_str) else {
            return Err(NetError::Auth(format!("the discovery document has no {key}")));
        };
        if !scheme_allowed(v) {
            return Err(NetError::Auth(format!("the discovery document's {key} isn't an https address: {}", v.chars().take(80).collect::<String>())));
        }
        endpoints.push(v.to_string());
    }
    let issuer_host = Url::parse(issuer).map(|u| u.host).unwrap_or_default();
    let token_host = Url::parse(&endpoints[1]).map(|u| u.host).unwrap_or_default();
    if token_host != issuer_host {
        return Err(NetError::Auth(format!(
            "the discovery document's token endpoint is on another host ({token_host}) than the issuer ({issuer_host}): tokens would be sent elsewhere"
        )));
    }
    // The document must declare S256; a provider that says nothing about its challenge methods
    // could hand the code out with `plain`, and a stolen code would then be enough.
    let has_s256 =
        doc.get("code_challenge_methods_supported").and_then(Value::as_array).is_some_and(|a| a.iter().any(|m| m.as_str() == Some("S256")));
    if !has_s256 {
        return Err(NetError::Auth(
            "the discovery document doesn't declare PKCE S256 (code_challenge_method=S256), so the sign-in code could be stolen".into(),
        ));
    }
    Ok(Discovery { issuer: issuer.to_string(), authorization_endpoint: endpoints[0].clone(), token_endpoint: endpoints[1].clone() })
}

/// The provider for the browser sign-in: a public client (no secret), identified by the issuer,
/// asking for the identity scope — and for a refresh token only when the sign-in is meant to
/// last (`offline_access`).
pub fn oidc_provider(d: &Discovery, client_id: &str, lasting: bool) -> Provider {
    Provider {
        id: "oidc".into(),
        name: Url::parse(&d.issuer).map(|u| u.host).unwrap_or_else(|_| d.issuer.clone()),
        auth_url: d.authorization_endpoint.clone(),
        token_url: d.token_endpoint.clone(),
        scope: if lasting { "openid email offline_access" } else { "openid email" }.to_string(),
        client_id: client_id.to_string(),
        client_secret: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NetError;
    use crate::fakes::fake_oidc::{CLIENT, FakeOidc, Knobs, start};
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn issuer(f: &FakeOidc) -> String {
        format!("{}/realms/demo", f.base)
    }

    #[test]
    fn discovery_gives_the_endpoints() {
        let f = start(Knobs::default());
        let d = discover(&issuer(&f)).unwrap();
        assert_eq!(d.issuer, issuer(&f));
        assert_eq!(d.authorization_endpoint, format!("{}/realms/demo/auth", f.base));
        assert_eq!(d.token_endpoint, format!("{}/realms/demo/token", f.base));
        // A provider for the authorization-code flow: no secret (a public client), the identity
        // scope, and the refresh token asked for only when the sign-in is meant to last.
        let p = oidc_provider(&d, CLIENT, true);
        assert_eq!(p.id, "oidc");
        assert_eq!(p.client_id, CLIENT);
        assert_eq!(p.client_secret, None);
        assert_eq!(p.scope, "openid email offline_access");
        assert_eq!(p.auth_url, d.authorization_endpoint);
        assert_eq!(p.token_url, d.token_endpoint);
        assert_eq!(p.name, "127.0.0.1");
        assert_eq!(oidc_provider(&d, CLIENT, false).scope, "openid email");
    }

    #[test]
    fn discovery_names_the_issuer_exactly() {
        let f = start(Knobs { issuer_said: Some("https://elsewhere.example/realms/demo".into()), ..Default::default() });
        match discover(&issuer(&f)) {
            Err(NetError::Auth(m)) => assert!(m.contains("issuer"), "{m}"),
            other => panic!("expected a refusal in words, got {other:?}"),
        }
    }

    #[test]
    fn the_token_endpoint_stays_on_the_issuers_host() {
        let f = start(Knobs { token_host: Some("elsewhere.example".into()), ..Default::default() });
        match discover(&issuer(&f)) {
            Err(NetError::Auth(m)) => assert!(m.contains("token endpoint"), "{m}"),
            other => panic!("expected a refusal in words, got {other:?}"),
        }
    }

    #[test]
    fn discovery_wants_s256() {
        let f = start(Knobs { no_s256: true, ..Default::default() });
        match discover(&issuer(&f)) {
            Err(NetError::Auth(m)) => assert!(m.contains("S256"), "{m}"),
            other => panic!("expected a refusal in words, got {other:?}"),
        }
    }

    #[test]
    fn a_huge_discovery_answer_is_refused() {
        // A server whose discovery document says it is 200 KB: the answer is refused from its
        // length, without reading it whole.
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for conn in l.incoming() {
                let Ok(mut s) = conn else { continue };
                let mut buf = [0u8; 4096];
                let _ = s.read(&mut buf);
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 200000\r\nConnection: close\r\n\r\n");
                let _ = s.write_all(&[b' '; 1000]);
            }
        });
        let e = discover(&format!("http://127.0.0.1:{port}/realms/demo")).unwrap_err();
        assert!(format!("{e}").contains("larger than"), "{e}");
    }

    #[test]
    fn only_https_issuers_are_asked() {
        // Outside the tests' loopback, an http issuer is refused before anything is sent.
        match discover("http://192.0.2.1/realms/demo") {
            Err(NetError::Auth(m)) => assert!(m.contains("https"), "{m}"),
            other => panic!("expected a refusal in words, got {other:?}"),
        }
    }
}
