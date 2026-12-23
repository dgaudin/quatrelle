// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Graph: a message filed in a folder as mail received and read (a `.msg` or `.eml` dropped on
//! a folder), not as a draft. Graph makes a draft of any message made from its MIME source, and
//! only at creation takes the message's flags (`PidTagMessageFlags`), so the message is made
//! from its fields instead, with the flags and the delivery and submit times as extended
//! properties; one too big for that (files over 3 MB together) goes the old way, as a draft.

use quatrelle_model::job::transfer::{TRANSFER_GRAPH_PROTECTED, TRANSFER_GRAPH_TOO_BIG, TRANSFER_NOT_MAIL, TransferMarks};

use super::*;

/// The most attachment bytes sent inline with the message (Graph takes a request up to 4 MB).
const INLINE_MAX: usize = 3 * 1024 * 1024;

/// The JSON of a message to make (`None` when it has too much to send in one request).
pub(super) fn received_json(raw: &[u8]) -> Option<Value> {
    let p = mime::parse(raw)?;
    let addr = |a: &quatrelle_model::EmailAddress| json!({"emailAddress": {"name": a.name, "address": a.email}});
    let (kind, content) = match mime::html_body(raw) {
        Some(h) => ("html", h),
        None => ("text", p.text.clone()),
    };
    let mut v = json!({
        "subject": p.subject,
        "body": {"contentType": kind, "content": content},
        "toRecipients": p.to.iter().map(addr).collect::<Vec<_>>(),
        "ccRecipients": p.cc.iter().map(addr).collect::<Vec<_>>(),
        "bccRecipients": p.bcc.iter().map(addr).collect::<Vec<_>>(),
        "replyTo": p.reply_to.iter().map(addr).collect::<Vec<_>>(),
    });
    if !p.from.email.is_empty() {
        v["from"] = addr(&p.from);
    }
    if !p.message_id.is_empty() {
        v["internetMessageId"] = json!(format!("<{}>", p.message_id));
    }
    // `PidTagMessageFlags` 1 is `MSGFLAG_READ`: read, and not unsent (a draft).
    let mut props = vec![json!({"id": "Integer 0x0E07", "value": "1"})];
    if p.date > 0 {
        let when = quatrelle_jmap::utc_date_string(p.date);
        props.push(json!({"id": "SystemTime 0x0E06", "value": when}));
        props.push(json!({"id": "SystemTime 0x0039", "value": when}));
    }
    v["singleValueExtendedProperties"] = json!(props);
    if !p.attachments.is_empty() {
        let wanted: Vec<usize> = p.attachments.iter().map(|a| a.index).collect();
        let data = mime::attachments_data(raw, &wanted, INLINE_MAX, INLINE_MAX);
        if data.len() < p.attachments.len() {
            return None;
        }
        let mut files = Vec::new();
        for a in &p.attachments {
            let bytes = &data.iter().find(|(i, _)| *i == a.index)?.1;
            files.push(json!({
                "@odata.type": "#microsoft.graph.fileAttachment", "name": a.name, "contentType": a.mime,
                "contentBytes": crate::imap::base64(bytes), "isInline": a.inline, "contentId": a.content_id,
            }));
        }
        v["attachments"] = json!(files);
    }
    Some(v)
}

/// The JSON of a message brought from another account, with the marks it had there; why it can't
/// be carried by its fields otherwise.
fn transfer_json(raw: &[u8], marks: &TransferMarks) -> Result<Value> {
    let refused = |why: &str| NetError::Refused(why.to_string());
    // Its signature wouldn't hold, nor its encrypted part open, made again from its fields.
    if mime::smime::is_protected(raw) {
        return Err(refused(TRANSFER_GRAPH_PROTECTED));
    }
    if mime::parse(raw).is_none() {
        return Err(refused(TRANSFER_NOT_MAIL));
    }
    let mut v = received_json(raw).ok_or_else(|| refused(TRANSFER_GRAPH_TOO_BIG))?;
    // `MSGFLAG_READ`, and `MSGFLAG_UNSENT` for a draft.
    let state = i32::from(marks.seen) + if marks.draft { 8 } else { 0 };
    let mut set = vec![("Integer 0x0E07", state.to_string())];
    if let Some(at) = marks.received.filter(|t| *t > 0) {
        set.push(("SystemTime 0x0E06", quatrelle_jmap::utc_date_string(at)));
    }
    if marks.answered || marks.forwarded {
        let (verb, icon) = crate::ews::replied_verb(marks.forwarded, false);
        set.push(("Integer 0x1081", verb.to_string()));
        set.push(("Integer 0x1080", icon.to_string()));
    }
    if let Some(props) = v.get_mut("singleValueExtendedProperties").and_then(Value::as_array_mut) {
        for (id, value) in set {
            props.retain(|p| p.get("id").and_then(Value::as_str) != Some(id));
            props.push(json!({"id": id, "value": value}));
        }
    }
    if marks.flagged || marks.complete() {
        v["flag"] = flag_json(marks);
    }
    Ok(v)
}

/// The flag of a message brought from another account: its days, each as its date at midnight UTC
/// (as `flag_patch` writes it), a due one never without a start one, which Graph refuses. Its
/// title and reminder have no place there: the session keeps them, and says so.
fn flag_json(marks: &TransferMarks) -> Value {
    let day = |t: i64| {
        let at = quatrelle_jmap::utc_date_string(t.saturating_sub(t.rem_euclid(86_400)));
        json!({"dateTime": at.trim_end_matches('Z'), "timeZone": "UTC"})
    };
    let (start, due) = (marks.follow_up.start, marks.follow_up.due);
    let mut flag = serde_json::Map::new();
    flag.insert("flagStatus".into(), json!(if marks.flagged { "flagged" } else { "complete" }));
    if let Some(start) = [start, due].into_iter().find(|t| *t > 0) {
        flag.insert("startDateTime".into(), day(start));
    }
    if due > 0 {
        flag.insert("dueDateTime".into(), day(due));
    }
    Value::Object(flag)
}

