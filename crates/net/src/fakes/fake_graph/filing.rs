// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Messages the fake Graph server makes from their fields, the files put in them after (one
//! request each, or an upload session for a large one), and the source it keeps of them: what
//! the fields say, and nothing they don't. Signed and encrypted mail is written as Exchange
//! does ([MS-OXOSMIME]): its one `smime.p7m` is the message's content.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::Data;

type Answer = (u16, Vec<u8>, &'static str);

/// The most a request to Graph takes, and the least a file has for an upload session.
const REQUEST_MAX: usize = 4 << 20;
const SESSION_MIN: u64 = 3_000_000;
/// What each range but the last is a multiple of, and the most one has.
const RANGE_UNIT: usize = 320 * 1024;
const RANGE_MAX: usize = 4_000_000;

/// What becomes of a range sent to an upload session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))]
pub enum Put {
    Taken,
    /// The connection closes, the range kept or not.
    CutKept,
    CutLost,
    /// Refused with this status, nothing kept.
    Status(u16),
    /// The session ends there: its address isn't known any more.
    Expired,
}

/// How many bytes the mailbox takes in a while; over it, a request is refused (HTTP 429), and told
/// when to come back.
#[cfg_attr(not(test), allow(dead_code))]
pub struct Pace {
    pub bytes: usize,
    pub within: Duration,
    /// How long one of the seconds it says is.
    pub second: Duration,
    /// Doesn't say how long, but that it is too soon.
    pub unsaid: bool,
    pub taken: VecDeque<(Instant, usize)>,
    pub until: Option<Instant>,
    /// The requests refused, and those of them that came before the time it had said.
    pub refused: usize,
    pub early: usize,
}

#[cfg_attr(not(test), allow(dead_code))]
impl Pace {
    pub fn new(bytes: usize, within: Duration, second: Duration) -> Pace {
        Pace { bytes, within, second, unsaid: false, taken: VecDeque::new(), until: None, refused: 0, early: 0 }
    }

    /// A request of `len` bytes: taken, or how many seconds to wait.
    fn take(&mut self, len: usize) -> Option<u64> {
        let now = Instant::now();
        self.early += usize::from(self.until.is_some_and(|t| now < t));
        while self.taken.front().is_some_and(|(at, _)| now.duration_since(*at) >= self.within) {
            self.taken.pop_front();
        }
        if self.taken.iter().map(|(_, n)| n).sum::<usize>() + len <= self.bytes {
            self.taken.push_back((now, len));
            return None;
        }
        self.refused += 1;
        let frees = self.taken.front().map_or(self.within, |(at, _)| self.within.saturating_sub(now.duration_since(*at)));
        let secs = frees.as_millis().div_ceil(self.second.as_millis().max(1)) as u64;
        self.until = (!self.unsaid).then(|| now + self.second * secs as u32);
        Some(secs)
    }
}

/// What becomes of a file put in a message in one request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))]
pub enum Post {
    Taken,
    /// The connection closes before the answer; the file isn't taken.
    Lost,
    /// The same, and the file goes in all the same: only as the next one comes.
    Late,
}

/// How the server writes the source it gives of a message, which no RFC settles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))]
pub enum Written {
    #[default]
    AsGiven,
    /// Each field of its header on as many lines as it has parameters.
    Folded,
    /// Its `Content-Type` with one more parameter, and fields of its own.
    Completed,
    /// Its lines end with a line feed alone.
    LineFeeds,
    /// The header of what is signed folded otherwise too: the signature is broken.
    FoldedWithin,
}

impl Written {
    fn write(self, raw: Vec<u8>) -> Vec<u8> {
        let text = String::from_utf8_lossy(&raw).into_owned();
        let Some((head, body)) = text.split_once("\r\n\r\n") else { return raw };
        let fold = |head: &str| head.replace("\r\n ", " ").replace("\r\n\t", " ").split(';').map(str::trim).collect::<Vec<_>>().join(";\r\n\t");
        match self {
            Written::AsGiven => raw,
            Written::Folded => format!("{}\r\n\r\n{body}", fold(head)).into_bytes(),
            Written::Completed => {
                let mut fields = fold(head);
                if let Some(at) = fields.find("Content-Type:").and_then(|at| fields.get(at..)?.find(';').map(|n| at + n)) {
                    fields.insert_str(at, ";\r\n\tcharset=\"utf-8\"");
                }
                format!(
                    "Received: from example.com by example.org; Wed, 14 Oct 2026 09:30:00 +0000\r\n{fields}\r\nX-MS-Has-Attach: yes\r\n\r\n{body}"
                )
                .into_bytes()
            }
            Written::LineFeeds => text.replace("\r\n", "\n").into_bytes(),
            Written::FoldedWithin => {
                let Some((boundary, part)) = body.split_once("\r\n") else { return raw };
                let Some((within, rest)) = part.split_once("\r\n\r\n") else { return raw };
                format!("{head}\r\n\r\n{boundary}\r\n{}\r\n\r\n{rest}", fold(within)).into_bytes()
            }
        }
    }
}

struct Session {
    token: String,
    message: String,
    item: Value,
    bytes: Vec<u8>,
    size: u64,
}

#[derive(Default)]
pub struct Filing {
    /// What each message was made of, its files with it.
    made: Vec<(String, Value)>,
    sessions: Vec<Session>,
    /// What becomes of the next ranges, in order; those after are taken.
    pub puts: VecDeque<Put>,
    /// What becomes of every range once `puts` is empty.
    pub then: Option<Put>,
    /// The ranges that came: first byte, and how many.
    pub ranges: Vec<(u64, usize)>,
    /// How many sessions were made, and how many ended by their client.
    pub opened: usize,
    pub cancelled: usize,
    /// A token came to an upload's address.
    pub told_a_token: bool,
    /// The address given for a session instead of its own.
    pub session_url: Option<String>,
    /// A session isn't told where it stands (HTTP 405).
    pub no_state: bool,
    /// The largest message the mailbox takes: a file that would make one larger is refused (413).
    pub mailbox_max: Option<u64>,
    /// The least a file has for a session, when not 3,000,000 bytes.
    pub session_min: Option<u64>,
    /// Signed and encrypted mail is written as any mail with a file.
    pub plain_smime: bool,
    /// How it writes the sources of messages.
    pub written: Written,
    /// Asked for the messages with a property, it answers with all the folder has.
    pub search_loose: bool,
    /// The properties of a conversation are refused (HTTP 400).
    pub thread_refused: bool,
    /// The next messages moved are, and the next files put in one request, then the connection is
    /// closed before the answer.
    pub moves_cut: usize,
    pub posts_cut: usize,
    /// What becomes of the next files put in one request, in order; those after are taken.
    pub posts: VecDeque<Post>,
    /// Those late, each with its message.
    late: Vec<(String, Value)>,
    /// The next messages made from their fields are, and answered 503, this many.
    pub made_503: usize,
    /// How fast it takes what is written, and how long each range takes to come.
    pub pace: Option<Pace>,
    pub range_takes: Duration,
    /// The server goes away ([`Data::down`]) with the answer of the next move, done or not.
    pub gone_at_move: Option<bool>,
    /// Each file of a message is kept twice.
    pub twice: bool,
}

/// The value of an extended property of a message made from `input`.
fn prop<'a>(input: &'a Value, name: &str) -> Option<&'a str> {
    let all = input["singleValueExtendedProperties"].as_array()?;
    all.iter().find(|p| p["id"].as_str().is_some_and(|i| i.eq_ignore_ascii_case(name)))?["value"].as_str()
}

