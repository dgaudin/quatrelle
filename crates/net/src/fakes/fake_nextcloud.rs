// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An in-memory Nextcloud on localhost, for tests: its status, its capabilities (Talk or not),
//! the browser sign-in (Login Flow v2, done after a set number of polls), app passwords (one
//! from a typed password, its revocation), who is signed in, and Talk's conversations (made,
//! renamed, unbound from their event, deleted), the user's files and their public links, and
//! Client Push's addresses, tokens and WebSocket.
//!
//! It notes every request it is sent, its `Authorization` masked (`Basic <redacted>`): a test
//! reads the log, never a credential. The poll's form (it carries the poll token) isn't noted, nor
//! a link's password.

use super::Stop;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use crate::imap::base64;
use crate::oauth::unpct;

mod cloud;
mod notes;
mod people;
mod push;
mod search;
mod status;
mod talk;
mod webdav;

pub use cloud::{LinkRules, Share};
pub use notes::FakeNote;
pub use people::{Directory, FakeEntry};
pub use push::{FakePush, Said};
pub use search::{FakeHit, Search};
pub use status::{Statuses, UserStatus};
pub use talk::{
    Avatars, Chat, ChatRoom, Doors, FakeLater, FakePoll, FakeThread, Invitation, Membership, Message, Mishap, Polls, RuleBook, Scheduling,
    SharedLists, ThreadBook,
};
pub use webdav::{Attachments, FakePreview, Files};

/// The login the server knows the user by.
pub const LOGIN: &str = "ana";
/// The user's own password (the directory's), which a person types.
pub const PASSWORD: &str = "directory-pass-1";
/// The app password the server gives, by the browser or for the typed password.
pub const APP_PASSWORD: &str = "app-pass-7f3e9a";
/// The token the Login Flow is polled with.
pub const POLL_TOKEN: &str = "poll-token-51c2d8";
/// The token in the page the Login Flow opens.
pub const FLOW_TOKEN: &str = "flow-token-b04e6f";

/// A request as the server noted it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    pub method: String,
    /// The path and its query.
    pub target: String,
    /// Its headers, `Authorization` masked.
    pub headers: Vec<(String, String)>,
    /// A digest of its `Authorization` (never the value itself): which sign-in it showed.
    pub authorization: Option<u64>,
    /// The form of a request to Talk or the user status app (no secret in it), decoded.
    pub form: Vec<(String, String)>,
}

impl Call {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    /// Whether it showed the bearer `token` (compared by digest: the log never keeps it).
    pub fn shows_bearer(&self, token: &str) -> bool {
        self.authorization == Some(digest(&format!("Bearer {token}")))
    }

    /// Whether it showed the sign-in of `login` with `password`.
    pub fn shows(&self, login: &str, password: &str) -> bool {
        self.authorization == Some(digest(&basic(login, password)))
    }

    /// `METHOD path` without the query.
    pub fn route(&self) -> String {
        format!("{} {}", self.method, self.target.split('?').next().unwrap_or_default())
    }
}

/// A Talk conversation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Room {
    pub token: String,
    pub name: String,
    pub kind: i64,
    /// `event` for a conversation that belongs to an event, empty for an ordinary one.
    pub object_type: String,
    pub object_id: String,
}

/// Where the Login Flow says its parts are, in place of this server's own address (the probe of
/// another origin).
#[derive(Default)]
pub struct LoginServer {
    /// The page to open.
    pub login: Option<String>,
    /// Where to poll.
    pub poll: Option<String>,
    /// The server signed in to.
    pub server: Option<String>,
}