impl Client {
    /// A message brought from another account, made in `folder` with its marks and when it came
    /// in; its id. Made once, from its fields: never as a draft, which is all Graph makes of a
    /// source; what the fields can't carry is refused.
    pub(super) fn import_transfer(&self, raw: &[u8], folder: &str, owner: Option<&str>, marks: &TransferMarks) -> Result<String> {
        // The source is a stranger's: one that breaks its reading is refused alone.
        let v = crate::worker::fenced(|| transfer_json(raw, marks)).unwrap_or_else(|| Err(NetError::Refused(TRANSFER_NOT_MAIL.into())))?;
        let body = serde_json::to_vec(&v).map_err(|e| NetError::Protocol(e.to_string()))?;
        match self.post_once(&format!("{}/mailFolders/{}/messages", who(owner), seg(folder)), "application/json", body) {
            Ok(made) => made
                .get("id")
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| NetError::Unconfirmed("Graph: the message made has no id".into())),
            // Not taken: too many requests, or none for now.
            Err(NetError::Closed(why)) if matches!(why.as_str(), "HTTP 429" | "HTTP 503") => Err(NetError::Later(why)),
            // No room left (RFC 4918).
            Err(NetError::Closed(why)) if why == "HTTP 507" => Err(NetError::No(format!("{why} (ErrorQuotaExceeded)"))),
            Err(NetError::No(why)) if why.starts_with("HTTP 413") => Err(NetError::Refused(TRANSFER_GRAPH_TOO_BIG.into())),
            Err(e) => Err(e),
        }
    }

    /// Whether the message `id` is in `folder`, with the Message-ID `mid` (no angle brackets)
    /// when it has one, and not a draft unless `draft`.
    pub(super) fn is_there(&self, folder: &str, owner: Option<&str>, id: &str, mid: Option<&str>, draft: bool) -> Result<bool> {
        let m = self.get_item(&format!("{}/messages/{}?$select=id,parentFolderId,internetMessageId,isDraft", who(owner), seg(id)))?;
        let said = |k: &str| m.get(k).and_then(Value::as_str).unwrap_or_default();
        let same = mid.is_none_or(|mid| said("internetMessageId").trim_matches(['<', '>']) == mid);
        Ok(said("parentFolderId") == folder && same && (draft || m.get("isDraft").and_then(Value::as_bool) != Some(true)))
    }

    /// A message from its MIME source, made in `folder` as mail received and read; its id. One
    /// the fields can't carry (or whose fields the server refuses) is made as a draft the old way
    /// and marked read. Sent once: an answer lost once it went out is never asked again (the
    /// message may be made), and never made the old way after; it's looked for by its
    /// Message-ID in `folder` instead, and one not found there is said
    /// ([`NetError::Unconfirmed`]), not filed twice. Any other failure of the server (busy, or
    /// down: HTTP 5xx) is said too: whether it made the message can't be told.
    pub fn import_received(&self, raw: &[u8], folder: &str, owner: Option<&str>) -> Result<String> {
        let me = who(owner);
        if let Some(v) = received_json(raw) {
            let body = serde_json::to_vec(&v).map_err(|e| NetError::Protocol(e.to_string()))?;
            match self.post_once(&format!("{me}/mailFolders/{}/messages", seg(folder)), "application/json", body) {
                Ok(made) => {
                    return made
                        .get("id")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .ok_or_else(|| NetError::Protocol("Graph: the message wasn't made".into()));
                }
                // The server refused its fields: made the old way.
                Err(NetError::No(_) | NetError::Bad(_)) => {}
                Err(NetError::Unconfirmed(why)) => {
                    let mid = v.get("internetMessageId").and_then(Value::as_str).unwrap_or_default();
                    return self.filed_by_id(&me, folder, mid)?.ok_or(NetError::Unconfirmed(why));
                }
                Err(e) => return Err(e),
            }
        }
        let id = self.import(raw, Some(folder), owner)?;
        let read = serde_json::to_vec(&json!({"isRead": true})).map_err(|e| NetError::Protocol(e.to_string()))?;
        self.send_raw("PATCH", &format!("{me}/messages/{}", seg(&id)), "application/json", read)?;
        Ok(id)
    }

    /// The message of `folder` (of the mailbox at `me`) with the Message-ID `mid` (as written,
    /// angle brackets kept): the newest, `None` when there's none, or no Message-ID to look by.
    fn filed_by_id(&self, me: &str, folder: &str, mid: &str) -> Result<Option<String>> {
        if mid.is_empty() {
            return Ok(None);
        }
        Ok(self.like(me, folder, mid)?.into_iter().next())
    }

    /// The messages of `folder` (of the mailbox at `me`) with the Message-ID `mid` (as written,
    /// angle brackets kept), a hundred at most.
    pub(super) fn like(&self, me: &str, folder: &str, mid: &str) -> Result<Vec<String>> {
        let filter = http::pct(&format!("internetMessageId eq '{}'", mid.replace('\'', "''")));
        let found = self.get(&format!("{me}/mailFolders/{}/messages?$filter={filter}&$select=id&$top=100", seg(folder)))?;
        let ids = found.get("value").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        Ok(ids.iter().filter_map(|m| m.get("id").and_then(Value::as_str)).take(100).map(str::to_string).collect())
    }
}
