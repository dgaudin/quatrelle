// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An in-memory OpenID Connect issuer on localhost, for tests: discovery, the authorization
//! page (answered with a redirect carrying a code), the token endpoint with PKCE S256 and
//! refresh tokens, and a revocation endpoint (RFC 7009) when asked for.

#[cfg(test)]
pub(crate) mod announcing;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use crate::oauth::{b64url, unpct};

/// The client the tests register with the issuer.
pub(crate) const CLIENT: &str = "quatrelle";
/// The account the issuer signs in.
pub(crate) const EMAIL: &str = "ana@example.org";
/// The redirect address the tests give the authorization page.
pub(crate) const REDIRECT: &str = "http://127.0.0.1:9/cb";

/// How the issuer answers: every field has its default, a test changes what it needs.
#[derive(Clone)]
pub(crate) struct Knobs {
    /// The issuer the discovery document names, when it isn't this server's own address.
    pub issuer_said: Option<String>,
    /// The host of the token endpoint, when it isn't this server's (an `https` host).
    pub token_host: Option<String>,
    /// The discovery document says nothing about `code_challenge_methods_supported`.
    pub no_s256: bool,
    /// The discovery document declares `plain` alone (no `S256`).
    pub plain_only: bool,
    /// A refresh grant that asks for `offline_access` in its scope is refused (`invalid_scope`).
    pub refuse_refresh_offline: bool,
    /// The `email` claim of the ID token.
    pub email: String,
    /// The `nonce` claim of the ID token isn't the one asked for.
    pub nonce_wrong: bool,
    /// A refresh grant answers with an ID token too.
    pub id_token_on_refresh: bool,
    /// A code grant answers without an ID token.
    pub no_id_token: bool,
    /// The `email` claim of the ID token that comes with a refresh, when it changed.
    pub refresh_email: Option<String>,
    /// An error code rendered when the scope asked for contains `offline_access`.
    pub refuse_offline: Option<&'static str>,
    /// Every refresh grant is refused (`invalid_grant`).
    pub refresh_refused: bool,
    /// No grant answers with a refresh token (a provider that gives none without
    /// `offline_access`, refused with `refuse_offline`).
    pub no_refresh: bool,
    /// The discovery document publishes a revocation endpoint on this server.
    pub revocation: bool,
    /// The host of the revocation endpoint published, when it isn't this server's (an `https`
    /// host): published whatever `revocation` says.
    pub revocation_host: Option<String>,
    /// What the revocation endpoint answers (0: 200, empty). Any other status comes with a body
    /// that says the token back, as a careless server might.
    pub revoke_status: u16,
    /// How long the revocation endpoint takes to answer.
    pub revoke_after: std::time::Duration,
    /// A refresh grant waits for this lock before it is answered (a token server that is slow):
    /// held by the test, which lets it go when it wants ([`FakeOidc::refreshes`] says it came).
    pub refresh_held: Option<Arc<Mutex<()>>>,
}

impl Default for Knobs {
    fn default() -> Self {
        Knobs {
            issuer_said: None,
            token_host: None,
            no_s256: false,
            plain_only: false,
            refuse_refresh_offline: false,
            email: EMAIL.to_string(),
            nonce_wrong: false,
            id_token_on_refresh: false,
            no_id_token: false,
            refresh_email: None,
            refuse_offline: None,
            refresh_refused: false,
            no_refresh: false,
            revocation: false,
            revocation_host: None,
            revoke_status: 0,
            revoke_after: std::time::Duration::ZERO,
            refresh_held: None,
        }
    }
}

struct State {
    knobs: Knobs,
    /// The request lines received, `METHOD path` without the query: the authorization page's
    /// query carries the state and the nonce, the token form carries the code and the verifier.
    seen: Vec<String>,
    /// The codes issued and not yet spent: (code, S256 challenge, nonce asked for).
    codes: Vec<(String, String, String)>,
    /// The states the authorization page was asked with (test memory only, so a test can prove
    /// they never reach a log or a file).
    asked: Vec<String>,
    /// The last tokens issued.
    access: String,
    refresh: String,
    /// The last code_verifier and ID token seen (test memory only, so a test can prove neither
    /// reaches a log or a file).
    verifier: String,
    id_token_issued: String,
    count: usize,
    /// The forms the revocation endpoint received, whole (test memory only).
    revoked: Vec<String>,
    /// The refresh grants that came, answered yet or not.
    refreshes: usize,
}

