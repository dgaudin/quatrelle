// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Microsoft Graph mail: the transport for Exchange Online (Microsoft 365, Outlook.com), behind
//! the same [`Job`](quatrelle_model::Job)/[`Event`](quatrelle_model::Event) interface as IMAP
//! and JMAP. It works where an organisation has switched IMAP off.
//!
//! Every request is HTTPS with an OAuth bearer token (`Mail.ReadWrite`, `Mail.Send`,
//! `MailboxSettings.ReadWrite`), against the documented REST API: mail folders, messages,
//! their MIME source (`$value`), `sendMail` with a MIME body, and mailbox settings for automatic
//! replies. Ids are asked for in their immutable form (`Prefer: IdType="ImmutableId"`), so a
//! message keeps its id when it moves, as JMAP's do: the numbering and folder paths are the
//! JMAP transport's ([`jmap::State`], [`jmap::folders`]). Several small requests go as one
//! `$batch` (four per batch; see [`BATCH`]).

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use quatrelle_mime as mime;
use quatrelle_model::organize::{Condition, Rule, RuleAction};
use quatrelle_model::{FieldChange, Flag, Flags, FolderRole, MessageKey, MessageKind, Op, Smime, Summary, sort_newest_first, utf7, voting};
use quatrelle_store::{FolderState, Store};
use serde_json::{Value, json};

use crate::http::{self, Request, Response};
use crate::jmap::{self, Mailbox, State, VALIDITY};
use crate::sync::{SyncOptions, SyncReport, WordQuery, fill_from_source};
use crate::{NetError, Result};

/// The Graph endpoint accounts use.
pub const DEFAULT_URL: &str = "https://graph.microsoft.com/v1.0";
/// Largest JSON response accepted.
const MAX_JSON: usize = 32 << 20;
/// Largest message source downloaded.
const MAX_MIME: usize = 64 << 20;
/// Entries per `$batch`. Graph executes a batch's entries concurrently and Exchange Online's
/// per-app, per-mailbox concurrency limit is 4, so larger batches mostly came back as 429s.
const BATCH: usize = 4;
/// Attempts per request (or batch entry) while the server keeps answering 429.
pub(crate) const BUSY_ROUNDS: u32 = 4;
/// Upper bound in seconds on a single back-off, whatever `Retry-After` says.
const BUSY_WAIT_CAP: u64 = 20;
/// Up to this many uncached messages are fetched individually (with internet headers); above
/// it the listing's own fields are used.
const FEW: usize = 20;
/// Pages followed for one listing.
pub(crate) const MAX_PAGES: usize = 200;
/// Folders listed at most.
const MAX_FOLDERS: usize = 5000;
const FOLDER_FIELDS: &str = "id,displayName,parentFolderId,childFolderCount,totalItemCount,unreadItemCount";
const HEADER_FIELDS: &str = "id,isRead,isDraft,flag,subject,from,sender,toRecipients,ccRecipients,replyTo,receivedDateTime,sentDateTime,bodyPreview,hasAttachments,internetMessageId,internetMessageHeaders";
/// The voting buttons (`PidLidVerbStream`), asked for with a message's details, with the last
/// thing done with it ([`VERB_EXPAND`]).
const VOTING_EXPAND: &str = "$expand=singleValueExtendedProperties($filter=id%20eq%20'Binary%20%7B00062008-0000-0000-C000-000000000046%7D%20Id%200x8520'\
     %20or%20id%20eq%20'Integer%200x1081'%20or%20id%20eq%20'SystemTime%200x1082')";
/// What a message is, as Exchange keeps it: its class (`PidTagMessageClass`) and its icon
/// (`PidTagIconIndex`), asked for with the verb ([`KINDS_VOTING_EXPAND`], [`KINDS_VERB_EXPAND`]).
const KINDS_VOTING_EXPAND: &str = "$expand=singleValueExtendedProperties($filter=id%20eq%20'Binary%20%7B00062008-0000-0000-C000-000000000046%7D%20Id%200x8520'\
     %20or%20id%20eq%20'Integer%200x1081'%20or%20id%20eq%20'SystemTime%200x1082'%20or%20id%20eq%20'Integer%200x1080'%20or%20id%20eq%20'String%200x001A')";
/// The last thing done with a message, as Outlook keeps it and Graph has no field for: replied
/// to or forwarded (`PidTagLastVerbExecuted`), and when (`PidTagLastVerbExecutionTime`), asked
/// for wherever its marks are.
const VERB_EXPAND: &str = "$expand=singleValueExtendedProperties($filter=id%20eq%20'Integer%200x1081'%20or%20id%20eq%20'SystemTime%200x1082')";
/// [`VERB_EXPAND`] with what the message is ([`KINDS_VOTING_EXPAND`]): a folder's listing asks for it.
const KINDS_VERB_EXPAND: &str = "$expand=singleValueExtendedProperties($filter=id%20eq%20'Integer%200x1081'%20or%20id%20eq%20'SystemTime%200x1082'\
     %20or%20id%20eq%20'Integer%200x1080'%20or%20id%20eq%20'String%200x001A')";
/// The choice a vote carries (`PidLidVerbResponse`), as Graph names the property.
const VERB_RESPONSE_ID: &str = "String {00062008-0000-0000-C000-000000000046} Id 0x8524";
/// `$select` for folder listings. `internetMessageHeaders` is left out on purpose: it is
/// expensive for the server to produce per item, and listing pages that include it are slow
/// enough to hit gateway timeouts. [`fill_from_source`] recovers threading later.
const LIST_FIELDS: &str = "id,subject,from,sender,toRecipients,ccRecipients,replyTo,internetMessageId,receivedDateTime,importance,hasAttachments,bodyPreview,isRead,flag,isDraft";
/// Sent on Exchange mail calls, including inside each `$batch` entry, where the outer header is
/// ignored; Microsoft To Do rejects these preferences, so `/todo/` calls don't take them.
const PREFER: &str = "IdType=\"ImmutableId\", outlook.timezone=\"UTC\"";

