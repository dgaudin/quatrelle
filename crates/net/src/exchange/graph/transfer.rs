// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Graph: a message brought from another account, made from its fields with the marks it had, its
//! conversation and its categories: never as a draft, which is all Graph makes of a source.
//!
//! One request takes 4 MB. A message that fits is made in its folder at once. A larger one is
//! made among the deleted messages, its files put in it one by one ([`super::uploading`]), and
//! moved to its folder once it has them all: the folder never shows it unfinished, and one left
//! there by a connection cut is where nobody misses it. It carries a mark by which the next try
//! finds it and takes it away, and loses it once it is whole: a copy the user throws away later is
//! theirs.
//!
//! Signed and encrypted mail is made as Exchange keeps it ([`crate::exchange::protected`]), the
//! same way, and read back before it is moved: only one whose signature still holds goes on.

use quatrelle_model::job::transfer::{
    TRANSFER_GRAPH_FILES, TRANSFER_GRAPH_LEFT, TRANSFER_GRAPH_PROTECTED, TRANSFER_GRAPH_SHARED, TRANSFER_GRAPH_TEXT, TRANSFER_GRAPH_TOO_BIG,
    TRANSFER_MAX_BYTES, TRANSFER_NOT_MAIL, TransferMarks,
};

use super::filing::{fields_json, file_json, flag_json};
use super::*;
use crate::exchange::protected::{self, P7M};
use mime::smime;

/// The most a request that makes a message, or puts a file in one, is given: Graph takes 4 MB.
const REQUEST_MAX: usize = 4_000_000;
/// The size from which a file goes by an upload session; under it, in one request.
pub(super) const SESSION_MIN: usize = 3_000_000;
/// The most files an Exchange message has.
const FILES_MAX: usize = 250;
/// How many times a file is sent when it didn't go out whole, and looked for in the message when
/// its answer doesn't come.
const FILE_TRIES: u32 = 3;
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
/// What an unfinished message carries: which one it is; [`WHOLE`] in its place once it's done.
const FILING: &str = "String {00020329-0000-0000-C000-000000000046} Name QuatrelleFiling";
const WHOLE: &str = "whole";

/// A file of a message to make.
pub(super) struct File {
    pub(super) name: String,
    pub(super) mime: String,
    pub(super) inline: bool,
    pub(super) content_id: Option<String>,
    pub(super) bytes: Vec<u8>,
}

impl File {
    fn json(&self) -> Value {
        file_json(&self.name, &self.mime, self.inline, self.content_id.as_deref(), &self.bytes)
    }
}

/// A message to make: what goes in the first request, and the files put in it after.
struct Made {
    fields: Value,
    /// How many files `fields` has.
    with: usize,
    files: Vec<File>,
    /// Signed or encrypted: compared before it goes to its folder.
    protected: bool,
}

fn refused(why: &str) -> NetError {
    NetError::Refused(why.to_string())
}

fn size_of(v: &Value) -> usize {
    serde_json::to_vec(v).map_or(usize::MAX, |b| b.len())
}