impl State {
    fn now() -> i64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
    }

    /// An unsigned JWT (`alg: none`): the tests check the claims, not a signature.
    fn id_token(&self, client_id: &str, nonce: Option<&str>, email: &str, base: &str) -> String {
        let header = b64url(br#"{"alg":"none","typ":"JWT"}"#);
        let mut claims = json!({
            "iss": format!("{base}/realms/demo"),
            "aud": client_id,
            "exp": Self::now() + 3600,
            "email": email,
        });
        if let Some(n) = nonce {
            claims["nonce"] = json!(n);
        }
        let payload = b64url(claims.to_string().as_bytes());
        format!("{header}.{payload}.")
    }

    /// Issue fresh tokens; `nonce` is the one the authorization asked for (a code grant), or
    /// none (a refresh grant, re-checked without one).
    fn issue(&mut self, client_id: &str, nonce: Option<String>, email: &str, with_id_token: bool, base: &str) -> Value {
        self.count += 1;
        self.access = format!("access-{}", self.count);
        self.refresh = format!("refresh-{}", self.count);
        let mut out = json!({
            "access_token": self.access,
            "token_type": "Bearer",
            "expires_in": 3600,
            "refresh_token": self.refresh,
        });
        if self.knobs.no_refresh
            && let Some(o) = out.as_object_mut()
        {
            o.remove("refresh_token");
        }
        if with_id_token {
            let idt = self.id_token(client_id, nonce.as_deref(), email, base);
            self.id_token_issued = idt.clone();
            out["id_token"] = json!(idt);
        }
        out
    }

    fn answer(&mut self, method: &str, target: &str, body: &[u8], base: &str) -> (u16, Value, Option<String>) {
        let path = target.split('?').next().unwrap_or("/");
        let query = target.split_once('?').map(|(_, q)| q).unwrap_or("");
        self.seen.push(format!("{method} {path}"));
        let field =
            |q: &str, k: &str| q.split('&').filter_map(|kv| kv.split_once('=')).find(|(n, _)| *n == k).map(|(_, v)| unpct(&v.replace('+', " ")));
        match (method, path) {
            ("GET", "/realms/demo/.well-known/openid-configuration") => {
                let mut doc = json!({
                    "issuer": self.knobs.issuer_said.clone().unwrap_or_else(|| format!("{base}/realms/demo")),
                    "authorization_endpoint": format!("{base}/realms/demo/auth"),
                    "token_endpoint": match &self.knobs.token_host {
                        Some(h) => format!("https://{h}/realms/demo/token"),
                        None => format!("{base}/realms/demo/token"),
                    },
                });
                if !self.knobs.no_s256 {
                    doc["code_challenge_methods_supported"] = json!([if self.knobs.plain_only { "plain" } else { "S256" }]);
                }
                match &self.knobs.revocation_host {
                    Some(h) => doc["revocation_endpoint"] = json!(format!("https://{h}/realms/demo/revoke")),
                    None if self.knobs.revocation => doc["revocation_endpoint"] = json!(format!("{base}/realms/demo/revoke")),
                    None => {}
                }
                (200, doc, None)
            }
            ("GET", "/realms/demo/auth") => {
                let redirect = field(query, "redirect_uri").unwrap_or_else(|| REDIRECT.to_string());
                let state = field(query, "state").unwrap_or_default();
                self.asked.push(state.clone());
                let scope = field(query, "scope").unwrap_or_default();
                let sep = if redirect.contains('?') { "&" } else { "?" };
                let send = |param: String| (302, Value::Null, Some(format!("{redirect}{sep}{param}&state={}", pct(&state))));
                if scope.contains("offline_access")
                    && let Some(err) = self.knobs.refuse_offline
                {
                    return send(format!("error={err}"));
                }
                self.count += 1;
                let code = format!("code-{}", self.count);
                let challenge = field(query, "code_challenge").unwrap_or_default();
                let nonce = field(query, "nonce").unwrap_or_default();
                self.codes.push((code.clone(), challenge, nonce));
                send(format!("code={}", pct(&code)))
            }
            ("POST", "/realms/demo/token") => {
                let text = String::from_utf8_lossy(body);
                let grant = field(&text, "grant_type").unwrap_or_default();
                let client = field(&text, "client_id").unwrap_or_else(|| CLIENT.to_string());
                match grant.as_str() {
                    "authorization_code" => {
                        let code = field(&text, "code").unwrap_or_default();
                        let verifier = field(&text, "code_verifier").unwrap_or_default();
                        self.verifier = verifier.clone();
                        // A code is spent whether or not its verifier checks.
                        let Some(p) = self.codes.iter().position(|(c, _, _)| *c == code) else {
                            return (400, json!({"error": "invalid_grant"}), None);
                        };
                        let (_, challenge, nonce) = self.codes.remove(p);
                        if b64url(ring::digest::digest(&ring::digest::SHA256, verifier.as_bytes()).as_ref()) != challenge {
                            return (400, json!({"error": "invalid_grant"}), None);
                        }
                        let nonce = if self.knobs.nonce_wrong { "wrong-nonce".to_string() } else { nonce };
                        let tokens = self.issue(&client, Some(nonce), &self.knobs.email.clone(), !self.knobs.no_id_token, base);
                        (200, tokens, None)
                    }
                    "refresh_token" => {
                        let asked = field(&text, "refresh_token").unwrap_or_default();
                        if self.knobs.refresh_refused || asked != self.refresh || asked.is_empty() {
                            return (400, json!({"error": "invalid_grant"}), None);
                        }
                        // RFC 6749 §6: a refresh may not ask for a scope that wasn't granted.
                        let scope = field(&text, "scope").unwrap_or_default();
                        if self.knobs.refuse_refresh_offline && scope.contains("offline_access") {
                            return (400, json!({"error": "invalid_scope"}), None);
                        }
                        let email = self.knobs.refresh_email.clone().unwrap_or_else(|| self.knobs.email.clone());
                        let tokens = self.issue(&client, None, &email, self.knobs.id_token_on_refresh, base);
                        (200, tokens, None)
                    }
                    _ => (400, json!({"error": "unsupported_grant_type"}), None),
                }
            }
            ("POST", "/realms/demo/revoke") => {
                let text = String::from_utf8_lossy(body).to_string();
                let token = field(&text, "token").unwrap_or_default();
                self.revoked.push(text);
                match self.knobs.revoke_status {
                    0 | 200 => (200, Value::Null, None),
                    status => (status, json!({"error": "server_error", "token": token}), None),
                }
            }
            _ => (404, json!({"error": "not_found"}), None),
        }
    }
}