#[derive(Default)]
pub struct Data {
    /// The server's own address, set by [`serve`].
    pub base: String,
    /// Every request, in order.
    pub calls: Vec<Call>,
    /// The JSON bodies of the requests.
    pub bodies: Vec<Value>,
    /// What time it is on the server (the `Date` of its answers), in seconds since 1970; none: no
    /// answer is dated.
    pub date: Option<i64>,
    /// [`date`](Self::date) by a clock that goes on (the test's), asked at each answer, when `date`
    /// says nothing: a real server's answers aren't all of the same second.
    pub dated_by: Option<Box<dyn Fn() -> i64 + Send + Sync>>,
    /// The next answers, (status, raw body), in place of what any request would get.
    pub next: VecDeque<(u16, String)>,
    /// The conversations.
    pub rooms: Vec<Room>,
    /// Talk isn't installed.
    pub no_talk: bool,
    /// Talk can't unbind a conversation from its event.
    pub no_unbind: bool,
    /// The server is in maintenance.
    pub maintenance: bool,
    /// How many polls answer "not yet" before the sign-in is done.
    pub pending_polls: usize,
    /// How many polls, first, get no answer at all: the connection closes (Wi-Fi gone a moment,
    /// a proxy restarting).
    pub dropped_polls: usize,
    /// Set as the poll that ends the sign-in is answered: a cancel crossing the answer.
    pub on_signed_in: Option<Arc<AtomicBool>>,
    /// See [`LoginServer`].
    pub login_server: LoginServer,
    /// The account has two-factor authentication: the typed password alone is refused.
    pub two_factor: bool,
    /// The app password was revoked.
    pub revoked: bool,
    /// The access token taken as a sign-in (`Authorization: Bearer <token>`), when there is one.
    pub bearer: Option<String>,
    /// Talk's chat.
    pub chat: Chat,
    /// The notifications.
    pub notes: notes::Notes,
    /// The user status app.
    pub statuses: Statuses,
    /// The unified search.
    pub search: Search,
    /// The directory of people, groups and teams.
    pub directory: Directory,
    /// The user's files.
    pub dav: Files,
    /// The user's own id on the server when it isn't the login (`cloud/user` says it, and the
    /// files are under it).
    pub user_id: Option<String>,
    /// Headers the answer to the request being served carries besides the usual ones.
    pub headers_out: Vec<(String, String)>,
    /// The raw body (its content type and bytes) of the answer to the request being served, in
    /// place of the JSON one.
    pub raw_out: Option<(String, Vec<u8>)>,
    /// The path the server is installed under (`/nextcloud`), empty at the host's root: every
    /// request's path starts with it, and so does every address it gives.
    pub under: String,
    /// What public links may be.
    pub links: LinkRules,
    /// Client Push (notify_push).
    pub push: FakePush,
}

/// Who a request comes from.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Who {
    Nobody,
    /// The login and the typed password.
    Typed,
    /// The login and the app password.
    App,
    Bearer,
}

impl Who {
    /// Signed in for the user's own data: with the app password or the access token.
    fn signed(self) -> bool {
        matches!(self, Who::App | Who::Bearer)
    }
}

/// An OCS answer: its envelope, with this status, around `data`.
fn ocs(status: u16, data: Value) -> (u16, Value) {
    let ok = (200..300).contains(&status);
    let meta = json!({"status": if ok { "ok" } else { "failure" }, "statuscode": status, "message": if ok { "OK" } else { "" }});
    (status, json!({"ocs": {"meta": meta, "data": data}}))
}

fn basic(login: &str, password: &str) -> String {
    format!("Basic {}", base64(format!("{login}:{password}").as_bytes()))
}

/// What the log keeps of an `Authorization`: a digest, to compare with a sign-in, not to read.
fn digest(value: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut h);
    h.finish()
}

/// A form as the log keeps it: a link's `password` masked.
fn noted_form(body: &[u8]) -> Vec<(String, String)> {
    let mut form = talk::form_pairs(body);
    for (k, v) in &mut form {
        if k == "password" && !v.is_empty() {
            *v = "<redacted>".into();
        }
    }
    form
}

/// A header's value as the log keeps it: `Authorization`'s masked.
fn masked(name: &str, value: &str) -> String {
    if !name.eq_ignore_ascii_case("authorization") {
        return value.to_string();
    }
    match value.split_once(' ') {
        Some((scheme, _)) => format!("{scheme} <redacted>"),
        None => "<redacted>".into(),
    }
}