/// Set an extended property, in place of the one there.
fn set(v: &mut Value, id: &str, value: &str) {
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
    // One encrypted with OpenPGP is two files Exchange has no form for: they would be no more
    // than that there.
    let inline = match guarded.then(|| mime::pgp::protection(raw)) {
        Some(mime::pgp::Protection::Encrypted(_)) => return Err(refused(TRANSFER_GRAPH_PROTECTED)),
        Some(mime::pgp::Protection::Inline { .. }) => true,
        _ => false,
    };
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
fn said(e: NetError) -> NetError {
    match e {
        // Not taken: too many requests. A 503 doesn't say so: the message may be made.
        NetError::Closed(why) if why == "HTTP 429" => NetError::Later(why),
        // No room left (RFC 4918).
        NetError::Closed(why) if why == "HTTP 507" => NetError::No(format!("{why} (ErrorQuotaExceeded)")),
        NetError::No(why) if why.starts_with("HTTP 413") || why.contains("maximum supported size") || why.contains("ErrorMessageSizeExceeded") => {
            refused(TRANSFER_GRAPH_TOO_BIG)
        }
        e => e,
    }
}

fn id_of(v: &Value) -> Option<String> {
    v.get("id").and_then(Value::as_str).filter(|id| !id.is_empty()).map(str::to_string)
}

/// What an unfinished message of the source `raw`, for `folder`, is marked with.
fn mark_of(raw: &[u8], folder: &str) -> String {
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
    /// in; its id.
    pub(crate) fn import_transfer(&self, raw: &[u8], folder: &str, owner: Option<&str>, marks: &TransferMarks) -> Result<String> {
        // The source is a stranger's: one that breaks its reading is refused alone.
        let mut made = crate::worker::fenced(|| made_of(raw, marks)).unwrap_or_else(|| Err(refused(TRANSFER_NOT_MAIL)))?;
        if made.files.is_empty() && !made.protected {
            return self.make(&who(owner), folder, &mut made).map_err(said);
        }
        // Graph makes no upload session in another mailbox (a known issue of its documentation).
        if owner.is_some() && made.files.iter().any(|f| f.bytes.len() >= SESSION_MIN) {
            return Err(refused(TRANSFER_GRAPH_SHARED));
        }
        self.make_beside(raw, folder, owner, made)
    }

    /// The message made in `folder`, once: its id. A server that refuses its conversation has it
    /// without.
    fn make(&self, me: &str, folder: &str, made: &mut Made) -> Result<String> {
        let path = format!("{me}/mailFolders/{}/messages", seg(folder));
        let post = |v: &Value| self.post_once(&path, "application/json", serde_json::to_vec(v).map_err(|e| NetError::Protocol(e.to_string()))?);
        let v = match post(&made.fields) {
            Err(NetError::No(why)) if why.starts_with("HTTP 400") && without_extras(&mut made.fields) => {
                log::info!("graph: a message's conversation was refused ({why}); it goes without");
                post(&made.fields)?
            }
            r => r?,
        };
        id_of(&v).ok_or_else(|| NetError::Unconfirmed("Graph: the message made has no id".into()))
    }

    /// The message made out of the way, whole, then moved to `folder`. Until then nothing is
    /// there, whatever happens: a failure takes the unfinished one away. What another try left is
    /// looked for each time: one cut off may not have been counted.
    fn make_beside(&self, raw: &[u8], folder: &str, owner: Option<&str>, mut made: Made) -> Result<String> {
        let me = who(owner);
        let (beside, this) = (self.beside(&me, folder)?, mark_of(raw, folder));
        self.take_away_begun(&me, &beside, &this)?;
        set(&mut made.fields, FILING, &this);
        let id = match self.make(&me, &beside, &mut made) {
            // It may be there, and not in its folder: the next try begins by taking it away.
            Err(NetError::Unconfirmed(why)) => return Err(NetError::Closed(why)),
            r => r.map_err(said)?,
        };
        let item = format!("{me}/messages/{}", seg(&id));
        let whole = self
            .put_files(&item, &made)
            .and_then(|()| self.has_them_all(&item, &made))
            .and_then(|()| self.still_protected(raw, &id, owner, &made))
            .and_then(|()| self.unmark(&item));
        if let Err(e) = whole {
            return Err(self.take_away(&item, said(e)));
        }
        let to = serde_json::to_vec(&json!({"destinationId": folder})).map_err(|e| NetError::Protocol(e.to_string()))?;
        match self.post_item_once(&format!("{item}/move"), to) {
            Ok(v) => Ok(id_of(&v).unwrap_or(id)),
            // The message keeps its id as it moves: where it is says whether it did.
            Err(NetError::Unconfirmed(why)) => match self.is_there(folder, owner, &id, None, true) {
                Ok(true) => Ok(id),
                Ok(false) => Err(self.take_away(&item, NetError::Closed(why))),
                Err(_) => Err(NetError::Unconfirmed(why)),
            },
            Err(e) => Err(self.take_away(&item, said(e))),
        }
    }

    /// The files that didn't go with the message, put in it one by one, in their order.
    fn put_files(&self, item: &str, made: &Made) -> Result<()> {
        for (i, f) in made.files.iter().enumerate() {
            let there = made.with.saturating_add(i);
            if f.bytes.len() < SESSION_MIN { self.put_file(item, f, there)? } else { self.upload(item, f, there)? }
        }
        Ok(())
    }

    /// The message has the files it was given, not one less nor one more.
    fn has_them_all(&self, item: &str, made: &Made) -> Result<()> {
        let (there, given) = (self.files_in(item)?, made.with.saturating_add(made.files.len()));
        if there == given { Ok(()) } else { Err(NetError::Closed(format!("the message made has {there} files, for {given} given"))) }
    }

    /// Whether the file whose answer was lost is in the message, which had `there` before: looked
    /// for a few times, as it may come in late. `None` when it isn't seen: it still may come, so it
    /// is never put in that message again, where it could be twice and stand for another one lost.
    pub(super) fn came_in(&self, item: &str, there: usize) -> Result<Option<()>> {
        for round in 1..=FILE_TRIES {
            pause(None, round);
            match self.files_in(item)? {
                n if n == there => {}
                n if n == there.saturating_add(1) => return Ok(Some(())),
                n => return Err(NetError::Closed(format!("the message being made has {n} files, for {there} given"))),
            }
        }
        Ok(None)
    }

    /// A file put in the message in one request; `there`: how many it has already, which tells
    /// whether one whose answer is lost is in.
    pub(super) fn put_file(&self, item: &str, f: &File, there: usize) -> Result<()> {
        let body = serde_json::to_vec(&f.json()).map_err(|e| NetError::Protocol(e.to_string()))?;
        let mut round = 0;
        loop {
            round += 1;
            let e = match self.post_item_once(&format!("{item}/attachments"), body.clone()) {
                Ok(_) => return Ok(()),
                Err(NetError::Unconfirmed(why)) => return self.came_in(item, there)?.ok_or(NetError::Closed(why)),
                // A server's error doesn't say whether it took it.
                Err(NetError::Closed(why)) if why.starts_with("HTTP 5") => return self.came_in(item, there)?.ok_or(NetError::Closed(why)),
                // It didn't go out whole, or was refused for now.
                Err(e @ (NetError::Closed(_) | NetError::Io(_))) => e,
                Err(e) => return Err(e),
            };
            if round >= FILE_TRIES {
                return Err(e);
            }
            pause(None, round);
        }
    }

    /// How many files the message has.
    pub(super) fn files_in(&self, item: &str) -> Result<usize> {
        Ok(self.all(&format!("{item}/attachments?$select=id&$top=100"), FILES_MAX.saturating_add(1))?.len())
    }

    /// One signed or encrypted is read back: as it was sent, to the byte, or refused.
    fn still_protected(&self, raw: &[u8], id: &str, owner: Option<&str>, made: &Made) -> Result<()> {
        if !made.protected {
            return Ok(());
        }
        let copy = self.download(id, owner)?;
        let same = crate::worker::fenced(|| smime::same_protection(raw, &copy)) == Some(true);
        if same { Ok(()) } else { Err(refused(TRANSFER_GRAPH_PROTECTED)) }
    }

    /// The message is whole: from here on it is as any other, and never looked for to be deleted.
    /// Before it is in its folder, where the user may do as they like with it.
    fn unmark(&self, item: &str) -> Result<()> {
        let done = json!({"singleValueExtendedProperties": [{"id": FILING, "value": WHOLE}]});
        self.patch_item(item, serde_json::to_vec(&done).map_err(|e| NetError::Protocol(e.to_string()))?).map(drop)
    }

    /// The folder a message for `folder` is made in: the deleted messages', which nobody looks for
    /// new mail in.
    fn beside(&self, me: &str, folder: &str) -> Result<String> {
        let deleted = self.get(&format!("{me}/mailFolders/deleteditems?$select=id"))?;
        Ok(id_of(&deleted).filter(|id| id != folder).unwrap_or_else(|| "drafts".into()))
    }

    /// Whether nothing unfinished is left of the message `raw` for `folder`, once what was begun is
    /// deleted: it's given up, and nothing else will look for it.
    pub(crate) fn tidied(&self, raw: &[u8], folder: &str, owner: Option<&str>) -> bool {
        let me = who(owner);
        let looked = self.beside(&me, folder).and_then(|beside| self.take_away_begun(&me, &beside, &mark_of(raw, folder)));
        looked.unwrap_or_else(|e| {
            log::info!("graph: an unfinished message may be left: {e}");
            false
        })
    }

    /// The unfinished message deleted, for `why`: what the transfer is told. One that can't be
    /// now is as an answer that didn't come, so that it's tried again, which begins by that; one
    /// the server won't delete is said, and nothing more is made: there would be one at each try.
    fn take_away(&self, item: &str, why: NetError) -> NetError {
        match self.delete_item(item) {
            Ok(_) | Err(NetError::Gone(_)) => why,
            Err(_) if why.is_fatal() || why.is_refused_sign_in() => why,
            Err(e) if e.is_fatal() => NetError::Closed(format!("an unfinished message couldn't be deleted ({e})")),
            Err(e) => {
                log::warn!("graph: an unfinished message can't be deleted ({e}), after: {why}");
                refused(TRANSFER_GRAPH_LEFT)
            }
        }
    }

    /// The unfinished messages an earlier try left in `beside`, marked `this`, deleted; whether they
    /// could be looked for.
    fn take_away_begun(&self, me: &str, beside: &str, this: &str) -> Result<bool> {
        let filter = http::pct(&format!("singleValueExtendedProperties/Any(ep: ep/id eq '{FILING}' and ep/value eq '{this}')"));
        let expand = http::pct(&format!("id eq '{FILING}'"));
        let path = format!(
            "{me}/mailFolders/{}/messages?$filter={filter}&$expand=singleValueExtendedProperties($filter={expand})&$select=id&$top=10",
            seg(beside)
        );
        let found = match self.get(&path) {
            Ok(v) => v,
            // Not asked so: one left there is only among the deleted messages.
            Err(NetError::No(why)) => {
                log::info!("graph: unfinished messages can't be looked for: {why}");
                return Ok(false);
            }
            Err(e) => return Err(e),
        };
        for m in found.get("value").and_then(Value::as_array).into_iter().flatten().take(10) {
            // Told by what it carries, not by the server having found it.
            let props = m.get("singleValueExtendedProperties").and_then(Value::as_array);
            let ours = props.into_iter().flatten().any(|p| {
                let has = |k: &str, v: &str| p.get(k).and_then(Value::as_str).is_some_and(|s| s.eq_ignore_ascii_case(v));
                has("id", FILING) && has("value", this)
            });
            if let Some(id) = id_of(m).filter(|_| ours) {
                match self.delete_item(&format!("{me}/messages/{}", seg(&id))) {
                    Ok(_) | Err(NetError::Gone(_)) => {}
                    Err(e) if e.is_fatal() || e.is_refused_sign_in() => return Err(e),
                    Err(e) => {
                        log::warn!("graph: an unfinished message can't be deleted: {e}");
                        return Err(refused(TRANSFER_GRAPH_LEFT));
                    }
                }
            }
        }
        Ok(true)
    }
}
