// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! JMAP (RFC 8620 core, RFC 8621 mail): Quatrelle's second transport, behind the same
//! [`Job`](quatrelle_model::Job)/[`Event`](quatrelle_model::Event) interface as IMAP. Portable:
//! it runs over any [`Http`] client, the desktop's own (through `quatrelle-net`, which waits on
//! each request) or the browser's `fetch` (the web app).
//!
//! Every request is one HTTPS POST of a batch of method calls to the session's API URL, signed
//! in with Basic authentication (user name and password) or an OAuth bearer token. Message
//! sources are blobs, downloaded and uploaded through the session's URL templates.
//!
//! The cache and the engine key messages the IMAP way (folder, UIDVALIDITY, UID). JMAP ids are
//! strings that stay the same across mailboxes, so each account numbers them as they are first
//! seen ([`State`]) and the folder's "UIDVALIDITY" is a constant. Folders are named by their
//! path of mailbox names (`Projects/Short film`, the Inbox is `INBOX`) like IMAP's, so moves,
//! favourites and rules work unchanged. (The Microsoft Graph transport shares this numbering.)
//!
//! A folder sync asks for the newest [`SyncOptions::window`] ids with their keywords, of the mail
//! received in the last [`SyncOptions::since_days`] when that's limited, a page of the server's
//! `maxObjectsInGet` per round trip (the mailbox's counts with the first), then the headers of
//! the ones not cached yet. Mail that falls out of the window, or came in before the time kept,
//! leaves the cache with its source, unless a search of the server found it ([`find_on_server`]):
//! that stays while the mailbox has it. What's kept is downloaded whole a few at a time
//! ([`download_ahead`]).
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod sse;
pub mod url;

use std::collections::{BTreeMap, HashMap};

use quatrelle_mime as mime;
use quatrelle_model::{Flag, Flags, Folder, FolderRole, MessageKey, MessageKind, Op, SendOptions, SentCopy, Summary, sort_newest_first, utf7};
use quatrelle_store::{FolderState, Store, StoreError};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub use url::{Url, base64, pct};

mod filing;
mod replace;
mod search;
mod session;
mod state;
mod syncing;
pub use filing::{Brief, FOUND_LIKE_MAX, Found, Imported, LookedFor, brief, by_message_id, copy_emails, import_dated};
pub use replace::{NOT_NOTED, Replacement, SUBJECT_TRIES, SubjectTry, forget_subject_try, note_subject_try, set_subject, subject_try};
pub use search::*;
use session::*;
pub use session::{Client, Credential, Http, Request, Response, session_url};
use state::*;
pub use state::*;
pub use syncing::{bring_still_in, download_ahead, fetch_body, find_on_server, marks, still_in, sync_folder, whereabouts};

/// The messages copied by one request.
const COPIED_AT_ONCE: usize = 20;

const CORE: &str = "urn:ietf:params:jmap:core";
const MAIL: &str = "urn:ietf:params:jmap:mail";
const SUBMISSION: &str = "urn:ietf:params:jmap:submission";
const QUOTA: &str = "urn:ietf:params:jmap:quota";
const VACATION: &str = "urn:ietf:params:jmap:vacationresponse";

/// Largest JSON response accepted.
const MAX_JSON: usize = 32 << 20;
/// Largest message source downloaded.
const MAX_BLOB: usize = 64 << 20;
/// The constant "UIDVALIDITY" of JMAP folders (the numbering is Quatrelle's own).
pub const VALIDITY: u32 = 1;
/// The Inbox's folder path, as on IMAP.
const INBOX: &str = "INBOX";
/// Deepest mailbox nesting followed.
const MAX_DEPTH: usize = 32;

