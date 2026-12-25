// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! An in-memory JMAP server (RFC 8620/8621, the parts Quatrelle uses) on localhost, for tests:
//! the session, `Mailbox/get|set`, `Email/query|get|set|import`, `Identity/get`,
//! `EmailSubmission/set`, back-references, blob download and upload, Basic authentication, and
//! CORS for web pages (so the browser app can be tried against it: see
//! `serve_for_the_browser`).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use super::Stop;

use serde_json::{Map, Value, json};

pub const ACCOUNT: &str = "A1";
pub const USER: &str = "me@studio.example";
pub const PASSWORD: &str = "pw";
/// The most objects one `/get` takes (the session's `maxObjectsInGet`).
const MAX_GET: usize = 100;

#[derive(Clone, Debug)]
pub struct Mb {
    pub id: String,
    pub name: String,
    pub parent: Option<String>,
    pub role: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Em {
    pub id: String,
    pub blob: String,
    pub mailboxes: BTreeSet<String>,
    pub keywords: BTreeSet<String>,
    pub received: String,
}

#[derive(Default)]
pub struct Data {
    pub mailboxes: Vec<Mb>,
    pub emails: Vec<Em>,
    pub blobs: HashMap<String, Vec<u8>>,
    /// (email id, from, recipients)
    pub submissions: Vec<(String, String, Vec<String>)>,
    /// The next submissions are made, then the connection closed before the answer, this many
    /// times.
    pub sends_cut: usize,
    pub calls: Vec<String>,
    /// The envelope of each submission, its parameters included.
    pub envelopes: Vec<Value>,
    /// The account's submissions take delivery receipts (`submissionExtensions`, `DSN`).
    pub receipts: bool,
    /// The filters `Email/query` was asked, in order.
    pub queries: Vec<Value>,
    /// The VacationResponse singleton.
    pub vacation: Value,
    /// Open event streams (push).
    pub listeners: Vec<std::sync::mpsc::Sender<String>>,
    /// The next so many `Mailbox/get` calls fail (a server that didn't answer).
    pub fail_mailbox_get: u32,
    /// The account starts with no identity to send from (Stalwart's new accounts); those made
    /// with `Identity/set` are listed (their addresses).
    pub no_identity: bool,
    pub made_identities: Vec<String>,
    /// Each request's host, and whether it carried the password or the token.
    pub seen: Vec<(String, bool)>,
    /// The well-known address redirects to `/session` on this host (`127.0.0.1`, or
    /// `localhost`: the same server on another site), as providers redirect to their own.
    pub redirect_session: Option<String>,
    /// The session's URLs (`apiUrl`, `downloadUrl`…) named on `localhost`, another site.
    pub elsewhere: Vec<&'static str>,
    /// Every request, as `host path` (its `Host` header without the port).
    pub requests: Vec<String>,
    /// Emails `Email/set` won't destroy (`forbidden`), as in a mailbox the user may only read.
    pub keep: Vec<String>,
    /// The next so many `Email/set` calls that destroy are dropped, the connection closed
    /// before anything is done (a connection lost between a copy and the delete after it).
    pub destroys_cut: usize,
    /// The next so many `Email/import` calls answer a message made, and keep nothing.
    pub imports_lost: usize,
    /// The next so many `Email/import` calls are done, then the connection closed before the
    /// answer.
    pub imports_cut: usize,
    /// That many of them are answered before those that are cut.
    pub cut_skips: usize,
    /// Once this many more emails are imported, the others are refused (`overQuota`).
    pub quota_after: Option<usize>,
    /// Emails imported go in [`Data::keep`]: `Email/set` won't destroy them.
    pub keep_imported: bool,
    /// A header line the server writes at the top of each message imported (a server that
    /// doesn't keep a message as it was given).
    pub import_stamp: Option<String>,
    /// One message for each Message-ID: an import of one already there is `alreadyExists`,
    /// naming it (RFC 8621 §4.8).
    pub one_per_message_id: bool,
    /// Emails `Email/get` leaves out of its answer, neither given nor said not found.
    pub unsaid: Vec<String>,
    /// The size every email is said to be (`size`), whatever its source's.
    pub size_said: Option<usize>,
    /// The largest file it takes, as its session says (`maxSizeUpload`); a larger one is refused.
    pub max_upload: Option<u64>,
    /// How many files were uploaded, those refused too.
    pub uploads: usize,
    next: u32,
}

impl Data {
    fn id(&mut self, prefix: &str) -> String {
        self.next += 1;
        format!("{prefix}{}", self.next)
    }