/// A folder as Graph lists it (`id`, `displayName`, `parentFolderId`, counts). `None` without an
/// id. For the fuzz target.
#[doc(hidden)]
pub fn mailbox_of(f: &Value) -> Option<Mailbox> {
    let id = f.get("id").and_then(Value::as_str).filter(|id| !id.trim().is_empty()).map(str::to_string)?;
    let count = |k: &str| f.get(k).and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
    Some(Mailbox {
        name: f.get("displayName").and_then(Value::as_str).unwrap_or_default().chars().take(255).collect(),
        parent: f.get("parentFolderId").and_then(Value::as_str).map(str::to_string),
        role: FolderRole::Other,
        total: count("totalItemCount"),
        unread: count("unreadItemCount"),
        id,
    })
}

/// The folders a listing page carries (`value`), at most `limit` and never more than the folder
/// cap, each once. For the fuzz target.
#[doc(hidden)]
pub fn mailboxes_listed(v: &Value, limit: usize) -> Vec<Mailbox> {
    let mut out: Vec<Mailbox> = Vec::new();
    for f in v.get("value").and_then(Value::as_array).into_iter().flatten() {
        if out.len() >= limit.min(MAX_FOLDERS) {
            break;
        }
        let Some(m) = mailbox_of(f) else { continue };
        if out.iter().any(|o| o.id == m.id) {
            continue;
        }
        out.push(m);
    }
    out
}

/// The next page's address in a listing, only when it is the same server as `base` (never a
/// token sent to another site). For the fuzz target.
#[doc(hidden)]
pub fn next_link(base: &str, v: &Value) -> Option<String> {
    let origin = http::Url::parse(base).ok()?.origin();
    match v.get("@odata.nextLink").and_then(Value::as_str) {
        Some(next) if http::Url::parse(next).is_ok_and(|u| u.origin() == origin) => Some(next.to_string()),
        _ => None,
    }
}

/// A message's marks as Graph's JSON gives them (read, draft, flagged or complete, replied to or
/// forwarded). For the fuzz target.
#[doc(hidden)]
pub fn flags_of(m: &Value) -> Flags {
    flags(m)
}

/// A message's header block from its details, and its list entry (its marks, preview, files and
/// voting buttons), read as hostile JSON. For the fuzz target.
#[doc(hidden)]
pub fn summary_of(m: &Value, key: MessageKey) -> Summary {
    sync::message_summary(m, key)
}

/// A message's header block alone, as it goes to the MIME reader. For the fuzz target.
#[doc(hidden)]
pub fn header_block_of(m: &Value) -> Vec<u8> {
    header_block(m)
}

/// A signed-in Graph session.
pub struct Client {
    base: String,
    /// `Bearer <token>`, sealed: open only while a request is made ([`Client::authorized`]).
    auth: quatrelle_shield::Sealed,
    /// The server refused the longer `$expand` (what a message is): the shorter one is asked from
    /// then on, for as long as this session lasts, and its copies share it.
    plain_expand: Arc<AtomicBool>,
    /// Most bytes a delta round's pages, or a whole listing's, take in together ([`ROUND_BYTES`]).
    round_bytes: usize,
}

/// Most bytes the pages of one delta round, or of one listing taken whole, bring in together:
/// past it, the round is given up (the folder listed again) or the listing refused, as past
/// their counts. Each page is bounded on its own; this bounds what is kept across them.
pub(crate) const ROUND_BYTES: usize = 256 << 20;

/// Where a mailbox is in Graph: this account's (`/me`), or another opened in it.
fn who(owner: Option<&str>) -> String {
    owner.map_or_else(|| "/me".to_string(), |o| format!("/users/{}", seg(o)))
}

/// Turn an HTTP failure into the error the worker knows how to handle.
fn check(resp: &Response) -> Result<()> {
    status_error(resp.status, &resp.body)
}

/// What a Microsoft account without a mailbox Graph can reach gets (a personal account made
/// with a Gmail or other address, a mailbox on premises).
pub(crate) const NO_MAILBOX: &str = "this Microsoft account has no Outlook.com or Microsoft 365 mailbox that Quatrelle can reach. \
If its mail is with another provider (such as Gmail), add it with that provider's settings instead";

pub(crate) fn status_error(status: u16, body: &[u8]) -> Result<()> {
    let error = serde_json::from_slice::<Value>(body).ok().and_then(|v| v.get("error").cloned());
    let field = |k: &str| error.as_ref().and_then(|e| e.get(k)).and_then(Value::as_str).unwrap_or_default().to_string();
    let detail = || {
        let message = field("message");
        if message.is_empty() { field("code") } else { message }
    };
    if matches!(field("code").as_str(), "MailboxNotEnabledForRESTAPI" | "MailboxNotSupportedForRESTAPI") {
        return Err(NetError::No(NO_MAILBOX.into()));
    }
    match status {
        200..=299 => Ok(()),
        401 => Err(NetError::Auth("Microsoft refused the sign-in; sign in again".into())),
        429 | 500..=599 => Err(NetError::Closed(format!("HTTP {status}"))),
        // A refusal for want of rights keeps its code: a change refused so is refused again at
        // every sync, and is given up ([`crate::ews::access_denied`]).
        403 if field("code") == crate::ews::ACCESS_DENIED => {
            let said = detail();
            Err(NetError::No(if said.contains(crate::ews::ACCESS_DENIED) {
                format!("HTTP 403 {said}")
            } else {
                format!("HTTP 403 {said} ({})", crate::ews::ACCESS_DENIED)
            }))
        }
        s => Err(NetError::No(format!("HTTP {s} {}", detail()).trim().to_string())),
    }
}