fn ok(v: &Value) -> Answer {
    (200, v.to_string().into_bytes(), "application/json")
}

fn refused(status: u16, code: &str, message: &str) -> Answer {
    (status, json!({"error": {"code": code, "message": message}}).to_string().into_bytes(), "application/json")
}

fn not_found() -> Answer {
    refused(404, "ErrorItemNotFound", "Not found.")
}

/// The message's source; without its last file when `short` (a server that loses one).
fn source_of(input: &Value, short: bool, plain_smime: bool) -> Vec<u8> {
    let who = |a: &Value| a["emailAddress"]["address"].as_str().unwrap_or_default().to_string();
    let list = |of: &str| input[of].as_array().map(|a| a.iter().map(who).collect::<Vec<_>>().join(", ")).unwrap_or_default();
    let mut raw =
        format!("From: {}\r\nTo: {}\r\nSubject: {}\r\n", who(&input["from"]), list("toRecipients"), input["subject"].as_str().unwrap_or(""));
    for (field, of) in [("Cc", "ccRecipients"), ("Bcc", "bccRecipients"), ("Reply-To", "replyTo")] {
        let those = list(of);
        if !those.is_empty() {
            raw.push_str(&format!("{field}: {those}\r\n"));
        }
    }
    if let Some(m) = input["internetMessageId"].as_str() {
        raw.push_str(&format!("Message-ID: {m}\r\n"));
    }
    for (field, id) in [("In-Reply-To", "String 0x1042"), ("References", "String 0x1039"), ("Thread-Index", "Binary 0x0071")] {
        if let Some(value) = prop(input, id) {
            raw.push_str(&format!("{field}: {}\r\n", value.replace("> <", ">\r\n <")));
        }
    }
    let content = input["body"]["content"].as_str().unwrap_or("");
    let mut files: Vec<&Value> = input["attachments"].as_array().map(|a| a.iter().collect()).unwrap_or_default();
    if short {
        files.pop();
    }
    let bytes = |f: &Value| crate::ews::unb64(f["contentBytes"].as_str().unwrap_or_default()).unwrap_or_default();
    if let ([one], Some(class), false) = (files.as_slice(), prop(input, "String 0x001A"), plain_smime) {
        raw.push_str("MIME-Version: 1.0\r\n");
        if class == "IPM.Note.SMIME.MultipartSigned" {
            return [raw.into_bytes(), bytes(one)].concat();
        }
        if class == "IPM.Note.SMIME" {
            let kind = prop(input, "String {00020386-0000-0000-C000-000000000046} Name Content-Type").unwrap_or("application/pkcs7-mime");
            raw.push_str(&format!("Content-Type: {kind}\r\nContent-Transfer-Encoding: base64\r\n\r\n"));
            raw.push_str(one["contentBytes"].as_str().unwrap_or_default());
            raw.push_str("\r\n");
            return raw.into_bytes();
        }
    }
    if files.is_empty() {
        raw.push_str(&format!("\r\n{content}\r\n"));
        return raw.into_bytes();
    }
    let kind = if input["body"]["contentType"] == "html" { "html" } else { "plain" };
    raw.push_str("MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"made-again\"\r\n\r\n");
    raw.push_str(&format!("--made-again\r\nContent-Type: text/{kind}; charset=utf-8\r\n\r\n{content}\r\n"));
    for f in files {
        let said = |k: &str| f[k].as_str().unwrap_or_default();
        raw.push_str(&format!(
            "--made-again\r\nContent-Type: {}; name=\"{}\"\r\nContent-Disposition: attachment; filename=\"{}\"\r\n\
             Content-Transfer-Encoding: base64\r\n\r\n{}\r\n",
            said("contentType"),
            said("name"),
            said("name"),
            said("contentBytes")
        ));
    }
    raw.push_str("--made-again--\r\n");
    raw.into_bytes()
}