    pub fn mailbox(&mut self, name: &str, parent: Option<&str>, role: Option<&str>) -> String {
        let id = self.id("M");
        self.mailboxes.push(Mb { id: id.clone(), name: name.into(), parent: parent.map(str::to_string), role: role.map(str::to_string) });
        id
    }

    /// Tell the event streams that mail changed.
    fn notify(&mut self) {
        let change = json!({"@type": "StateChange", "changed": {ACCOUNT: {"Email": format!("s{}", self.next)}}}).to_string();
        self.listeners.retain(|l| l.send(change.clone()).is_ok());
    }

    pub fn deliver(&mut self, mailbox: &str, raw: &[u8], keywords: &[&str], received: &str) -> String {
        let blob = self.id("B");
        self.blobs.insert(blob.clone(), raw.to_vec());
        let id = self.id("E");
        self.emails.push(Em {
            id: id.clone(),
            blob,
            mailboxes: [mailbox.to_string()].into(),
            keywords: keywords.iter().map(|k| k.to_string()).collect(),
            received: received.into(),
        });
        self.notify();
        id
    }

    pub fn by_name(&self, name: &str) -> Option<&Mb> {
        self.mailboxes.iter().find(|m| m.name == name)
    }

    pub fn email(&self, id: &str) -> Option<&Em> {
        self.emails.iter().find(|e| e.id == id)
    }

    /// Whether an email meets an `Email/query` filter (RFC 8621 §4.4.1): the conditions and
    /// operators Quatrelle asks, the words checked in the raw message.
    fn matches(&self, e: &Em, f: &Value) -> bool {
        if let Some(op) = f.get("operator").and_then(Value::as_str) {
            let conds = f.get("conditions").and_then(Value::as_array).cloned().unwrap_or_default();
            return match op {
                "AND" => conds.iter().all(|c| self.matches(e, c)),
                "OR" => conds.iter().any(|c| self.matches(e, c)),
                _ => !conds.iter().any(|c| self.matches(e, c)),
            };
        }
        let raw = String::from_utf8_lossy(&self.blobs.get(&e.blob).cloned().unwrap_or_default()).to_lowercase();
        let (head, body) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
        let header = |n: &str| head.split("\r\n").filter(|l| l.starts_with(&format!("{n}:"))).collect::<Vec<_>>().join(" ");
        let has = |hay: &str, k: &str| f.get(k).and_then(Value::as_str).is_none_or(|w| hay.contains(&w.to_lowercase()));
        // Received after that time, strictly.
        let after = |a: &str| crate::jmap::utc_date(a).is_some_and(|a| crate::jmap::utc_date(&e.received).is_some_and(|r| r > a));
        f.get("inMailbox").and_then(Value::as_str).is_none_or(|m| e.mailboxes.contains(m))
            && f.get("after").and_then(Value::as_str).is_none_or(after)
            && f.get("hasKeyword").and_then(Value::as_str).is_none_or(|k| e.keywords.contains(k))
            && f.get("notKeyword").and_then(Value::as_str).is_none_or(|k| !e.keywords.contains(k))
            && has(&raw, "text")
            && has(&header("from"), "from")
            && has(&header("to"), "to")
            && has(&header("subject"), "subject")
            && has(body, "body")
            && self.headed(&header, f)
    }