/// [`status_error`] of an answer already read (a `$batch` entry's body).
pub(crate) fn status_error_of(status: u16, body: Option<&Value>) -> Result<()> {
    let bytes = body.and_then(|b| serde_json::to_vec(b).ok()).unwrap_or_default();
    status_error(status, &bytes)
}

fn json_body(body: &[u8]) -> Result<Value> {
    serde_json::from_slice(body).map_err(|e| NetError::Protocol(format!("Graph: {e}")))
}

/// A path segment: an id percent-encoded (Graph's ids carry `/`, `:`, `@`, `=`…).
pub(crate) fn seg(id: &str) -> String {
    http::pct(id)
}

impl Client {
    /// Check the token works (and that the address is the mailbox's).
    pub fn connect(base: &str, token: &str) -> Result<Client> {
        let base = base.trim().trim_end_matches('/').to_string();
        let url = http::Url::parse(&base)?;
        if !url.https && !matches!(url.host.as_str(), "127.0.0.1" | "localhost") {
            return Err(NetError::Tls("the Graph address isn't https".into()));
        }
        let c = Client { base, auth: bearer_of(token), plain_expand: Arc::default(), round_bytes: ROUND_BYTES };
        c.get("/me/mailFolders/inbox?$select=id")?;
        Ok(c)
    }

    /// The same client with another bound on a round's bytes ([`ROUND_BYTES`]), for a test that
    /// reaches it without serving hundreds of megabytes.
    #[cfg(test)]
    pub(crate) fn with_round_bytes(mut self, bytes: usize) -> Client {
        self.round_bytes = bytes;
        self
    }

    /// Carry a new access token from now on (the old one ran out).
    pub fn set_token(&mut self, token: &str) {
        self.auth = bearer_of(token);
    }

    /// A copy of this session, with its address and its current token, to ask the server for
    /// something on a thread of its own (a message's whole source, while the main session goes
    /// on). A token renewed here later isn't known to the copy.
    pub(crate) fn sibling(&self) -> Client {
        Client { base: self.base.clone(), auth: self.auth.clone(), plain_expand: self.plain_expand.clone(), round_bytes: self.round_bytes }
    }

    /// The mail folders, with roles for the well-known ones (the Outbox among them); Exchange's
    /// own bookkeeping folders are left out.
    pub fn mailboxes(&self) -> Result<Vec<Mailbox>> {
        self.mailboxes_of(None)
    }

    /// Another mailbox opened in the account (a shared mailbox, or someone's who made this
    /// account a delegate): a folder named after its address, its mail folders under it. A
    /// delegate who may only open some folders gets those of the usual ones it can.
    pub fn shared_mailbox(&self, owner: &str) -> Result<Vec<Mailbox>> {
        let me = who(Some(owner));
        let root = self.get(&format!("{me}/mailFolders/msgfolderroot?$select=id")).ok().and_then(|v| v.get("id")?.as_str().map(str::to_string));
        let mut out = match self.mailboxes_of(Some(owner)) {
            Ok(list) => list,
            Err(e) => {
                let mut some = Vec::new();
                for (name, role) in [("inbox", FolderRole::Inbox), ("sentitems", FolderRole::Sent), ("drafts", FolderRole::Drafts)] {
                    if let Ok(f) = self.get(&format!("{me}/mailFolders/{name}?$select={FOLDER_FIELDS}")) {
                        let count = |k: &str| f.get(k).and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
                        let Some(id) = f.get("id").and_then(Value::as_str).map(str::to_string) else { continue };
                        some.push(Mailbox {
                            name: f.get("displayName").and_then(Value::as_str).unwrap_or(name).chars().take(255).collect(),
                            parent: None,
                            role,
                            total: count("totalItemCount"),
                            unread: count("unreadItemCount"),
                            id,
                        });
                    }
                }
                if some.is_empty() {
                    return Err(e);
                }
                some
            }
        };
        let root = root.unwrap_or_else(|| format!("root:{owner}"));
        let ids: Vec<String> = out.iter().map(|m| m.id.clone()).collect();
        for m in &mut out {
            if m.parent.as_ref().is_none_or(|p| !ids.contains(p)) {
                m.parent = Some(root.clone());
            }
        }
        out.insert(0, Mailbox { id: root, name: owner.to_string(), parent: None, role: FolderRole::Other, total: 0, unread: 0 });
        Ok(out)
    }

    /// The mail folders of a mailbox (`owner`: another one opened in the account).
    fn mailboxes_of(&self, owner: Option<&str>) -> Result<Vec<Mailbox>> {
        let me = who(owner);
        let mut roles = vec![
            ("inbox", FolderRole::Inbox),
            ("drafts", FolderRole::Drafts),
            ("sentitems", FolderRole::Sent),
            ("deleteditems", FolderRole::Trash),
            ("junkemail", FolderRole::Junk),
            ("archive", FolderRole::Archive),
        ];
        let mut hidden = vec!["conversationhistory", "syncissues", "recoverableitemsdeletions"];
        // The account's own Outbox, where a message sent with Delay Delivery waits for its time
        // on the server, as Outlook lists it; another mailbox's stays out.
        if owner.is_none() {
            roles.push(("outbox", FolderRole::Outbox));
        } else {
            hidden.push("outbox");
        }
        let wk: Vec<(&str, String, Option<Value>)> =
            roles.iter().map(|(n, _)| *n).chain(hidden.iter().copied()).map(|n| ("GET", format!("{me}/mailFolders/{n}?$select=id"), None)).collect();
        let ids: Vec<Option<String>> = self
            .batch(&wk)?
            .into_iter()
            .map(|(s, b)| if s == 200 { b.get("id").and_then(Value::as_str).map(str::to_string) } else { None })
            .collect();
        let role_of: HashMap<String, FolderRole> = roles.iter().zip(&ids).filter_map(|((_, r), id)| Some((id.clone()?, *r))).collect();
        let skip: Vec<String> = ids.iter().skip(roles.len()).flatten().cloned().collect();

        let mut out: Vec<Mailbox> = Vec::new();
        let mut pending: Vec<Value> = self.all(&format!("{me}/mailFolders?$top=100&$select={FOLDER_FIELDS}"), MAX_FOLDERS)?;
        while let Some(f) = pending.pop() {
            let Some(mut m) = mailbox_of(&f) else { continue };
            if skip.contains(&m.id) || out.iter().any(|o| o.id == m.id) || out.len() >= MAX_FOLDERS {
                continue;
            }
            if f.get("childFolderCount").and_then(Value::as_u64).unwrap_or(0) > 0 {
                pending.extend(self.all(&format!("{me}/mailFolders/{}/childFolders?$top=100&$select={FOLDER_FIELDS}", seg(&m.id)), MAX_FOLDERS)?);
            }
            m.role = role_of.get(&m.id).copied().unwrap_or(FolderRole::Other);
            out.push(m);
        }
        Ok(out)
    }