const ROOM: &str = "/ocs/v2.php/apps/spreed/api/v4/room";

impl Data {
    fn who(&self, authorization: Option<&str>) -> Who {
        match authorization {
            Some(a) if a == basic(LOGIN, APP_PASSWORD) && !self.revoked => Who::App,
            Some(a) if a == basic(LOGIN, PASSWORD) => Who::Typed,
            Some(a) if self.bearer.as_ref().is_some_and(|t| a == format!("Bearer {t}")) => Who::Bearer,
            _ => Who::Nobody,
        }
    }

    /// The answer to a request: its status and body (`null`: none; a string goes out as it is).
    /// Status 0: none, the connection closes.
    fn answer(&mut self, method: &str, target: &str, headers: &[(String, String)], body: &[u8]) -> (u16, Value) {
        let get = |name: &str| headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str());
        self.calls.push(Call {
            method: method.into(),
            target: target.into(),
            headers: headers.iter().map(|(k, v)| (k.clone(), masked(k, v))).collect(),
            authorization: get("authorization").map(digest),
            form: if target.contains("/apps/spreed/") || target.contains("/apps/user_status/") || target.contains("/files_sharing/") {
                noted_form(body)
            } else if Data::is_search(target.split('?').next().unwrap_or_default()) || target.contains(people::AUTOCOMPLETE) {
                // What was searched for, decoded, to compare with.
                talk::params(target, b"")
            } else {
                Vec::new()
            },
        });
        self.headers_out.clear();
        if let Some(date) = self.date.or_else(|| self.dated_by.as_ref().map(|now| now())) {
            self.headers_out.push(("Date".into(), crate::fake_graph::http_date(date)));
        }
        self.raw_out = None;
        let path = target.split('?').next().unwrap_or_default();
        let path = if self.under.is_empty() { path } else { path.strip_prefix(self.under.as_str()).unwrap_or(path) };
        if let Ok(v) = serde_json::from_slice::<Value>(body) {
            self.bodies.push(v);
        }
        if let Some((status, raw)) = self.next.pop_front() {
            return (status, Value::String(raw));
        }
        match (method, path) {
            ("GET", "/status.php") => return self.status(),
            ("POST", push::PRE_AUTH) => {
                let who = self.who(get("Authorization"));
                return self.pre_auth(who, get("OCS-APIRequest") == Some("true"));
            }
            ("POST", "/index.php/login/v2") => return self.flow(),
            ("POST", "/login/v2/poll") => return self.poll(body),
            _ => {}
        }
        if method == "GET" && path == "/index.php/core/preview" {
            let signed = self.who(get("Authorization")).signed();
            return self.preview_call(target, signed);
        }
        if self.who(get("Authorization")).signed()
            && let Some(found) = self.query_call(method, path, body)
        {
            return found;
        }
        if Data::is_files(path) {
            if !self.who(get("Authorization")).signed() {
                return (401, Value::Null);
            }
            return self.files_call(method, path, get("Depth"), body);
        }
        if !path.starts_with("/ocs/v2.php/") {
            return (404, json!({"message": "Page not found"}));
        }
        if get("OCS-APIRequest") != Some("true") {
            return (412, json!({"message": "CSRF check failed"}));
        }
        let who = self.who(get("Authorization"));
        if Data::is_notes(path) {
            if !who.signed() {
                return ocs(401, json!({}));
            }
            return self.notes_call(method, path, get("If-None-Match"));
        }
        if Data::is_search(path) {
            if !who.signed() {
                return ocs(401, json!({}));
            }
            return self.search_call(method, path, target);
        }
        if path == people::AUTOCOMPLETE {
            if !who.signed() {
                return ocs(401, json!({}));
            }
            return self.directory_call(method, target);
        }
        if Data::is_status(path) {
            if !who.signed() {
                return ocs(401, json!({}));
            }
            return self.status_call(method, path, body);
        }
        if Data::is_chat(method, path) || self.is_chat_room_write(method, path) || Data::is_chat_room_made(method, path, body) {
            if !who.signed() {
                return ocs(401, json!({}));
            }
            if self.no_talk {
                return (404, json!({"message": "Page not found"}));
            }
            return self.chat_call(method, path, target, body);
        }
        match (method, path) {
            ("POST", cloud::SHARES) if who.signed() => self.share(body),
            _ if who.signed() && path.starts_with(&format!("{}/", cloud::SHARES)) => {
                self.share_call(method, path.get(cloud::SHARES.len() + 1..).unwrap_or_default(), body)
            }
            ("GET", "/ocs/v2.php/core/getapppassword") => match who {
                Who::Typed if self.two_factor => ocs(401, json!({})),
                Who::Typed => ocs(200, json!({"apppassword": APP_PASSWORD})),
                Who::App => ocs(403, json!({})),
                _ => ocs(401, json!({})),
            },
            ("DELETE", "/ocs/v2.php/core/apppassword") => match who {
                Who::App => {
                    self.revoked = true;
                    ocs(200, json!([]))
                }
                Who::Typed => ocs(403, json!({})),
                _ => ocs(401, json!({})),
            },
            ("GET", "/ocs/v2.php/cloud/capabilities") => self.capabilities(),
            ("GET", "/ocs/v2.php/cloud/user") => match who {
                Who::App | Who::Bearer => ocs(200, json!({"id": self.user_id.as_deref().unwrap_or(LOGIN), "displayname": "Ana Lima"})),
                _ => ocs(401, json!({})),
            },
            _ if path.starts_with(ROOM) => {
                if !who.signed() {
                    return ocs(401, json!({}));
                }
                if self.no_talk {
                    return (404, json!({"message": "Page not found"}));
                }
                self.talk(method, path.get(ROOM.len()..).unwrap_or_default(), body)
            }
            _ => ocs(404, json!({})),
        }
    }

    fn status(&self) -> (u16, Value) {
        let status = json!({
            "installed": true, "maintenance": self.maintenance, "needsDbUpgrade": false, "version": "31.0.0.0",
            "versionstring": "31.0.0", "edition": "", "productname": "Nextcloud", "extendedSupport": false,
        });
        (200, status)
    }

    fn capabilities(&self) -> (u16, Value) {
        let mut caps = json!({"core": {"pollinterval": 60, "webdav-root": "remote.php/webdav"}, "files_sharing": self.sharing_caps()});
        if !self.no_talk {
            let mut features = vec!["audio", "video", "chat-v2", "conversation-v4", "guest-signaling"];
            if !self.chat.features_off.contains(&"invite-groups-and-mails") {
                features.push("invite-groups-and-mails");
            }
            if !self.no_unbind {
                features.push("unbind-conversation");
            }
            let mut config = json!({"call": {"enabled": true}});
            if self.chat.caps {
                features.extend([
                    "chat-read-marker",
                    "chat-read-status",
                    "federation-v1",
                    "federated-shared-items",
                    "chat-keep-notifications",
                    "reactions",
                    "edit-messages",
                    "delete-messages",
                ]);
                features.extend(self.chat_settings_features());
                if !self.chat.no_context {
                    features.push("chat-get-context");
                }
                if !self.chat.no_read_last {
                    features.push("chat-read-last");
                }
                if self.chat.delete_unlimited {
                    features.push("delete-messages-unlimited");
                }
                config["chat"] = json!({"max-length": self.chat.max_length});
                if !self.chat.read_privacy.is_null() {
                    config["chat"]["read-privacy"] = self.chat.read_privacy.clone();
                }
                let m = &self.chat.membership;
                config["conversations"] = json!({"can-create": !m.no_groups, "force-passwords": self.chat.force_passwords});
                if let Some(most) = self.chat.description_max {
                    config["conversations"]["description-length"] = json!(most);
                }
                config["federation"] = json!({"enabled": !m.no_federation, "outgoing-enabled": !m.no_federation, "incoming-enabled": true});
                config["attachments"] = json!({"folder": "/Talk", "conversation-subfolders": !self.chat.no_subfolders});
            }
            caps["spreed"] = json!({"features": features, "config": config, "version": "21.0.0"});
        }
        if self.statuses.app {
            caps["user_status"] = json!({"enabled": true, "restore": true, "supports_emoji": true});
        }
        if let Some(push) = self.push_caps() {
            caps["notify_push"] = push;
        }
        ocs(200, json!({"version": {"major": 31, "string": "31.0.0"}, "capabilities": caps}))
    }

    fn flow(&self) -> (u16, Value) {
        let at = &self.login_server;
        let login = at.login.clone().unwrap_or_else(|| format!("{}/login/v2/flow/{FLOW_TOKEN}", self.base));
        let poll = at.poll.clone().unwrap_or_else(|| format!("{}/login/v2/poll", self.base));
        (200, json!({"poll": {"token": POLL_TOKEN, "endpoint": poll}, "login": login}))
    }

    fn poll(&mut self, form: &[u8]) -> (u16, Value) {
        if self.dropped_polls > 0 {
            self.dropped_polls -= 1;
            return (0, Value::Null);
        }
        let text = String::from_utf8_lossy(form);
        let token = text.split('&').filter_map(|kv| kv.split_once('=')).find(|(k, _)| *k == "token").map(|(_, v)| unpct(v));
        if token.as_deref() != Some(POLL_TOKEN) {
            return (404, json!([]));
        }
        if self.pending_polls > 0 {
            self.pending_polls -= 1;
            return (404, json!([]));
        }
        let server = self.login_server.server.clone().unwrap_or_else(|| self.base.clone());
        if let Some(flag) = &self.on_signed_in {
            flag.store(true, Ordering::Relaxed);
        }
        (200, json!({"server": server, "loginName": LOGIN, "appPassword": APP_PASSWORD}))
    }

    /// A request to Talk's conversations, `rest` the path after `…/room`.
    fn talk(&mut self, method: &str, rest: &str, body: &[u8]) -> (u16, Value) {
        let params: Value = serde_json::from_slice(body).unwrap_or_else(|_| talk::form_json(body));
        let (token, object) = match rest.strip_prefix('/') {
            Some(t) => match t.strip_suffix("/object") {
                Some(t) => (t, true),
                None => (t, false),
            },
            None => ("", false),
        };
        let at = self.rooms.iter().position(|r| r.token == token);
        match (method, token.is_empty(), object, at) {
            ("POST", true, _, _) => {
                let room = Room {
                    token: format!("r{:07}", self.rooms.len() + 1),
                    name: params["roomName"].as_str().unwrap_or_default().into(),
                    kind: params["roomType"].as_i64().unwrap_or_default(),
                    object_type: params["objectType"].as_str().unwrap_or_default().into(),
                    object_id: params["objectId"].as_str().unwrap_or_default().into(),
                };
                let data =
                    json!({"token": room.token, "name": room.name, "type": room.kind, "objectType": room.object_type, "objectId": room.object_id});
                self.rooms.push(room);
                ocs(201, data)
            }
            (_, false, _, None) => ocs(404, json!({})),
            ("DELETE", false, true, Some(i)) => {
                if self.no_unbind {
                    return (404, json!({"message": "Page not found"}));
                }
                let room = &mut self.rooms[i];
                if room.object_type != "event" {
                    return ocs(400, json!({"error": "object-type"}));
                }
                room.object_type.clear();
                room.object_id.clear();
                ocs(200, json!({"token": room.token}))
            }
            ("PUT", false, false, Some(i)) => {
                let room = &mut self.rooms[i];
                if room.object_type == "event" {
                    return ocs(400, json!({"error": "event"}));
                }
                room.name = params["roomName"].as_str().unwrap_or_default().into();
                ocs(200, json!([]))
            }
            ("DELETE", false, false, Some(i)) => {
                self.rooms.remove(i);
                ocs(200, json!([]))
            }
            _ => ocs(405, json!({})),
        }
    }
}