/// What can go wrong, in the categories the callers act on.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The network failed (reconnect).
    #[error("network: {0}")]
    Io(String),
    #[error("secure connection: {0}")]
    Tls(String),
    #[error("unexpected server response: {0}")]
    Protocol(String),
    #[error("the server refused: {0}")]
    No(String),
    #[error("the server rejected the command: {0}")]
    Bad(String),
    #[error("sign-in failed: {0}")]
    Auth(String),
    #[error("the server closed the connection: {0}")]
    Closed(String),
    #[error("sending failed: {0}")]
    Send(String),
    #[error("{0}")]
    Store(#[from] StoreError),
    /// The server named a site the account doesn't trust: nothing was sent there.
    #[error("{site} isn't allowed for this account")]
    Untrusted { site: String },
    /// A submission went to the server whole, and its answer never came: the message may have
    /// gone. Never sent again unless the user says so.
    #[error("the server didn't say whether it took the message, which may have gone: {0}")]
    Unconfirmed(String),
    /// Can't go on, for a reason said in full: not a server's words (a subject's copy that may
    /// stay, [`quatrelle_model::job::COPY_STAYS`]).
    #[error("{0}")]
    Refused(String),
    /// A delivery receipt was asked for, and the server offers none: nothing was sent.
    #[error("the outgoing server doesn't offer delivery receipts, so the message wasn't sent")]
    NoReceipts,
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    /// Whether a change met with it is tried again once the account is connected again: the
    /// network or the secure connection failed, a sign-in is asked, a site isn't allowed. It may
    /// have been made in part (a subject's copy put), and a try after finds what it left. Any
    /// other is the change refused, or one that can't be made: tried again it would fail the same
    /// way, and hold up the changes after it.
    pub fn is_retried(&self) -> bool {
        matches!(self, Error::Io(_) | Error::Closed(_) | Error::Tls(_) | Error::Auth(_) | Error::Untrusted { .. })
    }

    /// Whether it's the server's own trouble, that passes (RFC 8620 §3.6.2: `serverUnavailable`,
    /// `serverFail`, `serverPartialFail`), not its word on what was asked.
    pub fn is_passing(&self) -> bool {
        matches!(self, Error::No(m) if ["serverUnavailable", "serverFail", "serverPartialFail"].iter().any(|k| m.starts_with(k)))
    }
}

impl<H: Http> Client<H> {
    /// Run a batch of method calls; the results in order. A method error fails the batch.
    async fn call(&self, using: &[&str], calls: Vec<(&str, Value)>) -> Result<Vec<Value>> {
        self.call_as(using, calls, false).await
    }

    /// [`Client::call`]; `once`: the batch mustn't go twice (a submission, [`Request::once`]).
    async fn call_as(&self, using: &[&str], calls: Vec<(&str, Value)>, once: bool) -> Result<Vec<Value>> {
        let method_calls: Vec<Value> = calls.iter().enumerate().map(|(i, (name, args))| json!([name, args, format!("c{i}")])).collect();
        let body = json!({ "using": using, "methodCalls": method_calls });
        let bytes = serde_json::to_vec(&body).map_err(|e| Error::Protocol(e.to_string()))?;
        let mut req = Request::post(&self.api, "application/json", bytes, MAX_JSON)
            .header("Authorization", &self.authorization()?)
            .header("Accept", "application/json")
            .trusting(self.trusted.clone());
        req.once = once;
        let resp = self.http.send(req).await?;
        check(&resp)?;
        let v = json_body(&resp)?;
        let responses = v.get("methodResponses").and_then(Value::as_array).ok_or_else(|| Error::Protocol("JMAP: no methodResponses".into()))?;
        let mut out = Vec::with_capacity(calls.len());
        for i in 0..calls.len() {
            let id = format!("c{i}");
            let r = responses
                .iter()
                .filter_map(Value::as_array)
                .find(|r| r.get(2).and_then(Value::as_str) == Some(id.as_str()))
                .ok_or_else(|| Error::Protocol(format!("JMAP: no answer to {}", calls.get(i).map_or("", |c| c.0))))?;
            let name = r.first().and_then(Value::as_str).unwrap_or_default();
            let args = r.get(1).cloned().unwrap_or(Value::Null);
            if name == "error" {
                let kind = args.get("type").and_then(Value::as_str).unwrap_or("error");
                let desc = args.get("description").and_then(Value::as_str).unwrap_or_default();
                return Err(Error::No(format!("{kind} {desc}").trim().to_string()));
            }
            out.push(args);
        }
        Ok(out)
    }

    async fn mail(&self, calls: Vec<(&str, Value)>) -> Result<Vec<Value>> {
        self.call(&[CORE, MAIL], calls).await
    }

    pub async fn mailboxes(&self) -> Result<Vec<Mailbox>> {
        let r = self.mail(vec![("Mailbox/get", json!({"accountId": self.account, "ids": null}))]).await?;
        Ok(list(r.first(), "list").iter().filter_map(Mailbox::from_json).collect())
    }

