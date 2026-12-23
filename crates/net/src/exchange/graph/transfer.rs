// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Graph: a message brought from another account, made from its fields with the marks it had, its
//! conversation and its categories: never as a draft, which is all Graph makes of a source.
//!
//! One request takes 4 MB. A message that fits is made in its folder at once. A larger one is
//! made among the deleted messages ([`super::beside`]), its files put in it one by one
//! ([`super::uploading`]), and moved to its folder once it has them all: the folder never shows it unfinished, and one left
//! there by a connection cut is where nobody misses it. It carries a mark by which the next try
//! finds it and takes it away, and loses it once it is whole: a copy the user throws away later is
//! theirs.
//!
//! Signed and encrypted mail is made as Exchange keeps it ([`crate::exchange::protected`]), the
//! same way, and read back before it is moved: only one whose signature still holds goes on.

use quatrelle_model::job::transfer::{
    TRANSFER_GRAPH_FILES, TRANSFER_GRAPH_PROTECTED, TRANSFER_GRAPH_SHARED, TRANSFER_GRAPH_TEXT, TRANSFER_GRAPH_TOO_BIG, TRANSFER_MAX_BYTES,
    TRANSFER_NOT_MAIL, TransferMarks,
};

use super::beside::{Filing, Going, Halted};
use super::filing::{fields_json, file_json, flag_json};
use super::*;
use crate::exchange::protected::{self, P7M};
use mime::smime;

/// The most a request that makes a message, or puts a file in one, is given: Graph takes 4 MB.
const REQUEST_MAX: usize = 4_000_000;
/// The size from which a file goes by an upload session; under it, in one request.
pub(super) const SESSION_MIN: usize = 3_000_000;
/// The most files an Exchange message has.
pub(super) const FILES_MAX: usize = 250;
/// The most of a message's references, in bytes; its last ones are kept.
const REFERENCES_MAX: usize = 32 << 10;
/// The longest Message-ID, and value of a header field, taken along.
const FIELD_MAX: usize = 998;
/// The most categories of a message, and the longest name of one, in characters.
const CATEGORIES_MAX: usize = 100;
const CATEGORY_CHARS: usize = 255;

/// The conversation, as Exchange keeps it: `PidTagInReplyToId`, `PidTagInternetReferences`,
/// `PidTagConversationIndex`.
const IN_REPLY_TO: &str = "String 0x1042";
const REFERENCES: &str = "String 0x1039";
const THREAD_INDEX: &str = "Binary 0x0071";
/// `PidTagMessageClass`, and the `Content-Type` an opaque-signed or encrypted message had
/// (MS-OXOSMIME 2.1.3.2).
const CLASS: &str = "String 0x001A";
const CONTENT_TYPE: &str = "String {00020386-0000-0000-C000-000000000046} Name Content-Type";

/// A file of a message to make.
pub(super) struct File {
    pub(super) name: String,
    pub(super) mime: String,
    pub(super) inline: bool,
    pub(super) content_id: Option<String>,
    pub(super) bytes: Vec<u8>,
}

impl File {
    pub(super) fn json(&self) -> Value {
        file_json(&self.name, &self.mime, self.inline, self.content_id.as_deref(), &self.bytes)
    }
}

/// A message to make: what goes in the first request, and the files put in it after.
pub(super) struct Made {
    pub(super) fields: Value,
    /// How many files `fields` has.
    pub(super) with: usize,
    pub(super) files: Vec<File>,
    /// Signed or encrypted: compared before it goes to its folder.
    pub(super) protected: bool,
}

pub(super) fn refused(why: &str) -> NetError {
    NetError::Refused(why.to_string())
}

fn size_of(v: &Value) -> usize {
    serde_json::to_vec(v).map_or(usize::MAX, |b| b.len())
}

/// Set an extended property, in place of the one there.
pub(super) fn set(v: &mut Value, id: &str, value: &str) {
    if let Some(props) = v.get_mut("singleValueExtendedProperties").and_then(Value::as_array_mut) {
        props.retain(|p| p.get("id").and_then(Value::as_str) != Some(id));
        props.push(json!({"id": id, "value": value}));
    }
}

/// Take the properties a server may refuse off a message to make; whether it had any.
fn without_extras(v: &mut Value) -> bool {
    let Some(props) = v.get_mut("singleValueExtendedProperties").and_then(Value::as_array_mut) else { return false };
    let had = props.len();
    props.retain(|p| !matches!(p.get("id").and_then(Value::as_str), Some(IN_REPLY_TO | REFERENCES | THREAD_INDEX)));
    props.len() < had
}