    /// The newest `window` messages of a folder with their list details ([`LIST_FIELDS`]), only
    /// those received since `since` (Unix seconds) when the age of mail kept is limited, and the
    /// folder's (total, unread).
    fn newest(&self, folder: &str, window: usize, since: Option<i64>, owner: Option<&str>) -> Result<(Vec<Value>, (u32, u32))> {
        let me = who(owner);
        let page = window.clamp(1, 1000);
        // Graph sorts a filtered listing only by a property its filter names first: the received
        // time is both. A time before 1970 asks for all of it.
        let since = since.filter(|t| *t > 0);
        let filter = since.map(|t| format!("$filter={}&", http::pct(&format!("receivedDateTime ge {}", utc(t))))).unwrap_or_default();
        let list = |expand: &str| {
            self.all(
                &format!(
                    "{me}/mailFolders/{}/messages?{filter}$top={page}&$orderby=receivedDateTime%20desc&$select={LIST_FIELDS}&{expand}",
                    seg(folder)
                ),
                window.min(100_000),
            )
        };
        // A server that refuses the longer `$expand` still lists the mail, by the shorter one.
        let mut entries = if self.plain_expand.load(Ordering::Relaxed) {
            list(VERB_EXPAND)?
        } else {
            match list(KINDS_VERB_EXPAND) {
                Err(NetError::No(_)) => {
                    let entries = list(VERB_EXPAND)?;
                    self.plain_expand.store(true, Ordering::Relaxed);
                    log::warn!("Graph refused asking what messages are; not asked again in this session");
                    entries
                }
                r => r?,
            }
        };
        // Measured here as the server measures it, should it list older mail all the same: one
        // whose received time can't be read is older than any (its summary would have none).
        entries.retain(|m| m["id"].is_string() && since.is_none_or(|t| received(m).is_some_and(|r| r >= t)));
        let ids = entries;
        let f = self.get(&format!("{me}/mailFolders/{}?$select=totalItemCount,unreadItemCount", seg(folder)))?;
        let count = |k: &str| f.get(k).and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
        Ok((ids, (count("totalItemCount"), count("unreadItemCount"))))
    }

    /// Of these messages, those still in a folder, with their flags (through `$batch`).
    pub(crate) fn still_in(&self, folder: &str, ids: &[String]) -> Result<Vec<(String, Flags)>> {
        let reqs: Vec<(&str, String, Option<Value>)> = ids
            .iter()
            .map(|id| ("GET", format!("/me/messages/{}?$select=id,isRead,isDraft,flag,parentFolderId&{VERB_EXPAND}", seg(id)), None))
            .collect();
        Ok(self
            .batch(&reqs)?
            .into_iter()
            .filter(|(s, m)| *s == 200 && m.get("parentFolderId").and_then(Value::as_str).is_none_or(|p| p == folder))
            .filter_map(|(_, m)| Some((m.get("id")?.as_str()?.to_string(), flags(&m))))
            .collect())
    }

    /// Messages' details, for the list.
    fn headers(&self, ids: &[String], owner: Option<&str>) -> Result<Vec<Value>> {
        let me = who(owner);
        let ask = |expand: &str| {
            let reqs: Vec<(&str, String, Option<Value>)> =
                ids.iter().map(|id| ("GET", format!("{me}/messages/{}?$select={HEADER_FIELDS}&{expand}", seg(id)), None)).collect();
            self.batch(&reqs)
        };
        let mut answers = if self.plain_expand.load(Ordering::Relaxed) { ask(VOTING_EXPAND)? } else { ask(KINDS_VOTING_EXPAND)? };
        // Refused for the longer `$expand` (not found, or gone, is another answer): asked again by the shorter.
        if !self.plain_expand.load(Ordering::Relaxed) && answers.iter().any(|(s, _)| *s == 400) {
            answers = ask(VOTING_EXPAND)?;
            self.plain_expand.store(true, Ordering::Relaxed);
        }
        Ok(answers.into_iter().filter(|(s, _)| *s == 200).map(|(_, b)| b).collect())
    }

    /// A message's MIME source.
    pub fn download(&self, id: &str, owner: Option<&str>) -> Result<Vec<u8>> {
        let r =
            Request::get(&format!("{}{}/messages/{}/$value", self.base, who(owner), seg(id)), MAX_MIME).header("Prefer", "IdType=\"ImmutableId\"");
        let resp = send_through_limits(&self.authorized(r)?)?;
        check(&resp)?;
        Ok(resp.body)
    }