    pub async fn download(&self, blob: &str) -> Result<Vec<u8>> {
        let url = expand(&self.download, &[("accountId", &self.account), ("blobId", blob), ("type", "message/rfc822"), ("name", "message.eml")]);
        let resp =
            self.http.send(Request::get(&url, MAX_BLOB).header("Authorization", &self.authorization()?).trusting(self.trusted.clone())).await?;
        check(&resp)?;
        Ok(resp.body)
    }

    pub async fn upload(&self, raw: &[u8]) -> Result<String> {
        let url = expand(&self.upload, &[("accountId", &self.account)]);
        let resp = self
            .http
            .send(
                Request::post(&url, "message/rfc822", raw.to_vec(), 1 << 20)
                    .header("Authorization", &self.authorization()?)
                    .trusting(self.trusted.clone()),
            )
            .await?;
        check(&resp)?;
        let v = json_body(&resp)?;
        Ok(str_at(&v, "blobId")?.to_string())
    }

    /// Add a message to a mailbox from its source.
    pub async fn import(&self, raw: &[u8], mailbox: &str, keywords: &[&str]) -> Result<String> {
        let blob = self.upload(raw).await?;
        let kw: Map<String, Value> = keywords.iter().map(|k| (k.to_string(), Value::Bool(true))).collect();
        let r = self
            .mail(vec![(
                "Email/import",
                json!({"accountId": self.account, "emails": {"m": {"blobId": blob, "mailboxIds": {mailbox: true}, "keywords": kw}}}),
            )])
            .await?;
        set_error(r.first(), "notCreated")?;
        r.first()
            .and_then(|v| v.get("created"))
            .and_then(|c| c.get("m"))
            .and_then(|m| m.get("id"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| Error::Protocol("JMAP: the import made no message".into()))
    }

    /// Update and destroy messages (`Email/set`).
    async fn set_emails(&self, update: Map<String, Value>, destroy: Vec<String>) -> Result<()> {
        if update.is_empty() && destroy.is_empty() {
            return Ok(());
        }
        let r = self.mail(vec![("Email/set", json!({"accountId": self.account, "update": update, "destroy": destroy}))]).await?;
        set_error(r.first(), "notUpdated")?;
        set_error(r.first(), "notDestroyed")
    }

    async fn set_mailboxes(&self, args: Value) -> Result<Value> {
        let mut a = args;
        if let Some(o) = a.as_object_mut() {
            o.insert("accountId".into(), Value::String(self.account.clone()));
        }
        let r = self.mail(vec![("Mailbox/set", a)]).await?;
        for k in ["notCreated", "notUpdated", "notDestroyed"] {
            set_error(r.first(), k)?;
        }
        Ok(r.into_iter().next().unwrap_or(Value::Null))
    }

    /// Send a message already stored on the server, from the identity for `from`. `receipt`: ask for
    /// a report of its delivery (RFC 3461, through the envelope's parameters), the envelope named
    /// so. Without `keep`, the server deletes the stored message once it's submitted.
    async fn submit(&self, email: &str, from: &str, recipients: &[String], receipt: Option<&str>, keep: bool) -> Result<()> {
        if !self.submission {
            return Err(Error::Send("this JMAP server doesn't send mail".into()));
        }
        let using = [CORE, MAIL, SUBMISSION];
        let r = self.call(&using, vec![("Identity/get", json!({"accountId": self.account, "ids": null}))]).await?;
        let identities = list(r.first(), "list");
        let found = identities
            .iter()
            .find(|i| i.get("email").and_then(Value::as_str).is_some_and(|e| e.eq_ignore_ascii_case(from)))
            .or_else(|| identities.first())
            .and_then(|i| i.get("id"))
            .and_then(Value::as_str)
            .map(str::to_string);
        // None yet (Stalwart makes none for a new account): one made for the address, as RFC 8621
        // §6 lets a client; a server that won't says why.
        let identity = match found {
            Some(id) => id,
            None => {
                let r = self.call(&using, vec![("Identity/set", json!({"accountId": self.account, "create": {"i": {"email": from}}}))]).await?;
                set_error(r.first(), "notCreated")
                    .map_err(|e| Error::Send(format!("the JMAP account has no identity to send from, and none could be made: {e}")))?;
                r.first()
                    .and_then(|v| v.get("created")?.get("i")?.get("id")?.as_str())
                    .map(str::to_string)
                    .ok_or_else(|| Error::Send("the JMAP account has no identity to send from".into()))?
            }
        };
        let identity = identity.as_str();
        let mut mail_from = json!({ "email": from });
        if let Some(id) = receipt {
            mail_from["parameters"] = if id.is_empty() { json!({"RET": "HDRS"}) } else { json!({"RET": "HDRS", "ENVID": id}) };
        }
        let rcpt: Vec<Value> = recipients
            .iter()
            .map(|r| match receipt {
                Some(_) => json!({"email": r, "parameters": {"NOTIFY": "SUCCESS,FAILURE,DELAY"}}),
                None => json!({ "email": r }),
            })
            .collect();
        let mut args = json!({"accountId": self.account, "create": {"s": {"identityId": identity, "emailId": email, "envelope": {"mailFrom": mail_from, "rcptTo": rcpt}}}});
        if !keep {
            args["onSuccessDestroyEmail"] = json!(["#s"]);
        }
        let r = self.call_as(&using, vec![("EmailSubmission/set", args)], true).await?;
        set_error(r.first(), "notCreated").map_err(|e| Error::Send(e.to_string()))
    }

    /// Space used and the limit in bytes for the whole account (RFC 9425); `None` without quotas.
    pub async fn quota(&self) -> Result<Option<(u64, u64)>> {
        if !self.quota {
            return Ok(None);
        }
        let r = self.call(&[CORE, QUOTA], vec![("Quota/get", json!({"accountId": self.account, "ids": null}))]).await?;
        let octets = list(r.first(), "list")
            .iter()
            .filter(|q| q.get("resourceType").and_then(Value::as_str) == Some("octets"))
            .filter(|q| q.get("scope").and_then(Value::as_str).is_none_or(|s| s == "account"))
            .find_map(|q| Some((q.get("used")?.as_u64()?, q.get("hardLimit").and_then(Value::as_u64).unwrap_or(0))));
        Ok(octets)
    }

    /// The automatic replies (RFC 8621 §8); an error when the server offers none.
    pub async fn vacation(&self) -> Result<quatrelle_model::job::Vacation> {
        if !self.vacation {
            return Err(Error::No("this server doesn't offer automatic replies".into()));
        }
        Ok(vacation_of(&self.vacation_response().await?))
    }

    /// The server's `VacationResponse` singleton, as it has it.
    async fn vacation_response(&self) -> Result<Value> {
        let r = self.call(&[CORE, VACATION], vec![("VacationResponse/get", json!({"accountId": self.account, "ids": ["singleton"]}))]).await?;
        Ok(list(r.first(), "list").first().cloned().unwrap_or(Value::Null))
    }

    pub async fn set_vacation(&self, v: &quatrelle_model::job::Vacation) -> Result<()> {
        if !self.vacation {
            return Err(Error::No("this server doesn't offer automatic replies".into()));
        }
        // To the second when the moments are known (issue #330), else whole days: from the start
        // of the first to the end of the last.
        let bound = |exact: &Option<String>, day: &Option<String>, at: &str| match exact.as_deref().and_then(quatrelle_model::job::moment) {
            Some(t) => Some(quatrelle_model::dates::utc_stamp(t)),
            None => day.as_deref().filter(|d| quatrelle_model::job::is_day(d)).map(|d| format!("{d}T{at}Z")),
        };
        let mut patch = json!({
            "isEnabled": v.enabled,
            "subject": if v.subject.trim().is_empty() { Value::Null } else { Value::String(v.subject.clone()) },
            "fromDate": bound(&v.starts, &v.from, "00:00:00"),
            "toDate": bound(&v.ends, &v.until, "23:59:59"),
        });
        // Its words changed: the text alone, so a formatted copy of the old words isn't sent
        // instead. Unchanged, the server's are left as they are, formatting and all (issue #330).
        let now = vacation_of(&self.vacation_response().await?);
        if let Some(html) = &v.html {
            // The formatted reply as given, with its plain words beside it.
            patch["textBody"] = json!(v.text);
            patch["htmlBody"] = json!(html);
        } else if now.text.trim() != v.text.trim() {
            patch["textBody"] = json!(v.text);
            patch["htmlBody"] = Value::Null;
        }
        let r =
            self.call(&[CORE, VACATION], vec![("VacationResponse/set", json!({"accountId": self.account, "update": {"singleton": patch}}))]).await?;
        set_error(r.first(), "notUpdated")
    }

    /// Destroy every message in a mailbox, in batches.
    async fn empty(&self, mailbox: &str) -> Result<()> {
        for _ in 0..1000 {
            let r = self
                .mail(vec![("Email/query", json!({"accountId": self.account, "filter": {"inMailbox": mailbox}, "limit": self.max_get.min(500)}))])
                .await?;
            let ids: Vec<String> = list(r.first(), "ids").iter().filter_map(|v| v.as_str().map(str::to_string)).collect();
            if ids.is_empty() {
                return Ok(());
            }
            self.set_emails(Map::new(), ids).await?;
        }
        Err(Error::No("the folder didn't empty".into()))
    }
}

fn list<'a>(v: Option<&'a Value>, key: &str) -> &'a [Value] {
    v.and_then(|v| v.get(key)).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn count(v: &Value, key: &str) -> u32 {
    v.get(key).and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()).unwrap_or(0)
}

