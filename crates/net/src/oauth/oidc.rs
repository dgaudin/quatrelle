// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! OpenID Connect: an organisation's sign-in page found by its discovery document, and held to
//! what it publishes (its issuer, https endpoints on its own host, PKCE S256).

pub mod finding;
pub mod revoke;

use std::time::Duration;

use serde_json::Value;

use super::{Provider, Tokens, authorize_while, now_unix, secret_token};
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
    /// Where a removed account's token is given back (RFC 7009): only one the issuer publishes
    /// over https on its own host, as the token endpoint; none otherwise.
    pub revocation_endpoint: Option<String>,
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
/// host, and PKCE S256 declared in `code_challenge_methods_supported` (the field absent or
/// `plain` alone is a refusal: Quatrelle never sends a challenge it could have sent as `plain`). Every refusal is said in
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
    // The revocation endpoint, kept only where a token may go: https, on the issuer's own host.
    // Elsewhere (Google's is on another host) or absent, there's none, and a removed account's
    // token is sent nowhere; never a refusal, the sign-in doesn't need it.
    let revocation_endpoint = doc
        .get("revocation_endpoint")
        .and_then(Value::as_str)
        .filter(|v| scheme_allowed(v) && !issuer_host.is_empty() && Url::parse(v).is_ok_and(|u| u.host.eq_ignore_ascii_case(&issuer_host)))
        .map(str::to_string);
    // The document must declare S256; a provider that says nothing about its challenge methods
    // could hand the code out with `plain`, and a stolen code would then be enough.
    let has_s256 =
        doc.get("code_challenge_methods_supported").and_then(Value::as_array).is_some_and(|a| a.iter().any(|m| m.as_str() == Some("S256")));
    if !has_s256 {
        return Err(NetError::Auth(
            "the discovery document doesn't declare PKCE S256 (code_challenge_method=S256), so the sign-in code could be stolen".into(),
        ));
    }
    Ok(Discovery {
        issuer: issuer.to_string(),
        authorization_endpoint: endpoints[0].clone(),
        token_endpoint: endpoints[1].clone(),
        revocation_endpoint,
    })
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

/// What a browser sign-in through an OpenID Connect provider handed out: the tokens, and
/// whether the provider gave a lasting one (`offline_access` was granted).
#[derive(Debug)]
pub struct OidcSignIn {
    pub tokens: Tokens,
    pub lasting: bool,
}

/// The browser sign-in for an account set to an OpenID Connect provider: discover the issuer,
/// sign in with a nonce, and check the ID token against the account's own address — a sign-in
/// as someone else is a refusal, not a signed-in account. A provider that refuses the lasting
/// scope (`offline_access`) is asked once without it; a page never finished in time is not
/// retried.
pub fn oidc_sign_in(
    acc: &quatrelle_model::AccountConfig,
    open: &mut dyn FnMut(&str) -> std::result::Result<(), String>,
    timeout: Duration,
) -> Result<OidcSignIn> {
    oidc_sign_in_while(acc, open, &|| true, timeout)
}

/// [`oidc_sign_in`] while it is `wanted`: left, it opens no page and waits for none.
pub(crate) fn oidc_sign_in_while(
    acc: &quatrelle_model::AccountConfig,
    open: &mut dyn FnMut(&str) -> std::result::Result<(), String>,
    wanted: &dyn Fn() -> bool,
    timeout: Duration,
) -> Result<OidcSignIn> {
    let (issuer, client_id) =
        acc.oidc().ok_or_else(|| NetError::Auth("the account's OpenID Connect issuer or client ID isn't set or doesn't check".into()))?;
    let d = discover(issuer)?;
    let nonce = secret_token()?;
    let attempt = |lasting: bool, open: &mut dyn FnMut(&str) -> std::result::Result<(), String>| {
        let p = oidc_provider(&d, client_id, lasting);
        authorize_while(&p, 0, &acc.email, Some(&nonce), open, wanted, timeout)
    };
    let (tokens, lasting) = match attempt(true, open) {
        Ok(t) => (t, true),
        Err(NetError::Auth(_)) => (attempt(false, open)?, false),
        Err(e) => return Err(e),
    };
    let id_token =
        tokens.id_token.as_ref().ok_or_else(|| NetError::Auth(format!("{} gave no ID token, so who signed in can't be checked", d.issuer)))?;
    id_token
        .open_str(|t| id_token_checked(t, &d.issuer, client_id, Some(&nonce), acc.email.trim(), now_unix()))
        .ok_or_else(|| NetError::Auth("the ID token isn't a readable JWT".into()))??;
    Ok(OidcSignIn { tokens, lasting })
}