    /// A message from its MIME source, as a draft (Graph files it in Drafts), moved to `folder`
    /// when that's somewhere else. Its id.
    pub fn import(&self, raw: &[u8], folder: Option<&str>, owner: Option<&str>) -> Result<String> {
        let me = who(owner);
        let v = self.send_raw("POST", &format!("{me}/messages"), "text/plain", crate::imap::base64(raw).into_bytes())?;
        let id = v.get("id").and_then(Value::as_str).ok_or_else(|| NetError::Protocol("Graph: the message wasn't made".into()))?.to_string();
        if let Some(f) = folder {
            let parent = v.get("parentFolderId").and_then(Value::as_str).unwrap_or_default();
            if parent != f {
                let moved = self.post(&format!("{me}/messages/{}/move", seg(&id)), &json!({"destinationId": f}))?;
                return Ok(moved.get("id").and_then(Value::as_str).unwrap_or(&id).to_string());
            }
        }
        Ok(id)
    }

    /// Answer a message's voting buttons with `choice`: a reply to it (so it stays in the
    /// conversation), its subject the choice's, carrying the choice (`PidLidVerbResponse`) for the
    /// sender's mail client to count; Exchange files the copy in Sent Items.
    pub fn vote(&self, id: &str, choice: &str, subject: &str, owner: Option<&str>) -> Result<()> {
        let me = who(owner);
        let reply = self.post(&format!("{me}/messages/{}/createReply", seg(id)), &json!({}))?;
        let rid = reply.get("id").and_then(Value::as_str).ok_or_else(|| NetError::Protocol("Graph: the reply wasn't made".into()))?.to_string();
        let change = json!({
            "subject": voting::response_subject(choice, subject),
            "singleValueExtendedProperties": [{"id": VERB_RESPONSE_ID, "value": choice}],
        });
        let bytes = serde_json::to_vec(&change).map_err(|e| NetError::Protocol(e.to_string()))?;
        self.send_raw("PATCH", &format!("{me}/messages/{}", seg(&rid)), "application/json", bytes)?;
        self.send_raw("POST", &format!("{me}/messages/{}/send", seg(&rid)), "application/json", Vec::new()).map(drop).map_err(|e| match e {
            NetError::No(m) | NetError::Bad(m) => NetError::Smtp(m),
            e => e,
        })
    }

    /// Send a MIME message; Exchange files the copy in Sent Items. Up once: with no answer once
    /// it went out whole, it may have gone (`Unconfirmed`).
    pub fn send_mime(&self, raw: &[u8]) -> Result<()> {
        self.post_once("/me/sendMail", "text/plain", crate::imap::base64(raw).into_bytes()).map(|_| ()).map_err(|e| match e {
            NetError::No(m) | NetError::Bad(m) => NetError::Smtp(m),
            e => e,
        })
    }

    /// The picture the directory keeps for an address (`/users/{id}/photo/$value`): its bytes
    /// and type. `No` when the person has none.
    pub fn user_photo(&self, email: &str) -> Result<(String, Vec<u8>)> {
        self.photo(&format!("/users/{}/photo/$value", seg(email)))
    }

    /// The picture a contact carries (`/me/contacts/{id}/photo/$value`): its bytes and type.
    /// `No` when the contact has none.
    pub fn contact_photo(&self, id: &str) -> Result<(String, Vec<u8>)> {
        self.photo(&format!("/me/contacts/{}/photo/$value", seg(id)))
    }

    /// A picture endpoint's answer: its bytes and type.
    fn photo(&self, path: &str) -> Result<(String, Vec<u8>)> {
        let r = Request::get(&format!("{}{path}", self.base), MAX_JSON)
            .header("Accept", "image/jpeg, image/png, image/gif")
            .header("Prefer", "IdType=\"ImmutableId\"");
        let resp = http::send(&self.authorized(r)?)?;
        if !resp.ok() {
            return Err(NetError::No("no picture for this person".into()));
        }
        let data = resp.body;
        if data.is_empty() || data.len() > crate::MAX_PICTURE {
            return Err(NetError::No("no picture for this person".into()));
        }
        Ok((crate::picture_media(&data).to_string(), data))
    }

    /// Delete every message in a folder, a batch at a time.
    fn empty(&self, folder: &str, owner: Option<&str>) -> Result<()> {
        let me = who(owner);
        for _ in 0..1000 {
            let ids = self.all(&format!("{me}/mailFolders/{}/messages?$top=100&$select=id", seg(folder)), 100)?;
            let reqs: Vec<(&str, String, Option<Value>)> = ids
                .iter()
                .filter_map(|m| m.get("id").and_then(Value::as_str))
                .map(|id| ("DELETE", format!("{me}/messages/{}", seg(id)), None))
                .collect();
            if reqs.is_empty() {
                return Ok(());
            }
            self.batch_ok(&reqs)?;
        }
        Err(NetError::No("the folder didn't empty".into()))
    }
}

/// When the server received a message (`receivedDateTime`), in Unix seconds.
fn received(m: &Value) -> Option<i64> {
    m.get("receivedDateTime").and_then(Value::as_str).and_then(jmap::utc_date)
}

/// Unix seconds as an ISO 8601 UTC time (`2026-10-23T09:00:00Z`), as `$filter` takes them.
pub(crate) fn utc(t: i64) -> String {
    let (y, m, d) = quatrelle_model::dates::civil_from_days(t.div_euclid(86_400));
    let s = t.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", s / 3600, s / 60 % 60, s % 60)
}

/// An extended property of a message by its tag (`0x1081`), as Graph spells it in the property's
/// id (`Integer 0x1081`), whatever its case.
fn extended<'a>(m: &'a Value, tag: &str) -> Option<&'a str> {
    m.get("singleValueExtendedProperties")
        .and_then(Value::as_array)?
        .iter()
        .find(|p| p.get("id").and_then(Value::as_str).and_then(|id| id.trim().rsplit_once(' ')).is_some_and(|(_, t)| crate::ews::is_tag(t, tag)))?
        .get("value")?
        .as_str()
}