/// The first `notCreated`/`notUpdated`/`notDestroyed` reason, as an error.
fn set_error(v: Option<&Value>, key: &str) -> Result<()> {
    match v.and_then(|v| v.get(key)).and_then(Value::as_object).and_then(|m| m.values().next()) {
        Some(e) => {
            let kind = e.get("type").and_then(Value::as_str).unwrap_or("refused");
            let desc = e.get("description").and_then(Value::as_str).unwrap_or_default();
            Err(Error::No(format!("{kind} {desc}").trim().to_string()))
        }
        None => Ok(()),
    }
}

/// JMAP keywords as the IMAP flags the model knows (RFC 8621 §4.1.1).
fn keywords(v: Option<&Value>) -> Flags {
    let names: Vec<String> = v
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .filter(|(_, on)| on.as_bool() == Some(true))
                .take(64)
                .map(|(k, _)| match k.to_ascii_lowercase().as_str() {
                    "$seen" => "\\Seen".to_string(),
                    "$flagged" => "\\Flagged".to_string(),
                    "$answered" => "\\Answered".to_string(),
                    "$draft" => "\\Draft".to_string(),
                    _ => k.clone(),
                })
                .collect()
        })
        .unwrap_or_default();
    Flags::from_imap(names.iter().map(String::as_str))
}