impl Data {
    /// What the message `id` was made of.
    #[cfg(test)]
    pub fn made_of(&self, id: &str) -> Option<&Value> {
        self.filing.made.iter().find(|(i, _)| i == id).map(|(_, v)| v)
    }

    /// The requests that make messages from their fields and put files in them.
    pub(super) fn filing_route(&mut self, method: &str, parts: &[&str], query: &str, input: &Value, size: usize, base: &str) -> Option<Answer> {
        match (method, parts) {
            ("POST", ["me", "mailFolders", _, "messages"] | ["me", "messages", _, "attachments"]) if size > REQUEST_MAX => {
                Some(refused(413, "RequestEntityTooLarge", "The request is too large."))
            }
            ("POST", ["me", "mailFolders", _, "messages"]) if self.quota_after == Some(0) => Some(refused(507, "ErrorQuotaExceeded", "")),
            ("POST", ["me", "mailFolders", id, "messages"]) => Some(self.make(id, input)),
            // Those with an extended property's value, which is given with each.
            ("GET", ["me", "mailFolders", id, "messages"]) if query.contains("$filter=singleValueExtendedProperties") => {
                let folder = self.resolve(id)?;
                let asked = crate::oauth::unpct(query.split('&').find_map(|q| q.strip_prefix("$filter="))?);
                let quoted: Vec<&str> = asked.split('\'').collect();
                let (name, value) = (quoted.get(1)?.to_string(), quoted.get(3)?.to_string());
                let here = self.messages.iter().filter(|m| m.folder == folder);
                let made = |id: &str| self.filing.made.iter().find(|(i, _)| i == id).map(|(_, v)| v);
                let of = |m: &super::Msg| made(&m.id).and_then(|v| prop(v, &name));
                let found: Vec<Value> = here
                    .filter(|m| self.filing.search_loose || of(m) == Some(value.as_str()))
                    .map(|m| match of(m) {
                        Some(v) => json!({"id": m.id, "singleValueExtendedProperties": [{"id": name, "value": v}]}),
                        None => json!({"id": m.id}),
                    })
                    .collect();
                Some(ok(&json!({ "value": found })))
            }
            ("GET", ["me", "messages", id, "attachments"]) => {
                let files = self.filing.made.iter().find(|(i, _)| i == id)?.1["attachments"].as_array().cloned().unwrap_or_default();
                let listed: Vec<Value> = files.iter().enumerate().map(|(i, f)| json!({"id": format!("A{i}"), "name": f["name"]})).collect();
                Some(ok(&json!({ "value": listed })))
            }
            ("POST", ["me", "messages", id, "attachments"]) => {
                self.message(id)?;
                match self.filing.posts.pop_front().unwrap_or(Post::Taken) {
                    Post::Taken => {}
                    // Closed on: 201 is what is cut.
                    fate => {
                        self.filing.posts_cut += 1;
                        if fate == Post::Late {
                            self.filing.late.push((id.to_string(), input.clone()));
                        }
                        return Some((201, b"{}".to_vec(), "application/json"));
                    }
                }
                for (of, file) in std::mem::take(&mut self.filing.late) {
                    self.attach(&of, file);
                }
                Some(if self.attach(id, input.clone()) { (201, b"{}".to_vec(), "application/json") } else { not_found() })
            }
            ("POST", ["me", "messages", id, "attachments", "createUploadSession"]) => {
                self.message(id)?;
                Some(self.open_session(id, &input["AttachmentItem"], base))
            }
            _ => None,
        }
    }