    /// Whether an email meets a filter's `header` (a field's name, and text in its value, any
    /// case); `header` gives a field's lines, lower case.
    fn headed(&self, header: &dyn Fn(&str) -> String, f: &Value) -> bool {
        f.get("header").and_then(Value::as_array).is_none_or(|h| {
            let name = h.first().and_then(Value::as_str).unwrap_or_default().to_lowercase();
            let want = h.get(1).and_then(Value::as_str).unwrap_or_default().to_lowercase();
            let lines = header(&name);
            !lines.is_empty() && lines.contains(&want)
        })
    }

    /// The Message-ID of a message's source, as written.
    fn message_id(raw: &[u8]) -> String {
        let text = String::from_utf8_lossy(raw);
        let head = text.split("\r\n\r\n").next().unwrap_or_default();
        head.split("\r\n")
            .find_map(|l| l.get(..11).filter(|n| n.eq_ignore_ascii_case("message-id:")).map(|_| l[11..].trim().to_string()))
            .unwrap_or_default()
    }

    fn email_json(&self, e: &Em) -> Value {
        let raw = self.blobs.get(&e.blob).cloned().unwrap_or_default();
        let text = String::from_utf8_lossy(&raw).to_string();
        let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
        let mut headers: Vec<(String, String)> = Vec::new();
        for line in head.split("\r\n") {
            if line.starts_with([' ', '\t']) {
                if let Some(last) = headers.last_mut() {
                    last.1.push_str("\r\n");
                    last.1.push_str(line);
                }
            } else if let Some((n, v)) = line.split_once(':') {
                headers.push((n.to_string(), v.to_string()));
            }
        }
        json!({
            "id": e.id,
            "blobId": e.blob,
            "mailboxIds": e.mailboxes.iter().map(|m| (m.clone(), Value::Bool(true))).collect::<Map<_, _>>(),
            "keywords": e.keywords.iter().map(|k| (k.clone(), Value::Bool(true))).collect::<Map<_, _>>(),
            "size": self.size_said.unwrap_or(raw.len()),
            "receivedAt": e.received,
            "sentAt": sent_at(&raw),
            "subject": quatrelle_mime::summary_from_header(&raw, Default::default(), Default::default(), 0, 0).subject,
            "preview": body.chars().take(60).collect::<String>(),
            "hasAttachment": text.contains("Content-Disposition: attachment"),
            "headers": headers.iter().map(|(n, v)| json!({"name": n, "value": v})).collect::<Vec<_>>(),
        })
    }

    fn mailbox_json(&self, m: &Mb) -> Value {
        let inside: Vec<&Em> = self.emails.iter().filter(|e| e.mailboxes.contains(&m.id)).collect();
        json!({
            "id": m.id, "name": m.name, "parentId": m.parent, "role": m.role,
            "totalEmails": inside.len(),
            "unreadEmails": inside.iter().filter(|e| !e.keywords.contains("$seen")).count(),
        })
    }