/// The JMAP keyword for a flag; `None` for `\Deleted`, which JMAP doesn't have (messages are
/// destroyed instead).
fn flag_keyword(f: Flag) -> Option<&'static str> {
    match f {
        Flag::Seen => Some("$seen"),
        Flag::Flagged => Some("$flagged"),
        Flag::Answered => Some("$answered"),
        Flag::Forwarded => Some("$forwarded"),
        Flag::Deleted => None,
    }
}

/// `2024-05-01T09:30:00Z` (RFC 3339, as JMAP's UTCDate) in Unix seconds.
pub fn utc_date(s: &str) -> Option<i64> {
    let s = s.trim();
    let digits = |x: &str| x.bytes().all(|b| b.is_ascii_digit());
    let num = |a: usize, b: usize| s.get(a..b).filter(|x| digits(x)).and_then(|x| x.parse::<i64>().ok());
    let (y, mo, d, h, mi, se) = (num(0, 4)?, num(5, 7)?, num(8, 10)?, num(11, 13)?, num(14, 16)?, num(17, 19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || se > 60 {
        return None;
    }
    let mut t = quatrelle_model::dates::days_from_civil(y, u32::try_from(mo).ok()?, u32::try_from(d).ok()?) * 86_400 + h * 3600 + mi * 60 + se;
    // Fractions are skipped; an offset other than Z is applied.
    let tail = s.get(19..)?.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    if let Some(off) = tail.strip_prefix('+').map(|o| (1, o)).or_else(|| tail.strip_prefix('-').map(|o| (-1, o))) {
        let (sign, o) = off;
        let oh = o.get(0..2).filter(|x| digits(x)).and_then(|x| x.parse::<i64>().ok())?;
        let om = o.get(3..5).filter(|x| digits(x)).and_then(|x| x.parse::<i64>().ok())?;
        t -= sign * (oh * 3600 + om * 60);
    }
    Some(t)
}

/// Unix seconds as a UTCDate (`2024-05-01T09:30:00Z`), between 1970 and the end of 9999.
pub fn utc_date_string(t: i64) -> String {
    let t = t.clamp(0, 253_402_300_799);
    let (y, m, d) = quatrelle_model::dates::civil_from_days(t.div_euclid(86_400));
    let s = t.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", s / 3600, s / 60 % 60, s % 60)
}

/// A mailbox as the server describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mailbox {
    pub id: String,
    pub name: String,
    pub parent: Option<String>,
    pub role: FolderRole,
    pub total: u32,
    pub unread: u32,
}

impl Mailbox {
    fn from_json(v: &Value) -> Option<Mailbox> {
        Some(Mailbox {
            id: v.get("id")?.as_str()?.to_string(),
            name: v.get("name").and_then(Value::as_str).unwrap_or_default().chars().take(255).collect(),
            parent: v.get("parentId").and_then(Value::as_str).map(str::to_string),
            role: v.get("role").and_then(Value::as_str).and_then(FolderRole::from_code).unwrap_or(FolderRole::Other),
            total: count(v, "totalEmails"),
            unread: count(v, "unreadEmails"),
        })
    }
}

/// Folders for mailboxes, each with its mailbox id. Paths are the names from the top joined by
/// `/` (in modified UTF-7, as IMAP names are kept); the Inbox is `INBOX`.
pub fn folders(account: &str, boxes: &[Mailbox]) -> Vec<(Folder, String)> {
    let by_id: HashMap<&str, &Mailbox> = boxes.iter().map(|b| (b.id.as_str(), b)).collect();
    let mut out: Vec<(Folder, String)> = Vec::new();
    for b in boxes {
        let mut parts: Vec<String> = Vec::new();
        let mut cur = Some(b);
        while let Some(m) = cur {
            if parts.len() >= MAX_DEPTH {
                break;
            }
            // The account's own Inbox is `INBOX`; another mailbox's (under a folder) keeps its name.
            let own_inbox = m.role == FolderRole::Inbox && m.parent.as_deref().and_then(|p| by_id.get(p)).is_none();
            parts.push(if own_inbox { INBOX.to_string() } else { utf7::encode(&m.name.replace('/', "∕")) });
            cur = m.parent.as_deref().and_then(|p| by_id.get(p).copied()).filter(|p| p.id != b.id);
        }
        parts.reverse();
        let mut path = parts.join("/");
        // Two mailboxes with one path (or an unnamed one) stay apart.
        if path.is_empty() || out.iter().any(|(f, _)| f.path == path) {
            path = format!("{path}~{}", b.id.chars().filter(char::is_ascii_alphanumeric).take(16).collect::<String>());
        }
        let folder = Folder {
            account: account.to_string(),
            path,
            delimiter: Some('/'),
            role: b.role,
            selectable: true,
            unread: b.unread,
            total: b.total,
            ..Default::default()
        };
        out.push((folder, b.id.clone()));
    }
    out
}

/// Special folders keep the names their mailbox gives them (Exchange names them in the
/// language the mailbox was made in: "Postvak IN", "Verzonden items"), shown as Outlook shows
/// them rather than in Quatrelle's own words.
pub fn name_special(found: &mut [(Folder, String)], boxes: &[Mailbox]) {
    let names: HashMap<&str, &str> = boxes.iter().map(|b| (b.id.as_str(), b.name.trim())).collect();
    for (f, id) in found {
        if f.role != FolderRole::Other
            && let Some(name) = names.get(id.as_str()).filter(|n| !n.is_empty())
        {
            f.name = Some((*name).to_string());
        }
    }
}

/// Refresh the folder list (and the mailbox ids behind it).
pub async fn list_folders<H: Http>(c: &Client<H>, st: &mut State, account: &str) -> Result<Vec<Folder>> {
    let found = folders(account, &c.mailboxes().await?);
    st.mailboxes = found.iter().map(|(f, id)| (f.path.clone(), id.clone())).collect();
    Ok(found.into_iter().map(|(f, _)| f).collect())
}

/// Apply one change on the server.
pub async fn apply_remote<H: Http>(c: &Client<H>, st: &State, op: &Op) -> Result<()> {
    let ids = |keys: &[MessageKey]| -> Vec<(String, String)> {
        keys.iter().filter(|k| k.validity == VALIDITY).filter_map(|k| Some((st.id(k.uid)?, k.folder.clone()))).collect()
    };
    let patch_all = |keys: &[MessageKey], field: &str, on: bool| -> Map<String, Value> {
        let value = if on { Value::Bool(true) } else { Value::Null };
        ids(keys).into_iter().map(|(id, _)| (id, json!({ field: value.clone() }))).collect()
    };
    match op {
        // A reply to all: `$answered` with the keyword that says so, in one change.
        Op::SetFlag { keys, flag: Flag::Answered, on: true, all: true } => {
            let mut both = Map::new();
            both.insert("keywords/$answered".into(), Value::Bool(true));
            both.insert(format!("keywords/{}", quatrelle_model::REPLIED_ALL.to_ascii_lowercase()), Value::Bool(true));
            c.set_emails(ids(keys).into_iter().map(|(id, _)| (id, Value::Object(both.clone()))).collect(), Vec::new()).await
        }
        Op::SetFlag { keys, flag, on, .. } => match flag_keyword(*flag) {
            Some(k) => c.set_emails(patch_all(keys, &format!("keywords/{k}"), *on), Vec::new()).await,
            None => Ok(()),
        },
        Op::SetKeyword { keys, keyword, on, .. } if quatrelle_model::is_keyword(keyword) => {
            c.set_emails(patch_all(keys, &format!("keywords/{}", keyword.to_ascii_lowercase()), *on), Vec::new()).await
        }
        Op::SetKeyword { .. } => Ok(()),
        // JMAP has nowhere for a flag's follow-up dates: they stay in the preferences.
        Op::SetFollowUp { .. } => Ok(()),
        Op::Move { keys, to } => {
            let to_box = st.mailbox(to)?.to_string();
            let mut update = Map::new();
            for (id, from) in ids(keys) {
                if from == *to {
                    continue;
                }
                let mut p = Map::new();
                if let Ok(b) = st.mailbox(&from) {
                    p.insert(format!("mailboxIds/{b}"), Value::Null);
                }
                p.insert(format!("mailboxIds/{to_box}"), Value::Bool(true));
                update.insert(id, Value::Object(p));
            }
            c.set_emails(update, Vec::new()).await
        }
        // The browser's: one whose answer is lost is said, never sent again (the desktop finds
        // out what was made, `worker/changes/copy_mail.rs`).
        Op::Copy { keys, to, .. } => {
            let to_box = st.mailbox(to)?.to_string();
            let from: Vec<String> = ids(keys).into_iter().map(|(id, _)| id).collect();
            for step in from.chunks(COPIED_AT_ONCE) {
                copy_emails(c, step, &to_box).await.1?;
            }
            Ok(())
        }
        Op::Expunge { keys, .. } => c.set_emails(Map::new(), ids(keys).into_iter().map(|(id, _)| id).collect()).await,
        // Nothing goes: the engine asks before deleting it for good.
        Op::MoveToDeletedItems { .. } => Err(Error::No("only Exchange puts mail in another mailbox's Deleted Items".into())),
        // Made with its source, the copy checked and the numbering kept: [`set_subject`].
        Op::SetSubject { .. } => Err(Error::Bad("a subject is changed with its source (set_subject)".into())),
        Op::CreateFolder { path } => {
            let (parent, name) = split_path(st, path)?;
            c.set_mailboxes(json!({"create": {"f": {"name": name, "parentId": parent}}})).await.map(|_| ())
        }
        Op::RenameFolder { from, to } => {
            let id = st.mailbox(from)?.to_string();
            let (parent, name) = split_path(st, to)?;
            c.set_mailboxes(json!({"update": {id: {"name": name, "parentId": parent}}})).await.map(|_| ())
        }
        Op::DeleteFolder { path } => {
            let id = st.mailbox(path)?.to_string();
            c.set_mailboxes(json!({"destroy": [id], "onDestroyRemoveEmails": true})).await.map(|_| ())
        }
        Op::EmptyFolder { path } => c.empty(st.mailbox(path)?).await,
        // An archive policy is Exchange's: JMAP has no such thing.
        Op::SetArchiveTag { .. } => Ok(()),
        // Its calendars aren't changed from here (the engine never asks): refused, the change goes.
        Op::CreateCalendar { .. } | Op::RenameCalendar { .. } | Op::DeleteCalendar { .. } => {
            Err(Error::No("this server's calendars aren't made or changed from here".into()))
        }
        Op::CreateCalendarGroup { .. }
        | Op::RenameCalendarGroup { .. }
        | Op::DeleteCalendarGroup { .. }
        | Op::MoveCalendarGroup { .. }
        | Op::MoveCalendarToGroup { .. } => Err(Error::No("this server's calendar groups aren't changed from here".into())),
    }
}

/// The parent mailbox id (`None` at the top) and the leaf name of a folder path.
fn split_path(st: &State, path: &str) -> Result<(Option<String>, String)> {
    match path.rsplit_once('/') {
        Some((parent, leaf)) => Ok((Some(st.mailbox(parent)?.to_string()), utf7::decode(leaf))),
        None => Ok((None, utf7::decode(path))),
    }
}

/// Store a message in a folder (a draft, or the copy of a sent message).
pub async fn append<H: Http>(c: &Client<H>, st: &State, folder: &str, raw: &[u8], keywords: &[&str]) -> Result<String> {
    c.import(raw, st.mailbox(folder)?, keywords).await
}

/// Send a message: stored in the Sent folder, then submitted for the server to deliver (so the
/// copy in Sent needs no second upload).
///
/// `options`: a report of its delivery, only where the server offers one ([`Error::NoReceipts`]
/// otherwise, nothing sent); its copy in another folder, or none (stored there while it's
/// submitted all the same: a submission names a stored message). `true` when the folder chosen
/// isn't on the server any more and the copy is in Sent instead.
pub async fn send<H: Http>(
    c: &Client<H>,
    st: &State,
    sent: Option<&str>,
    raw: &[u8],
    from: &str,
    recipients: &[String],
    options: &SendOptions,
) -> Result<bool> {
    if options.delivery_receipt && !c.receipts {
        return Err(Error::NoReceipts);
    }
    let chosen = options.copy.folder().filter(|f| st.mailboxes.contains_key(*f));
    let elsewhere = options.copy.folder().is_some() && chosen.is_none();
    let folder =
        chosen.or(sent.filter(|f| st.mailboxes.contains_key(*f))).ok_or_else(|| Error::Send("the account has no Sent folder to send from".into()))?;
    let envelope = options.delivery_receipt.then(|| envelope_id(raw));
    let id = append(c, st, folder, raw, &["$seen"]).await?;
    match c.submit(&id, from, recipients, envelope.as_deref(), options.copy != SentCopy::None).await {
        Ok(()) => Ok(elsewhere),
        Err(e) => {
            // Not sent: don't leave a copy that looks sent.
            let _ = c.set_emails(Map::new(), vec![id]).await;
            Err(e)
        }
    }
}

/// The envelope's name for a message, which a delivery report gives back: its Message-ID, when an
/// `ENVID` can hold it (RFC 3461 section 5.4: 100 characters, printable ASCII); empty otherwise.
fn envelope_id(raw: &[u8]) -> String {
    let id = quatrelle_mime::written_message_id(raw);
    if id.len() <= 100 && id.bytes().all(|b| b.is_ascii_graphic() && !matches!(b, b'+' | b'=')) { id } else { String::new() }
}

/// Run a future whose every wait is already over, as the desktop's blocking HTTP client's are:
/// it completes on the first poll. (A future that does wait is polled again until done.)
pub fn block_on<F: std::future::Future>(f: F) -> F::Output {
    let mut f = std::pin::pin!(f);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
        std::thread::yield_now();
    }
}