/// Percent-encode everything but the unreserved characters, for a query value or a path.
fn pct(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub(crate) struct FakeOidc {
    /// The issuer's base address (`http://127.0.0.1:<port>`); the issuer itself is
    /// `<base>/realms/demo`.
    pub base: String,
    state: Arc<Mutex<State>>,
}

impl FakeOidc {
    /// The states and nonces the authorization page was asked with, and the codes issued —
    /// test memory only, so a test can prove none of them reaches a log or a file.
    pub(crate) fn asked(&self) -> Vec<String> {
        let st = self.state.lock().unwrap();
        let mut v: Vec<String> = st.asked.clone();
        v.extend(st.codes.iter().map(|(c, _, n)| format!("{c} {n}")));
        v
    }

    /// The last access token issued.
    pub(crate) fn access_token(&self) -> String {
        self.state.lock().unwrap().access.clone()
    }

    /// The last code_verifier the token endpoint saw, and the last ID token issued.
    pub(crate) fn verifier_and_id_token(&self) -> (String, String) {
        let st = self.state.lock().unwrap();
        (st.verifier.clone(), st.id_token_issued.clone())
    }

    /// The last refresh token issued.
    pub(crate) fn refresh_token(&self) -> String {
        self.state.lock().unwrap().refresh.clone()
    }

    /// The refresh token the next refresh grant must give: one a sign-in gave before the test.
    pub(crate) fn takes_refresh(&self, token: &str) {
        self.state.lock().unwrap().refresh = token.to_string();
    }

    /// How many refresh grants came, those waiting for their answer included.
    pub(crate) fn refreshes(&self) -> usize {
        self.state.lock().unwrap().refreshes
    }

    /// The request lines received, `METHOD path` (never a query: it carries secrets).
    pub(crate) fn seen(&self) -> Vec<String> {
        self.state.lock().unwrap().seen.clone()
    }

    /// The forms the revocation endpoint received, each decoded into its fields.
    pub(crate) fn revoked(&self) -> Vec<Vec<(String, String)>> {
        let forms = self.state.lock().unwrap().revoked.clone();
        forms
            .iter()
            .map(|f| f.split('&').filter_map(|kv| kv.split_once('=')).map(|(k, v)| (unpct(k), unpct(&v.replace('+', " ")))).collect())
            .collect()
    }
}

/// Start the issuer; it runs until the test process ends. It serves plain HTTP on 127.0.0.1:
/// the tests' allowance — the code outside tests only ever accepts `https`.
pub(crate) fn start(knobs: Knobs) -> FakeOidc {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
    let state = Arc::new(Mutex::new(State {
        knobs,
        seen: Vec::new(),
        codes: Vec::new(),
        asked: Vec::new(),
        access: String::new(),
        refresh: String::new(),
        verifier: String::new(),
        id_token_issued: String::new(),
        count: 0,
        revoked: Vec::new(),
        refreshes: 0,
    }));
    let shared = state.clone();
    let base2 = base.clone();
    std::thread::spawn(move || {
        for conn in l.incoming() {
            let Ok(s) = conn else { continue };
            let (shared, base) = (shared.clone(), base2.clone());
            std::thread::spawn(move || serve_one(s, &shared, &base));
        }
    });
    FakeOidc { base, state }
}

/// One connection: a request, and its answer.
fn serve_one(mut s: std::net::TcpStream, shared: &Mutex<State>, base: &str) {
    let mut reader = BufReader::new(s.try_clone().unwrap());
    let mut first = String::new();
    if reader.read_line(&mut first).unwrap_or(0) == 0 {
        return;
    }
    let mut len = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
            break;
        }
        if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            len = v.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0u8; len];
    let _ = reader.read_exact(&mut body);
    let mut words = first.split(' ');
    let (method, target) = (words.next().unwrap_or("GET"), words.next().unwrap_or("/"));
    if target.ends_with("/token") && String::from_utf8_lossy(&body).contains("grant_type=refresh_token") {
        let held = {
            let mut st = shared.lock().unwrap();
            st.refreshes += 1;
            st.knobs.refresh_held.clone()
        };
        if let Some(held) = held {
            drop(held.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        }
    }
    if target.ends_with("/revoke") {
        let wait = shared.lock().unwrap().knobs.revoke_after;
        std::thread::sleep(wait);
    }
    let (status, out, location) = shared.lock().unwrap().answer(method, target, &body, base);
    let out = match out {
        Value::Null => Vec::new(),
        Value::String(raw) => raw.into_bytes(),
        json => json.to_string().into_bytes(),
    };
    let mut head = format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n", out.len());
    if let Some(loc) = location {
        head.push_str(&format!("Location: {loc}\r\n"));
    }
    head.push_str("\r\n");
    let _ = s.write_all(head.as_bytes());
    let _ = s.write_all(&out);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::oauth::unpct;
    use serde_json::Value;
    use std::io::{Read, Write};
    use std::net::TcpStream;

    /// One HTTP request to the fake, answered to the end (it always closes the connection).
    fn request(base: &str, req: &str) -> (u16, Vec<(String, String)>, Vec<u8>) {
        let port = base.rsplit(':').next().unwrap_or("80");
        let mut s = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
        s.write_all(req.as_bytes()).unwrap();
        let mut raw = Vec::new();
        s.read_to_end(&mut raw).unwrap();
        let pos = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or(raw.len());
        let head = String::from_utf8_lossy(&raw[..pos]).to_string();
        let mut lines = head.split("\r\n");
        let status: u16 = lines.next().unwrap_or("").split(' ').nth(1).unwrap_or("0").parse().unwrap_or(0);
        let headers = lines.filter_map(|l| l.split_once(':').map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))).collect();
        (status, headers, raw[pos + 4..].to_vec())
    }

    fn get(base: &str, path: &str) -> (u16, Vec<(String, String)>, Vec<u8>) {
        request(base, &format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"))
    }

    fn post(base: &str, path: &str, body: &str) -> (u16, Vec<(String, String)>, Vec<u8>) {
        request(
            base,
            &format!(
                "POST {path} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            ),
        )
    }

    fn auth(f: &FakeOidc, state: &str, nonce: &str, scope: &str, challenge: &str) -> String {
        let (status, headers, _) = get(
            &f.base,
            &format!(
                "/realms/demo/auth?client_id={CLIENT}&redirect_uri=http://127.0.0.1:9/cb&response_type=code&scope={scope}&state={state}&code_challenge={challenge}&code_challenge_method=S256&nonce={nonce}"
            ),
        );
        assert_eq!(status, 302, "the authorization page redirects");
        let location = headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("location")).map(|(_, v)| v.clone()).unwrap();
        assert!(location.starts_with("http://127.0.0.1:9/cb?"), "{location}");
        let q = location.split('?').nth(1).unwrap_or("");
        let get = |k: &str| q.split('&').filter_map(|kv| kv.split_once('=')).find(|(n, _)| *n == k).map(|(_, v)| unpct(v));
        assert_eq!(get("state").as_deref(), Some(state));
        get("code").unwrap_or_else(|| panic!("no code in {location}"))
    }

    #[test]
    fn the_fake_issuer_hands_out_tokens_for_a_verified_code() {
        let f = start(Knobs::default());
        // Discovery names the issuer and its two endpoints.
        let (status, _, out) = get(&f.base, "/realms/demo/.well-known/openid-configuration");
        assert_eq!(status, 200);
        let doc: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(doc["issuer"].as_str(), Some(format!("{}/realms/demo", f.base).as_str()));
        assert_eq!(doc["authorization_endpoint"].as_str(), Some(format!("{}/realms/demo/auth", f.base).as_str()));
        assert_eq!(doc["token_endpoint"].as_str(), Some(format!("{}/realms/demo/token", f.base).as_str()));
        // A code plus its S256 verifier gives tokens, and an ID token naming the account.
        let (verifier, challenge) = crate::oauth::pkce().unwrap();
        let code = auth(&f, "st1", "n1", "openid%20email%20offline_access", &challenge);
        let body =
            format!("grant_type=authorization_code&code={code}&redirect_uri=http://127.0.0.1:9/cb&code_verifier={verifier}&client_id={CLIENT}");
        let (status, _, out) = post(&f.base, "/realms/demo/token", &body);
        assert_eq!(status, 200, "{}", String::from_utf8_lossy(&out));
        let v: Value = serde_json::from_slice(&out).unwrap();
        let access = v["access_token"].as_str().unwrap().to_string();
        let refresh = v["refresh_token"].as_str().unwrap().to_string();
        let id_token = v["id_token"].as_str().unwrap();
        assert_eq!(crate::oauth::id_token_claim(id_token, "iss").as_deref(), Some(format!("{}/realms/demo", f.base).as_str()));
        assert_eq!(crate::oauth::id_token_claim(id_token, "aud").as_deref(), Some(CLIENT));
        assert_eq!(crate::oauth::id_token_claim(id_token, "email").as_deref(), Some(EMAIL));
        assert_eq!(crate::oauth::id_token_claim(id_token, "nonce").as_deref(), Some("n1"));
        assert_eq!(f.access_token(), access);
        assert_eq!(f.refresh_token(), refresh);
        // A wrong verifier is refused…
        let (_, challenge2) = crate::oauth::pkce().unwrap();
        let (wrong, _) = crate::oauth::pkce().unwrap();
        let code2 = auth(&f, "st2", "n2", "openid%20email", &challenge2);
        let body = format!("grant_type=authorization_code&code={code2}&redirect_uri=http://127.0.0.1:9/cb&code_verifier={wrong}&client_id={CLIENT}");
        let (status, _, out) = post(&f.base, "/realms/demo/token", &body);
        assert_eq!(status, 400, "{}", String::from_utf8_lossy(&out));
        assert_eq!(serde_json::from_slice::<Value>(&out).unwrap()["error"].as_str(), Some("invalid_grant"));
        // …and a code is spent: replaying the first one is refused too.
        let body =
            format!("grant_type=authorization_code&code={code}&redirect_uri=http://127.0.0.1:9/cb&code_verifier={verifier}&client_id={CLIENT}");
        let (status, _, out) = post(&f.base, "/realms/demo/token", &body);
        assert_eq!(status, 400, "{}", String::from_utf8_lossy(&out));
        // A refresh token gives new tokens, a new refresh token each time.
        let body = format!("grant_type=refresh_token&refresh_token={refresh}&client_id={CLIENT}");
        let (status, _, out) = post(&f.base, "/realms/demo/token", &body);
        assert_eq!(status, 200, "{}", String::from_utf8_lossy(&out));
        let v: Value = serde_json::from_slice(&out).unwrap();
        assert_ne!(v["refresh_token"].as_str().unwrap(), refresh, "a new refresh token each time");
        assert_eq!(f.refresh_token(), v["refresh_token"].as_str().unwrap());
        // The trace has the request lines, never a query: the authorization page's query carries
        // the state and the nonce.
        assert!(f.seen().iter().any(|l| l == "GET /realms/demo/auth"));
        assert!(f.seen().iter().all(|l| !l.contains("state=") && !l.contains("nonce=") && !l.contains("code=")), "{:?}", f.seen());
    }
}