    /// A message made in a folder: read and delivered when it carries `PidTagMessageFlags`
    /// without `MSGFLAG_UNSENT` (8) (and the delivery time), a draft otherwise.
    fn make(&mut self, id: &str, input: &Value) -> Answer {
        let Some(folder) = self.resolve(id) else { return not_found() };
        if self.filing.thread_refused && ["String 0x1042", "String 0x1039", "Binary 0x0071"].iter().any(|p| prop(input, p).is_some()) {
            return refused(400, "ErrorInvalidProperty", "The property can't be set.");
        }
        self.quota_after = self.quota_after.map(|n| n - 1);
        // Refused as a change is: a due date goes with a start one.
        if input["flag"]["dueDateTime"].is_object() && !input["flag"]["startDateTime"].is_object() {
            return refused(400, "BadRequest", "To set the due date, you must also specify the startDateTime.");
        }
        let mut input = input.clone();
        if let Some(files) = input["attachments"].as_array_mut().filter(|_| self.filing.twice) {
            files.extend(files.clone());
        }
        let (input, written) = (&input, self.filing.written);
        let raw = written.write(source_of(input, self.files_dropped, self.filing.plain_smime));
        let said = |name: &str| prop(input, name).map(str::to_string);
        let flags = said("Integer 0x0E07").and_then(|v| v.parse::<u32>().ok());
        let received = said("SystemTime 0x0E06").unwrap_or_else(|| "2030-01-01T00:00:00Z".into());
        let new = self.deliver(&folder, &raw, flags.is_some_and(|f| f & 1 != 0), &received);
        if let Some(m) = self.messages.iter_mut().find(|m| m.id == new) {
            m.draft = flags.is_none_or(|f| f & 8 != 0);
            m.flagged = input["flag"]["flagStatus"] == "flagged";
            m.complete = (input["flag"]["flagStatus"] == "complete").then(|| "2026-11-05T10:00:00.0000000".to_string());
            let day = |key: &str| input["flag"][key]["dateTime"].as_str().map(str::to_string);
            (m.start, m.due) = (day("startDateTime"), day("dueDateTime"));
            (m.verb, m.icon) = (said("Integer 0x1081"), said("Integer 0x1080"));
            m.class = said("String 0x001A");
            m.categories = input["categories"].as_array().into_iter().flatten().filter_map(|c| c.as_str().map(str::to_string)).collect();
        }
        self.filing.made.push((new.clone(), input.clone()));
        if self.filing.made_503 > 0 {
            self.filing.made_503 -= 1;
            return refused(503, "ServiceUnavailable", "The service is unavailable.");
        }
        ok(&json!({ "id": new, "parentFolderId": folder }))
    }

