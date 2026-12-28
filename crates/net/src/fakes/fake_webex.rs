// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! An in-memory Webex on localhost, for tests: meetings (made, changed, deleted), who is signed
//! in, and the sign-in service's token form, with a bearer token; and, with a [`Chat`], spaces,
//! their messages and members, and files.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use super::Stop;

use serde_json::{Value, json};

use crate::oauth::unpct;

/// Spaces, messages, members, people and files.
pub mod chat;
/// An account with spaces, for other crates' tests too.
pub mod sample;

pub use chat::Chat;

pub const TOKEN: &str = "test-token";
/// The integration's client secret: the token form takes no other.
pub const SECRET: &str = "test-secret";
/// A refresh token the token form no longer takes.
pub const REVOKED: &str = "revoked";

#[derive(Default)]
pub struct Data {
    /// The meetings, as Webex answers them.
    pub meetings: Vec<Value>,
    /// Every request, as `METHOD path` with its query.
    pub calls: Vec<String>,
    /// The JSON bodies of the requests.
    pub bodies: Vec<Value>,
    /// The next answers to anything but the token form, (status, body), in place of what the
    /// request would get. A string goes out as it is: an answer that isn't JSON.
    pub refuse: VecDeque<(u16, Value)>,
    /// Tokens the form has given.
    pub refreshes: usize,
    /// Each token comes with a new refresh token, not the one it was asked with.
    pub rotate: bool,
    /// The only refresh token the form still takes: under `rotate`, the last it gave, or what a
    /// test sets (a sign-in of its own). `None`: any.
    pub latest: Option<String>,
    /// The permissions the token form says it gave.
    pub scope: Option<String>,
    /// The spaces of the account; none: only meetings.
    pub chat: Option<Chat>,
    /// A form with a file isn't read while a test holds this: the send stays under way.
    pub hold: Arc<Mutex<()>>,
    /// The next request that begins so is answered as things are when it comes, but only once a test
    /// lets go of this.
    pub late: Option<(&'static str, Arc<Mutex<()>>)>,
}

/// An answer: its status, the headers it has besides the usual ones, and its body (`null`: none;
/// a string: as it is).
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Value,
    /// What was asked is done, and the connection closed without a word.
    pub lost: bool,
    /// The bytes sent in place of `body`, a file's; `zeros`: this many after them, no length said.
    pub bytes: Option<Vec<u8>>,
    pub zeros: Option<u64>,
}

impl From<(u16, Value)> for Reply {
    fn from((status, body): (u16, Value)) -> Reply {
        Reply { status, headers: Vec::new(), body, lost: false, bytes: None, zeros: None }
    }
}

impl Data {
    /// The answer to a request.
    fn reply(&mut self, base: &str, method: &str, target: &str, authorized: bool, body: &[u8]) -> Reply {
        let asks_chat = authorized && self.refuse.is_empty() && target != "/v1/access_token";
        if let Some(chat) = self.chat.as_mut().filter(|_| asks_chat)
            && let Some(reply) = chat.answer(base, method, target, body)
        {
            self.calls.push(format!("{method} {target}"));
            return reply;
        }
        self.answer(method, target, authorized, body).into()
    }

    /// The answer to a request about anything but the spaces: its status and body.
    fn answer(&mut self, method: &str, target: &str, authorized: bool, body: &[u8]) -> (u16, Value) {
        self.calls.push(format!("{method} {target}"));
        if (method, target) == ("POST", "/v1/access_token") {
            return self.token(body);
        }
        if let Ok(v) = serde_json::from_slice(body) {
            self.bodies.push(v);
        }
        if let Some(r) = self.refuse.pop_front() {
            return r;
        }
        if !authorized {
            return (401, json!({"message": "The request requires a valid access token."}));
        }
        let id = target.split('?').next().and_then(|p| p.strip_prefix("/v1/meetings/"));
        match (method, target, id) {
            ("POST", "/v1/meetings", _) => self.make(body),
            ("GET", "/v1/people/me", _) => (200, json!({"id": "p1", "emails": ["zoe@acme.example", "z@acme.example"], "displayName": "Zoe"})),
            ("PATCH", _, Some(id)) => self.change(id, body),
            ("DELETE", _, Some(id)) => self.remove(id),
            _ => (404, json!({"message": "The requested resource could not be found."})),
        }
    }

