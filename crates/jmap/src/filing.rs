// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! JMAP: messages filed as they are (RFC 8621 §4.8): copied to another mailbox of the account
//! from the source the server has, or brought from another account with their marks and the time
//! they came in; and what a mailbox holds of a Message-ID, by which one filed is found again when
//! the server's answer is lost. An import is sent once: one that may have been made is said
//! ([`Error::Unconfirmed`]), never sent again blind.
//!
//! What is hostile here is the server's answers: ids and sizes are only compared, and
//! [`FOUND_LIKE_MAX`] messages at most are looked at.

use quatrelle_model::job::transfer::JMAP_ONE_PER_MESSAGE_ID;

use super::*;

mod found;
pub use found::{Found, LookedFor};

/// The most messages of one Message-ID a mailbox is looked through for.
pub const FOUND_LIKE_MAX: usize = 100;

/// What an import gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Imported {
    /// The message made: its id.
    Made { id: String },
    /// The server keeps one message for each Message-ID, and has this one.
    Exists { id: String },
}

/// What a message is, as far as one filed is checked by it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Brief {
    pub mailboxes: Vec<String>,
    pub size: u64,
}

/// What became of the email imported under `k`.
fn imported(answer: &Value, k: &str) -> Result<Imported> {
    let id_in = |v: &Value, field: &str| v.get(field).and_then(Value::as_str).filter(|i| !i.is_empty()).map(str::to_string);
    if let Some(id) = answer.get("created").and_then(|c| c.get(k)).and_then(|m| id_in(m, "id")) {
        return Ok(Imported::Made { id });
    }
    let refused = answer.get("notCreated").and_then(|n| n.get(k));
    match refused {
        Some(e) if e.get("type").and_then(Value::as_str) == Some("alreadyExists") => {
            Ok(Imported::Exists { id: id_in(e, "existingId").unwrap_or_default() })
        }
        Some(e) => {
            set_error(Some(&json!({"notCreated": {"m": e}})), "notCreated").and(Err(Error::Protocol("JMAP: the import made no message".into())))
        }
        None => Err(Error::Protocol("JMAP: the import made no message".into())),
    }
}

/// A message filed in `mailbox` from its source, with these keywords, as received at
/// `received_at` (a UTC date).
pub async fn import_dated<H: Http>(c: &Client<H>, raw: &[u8], mailbox: &str, keywords: &[String], received_at: Option<&str>) -> Result<Imported> {
    let blob = c.upload(raw).await?;
    let kw: Map<String, Value> = keywords.iter().map(|k| (k.clone(), Value::Bool(true))).collect();
    let mut email = json!({"blobId": blob, "mailboxIds": {mailbox: true}, "keywords": kw});
    if let Some(at) = received_at {
        email["receivedAt"] = Value::String(at.to_string());
    }
    let args = json!({"accountId": c.account, "emails": {"m": email}});
    let r = c.call_as(&[CORE, MAIL], vec![("Email/import", args)], true).await?;
    imported(r.first().unwrap_or(&Value::Null), "m")
}

/// The message `id`: where it is and its size; `None` when the server has none.
pub async fn brief<H: Http>(c: &Client<H>, id: &str) -> Result<Option<Brief>> {
    let read = c.emails(&[id.to_string()], &["id", "mailboxIds", "size"]).await?;
    let Some(e) = read.iter().find(|e| e.get("id").and_then(Value::as_str) == Some(id)) else { return Ok(None) };
    let mailboxes = e.get("mailboxIds").and_then(Value::as_object).map(|m| m.keys().cloned().collect()).unwrap_or_default();
    Ok(Some(Brief { mailboxes, size: e.get("size").and_then(Value::as_u64).unwrap_or(0) }))
}

/// The messages of `mailbox` with the Message-ID `mid` (no angle brackets), with what tells them apart.
pub async fn by_message_id<H: Http>(c: &Client<H>, mailbox: &str, mid: &str) -> Result<Vec<Found>> {
    let ids = c.search(mailbox, &json!({"header": ["Message-ID", format!("<{mid}>")]}), FOUND_LIKE_MAX).await?;
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let read = c.emails(&ids, &["id", "size", "receivedAt", "sentAt"]).await?;
    let at = |e: &Value, field: &str| e.get(field).and_then(Value::as_str).and_then(utc_date).unwrap_or(0);
    let found = |e: &Value| {
        let size = e.get("size").and_then(Value::as_u64).unwrap_or(0);
        Some(Found { id: e.get("id")?.as_str()?.to_string(), received: at(e, "receivedAt"), sent: at(e, "sentAt"), size, subject: None })
    };
    Ok(read.iter().filter_map(found).take(FOUND_LIKE_MAX).collect())
}

/// Copy messages (their ids) into `mailbox`, each made from the source the server has, with its
/// keywords and when it came in. Which were seen to (copied, or gone from the server), and why
/// the others weren't.
pub async fn copy_emails<H: Http>(c: &Client<H>, ids: &[String], mailbox: &str) -> (Vec<bool>, Result<()>) {
    let mut done = vec![false; ids.len()];
    let read = match c.emails(ids, &["id", "blobId", "keywords", "receivedAt"]).await {
        Ok(read) => read,
        Err(e) => return (done, Err(e)),
    };
    let mut emails = Map::new();
    for (i, id) in ids.iter().enumerate() {
        let Some(e) = read.iter().find(|e| e.get("id").and_then(Value::as_str) == Some(id)) else {
            if let Some(d) = done.get_mut(i) {
                *d = true;
            }
            continue;
        };
        let mut email = Map::new();
        email.insert("mailboxIds".into(), json!({mailbox: true}));
        for k in ["blobId", "keywords", "receivedAt"] {
            if let Some(v) = e.get(k).filter(|v| !v.is_null()) {
                email.insert(k.into(), v.clone());
            }
        }
        emails.insert(format!("m{i}"), Value::Object(email));
    }
    if emails.is_empty() {
        return (done, Ok(()));
    }
    let args = json!({"accountId": c.account, "emails": emails});
    let answer = match c.call_as(&[CORE, MAIL], vec![("Email/import", args)], true).await {
        Ok(r) => r.into_iter().next().unwrap_or(Value::Null),
        Err(e) => return (done, Err(e)),
    };
    let mut refused = Ok(());
    for (i, d) in done.iter_mut().enumerate().filter(|(_, d)| !**d) {
        match imported(&answer, &format!("m{i}")) {
            Ok(Imported::Made { .. }) => *d = true,
            Ok(Imported::Exists { .. }) => refused = Err(Error::No(JMAP_ONE_PER_MESSAGE_ID.into())),
            Err(e) => refused = Err(e),
        }
    }
    (done, refused)
}