/// What a message is, as Exchange says it ([`KINDS_VERB_EXPAND`]): its kind
/// ([`MessageKind::from_exchange`], by its class then its icon) and what protects it
/// ([`Smime::from_class`]). Neither asked for, or neither said, it is ordinary mail.
fn kind_of(m: &Value) -> (MessageKind, Smime) {
    let class = extended(m, "0x001A").unwrap_or_default();
    let icon = extended(m, "0x1080").and_then(|i| i.trim().parse::<i64>().ok());
    (MessageKind::from_exchange(class, icon), Smime::from_class(class))
}

/// A message's flags as the model knows them.
fn flags(m: &Value) -> Flags {
    let mut names: Vec<&str> = Vec::new();
    if m.get("isRead").and_then(Value::as_bool) == Some(true) {
        names.push("\\Seen");
    }
    if m.get("isDraft").and_then(Value::as_bool) == Some(true) {
        names.push("\\Draft");
    }
    let flag = m.get("flag");
    let complete = match flag.and_then(|f| f.get("flagStatus")).and_then(Value::as_str) {
        Some("flagged") => {
            names.push("\\Flagged");
            false
        }
        // Marked complete: Graph keeps one status for both.
        Some("complete") => {
            names.push(quatrelle_model::FOLLOW_UP_COMPLETE);
            true
        }
        _ => false,
    };
    let mut f = Flags::from_imap(names);
    // A time Graph gives (a `dateTimeTimeZone`), in UTC (asked so: `PREFER`); one in another
    // zone is left out, as the completion's.
    let time = |key: &str| {
        let t = flag?.get(key)?;
        t.get("timeZone").and_then(Value::as_str).is_none_or(|z| z.eq_ignore_ascii_case("UTC")).then_some(t)?;
        t.get("dateTime").and_then(Value::as_str).and_then(jmap::utc_date).filter(|t| *t > 0)
    };
    // When it was done, in UTC (asked so: `PREFER`); a time in another zone is left out.
    if complete {
        f.completed = time("completedDateTime").unwrap_or(0);
    }
    // Its follow-up dates (Graph's `message.flag`): no reminder, which Graph has nowhere for.
    // Graph keeps them as instants; the day is the local one, kept as the floating midnight
    // (`day * 86_400`) Exchange's `PidLidTask*Date` uses, so one convention serves both.
    let zone = crate::system_zone();
    let as_floating = |t: i64| (t + zone.offset_at(t)).div_euclid(86_400).saturating_mul(86_400);
    f.follow_up = quatrelle_model::FollowUp {
        start: time("startDateTime").map(as_floating).unwrap_or(0),
        due: time("dueDateTime").map(as_floating).unwrap_or(0),
        ..Default::default()
    };
    // Replied to (102, 103 to all, with the keyword that says so) or forwarded (104), the last of
    // them, and when, read as EWS reads them.
    let prop = |tag: &str| extended(m, tag);
    let verb = prop("0x1081").and_then(|v| v.trim().parse::<i64>().ok());
    f.answered = matches!(verb, Some(crate::ews::VERB_REPLY | crate::ews::VERB_REPLY_ALL));
    f.forwarded = verb == Some(crate::ews::VERB_FORWARD);
    if verb == Some(crate::ews::VERB_REPLY_ALL) {
        f.set_keyword(quatrelle_model::REPLIED_ALL, true);
    }
    if f.answered || f.forwarded {
        f.acted = prop("0x1082").map_or(0, crate::ews::verb_time);
    }
    f
}

/// The change a flag or follow-up op makes to a message on the server (`None`: nothing Graph
/// keeps). Graph's one `flagStatus` holds both the flag and the follow-up marked complete: the
/// engine sends the keyword taken off before the flag is set, and put on after it (adapted from
/// upstream 39d8684).
fn flag_patch(op: &Op) -> Option<Value> {
    match op {
        Op::SetFlag { flag: Flag::Seen, on, .. } => Some(json!({"isRead": on})),
        Op::SetFlag { flag: Flag::Flagged, on, .. } => Some(json!({"flag": {"flagStatus": if *on { "flagged" } else { "notFlagged" }}})),
        Op::SetKeyword { keyword, on, .. } if keyword.eq_ignore_ascii_case(quatrelle_model::FOLLOW_UP_COMPLETE) => {
            Some(json!({"flag": {"flagStatus": if *on { "complete" } else { "notFlagged" }}}))
        }
        // Its follow-up dates (Graph's `message.flag.startDateTime`/`dueDateTime`, in UTC): only
        // the fields the change names are sent — a date taken off is nulled, an unnamed one left
        // as the server has it. Graph has no reminder on a flag. A day comes as its floating
        // midnight (`day * 86_400`) and goes as that midnight in the local zone, so Outlook shows
        // the same day whatever the zone.
        Op::SetFollowUp { start, due, .. } => {
            let zone = crate::system_zone();
            let time = |c: Option<FieldChange>| match c {
                Some(FieldChange::Set(t)) => Some(json!({"dateTime": utc(zone.to_utc(t)).trim_end_matches('Z'), "timeZone": "UTC"})),
                Some(FieldChange::Clear) => Some(Value::Null),
                None => None,
            };
            let due_v = time(*due);
            let start_v = time(*start);
            // Graph refuses a due date without a start one (a 400): the engine sends the start
            // along only when the server has none yet, so a named due never rewrites a start
            // the server already has.
            let mut flag = serde_json::Map::new();
            if let Some(v) = start_v {
                flag.insert("startDateTime".into(), v);
            }
            if let Some(v) = due_v {
                flag.insert("dueDateTime".into(), v);
            }
            if flag.is_empty() {
                return None;
            }
            // Its dates with the flag still on: it stays flagged (clearing them all leaves the
            // flag as it was).
            if matches!(start, Some(FieldChange::Set(_))) || matches!(due, Some(FieldChange::Set(_))) {
                flag.insert("flagStatus".into(), json!("flagged"));
            }
            Some(json!({ "flag": Value::Object(flag) }))
        }
        // Replied to or forwarded here: the original marked as Outlook marks it (as over EWS:
        // `crate::ews` says where the values come from). Taken off, nothing: the next one
        // replaces the last.
        Op::SetFlag { flag: flag @ (Flag::Answered | Flag::Forwarded), on: true, all, .. } => {
            let (verb, icon) = crate::ews::replied_verb(*flag == Flag::Forwarded, *all);
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
            Some(json!({"singleValueExtendedProperties": [
                {"id": "Integer 0x1081", "value": verb.to_string()},
                {"id": "SystemTime 0x1082", "value": quatrelle_jmap::utc_date_string(now)},
                {"id": "Integer 0x1080", "value": icon.to_string()},
            ]}))
        }
        _ => None,
    }
}