/// Check an ID token (a JWT read as hostile: anything in it may be missing or of the wrong
/// shape) against what this sign-in expects: the issuer exactly, the audience (a string or a
/// list) containing the client, not run out, the nonce when one was given, and the account's
/// own address (case aside). `email_verified` isn't required: the address is only ever compared
/// with the account's. Every refusal is said in words, without the token.
pub(crate) fn id_token_checked(id_token: &str, issuer: &str, client_id: &str, nonce: Option<&str>, email: &str, now: i64) -> Result<()> {
    let unreadable = || NetError::Auth("the ID token isn't a readable JWT".into());
    let payload = id_token.split('.').nth(1).and_then(crate::ews::unb64).ok_or_else(unreadable)?;
    let v: Value = serde_json::from_slice(&payload).map_err(|_| unreadable())?;
    let claim = |k: &str| v.get(k).and_then(Value::as_str);
    if claim("iss") != Some(issuer) {
        return Err(NetError::Auth(format!("the ID token comes from another issuer than {issuer}")));
    }
    let aud_ok = match v.get("aud") {
        Some(Value::String(a)) => a == client_id,
        Some(Value::Array(a)) => a.iter().any(|x| x.as_str() == Some(client_id)),
        _ => false,
    };
    if !aud_ok {
        return Err(NetError::Auth("the ID token is for another application (its aud isn't this client)".into()));
    }
    match v.get("exp").and_then(Value::as_i64) {
        Some(exp) if exp > now => {}
        _ => return Err(NetError::Auth("the ID token has run out (exp)".into())),
    }
    if let Some(n) = nonce
        && claim("nonce") != Some(n)
    {
        return Err(NetError::Auth("the ID token doesn't carry this sign-in's nonce".into()));
    }
    match claim("email") {
        Some(found) if found.eq_ignore_ascii_case(email) => Ok(()),
        Some(found) => {
            // The provider's words, said back in the error the window and the log show: no
            // control character (a line that would pass for another), at most 80 characters.
            let shown: String = found.chars().filter(|c| !c.is_control()).take(80).collect();
            Err(NetError::Auth(format!("the sign-in page signed in {shown}, not {email}")))
        }
        None => Err(NetError::Auth("the ID token says no address (no email claim)".into())),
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
        // The field absent: refused (the strict reading, tranchée: S256 must be declared).
        let f = start(Knobs { no_s256: true, ..Default::default() });
        match discover(&issuer(&f)) {
            Err(NetError::Auth(m)) => assert!(m.contains("S256"), "{m}"),
            other => panic!("expected a refusal in words, got {other:?}"),
        }
    }

    #[test]
    fn a_provider_declaring_only_plain_is_refused() {
        let f = start(Knobs { plain_only: true, ..Default::default() });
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

    /// The revocation endpoint is kept on the issuer's own host only: another host (as Google's)
    /// or none (as Microsoft's) leaves none, and discovery itself still succeeds.
    #[test]
    fn the_revocation_endpoint_stays_on_the_issuers_host() {
        let f = start(Knobs { revocation: true, ..Default::default() });
        assert_eq!(discover(&issuer(&f)).unwrap().revocation_endpoint, Some(format!("{}/realms/demo/revoke", f.base)));
        let f = start(Knobs { revocation_host: Some("revoke.example.com".into()), ..Default::default() });
        assert_eq!(discover(&issuer(&f)).unwrap().revocation_endpoint, None, "another host: none");
        let f = start(Knobs::default());
        assert_eq!(discover(&issuer(&f)).unwrap().revocation_endpoint, None, "none published");
        // Over plain http (outside the tests' loopback), or on another host by a trick of case
        // or port, as the document might say it.
        let doc = |r: &str| {
            serde_json::json!({
                "issuer": "https://auth.example.org/realms/demo",
                "authorization_endpoint": "https://auth.example.org/realms/demo/auth",
                "token_endpoint": "https://auth.example.org/realms/demo/token",
                "code_challenge_methods_supported": ["S256"],
                "revocation_endpoint": r,
            })
        };
        let kept = |r: &str| checked(&doc(r), "https://auth.example.org/realms/demo").unwrap().revocation_endpoint;
        assert_eq!(kept("https://AUTH.example.org:8443/realms/demo/revoke").as_deref(), Some("https://AUTH.example.org:8443/realms/demo/revoke"));
        for elsewhere in [
            "http://auth.example.org/realms/demo/revoke",
            "https://auth.example.org.example.com/revoke",
            "https://example.org/revoke",
            "https://auth.example.org@revoke.example.com/revoke",
            "https:///revoke",
            "not an address",
        ] {
            assert_eq!(kept(elsewhere), None, "{elsewhere}");
        }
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