pub struct Server {
    /// The server's address (`http://127.0.0.1:<port>`).
    pub base: String,
    pub data: Arc<Mutex<Data>>,
    /// Ends the listening thread when the server is dropped.
    pub(crate) _stop: Stop,
}

impl Server {
    /// The requests sent so far.
    pub fn calls(&self) -> Vec<Call> {
        self.data.lock().unwrap().calls.clone()
    }

    /// Give `user` a status: its kind, icon and message, the message clearing itself at `clear_at`
    /// (seconds since 1970; 0: never).
    pub fn set_user_status(&self, user: &str, status: &str, icon: &str, message: &str, clear_at: i64) {
        let given = UserStatus { status: status.into(), icon: icon.into(), message: message.into(), clear_at, user_defined: true };
        self.data.lock().unwrap().statuses.users.insert(user.into(), given);
    }

    /// The user's own status, as the server has it.
    pub fn own_status(&self) -> UserStatus {
        self.data.lock().unwrap().own().clone()
    }

    /// The `status` of every heartbeat the server was sent, in order.
    pub fn heartbeats(&self) -> Vec<String> {
        self.data.lock().unwrap().statuses.heartbeats.clone()
    }

    /// The user status app is installed, or not (every one of its routes is then a 404).
    pub fn set_user_status_app(&self, on: bool) {
        self.data.lock().unwrap().statuses.app = on;
    }