    fn token(&mut self, form: &[u8]) -> (u16, Value) {
        let text = String::from_utf8_lossy(form);
        let get = |k: &str| text.split('&').filter_map(|kv| kv.split_once('=')).find(|(n, _)| *n == k).map(|(_, v)| unpct(v));
        let asked = get("refresh_token").unwrap_or_default();
        let replaced = self.latest.as_ref().is_some_and(|latest| *latest != asked);
        if get("client_secret").as_deref() != Some(SECRET) || asked == REVOKED || replaced {
            return (400, json!({"message": "The refresh token provided is expired, revoked, malformed, or invalid."}));
        }
        self.refreshes += 1;
        // A sign-in by the browser (its code) is given its first refresh token.
        let asked = if get("grant_type").as_deref() == Some("authorization_code") { "first".into() } else { asked };
        let refresh = if self.rotate { format!("rotated-{}", self.refreshes) } else { asked };
        if self.rotate {
            self.latest = Some(refresh.clone());
        }
        let mut given = json!({"access_token": TOKEN, "expires_in": 1_209_600, "refresh_token": refresh, "token_type": "Bearer"});
        given["refresh_token_expires_in"] = json!(7_775_999);
        if let Some(scope) = &self.scope {
            given["scope"] = json!(scope);
        }
        (200, given)
    }

    fn make(&mut self, body: &[u8]) -> (u16, Value) {
        if let Some(refused) = other_offset(body) {
            return refused;
        }
        let n = self.meetings.len() + 1;
        let id = format!("m{n}");
        let number = format!("26234567{n:02}");
        let mut m: Value = serde_json::from_slice(body).unwrap_or_else(|_| json!({}));
        m["id"] = json!(id);
        m["webLink"] = json!(format!("https://acme.webex.com/acme/j.php?MTID={id}"));
        m["meetingNumber"] = json!(number);
        m["password"] = json!("Xy7qT2");
        m["sipAddress"] = json!(format!("{number}@acme.webex.com"));
        self.meetings.push(m.clone());
        (200, m)
    }

    fn change(&mut self, id: &str, body: &[u8]) -> (u16, Value) {
        if let Some(refused) = other_offset(body) {
            return refused;
        }
        let Some(m) = self.meetings.iter_mut().find(|m| m["id"] == id) else {
            return (404, json!({"message": "The requested resource could not be found."}));
        };
        if let Ok(Value::Object(changed)) = serde_json::from_slice(body) {
            for (k, v) in changed {
                m[k] = v;
            }
        }
        (200, m.clone())
    }

    fn remove(&mut self, id: &str) -> (u16, Value) {
        let was = self.meetings.len();
        self.meetings.retain(|m| m["id"] != id);
        if self.meetings.len() == was { (404, json!({"message": "The requested resource could not be found."})) } else { (204, Value::Null) }
    }
}

pub struct Server {
    /// The API address (`…/v1`).
    pub base: String,
    pub data: Arc<Mutex<Data>>,
    /// Ends the listening thread when the server is dropped.
    pub(crate) _stop: Stop,
}