    fn method(&mut self, name: &str, args: &Value, earlier: &BTreeMap<String, Value>) -> (String, Value) {
        self.calls.push(name.to_string());
        if name.ends_with("/set") || name.ends_with("/import") {
            self.notify();
        }
        let ids = |args: &Value| -> Option<Vec<String>> {
            if let Some(r) = args.get("#ids") {
                let of = r.get("resultOf")?.as_str()?;
                return Some(earlier.get(of)?.get("ids")?.as_array()?.iter().filter_map(|v| v.as_str().map(str::to_string)).collect());
            }
            args.get("ids")?.as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
        };
        match name {
            "Mailbox/get" if self.fail_mailbox_get > 0 => {
                self.fail_mailbox_get -= 1;
                ("error".into(), json!({"type": "serverUnavailable"}))
            }
            "Mailbox/get" => {
                let want = ids(args);
                let list: Vec<Value> =
                    self.mailboxes.iter().filter(|m| want.as_ref().is_none_or(|w| w.contains(&m.id))).map(|m| self.mailbox_json(m)).collect();
                (name.into(), json!({"accountId": ACCOUNT, "state": "s", "list": list, "notFound": []}))
            }
            "Mailbox/set" => {
                let mut created = Map::new();
                for (k, v) in args.get("create").and_then(Value::as_object).cloned().unwrap_or_default() {
                    let id = self.mailbox(v["name"].as_str().unwrap_or("?"), v["parentId"].as_str(), None);
                    created.insert(k, json!({"id": id}));
                }
                let mut not_updated = Map::new();
                for (id, v) in args.get("update").and_then(Value::as_object).cloned().unwrap_or_default() {
                    match self.mailboxes.iter_mut().find(|m| m.id == id) {
                        Some(m) => {
                            m.name = v["name"].as_str().unwrap_or(&m.name).to_string();
                            m.parent = v["parentId"].as_str().map(str::to_string);
                        }
                        None => {
                            not_updated.insert(id, json!({"type": "notFound"}));
                        }
                    }
                }
                for id in args.get("destroy").and_then(Value::as_array).cloned().unwrap_or_default() {
                    let id = id.as_str().unwrap_or_default().to_string();
                    self.mailboxes.retain(|m| m.id != id);
                    for e in &mut self.emails {
                        e.mailboxes.remove(&id);
                    }
                    self.emails.retain(|e| !e.mailboxes.is_empty());
                }
                (name.into(), json!({"accountId": ACCOUNT, "created": created, "notUpdated": not_updated}))
            }
            "Email/query" => {
                self.queries.push(args["filter"].clone());
                let mut found: Vec<&Em> = self.emails.iter().filter(|e| self.matches(e, &args["filter"])).collect();
                found.sort_by(|a, b| b.received.cmp(&a.received));
                let limit = args["limit"].as_u64().unwrap_or(1000) as usize;
                let position = args["position"].as_u64().unwrap_or(0) as usize;
                let ids: Vec<&str> = found.iter().skip(position).take(limit).map(|e| e.id.as_str()).collect();
                let mut answer = json!({"accountId": ACCOUNT, "queryState": "q", "ids": ids, "position": position});
                if args["calculateTotal"] == Value::Bool(true) {
                    answer["total"] = json!(found.len());
                }
                (name.into(), answer)
            }
            "Email/get" => {
                let want = ids(args).unwrap_or_default();
                // As a server refuses more than its maxObjectsInGet (RFC 8620 §5.1).
                if want.len() > MAX_GET {
                    return ("error".into(), json!({"type": "requestTooLarge"}));
                }
                let want: Vec<String> = want.into_iter().filter(|id| !self.unsaid.contains(id)).collect();
                let list: Vec<Value> = want.iter().filter_map(|id| self.email(id)).map(|e| self.email_json(e)).collect();
                let gone: Vec<&String> = want.iter().filter(|id| self.email(id).is_none()).collect();
                (name.into(), json!({"accountId": ACCOUNT, "state": "s", "list": list, "notFound": gone}))
            }
            "Email/set" => {
                let mut not_updated = Map::new();
                for (id, patch) in args.get("update").and_then(Value::as_object).cloned().unwrap_or_default() {
                    let Some(e) = self.emails.iter_mut().find(|e| e.id == id) else {
                        not_updated.insert(id, json!({"type": "notFound"}));
                        continue;
                    };
                    for (path, v) in patch.as_object().cloned().unwrap_or_default() {
                        let (field, key) = path.split_once('/').unwrap_or((&path, ""));
                        let set = if field == "keywords" { &mut e.keywords } else { &mut e.mailboxes };
                        if v == Value::Bool(true) {
                            set.insert(key.to_string());
                        } else {
                            set.remove(key);
                        }
                    }
                }
                let (refused, destroy): (Vec<String>, Vec<String>) = args
                    .get("destroy")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect::<Vec<String>>())
                    .unwrap_or_default()
                    .into_iter()
                    .partition(|id| self.keep.contains(id));
                self.emails.retain(|e| !destroy.contains(&e.id));
                let not_destroyed: Map<String, Value> = refused.into_iter().map(|id| (id, json!({"type": "forbidden"}))).collect();
                (name.into(), json!({"accountId": ACCOUNT, "notUpdated": not_updated, "destroyed": destroy, "notDestroyed": not_destroyed}))
            }
            "Email/import" => {
                let (mut created, mut not_created) = (Map::new(), Map::new());
                for (k, v) in args.get("emails").and_then(Value::as_object).cloned().unwrap_or_default() {
                    let mut blob = v["blobId"].as_str().unwrap_or_default().to_string();
                    let raw = self.blobs.get(&blob).cloned().unwrap_or_default();
                    let message_id = Self::message_id(&raw);
                    let there = self.emails.iter().find(|e| self.blobs.get(&e.blob).is_some_and(|r| Self::message_id(r) == message_id));
                    if let Some(e) = there.filter(|_| self.one_per_message_id && !message_id.is_empty()) {
                        not_created.insert(k, json!({"type": "alreadyExists", "existingId": e.id}));
                        continue;
                    }
                    if self.quota_after == Some(0) {
                        not_created.insert(k, json!({"type": "overQuota"}));
                        continue;
                    }
                    self.quota_after = self.quota_after.map(|n| n - 1);
                    let id = self.id("E");
                    if self.keep_imported {
                        self.keep.push(id.clone());
                    }
                    if self.imports_lost > 0 {
                        self.imports_lost -= 1;
                        created.insert(k, json!({"id": id, "blobId": blob}));
                        continue;
                    }
                    if let Some(stamp) = self.import_stamp.clone() {
                        blob = self.id("B");
                        self.blobs.insert(blob.clone(), [format!("{stamp}\r\n").into_bytes(), raw].concat());
                    }
                    let keys = |f: &str| v[f].as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default();
                    self.emails.push(Em {
                        id: id.clone(),
                        blob: blob.clone(),
                        mailboxes: keys("mailboxIds"),
                        keywords: keys("keywords"),
                        received: v["receivedAt"].as_str().unwrap_or("2030-01-01T00:00:00Z").into(),
                    });
                    created.insert(k, json!({"id": id, "blobId": blob}));
                }
                (name.into(), json!({"accountId": ACCOUNT, "created": created, "notCreated": not_created}))
            }
            "Quota/get" => (
                name.into(),
                json!({"accountId": ACCOUNT, "list": [
                    {"id": "q1", "resourceType": "count", "used": self.emails.len(), "hardLimit": 1000, "scope": "account"},
                    {"id": "q2", "resourceType": "octets", "used": self.blobs.values().map(Vec::len).sum::<usize>(), "hardLimit": 1_000_000, "scope": "account"},
                ]}),
            ),
            "VacationResponse/get" => {
                let mut v = if self.vacation.is_object() { self.vacation.clone() } else { json!({"isEnabled": false}) };
                v["id"] = json!("singleton");
                (name.into(), json!({"accountId": ACCOUNT, "list": [v]}))
            }
            "VacationResponse/set" => {
                let patch = args["update"]["singleton"].clone();
                if patch["textBody"].as_str().is_some_and(|t| t.contains("refuse")) {
                    return (
                        name.into(),
                        json!({"accountId": ACCOUNT, "notUpdated": {"singleton": {"type": "invalidProperties", "description": "not allowed"}}}),
                    );
                }
                // A patch (RFC 8620 §5.3): the properties named, the others as they were.
                if !self.vacation.is_object() {
                    self.vacation = json!({});
                }
                for (k, v) in patch.as_object().cloned().unwrap_or_default() {
                    self.vacation[k] = v;
                }
                (name.into(), json!({"accountId": ACCOUNT, "updated": {"singleton": null}}))
            }
            "Identity/get" => {
                let mut list: Vec<Value> = if self.no_identity { Vec::new() } else { vec![json!({"id": "I1", "email": USER, "name": "Me"})] };
                list.extend(self.made_identities.iter().enumerate().map(|(i, e)| json!({"id": format!("M{i}"), "email": e, "name": ""})));
                (name.into(), json!({"accountId": ACCOUNT, "list": list}))
            }
            "Identity/set" => {
                let mut created = Map::new();
                for (k, v) in args.get("create").and_then(Value::as_object).cloned().unwrap_or_default() {
                    let email = v["email"].as_str().unwrap_or_default().to_string();
                    created.insert(k, json!({"id": format!("M{}", self.made_identities.len())}));
                    self.made_identities.push(email);
                }
                (name.into(), json!({"accountId": ACCOUNT, "created": created}))
            }
            "EmailSubmission/set" => {
                let mut created = Map::new();
                let mut not_created = Map::new();
                for (k, v) in args.get("create").and_then(Value::as_object).cloned().unwrap_or_default() {
                    let rcpt: Vec<String> = v["envelope"]["rcptTo"]
                        .as_array()
                        .map(|a| a.iter().filter_map(|r| r["email"].as_str().map(str::to_string)).collect())
                        .unwrap_or_default();
                    if rcpt.iter().any(|r| r.starts_with("nobody@")) {
                        not_created.insert(k, json!({"type": "forbiddenToSend", "description": "no such recipient"}));
                        continue;
                    }
                    let from = v["envelope"]["mailFrom"]["email"].as_str().unwrap_or_default().to_string();
                    self.submissions.push((v["emailId"].as_str().unwrap_or_default().to_string(), from, rcpt));
                    self.envelopes.push(v["envelope"].clone());
                    // The stored message goes with its submission, when asked (RFC 8621 section 7.5).
                    if args["onSuccessDestroyEmail"].as_array().is_some_and(|a| a.iter().any(|r| r.as_str() == Some(format!("#{k}").as_str()))) {
                        self.emails.retain(|e| Some(e.id.as_str()) != v["emailId"].as_str());
                    }
                    created.insert(k, json!({"id": "S1"}));
                }
                (name.into(), json!({"accountId": ACCOUNT, "created": created, "notCreated": not_created}))
            }
            _ => ("error".into(), json!({"type": "unknownMethod"})),
        }
    }
}