/// The automatic replies a `VacationResponse` holds: its moments to the second (issue #330), its
/// text (the words of its HTML when it has no text), and whether it's formatted.
fn vacation_of(v: &Value) -> quatrelle_model::job::Vacation {
    let at = |k: &str| v.get(k).and_then(Value::as_str).and_then(utc_date);
    let (start, end) = (at("fromDate"), at("toDate"));
    let day = |t: i64| quatrelle_model::dates::day_string(t.div_euclid(86_400));
    let html = v.get("htmlBody").and_then(Value::as_str).filter(|h| !h.trim().is_empty());
    // An empty text beside the HTML is none (the reply showed blank).
    let text = match v.get("textBody").and_then(Value::as_str).filter(|t| !t.trim().is_empty() || html.is_none()) {
        Some(t) => t.to_string(),
        None => html.map(|h| quatrelle_mime::html_to_text(h).trim().to_string()).unwrap_or_default(),
    };
    quatrelle_model::job::Vacation {
        enabled: v.get("isEnabled").and_then(Value::as_bool).unwrap_or(false),
        subject: v.get("subject").and_then(Value::as_str).unwrap_or_default().to_string(),
        text,
        from: start.map(day),
        until: end.map(day),
        starts: start.map(quatrelle_model::dates::utc_stamp),
        ends: end.map(quatrelle_model::dates::utc_stamp),
        formatted: html.is_some(),
        html: html.map(str::to_string),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests;