/// What a message answers and its conversation, as properties.
fn conversation(raw: &[u8], p: &mime::Parsed) -> Vec<(&'static str, String)> {
    let clean =
        |id: &&String| !id.is_empty() && id.len() <= FIELD_MAX && !id.contains(|c: char| c.is_control() || c.is_whitespace() || "<>".contains(c));
    let mut out = Vec::new();
    if let Some(id) = Some(&p.in_reply_to).filter(clean) {
        out.push((IN_REPLY_TO, format!("<{id}>")));
    }
    let mut room = REFERENCES_MAX;
    let mut last: Vec<String> = Vec::new();
    for id in p.references.iter().rev().filter(clean) {
        let Some(left) = room.checked_sub(id.len().saturating_add(3)) else { break };
        room = left;
        last.push(format!("<{id}>"));
    }
    if !last.is_empty() {
        last.reverse();
        out.push((REFERENCES, last.join(" ")));
    }
    // 22 bytes, and 5 for each answer since (MS-OXOMSG 2.2.1.3).
    let index = smime::header_field(raw, "Thread-Index", 4 * FIELD_MAX).map(|v| v.split_whitespace().collect::<String>());
    if let Some(index) = index.filter(|v| {
        crate::ews::unb64(v).is_some_and(|b| b.len().checked_sub(22).is_some_and(|more| more.is_multiple_of(5)) && crate::imap::base64(&b) == *v)
    }) {
        out.push((THREAD_INDEX, index));
    }
    out
}

/// The marks a message had, on the message to make.
fn mark(v: &mut Value, marks: &TransferMarks) {
    // `MSGFLAG_READ`, and `MSGFLAG_UNSENT` for a draft.
    let state = i32::from(marks.seen) + if marks.draft { 8 } else { 0 };
    set(v, "Integer 0x0E07", &state.to_string());
    if let Some(at) = marks.received.filter(|t| *t > 0) {
        set(v, "SystemTime 0x0E06", &quatrelle_jmap::utc_date_string(at));
    }
    if marks.answered || marks.forwarded {
        let (verb, icon) = crate::ews::replied_verb(marks.forwarded, false);
        set(v, "Integer 0x1081", &verb.to_string());
        set(v, "Integer 0x1080", &icon.to_string());
    }
    if marks.flagged || marks.complete() {
        v["flag"] = flag_json(marks);
    }
    let mut names: Vec<&str> = Vec::new();
    for (_, name) in &marks.categories {
        let sane = !name.trim().is_empty() && name.chars().count() <= CATEGORY_CHARS && !name.chars().any(char::is_control);
        if sane && !names.contains(&name.as_str()) && names.len() < CATEGORIES_MAX {
            names.push(name);
        }
    }
    if !names.is_empty() {
        v["categories"] = json!(names);
    }
}

/// The message to make of the source `raw`; why it can't be otherwise.
fn made_of(raw: &[u8], marks: &TransferMarks) -> Result<Made> {
    let p = mime::parse(raw).ok_or_else(|| refused(TRANSFER_NOT_MAIL))?;
    let mut v = fields_json(raw, &p);
    mark(&mut v, marks);
    for (id, value) in conversation(raw, &p) {
        set(&mut v, id, &value);
    }
    let guarded = smime::is_protected(raw);
    let kept = if guarded { protected::protected(raw, &p).or_else(|| protected::pgp_signed(raw, &p)) } else { None };
    if let Some(kept) = kept {
        set(&mut v, CLASS, kept.class);
        if kept.mime != "multipart/signed"
            && let Some(said) = smime::header_field(raw, "Content-Type", FIELD_MAX)
        {
            set(&mut v, CONTENT_TYPE, &said);
        }
        v["body"] = match &kept.html {
            Some(html) => json!({"contentType": "html", "content": html}),
            None => json!({"contentType": "text", "content": kept.body}),
        };
        // What it says is in its file: its text here is for searching.
        if size_of(&v) > REQUEST_MAX {
            v["body"] = json!({"contentType": "text", "content": ""});
        }
        let file = File { name: P7M.into(), mime: kept.mime.into(), inline: false, content_id: None, bytes: kept.data };
        return pack(v, vec![file], true);
    }
    // Encrypted with OpenPGP, which Exchange has no form for, or said to be protected and not read
    // so: it would be no more than its files there.
    if smime::says_protected(raw) {
        return Err(refused(TRANSFER_GRAPH_PROTECTED));
    }
    let inline = guarded && matches!(mime::pgp::protection(raw), mime::pgp::Protection::Inline { .. });
    if p.attachments.len() > FILES_MAX {
        return Err(refused(TRANSFER_GRAPH_FILES));
    }
    let wanted: Vec<usize> = p.attachments.iter().map(|a| a.index).collect();
    let most = usize::try_from(TRANSFER_MAX_BYTES).unwrap_or(usize::MAX);
    let mut data: HashMap<usize, Vec<u8>> = mime::attachments_data(raw, &wanted, most, most).into_iter().collect();
    let mut files = Vec::new();
    for a in p.attachments {
        let bytes = data.remove(&a.index).ok_or_else(|| refused(TRANSFER_GRAPH_TOO_BIG))?;
        files.push(File { name: a.name, mime: a.mime, inline: a.inline, content_id: a.content_id, bytes });
    }
    pack(v, files, inline)
}