    /// The extended properties `input` has, set on the message `id`.
    pub(super) fn set_props(&mut self, id: &str, input: &Value) {
        let Some((_, made)) = self.filing.made.iter_mut().find(|(i, _)| i == id) else { return };
        let Some(all) = made["singleValueExtendedProperties"].as_array_mut() else { return };
        for p in input["singleValueExtendedProperties"].as_array().into_iter().flatten() {
            all.retain(|had| had["id"] != p["id"]);
            all.push(p.clone());
        }
    }

    /// A file put in the message `id`, its source written again.
    fn attach(&mut self, id: &str, file: Value) -> bool {
        let written = self.filing.written;
        let Some((_, input)) = self.filing.made.iter_mut().find(|(i, _)| i == id) else { return false };
        match input["attachments"].as_array_mut() {
            Some(files) => files.push(file),
            None => input["attachments"] = json!([file]),
        }
        let raw = written.write(source_of(input, self.files_dropped, self.filing.plain_smime));
        self.messages.iter_mut().find(|m| m.id == id).map(|m| m.raw = raw).is_some()
    }

    fn open_session(&mut self, id: &str, item: &Value, base: &str) -> Answer {
        let size = item["size"].as_u64().unwrap_or(0);
        if self.ctx.is_some() {
            return refused(403, "ErrorAccessDenied", "Access is denied.");
        }
        if size < self.filing.session_min.unwrap_or(SESSION_MIN) {
            return refused(400, "ErrorAttachmentSizeShouldNotBeLessThanMinimumSize", "The attachment is too small.");
        }
        if self.filing.mailbox_max.is_some_and(|max| size > max) {
            return refused(413, "ErrorMessageSizeExceeded", "The message exceeds the maximum supported size.");
        }
        let token = self.id("upload-");
        self.filing.opened += 1;
        let at = base.trim_end_matches("/v1.0");
        let url = self.filing.session_url.clone().unwrap_or_else(|| format!("{at}/upload/{token}?authtoken=zq7signed"));
        self.filing.sessions.push(Session { token, message: id.to_string(), item: item.clone(), bytes: Vec::new(), size });
        (201, json!({"uploadUrl": url, "nextExpectedRanges": ["0-"]}).to_string().into_bytes(), "application/json")
    }