    /// Their routes, `METHOD path` without the query.
    pub fn routes(&self) -> Vec<String> {
        self.calls().iter().map(Call::route).collect()
    }
}

/// Start the server; it runs until the test process ends.
pub fn serve(mut data: Data) -> Server {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
    data.base.clone_from(&base);
    let data = Arc::new(Mutex::new(data));
    let shared = data.clone();
    let stop = Stop::new(&l);
    let done = stop.flag();
    std::thread::spawn(move || {
        for conn in l.incoming() {
            if done.load(Ordering::SeqCst) {
                break;
            }
            let Ok(mut s) = conn else { continue };
            let mut reader = BufReader::new(s.try_clone().unwrap());
            let mut first = String::new();
            if reader.read_line(&mut first).unwrap_or(0) == 0 {
                continue;
            }
            let mut headers = Vec::new();
            let mut len = 0usize;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                if let Some((k, v)) = line.trim_end().split_once(':') {
                    if k.eq_ignore_ascii_case("content-length") {
                        len = v.trim().parse().unwrap_or(0);
                    }
                    headers.push((k.trim().to_string(), v.trim().to_string()));
                }
            }
            let mut body = vec![0u8; len];
            // A body shorter than its length (the connection cut) is no request: Nextcloud
            // refuses an upload that didn't come whole.
            if reader.read_exact(&mut body).is_err() {
                continue;
            }
            let mut words = first.split(' ');
            let (method, target) = (words.next().unwrap_or("GET"), words.next().unwrap_or("/"));
            // Client Push's WebSocket is held on a thread of its own, with what was read past
            // its request.
            if let Some(key) = push::upgrade(method, target, &headers) {
                let read = reader.buffer().to_vec();
                drop(reader);
                push::websocket(s, read, key, shared.clone());
                continue;
            }
            let (status, out, extra, raw) = {
                let mut data = shared.lock().unwrap();
                let (status, out) = data.answer(method, target, &headers, &body);
                (status, out, std::mem::take(&mut data.headers_out), data.raw_out.take())
            };
            if status == 0 {
                continue;
            }
            let (kind, out) = match raw {
                Some(raw) => raw,
                None => {
                    let out = match out {
                        Value::Null => Vec::new(),
                        Value::String(raw) => raw.into_bytes(),
                        json => json.to_string().into_bytes(),
                    };
                    ("application/json".to_string(), out)
                }
            };
            let extra: String = extra.iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect();
            let head = format!("HTTP/1.1 {status} X\r\nContent-Type: {kind}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n", out.len());
            let _ = s.write_all(head.as_bytes());
            let _ = s.write_all(&out);
        }
    });
    Server { base, data, _stop: stop }
}