pub struct Server {
    pub base: String,
    pub data: Arc<Mutex<Data>>,
    /// Ends the listening thread when the server is dropped.
    pub(crate) _stop: Stop,
}

/// When a message says it was sent (`sentAt`, its `Date`), null without one.
fn sent_at(raw: &[u8]) -> Value {
    quatrelle_mime::parse(raw).filter(|p| p.date > 0).map_or(Value::Null, |p| Value::String(quatrelle_jmap::utc_date_string(p.date)))
}

fn respond(s: &mut impl Write, status: u16, body: &[u8], kind: &str) {
    let head = format!("HTTP/1.1 {status} X\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n{CORS}Connection: close\r\n\r\n", body.len());
    let _ = s.write_all(head.as_bytes());
    let _ = s.write_all(body);
}

/// Any web page may call (a test server on this computer).
const CORS: &str = "Access-Control-Allow-Origin: *\r\nAccess-Control-Allow-Headers: Authorization, Content-Type, Accept\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\n";

/// Start the server; it runs until the test process ends.
pub fn serve(data: Data) -> Server {
    serve_at(data, 0)
}

pub fn serve_at(data: Data, port: u16) -> Server {
    let l = TcpListener::bind(("127.0.0.1", port)).unwrap();
    let base = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
    let data = Arc::new(Mutex::new(data));
    let shared = data.clone();
    let auth = format!("Basic {}", crate::imap::base64(format!("{USER}:{PASSWORD}").as_bytes()));
    let stop = Stop::new(&l);
    let done = stop.flag();
    std::thread::spawn(move || {
        for conn in l.incoming() {
            if done.load(Ordering::SeqCst) {
                break;
            }
            let Ok(s) = conn else { continue };
            let (shared, auth) = (shared.clone(), auth.clone());
            std::thread::spawn(move || handle(s, &shared, &auth));
        }
    });
    Server { base, data, _stop: stop }
}