    /// Whether a request that writes goes too fast: how many seconds it is told to wait (none
    /// said: 0).
    pub(super) fn paced(&mut self, method: &str, len: usize) -> Option<u64> {
        let pace = self.filing.pace.as_mut().filter(|_| matches!(method, "POST" | "PUT" | "PATCH"))?;
        let secs = pace.take(len)?;
        Some(if pace.unsaid { 0 } else { secs })
    }

    /// A request to an upload session's address: its answer, or none when the connection is cut;
    /// `None` for any other address.
    #[allow(clippy::type_complexity)]
    pub(super) fn upload_request(&mut self, method: &str, target: &str, headers: &[(String, String)], body: &[u8]) -> Option<Option<(u16, Vec<u8>)>> {
        let token = target.strip_prefix("/upload/")?.split('?').next()?.to_string();
        if self.down {
            return Some(None);
        }
        self.calls.push(format!("{method} /upload"));
        self.filing.told_a_token |= headers.iter().any(|(k, _)| k == "authorization");
        let Some(at) = self.filing.sessions.iter().position(|s| s.token == token) else { return Some(Some((404, Vec::new()))) };
        let stands = |s: &Session| (200, json!({"nextExpectedRanges": [s.bytes.len().to_string()]}).to_string().into_bytes());
        Some(match method {
            "GET" if self.filing.no_state => Some((405, Vec::new())),
            "GET" => self.filing.sessions.get(at).map(stands),
            "DELETE" => {
                self.filing.sessions.remove(at);
                self.filing.cancelled += 1;
                Some((204, Vec::new()))
            }
            "PUT" => {
                let said = headers.iter().find(|(k, _)| k == "content-range").map(|(_, v)| v.as_str()).unwrap_or_default();
                let numbers: Vec<u64> = said.trim_start_matches("bytes ").split(['-', '/']).filter_map(|n| n.parse().ok()).collect();
                let &[from, last, total] = numbers.as_slice() else { return Some(Some((400, Vec::new()))) };
                self.filing.ranges.push((from, body.len()));
                let fate = self.filing.puts.pop_front().or(self.filing.then).unwrap_or(Put::Taken);
                let Some(s) = self.filing.sessions.get_mut(at) else { return Some(None) };
                let whole = last + 1 - from == body.len() as u64 && total == s.size && from == s.bytes.len() as u64;
                let sized = body.len() <= RANGE_MAX && (last + 1 == total || body.len().is_multiple_of(RANGE_UNIT));
                if !whole || !sized {
                    return Some(Some((416, Vec::new())));
                }
                match fate {
                    Put::CutLost => return Some(None),
                    Put::Status(status) => return Some(Some((status, Vec::new()))),
                    Put::Expired => {
                        self.filing.sessions.remove(at);
                        return Some(Some((404, Vec::new())));
                    }
                    Put::Taken | Put::CutKept => s.bytes.extend_from_slice(body),
                }
                let answer = if s.bytes.len() as u64 == s.size {
                    let s = self.filing.sessions.remove(at);
                    let mut file =
                        json!({"name": s.item["name"], "contentType": s.item["contentType"], "contentBytes": crate::imap::base64(&s.bytes)});
                    file["isInline"] = s.item["isInline"].clone();
                    file["contentId"] = s.item["contentId"].clone();
                    if self.attach(&s.message, file) { (201, Vec::new()) } else { (404, Vec::new()) }
                } else {
                    stands(s)
                };
                (fate == Put::Taken).then_some(answer)
            }
            _ => Some((405, Vec::new())),
        })
    }
}
