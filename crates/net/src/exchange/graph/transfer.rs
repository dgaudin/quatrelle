// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Graph: a message brought from another account, made from its fields with the marks it
//! had: never as a draft, which is all Graph makes of a source.
//!
//! One request takes 4 MB. A message that fits is made in its folder at once. A larger one is
//! made among the deleted messages, its files put in it one by one ([`super::uploading`]), and
//! moved to its folder once it has them all: the folder never shows it unfinished, and one left
//! there by a connection cut is where nobody misses it. It carries a mark by which the next try
//! finds it and takes it away.
//!
//! Signed and encrypted mail is made as Exchange keeps it ([`crate::exchange::protected`]), the
//! same way, and read back before it is moved: only one whose signature still holds goes on.

use quatrelle_model::job::transfer::{
    TRANSFER_GRAPH_FILES, TRANSFER_GRAPH_PROTECTED, TRANSFER_GRAPH_SHARED, TRANSFER_GRAPH_TEXT, TRANSFER_GRAPH_TOO_BIG, TRANSFER_MAX_BYTES,
    TRANSFER_NOT_MAIL, TransferMarks,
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
/// How many times a file is put in a message whose answer doesn't come.
const FILE_TRIES: u32 = 3;
/// The longest value of a header field taken along.
const FIELD_MAX: usize = 998;

/// `PidTagMessageClass`, and the `Content-Type` an opaque-signed or encrypted message had
/// (MS-OXOSMIME 2.1.3.2).
const CLASS: &str = "String 0x001A";
const CONTENT_TYPE: &str = "String {00020386-0000-0000-C000-000000000046} Name Content-Type";
/// What an unfinished message carries: which one it is.
const FILING: &str = "String {00020329-0000-0000-C000-000000000046} Name QuatrelleFiling";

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
}

/// The message to make of the source `raw`; why it can't be otherwise.
fn made_of(raw: &[u8], marks: &TransferMarks) -> Result<Made> {
    let p = mime::parse(raw).ok_or_else(|| refused(TRANSFER_NOT_MAIL))?;
    let mut v = fields_json(raw, &p);
    mark(&mut v, marks);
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
        // Not taken: too many requests, or none for now.
        NetError::Closed(why) if matches!(why.as_str(), "HTTP 429" | "HTTP 503") => NetError::Later(why),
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

/// Wait before asking again, a server's hint or longer each round; hardly at all in a test.
pub(super) fn pause(hint: Option<&str>, round: u32) {
    let secs = backoff_secs(hint, round);
    std::thread::sleep(if cfg!(test) { std::time::Duration::from_millis(5) } else { std::time::Duration::from_secs(secs) });
}

impl Client {
    /// A message brought from another account, made in `folder` with its marks and when it came
    /// in; its id. `again`: tried before, and what that began may be there still.
    pub(crate) fn import_transfer(&self, raw: &[u8], folder: &str, owner: Option<&str>, marks: &TransferMarks, again: bool) -> Result<String> {
        // The source is a stranger's: one that breaks its reading is refused alone.
        let made = crate::worker::fenced(|| made_of(raw, marks)).unwrap_or_else(|| Err(refused(TRANSFER_NOT_MAIL)))?;
        if made.files.is_empty() && !made.protected {
            return self.make(&who(owner), folder, &made).map_err(said);
        }
        // Graph makes no upload session in another mailbox (a known issue of its documentation).
        if owner.is_some() && made.files.iter().any(|f| f.bytes.len() >= SESSION_MIN) {
            return Err(refused(TRANSFER_GRAPH_SHARED));
        }
        self.make_beside(raw, folder, owner, made, again)
    }

    /// The message made in `folder`, once: its id.
    fn make(&self, me: &str, folder: &str, made: &Made) -> Result<String> {
        let body = serde_json::to_vec(&made.fields).map_err(|e| NetError::Protocol(e.to_string()))?;
        let v = self.post_once(&format!("{me}/mailFolders/{}/messages", seg(folder)), "application/json", body)?;
        id_of(&v).ok_or_else(|| NetError::Unconfirmed("Graph: the message made has no id".into()))
    }

    /// The message made out of the way, whole, then moved to `folder`. Until then nothing is
    /// there, whatever happens: a failure takes the unfinished one away.
    fn make_beside(&self, raw: &[u8], folder: &str, owner: Option<&str>, mut made: Made, again: bool) -> Result<String> {
        let me = who(owner);
        let deleted = self.get(&format!("{me}/mailFolders/deleteditems?$select=id"))?;
        let beside = id_of(&deleted).filter(|id| id != folder).unwrap_or_else(|| "drafts".into());
        let mut hash = ring::digest::Context::new(&ring::digest::SHA256);
        for part in [raw, b"\n", folder.as_bytes()] {
            hash.update(part);
        }
        let this: String = hash.finish().as_ref().iter().map(|b| format!("{b:02x}")).collect();
        if again {
            self.take_away_begun(&me, &beside, &this)?;
        }
        set(&mut made.fields, FILING, &this);
        let id = match self.make(&me, &beside, &made) {
            // It may be there, and not in its folder: the next try begins by taking it away.
            Err(NetError::Unconfirmed(why)) => return Err(NetError::Closed(why)),
            r => r.map_err(said)?,
        };
        let item = format!("{me}/messages/{}", seg(&id));
        let whole = self.put_files(&item, &made).and_then(|()| self.still_protected(raw, &id, owner, &made));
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

    /// A file put in the message in one request; `there`: how many it has already, which tells
    /// whether one whose answer is lost is in.
    pub(super) fn put_file(&self, item: &str, f: &File, there: usize) -> Result<()> {
        let body = serde_json::to_vec(&f.json()).map_err(|e| NetError::Protocol(e.to_string()))?;
        let mut round = 0;
        loop {
            round += 1;
            let e = match self.post_item_once(&format!("{item}/attachments"), body.clone()) {
                Ok(_) => return Ok(()),
                Err(NetError::Unconfirmed(why)) => NetError::Closed(why),
                Err(e @ (NetError::Closed(_) | NetError::Io(_))) => e,
                Err(e) => return Err(e),
            };
            pause(None, round);
            if self.files_in(item)? > there {
                return Ok(());
            }
            if round >= FILE_TRIES {
                return Err(e);
            }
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

    /// The unfinished message deleted, for `why`: what the transfer is told. One that can't be
    /// now is as an answer that didn't come, so that it's tried again, which begins by that.
    fn take_away(&self, item: &str, why: NetError) -> NetError {
        match self.delete_item(item) {
            Ok(_) | Err(NetError::Gone(_)) => why,
            Err(_) if why.is_fatal() || why.is_refused_sign_in() => why,
            Err(e) => NetError::Closed(format!("an unfinished message couldn't be deleted ({e})")),
        }
    }

    /// The unfinished messages an earlier try left in `beside`, marked `this`, deleted.
    fn take_away_begun(&self, me: &str, beside: &str, this: &str) -> Result<()> {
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
                return Ok(());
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
                    Err(e) => return Err(e),
                }
            }
        }
        Ok(())
    }
}