/// How many files the message made of the source `raw` is given; `None` when none is made of it.
pub(crate) fn files_given(raw: &[u8]) -> Option<usize> {
    let p = mime::parse(raw)?;
    let one = smime::is_protected(raw) && protected::protected(raw, &p).or_else(|| protected::pgp_signed(raw, &p)).is_some();
    Some(if one { 1 } else { p.attachments.len() })
}

/// The message, with the first of its files that fit in the request that makes it.
fn pack(mut fields: Value, files: Vec<File>, protected: bool) -> Result<Made> {
    let mut size = size_of(&fields);
    if size > REQUEST_MAX {
        return Err(refused(TRANSFER_GRAPH_TEXT));
    }
    let mut with = Vec::new();
    let mut rest = files.into_iter().peekable();
    while let Some(f) = rest.next_if(|f| f.bytes.len() < SESSION_MIN) {
        let json = f.json();
        let more = size.saturating_add(size_of(&json)).saturating_add(64);
        if more > REQUEST_MAX {
            let files = std::iter::once(f).chain(rest).collect();
            return Ok(Made { with: with.len(), fields: with_files(fields, with), files, protected });
        }
        size = more;
        with.push(json);
    }
    let files = rest.collect();
    fields = with_files(fields, std::mem::take(&mut with));
    let with = fields.get("attachments").and_then(Value::as_array).map_or(0, Vec::len);
    Ok(Made { with, fields, files, protected })
}

fn with_files(mut fields: Value, files: Vec<Value>) -> Value {
    if !files.is_empty() {
        fields["attachments"] = json!(files);
    }
    fields
}

/// An error of a request that makes a message, as a transfer is told it.
pub(super) fn said(e: NetError) -> NetError {
    match e {
        // No room left (RFC 4918).
        NetError::Closed(why) if why == "HTTP 507" => NetError::No(format!("{why} (ErrorQuotaExceeded)")),
        NetError::No(why) if why.starts_with("HTTP 413") || why.contains("maximum supported size") || why.contains("ErrorMessageSizeExceeded") => {
            refused(TRANSFER_GRAPH_TOO_BIG)
        }
        e => e,
    }
}

pub(super) fn id_of(v: &Value) -> Option<String> {
    v.get("id").and_then(Value::as_str).filter(|id| !id.is_empty()).map(str::to_string)
}

/// What an unfinished message of the source `raw`, for `folder`, is marked with.
pub(super) fn mark_of(raw: &[u8], folder: &str) -> String {
    let mut hash = ring::digest::Context::new(&ring::digest::SHA256);
    for part in [raw, b"\n", folder.as_bytes()] {
        hash.update(part);
    }
    hash.finish().as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// Wait before asking again, a server's hint or longer each round; hardly at all in a test.
pub(super) fn pause(hint: Option<&str>, round: u32) {
    let secs = backoff_secs(hint, round);
    std::thread::sleep(if cfg!(test) { std::time::Duration::from_millis(5) } else { std::time::Duration::from_secs(secs) });
}

impl Client {
    /// A message brought from another account, made in `folder` with its marks and when it came
    /// in: its id once it is there, or how it goes on (`going`: what was begun).
    pub(crate) fn import_transfer(&self, raw: &[u8], folder: &str, owner: Option<&str>, marks: &TransferMarks, going: &mut Going) -> Result<Filing> {
        // The source is a stranger's: one that breaks its reading is refused alone.
        let made = crate::worker::fenced(|| made_of(raw, marks)).unwrap_or_else(|| Err(refused(TRANSFER_NOT_MAIL)))?;
        // Graph makes no upload session in another mailbox (a known issue of its documentation).
        if owner.is_some() && made.files.iter().any(|f| f.bytes.len() >= SESSION_MIN) {
            return Err(refused(TRANSFER_GRAPH_SHARED));
        }
        self.hand_over(raw, folder, owner, made, going)
    }

    /// The message made in `folder`, once: its id. A server that refuses its conversation has it
    /// without.
    pub(super) fn make(&self, me: &str, folder: &str, made: &mut Made) -> std::result::Result<String, Halted> {
        let path = format!("{me}/mailFolders/{}/messages", seg(folder));
        let post = |v: &Value| self.ask_once("POST", &path, serde_json::to_vec(v).map_err(|e| NetError::Protocol(e.to_string()))?, false);
        let v = match post(&made.fields) {
            Err(Halted::Failed(NetError::No(why))) if why.starts_with("HTTP 400") && without_extras(&mut made.fields) => {
                log::info!("graph: a message's conversation was refused ({why}); it goes without");
                post(&made.fields)?
            }
            r => r?,
        };
        id_of(&v).ok_or_else(|| NetError::Unconfirmed("Graph: the message made has no id".into()).into())
    }
}