/// One connection: one request (`Connection: close`), or an event stream held open.
fn handle(mut s: std::net::TcpStream, shared: &Arc<Mutex<Data>>, auth: &str) {
    {
        {
            let mut reader = BufReader::new(s.try_clone().unwrap());
            let mut first = String::new();
            if reader.read_line(&mut first).unwrap_or(0) == 0 {
                return;
            }
            let (mut len, mut authorized, mut host) = (0usize, false, String::new());
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                let lower = line.to_ascii_lowercase();
                if let Some(v) = lower.strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap_or(0);
                }
                if let Some(v) = lower.strip_prefix("host:") {
                    host = v.trim().rsplit_once(':').map_or(v.trim(), |(h, _)| h).to_string();
                }
                if line.split_once(':').is_some_and(|(k, v)| k.eq_ignore_ascii_case("authorization") && v.trim() == auth) {
                    authorized = true;
                }
            }
            let mut body = vec![0u8; len];
            let _ = reader.read_exact(&mut body);
            // A browser's CORS preflight carries no credentials.
            if first.starts_with("OPTIONS ") {
                respond(&mut s, 204, b"", "text/plain");
                return;
            }
            let path = first.split(' ').nth(1).unwrap_or("/").to_string();
            let port = s.local_addr().map(|a| a.port()).unwrap_or(0);
            let (redirect, elsewhere) = {
                let mut d = shared.lock().unwrap();
                d.requests.push(format!("{host} {path}"));
                d.seen.push((host.clone(), authorized));
                (d.redirect_session.clone(), d.elsewhere.clone())
            };
            // Before signing in, as a provider's well-known address answers anyone.
            if let Some(to) = redirect.filter(|_| path == "/.well-known/jmap") {
                let head = format!(
                    "HTTP/1.1 307 Temporary Redirect\r\nLocation: http://{to}:{port}/session\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                let _ = s.write_all(head.as_bytes());
                return;
            }
            if !authorized {
                respond(&mut s, 401, b"{}", "application/json");
                return;
            }
            let mut d = shared.lock().unwrap();
            if path.starts_with("/events/") {
                assert!(path.contains("types=%2A") || path.contains("types=*"), "{path}");
                let (tx, rx) = std::sync::mpsc::channel::<String>();
                d.listeners.push(tx);
                drop(d);
                let _ =
                    s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n{CORS}Transfer-Encoding: chunked\r\n\r\n").as_bytes());
                loop {
                    let msg = match rx.recv_timeout(std::time::Duration::from_secs(1)) {
                        Ok(m) => format!("event: state\r\ndata: {m}\r\n\r\n"),
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => ": keep-alive\n\nevent: ping\ndata: {\"interval\":1}\n\n".to_string(),
                        Err(_) => break,
                    };
                    if s.write_all(format!("{:x}\r\n{msg}\r\n", msg.len()).as_bytes()).is_err() {
                        break;
                    }
                }
                return;
            }
            if path == "/.well-known/jmap" || path == "/session" {
                let mut session = json!({
                    "capabilities": {"urn:ietf:params:jmap:core": {"maxObjectsInGet": MAX_GET}, "urn:ietf:params:jmap:mail": {}, "urn:ietf:params:jmap:submission": {}, "urn:ietf:params:jmap:quota": {}, "urn:ietf:params:jmap:vacationresponse": {}},
                    "accounts": {ACCOUNT: {"name": USER}},
                    "primaryAccounts": {"urn:ietf:params:jmap:mail": ACCOUNT, "urn:ietf:params:jmap:submission": ACCOUNT},
                    "username": USER,
                    "apiUrl": "/api/",
                    "downloadUrl": "/download/{accountId}/{blobId}/{name}?accept={type}",
                    "uploadUrl": "/upload/{accountId}/",
                    "eventSourceUrl": "/events/?types={types}&closeafter={closeafter}&ping={ping}",
                    "state": "1",
                });
                if d.receipts {
                    let extensions = json!({"urn:ietf:params:jmap:submission": {"maxDelayedSend": 0, "submissionExtensions": {"DSN": []}}});
                    session["accounts"][ACCOUNT]["accountCapabilities"] = extensions;
                }
                if let Some(most) = d.max_upload {
                    session["capabilities"]["urn:ietf:params:jmap:core"]["maxSizeUpload"] = json!(most);
                }
                for key in elsewhere {
                    if let Some(u) = session.get(key).and_then(Value::as_str).map(|u| format!("http://localhost:{port}{u}")) {
                        session[key] = Value::String(u);
                    }
                }
                respond(&mut s, 200, session.to_string().as_bytes(), "application/json");
            } else if path == "/api/" {
                let req: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                let mut earlier = BTreeMap::new();
                let mut out = Vec::new();
                let (mut submitted, mut imported) = (false, false);
                let calls = req["methodCalls"].as_array().cloned().unwrap_or_default();
                // A delete lost on the way: the connection closed, nothing done.
                let destroys = |c: &Value| c[0] == "Email/set" && c[1]["destroy"].as_array().is_some_and(|a| !a.is_empty());
                if d.destroys_cut > 0 && calls.iter().any(destroys) {
                    d.destroys_cut -= 1;
                    return;
                }
                for call in calls {
                    let (name, args, id) =
                        (call[0].as_str().unwrap_or_default().to_string(), call[1].clone(), call[2].as_str().unwrap_or_default().to_string());
                    submitted |= name == "EmailSubmission/set";
                    imported |= name == "Email/import";
                    let (rname, result) = d.method(&name, &args, &earlier);
                    earlier.insert(id.clone(), result.clone());
                    out.push(json!([rname, result, id]));
                }
                if imported && d.imports_cut > 0 {
                    if d.cut_skips == 0 {
                        d.imports_cut -= 1;
                        return;
                    }
                    d.cut_skips -= 1;
                }
                // Submitted, and the connection closed before the answer.
                if submitted && d.sends_cut > 0 {
                    d.sends_cut -= 1;
                    return;
                }
                respond(&mut s, 200, json!({"methodResponses": out, "sessionState": "1"}).to_string().as_bytes(), "application/json");
            } else if let Some(rest) = path.strip_prefix(&format!("/download/{ACCOUNT}/")) {
                let blob = rest.split('/').next().unwrap_or_default();
                match d.blobs.get(blob) {
                    Some(raw) => respond(&mut s, 200, &raw.clone(), "message/rfc822"),
                    None => respond(&mut s, 404, b"", "text/plain"),
                }
            } else if path == format!("/upload/{ACCOUNT}/") && d.max_upload.is_some_and(|most| body.len() as u64 > most) {
                d.uploads += 1;
                respond(&mut s, 413, br#"{"type":"urn:ietf:params:jmap:error:limit","limit":"maxSizeUpload"}"#, "application/problem+json");
            } else if path == format!("/upload/{ACCOUNT}/") {
                d.uploads += 1;
                let blob = d.id("B");
                d.blobs.insert(blob.clone(), body.clone());
                let r = json!({"accountId": ACCOUNT, "blobId": blob, "type": "message/rfc822", "size": body.len()});
                respond(&mut s, 201, r.to_string().as_bytes(), "application/json");
            } else {
                respond(&mut s, 404, b"", "text/plain");
            }
        }
    }
}

#[cfg(test)]
mod tests;