/// What Webex answers, word for word, to a time whose offset isn't the one its `timezone` has then.
fn other_offset(body: &[u8]) -> Option<(u16, Value)> {
    let v: Value = serde_json::from_slice(body).ok()?;
    let zone = v["timezone"].as_str()?;
    ["start", "end"].iter().filter_map(|k| v[*k].as_str()).find_map(|at| {
        let clock = at.get(..19)?;
        let said = quatrelle_jmap::utc_date(&format!("{clock}Z"))?.saturating_sub(quatrelle_jmap::utc_date(at)?);
        let its = quatrelle_model::zone::Zone::named(zone)?.offset_at(quatrelle_jmap::utc_date(at)?);
        (said != its).then(|| (400, json!({"message": format!("timezone '{zone}' and timezone offset in '{at}' do not match")})))
    })
}

/// Start the server; it runs until the test process ends.
pub fn serve(data: Data) -> Server {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}/v1", l.local_addr().unwrap().port());
    let api = base.clone();
    let data = Arc::new(Mutex::new(data));
    let shared = data.clone();
    let stop = Stop::new(&l);
    let done = stop.flag();
    std::thread::spawn(move || {
        for conn in l.incoming() {
            if done.load(Ordering::SeqCst) {
                break;
            }
            let Ok(s) = conn else { continue };
            let (shared, api) = (shared.clone(), api.clone());
            // Each on its own: a long one holds none of the others.
            std::thread::spawn(move || answer(s, &shared, &api));
        }
    });
    Server { base, data, _stop: stop }
}

/// One request, read and answered.
fn answer(mut s: TcpStream, shared: &Mutex<Data>, api: &str) {
    let mut reader = BufReader::new(s.try_clone().unwrap());
    let mut first = String::new();
    if reader.read_line(&mut first).unwrap_or(0) == 0 {
        return;
    }
    let (mut len, mut authorized, mut form) = (0usize, false, false);
    let bearer = format!("Bearer {TOKEN}");
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
            break;
        }
        let lower = line.to_ascii_lowercase();
        if let Some(v) = lower.strip_prefix("content-length:") {
            len = v.trim().parse().unwrap_or(0);
        }
        form |= lower.starts_with("content-type: multipart/form-data");
        authorized |= line.split_once(':').is_some_and(|(k, v)| k.eq_ignore_ascii_case("authorization") && v.trim() == bearer);
    }
    if form {
        let hold = shared.lock().unwrap().hold.clone();
        drop(hold.lock());
    }
    let mut body = vec![0u8; len];
    // Cut before its end: never a request.
    if reader.read_exact(&mut body).is_err() {
        return;
    }
    let mut words = first.split(' ');
    let (method, target) = (words.next().unwrap_or("GET"), words.next().unwrap_or("/"));
    let (reply, late) = {
        let mut data = shared.lock().unwrap();
        let call = format!("{method} {target}");
        let late = data.late.take_if(|(start, _)| call.starts_with(*start));
        (data.reply(api, method, target, authorized, &body), late)
    };
    if let Some((_, held)) = late {
        drop(held.lock());
    }
    if reply.lost {
        return;
    }
    let out = match (reply.bytes, reply.body) {
        (Some(bytes), _) => bytes,
        (None, Value::Null) => Vec::new(),
        (None, Value::String(raw)) => raw.into_bytes(),
        (None, json) => json.to_string().into_bytes(),
    };
    let mut head = format!("HTTP/1.1 {} X\r\nConnection: close\r\n", reply.status);
    for (name, value) in &reply.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    // An answer to `HEAD` says the length of what it doesn't send; one that says a type or a length of its
    // own isn't given another.
    let says = |name: &str| reply.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case(name));
    if method != "HEAD" && !says("Content-Type") {
        head.push_str("Content-Type: application/json\r\n");
    }
    if method != "HEAD" && !says("Content-Length") && reply.zeros.is_none() {
        head.push_str(&format!("Content-Length: {}\r\n", out.len()));
    }
    head.push_str("\r\n");
    let _ = s.write_all(head.as_bytes());
    if method == "HEAD" {
        return;
    }
    let _ = s.write_all(&out);
    let _ = std::io::copy(&mut std::io::repeat(0).take(reply.zeros.unwrap_or(0)), &mut s);
}