/// `{"emailAddress": {"name", "address"}}` as a header value.
fn address(v: &Value) -> Option<String> {
    let e = v.get("emailAddress")?;
    let addr = e.get("address").and_then(Value::as_str).unwrap_or_default().trim();
    if addr.is_empty() || addr.contains(['\r', '\n', '<', '>']) {
        return None;
    }
    let name = e.get("name").and_then(Value::as_str).unwrap_or_default().replace(['"', '\\', '\r', '\n'], "");
    Some(if name.trim().is_empty() || name == addr { addr.to_string() } else { format!("\"{}\" <{addr}>", name.trim()) })
}

fn addresses(v: Option<&Value>) -> String {
    v.and_then(Value::as_array).map(|a| a.iter().take(500).filter_map(address).collect::<Vec<_>>().join(", ")).unwrap_or_default()
}

/// A header block for a message's details: its own internet headers when Graph has them, else
/// one made from its fields.
fn header_block(m: &Value) -> Vec<u8> {
    let mut out = String::new();
    let own = m.get("internetMessageHeaders").and_then(Value::as_array).filter(|h| !h.is_empty());
    match own {
        Some(headers) => {
            for h in headers.iter().take(500) {
                let (Some(name), Some(value)) = (h.get("name").and_then(Value::as_str), h.get("value").and_then(Value::as_str)) else { continue };
                if name.is_empty() || name.contains([':', '\r', '\n', ' ']) || value.contains(['\r', '\n']) {
                    continue;
                }
                out.push_str(&format!("{name}: {value}\r\n"));
            }
        }
        None => {
            let clean = |s: &str| s.replace(['\r', '\n'], " ");
            for (name, value) in [
                ("From", m.get("from").and_then(address).or_else(|| m.get("sender").and_then(address)).unwrap_or_default()),
                ("To", addresses(m.get("toRecipients"))),
                ("Cc", addresses(m.get("ccRecipients"))),
                ("Reply-To", addresses(m.get("replyTo"))),
                ("Subject", clean(m.get("subject").and_then(Value::as_str).unwrap_or_default())),
                ("Message-ID", clean(m.get("internetMessageId").and_then(Value::as_str).unwrap_or_default())),
                ("Importance", importance_header(m)),
            ] {
                if !value.trim().is_empty() {
                    out.push_str(&format!("{name}: {value}\r\n"));
                }
            }
        }
    }
    out.push_str("\r\n");
    out.into_bytes()
}

/// The `Importance:` value for Graph's `importance` property (`normal` gives none).
fn importance_header(m: &Value) -> String {
    let level = m["importance"].as_str().unwrap_or_default();
    if level.eq_ignore_ascii_case("high") || level.eq_ignore_ascii_case("low") {
        let mut c = level.chars();
        c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default()
    } else {
        String::new()
    }
}

mod between;
mod delayed;
mod filing;
mod recoverable;
mod requests;
pub(crate) use requests::gone_on_404;
mod rules;
mod sync;
mod text_first;

pub use super::missed::{Listed, Missed, PublicMissed};
pub use delayed::{HELD_LOOKED_AT, found_on_server, held_listed, send_at, time_kept};
pub(crate) use requests::backoff_secs;
use requests::{bearer_of, send_through_limits};
pub use sync::{append, append_received, apply_remote, fetch_body, find_on_server, list_folders, send, sync_folder, vote};
pub(crate) use sync::{download_ahead, shared_refusal_granted};
pub use text_first::{fetch_text, text_first};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_from_fields() {
        let m = json!({
            "from": {"emailAddress": {"name": "Zoe \"Z\" Park", "address": "zoe@studio.example"}},
            "toRecipients": [{"emailAddress": {"name": "", "address": "me@studio.example"}}, {"emailAddress": {"name": "bad", "address": "x\r\nBcc: evil"}}],
            "subject": "Hello\r\nX-Injected: 1",
            "internetMessageId": "<m1@x>",
        });
        let h = String::from_utf8(header_block(&m)).unwrap();
        assert!(h.starts_with("From: \"Zoe Z Park\" <zoe@studio.example>\r\nTo: me@studio.example\r\n"), "{h}");
        assert!(h.contains("Subject: Hello  X-Injected: 1\r\n"), "no header injection: {h}");
        assert!(!h.contains("evil"));
        let s = mime::summary_from_header(&header_block(&m), MessageKey::default(), Flags::default(), 0, 5);
        assert_eq!((s.from.email.as_str(), s.message_id.as_str()), ("zoe@studio.example", "m1@x"));
        let own = json!({"internetMessageHeaders": [{"name": "Subject", "value": "Own"}, {"name": "Bad Name", "value": "x"}]});
        assert_eq!(String::from_utf8(header_block(&own)).unwrap(), "Subject: Own\r\n\r\n");
        let f = flags(&json!({"isRead": true, "flag": {"flagStatus": "flagged"}, "isDraft": false}));
        assert!(f.seen && f.flagged && !f.draft && !f.follow_up_complete());
        let f = flags(&json!({"flag": {"flagStatus": "complete", "completedDateTime": {"dateTime": "2026-10-30T00:00:00", "timeZone": "UTC"}}}));
        assert!(!f.flagged && f.follow_up_complete() && f.completed == jmap::utc_date("2026-10-30T00:00:00Z").unwrap_or(-1), "{f:?}");
        assert!(!flags(&json!({"flag": {"flagStatus": "notFlagged"}})).has(quatrelle_model::FOLLOW_UP_COMPLETE));
        // A day in another zone, or not a time: complete, its day not said.
        for done in [json!({"dateTime": "2026-10-30T00:00:00", "timeZone": "Pacific Standard Time"}), json!({"dateTime": "soon"}), json!(7)] {
            let f = flags(&json!({"flag": {"flagStatus": "complete", "completedDateTime": done}}));
            assert!(f.follow_up_complete() && f.completed == 0, "{f:?}");
        }
    }

    /// Mark Complete, its Undo and a flag set again reach Graph's one flag status in the order
    /// the engine sends them; other keywords (categories) stay on this computer.
    #[test]
    fn follow_up_changes_as_graph_keeps_them() {
        let keys = vec![MessageKey::default()];
        let status = |op: Op| flag_patch(&op).and_then(|p| p["flag"]["flagStatus"].as_str().map(str::to_string));
        let flag = |on| Op::SetFlag { keys: keys.clone(), flag: Flag::Flagged, on, all: false };
        let complete = |on| Op::SetKeyword { keys: keys.clone(), keyword: quatrelle_model::FOLLOW_UP_COMPLETE.into(), on, name: None };
        // Mark Complete: the flag off, then complete.
        assert_eq!([status(flag(false)), status(complete(true))], [Some("notFlagged".into()), Some("complete".into())]);
        // Its Undo, or flagged again: the keyword off, then the flag on.
        assert_eq!([status(complete(false)), status(flag(true))], [Some("notFlagged".into()), Some("flagged".into())]);
        assert_eq!(flag_patch(&Op::SetKeyword { keys: keys.clone(), keyword: "work".into(), on: true, name: None }), None);
        assert_eq!(flag_patch(&Op::SetFlag { keys: keys.clone(), flag: Flag::Seen, on: true, all: false }), Some(json!({"isRead": true})));
        // Replied to: the verb, its time and the icon, as Outlook writes them; an arrow taken
        // off (before the other is put on) writes nothing.
        let p = flag_patch(&Op::SetFlag { keys: keys.clone(), flag: Flag::Answered, on: true, all: false }).unwrap();
        let props = p["singleValueExtendedProperties"].as_array().unwrap();
        assert_eq!((props[0]["id"].as_str(), props[0]["value"].as_str()), (Some("Integer 0x1081"), Some("102")));
        assert!(props[1]["value"].as_str().and_then(jmap::utc_date).is_some_and(|t| t > 1_790_000_000), "{p}");
        assert_eq!((props[2]["id"].as_str(), props[2]["value"].as_str()), (Some("Integer 0x1080"), Some("261")));
        // Replied to all: its own verb, the reply's icon; a forward is one whatever it says.
        let marked = |flag, all| {
            let p = flag_patch(&Op::SetFlag { keys: keys.clone(), flag, on: true, all }).unwrap();
            let props = p["singleValueExtendedProperties"].as_array().unwrap().clone();
            let value = |id: &str| props.iter().find(|q| q["id"] == id).and_then(|q| q["value"].as_str().map(str::to_string));
            (value("Integer 0x1081"), value("Integer 0x1080"))
        };
        assert_eq!(marked(Flag::Answered, true), (Some("103".into()), Some("261".into())));
        assert_eq!(marked(Flag::Answered, false), (Some("102".into()), Some("261".into())));
        assert_eq!(marked(Flag::Forwarded, true), (Some("104".into()), Some("262".into())));
        assert_eq!(flag_patch(&Op::SetFlag { keys, flag: Flag::Forwarded, on: false, all: false }), None);
    }

    #[test]
    fn times_for_a_filter() {
        assert_eq!(utc(0), "1970-01-01T00:00:00Z");
        let t = jmap::utc_date("2026-10-23T09:05:07Z").unwrap();
        assert_eq!(utc(t), "2026-10-23T09:05:07Z");
        assert_eq!(received(&json!({"receivedDateTime": "2026-10-23T09:05:07Z"})), Some(t));
        assert_eq!(received(&json!({"receivedDateTime": "soon"})), None);
    }

    /// A folder whose id is empty can't be opened and would be the same as another empty one.
    #[test]
    fn a_folder_without_an_id_is_left_out() {
        assert!(mailbox_of(&json!({"id": "", "displayName": "Ghost"})).is_none());
        assert!(mailbox_of(&json!({"id": "  ", "displayName": "Ghost"})).is_none());
        assert!(mailbox_of(&json!({"displayName": "Ghost"})).is_none());
    }

    #[test]
    fn errors() {
        assert!(matches!(status_error(401, b""), Err(NetError::Auth(_))));
        assert!(matches!(status_error(503, b""), Err(NetError::Closed(_))));
        let e = status_error(403, br#"{"error": {"code": "ErrorAccessDenied", "message": "Access is denied."}}"#);
        assert!(matches!(e, Err(NetError::No(m)) if m == "HTTP 403 Access is denied. (ErrorAccessDenied)"), "the code kept");
        assert!(Client::connect("http://graph.example.com/v1.0", "t").is_err(), "https only, except on this computer");
    }
}
