// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Exchange telling of changes as they happen (streaming notifications, Exchange 2010 SP1 and
//! later), as Outlook's Cached Exchange Mode is told: a subscription to a mailbox's folders, and
//! an answer the server keeps open, sending a notification whenever something in them changes.
//! The answer is read on a connection of its own, a slice at a time, so the account's connection
//! stays free for everything else.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use super::*;
use crate::stream::Stream;

/// What the server is asked to tell of.
const EVENT_TYPES: &str = "<t:EventTypes><t:EventType>NewMailEvent</t:EventType><t:EventType>CreatedEvent</t:EventType>\
<t:EventType>DeletedEvent</t:EventType><t:EventType>ModifiedEvent</t:EventType><t:EventType>MovedEvent</t:EventType>\
<t:EventType>CopiedEvent</t:EventType></t:EventTypes>";
/// How long the server keeps one answer open (minutes; Exchange takes 1 to 30); one may stay
/// silent a minute longer before it's taken for lost (a connection a router dropped without a word).
const STREAM_MINUTES: u64 = 10;
/// How long an answer is kept open on a server that sends its notifications only when the answer
/// ends ([`Listener::ended`]): what a new mail may wait, then.
const HELD_MINUTES: u64 = 1;
/// An answer whose first envelope came this long after it was opened, together with all it told
/// (within [`AT_ONCE`] of its end), was held by the server (or something in between) until it
/// ended. Exchange sends its first word at once, and each notification as it comes.
#[cfg(not(test))]
const HELD_AFTER: Duration = Duration::from_secs(30);
#[cfg(test)]
const HELD_AFTER: Duration = Duration::from_millis(200);
#[cfg(not(test))]
const AT_ONCE: Duration = Duration::from_secs(3);
#[cfg(test)]
const AT_ONCE: Duration = Duration::from_millis(150);
/// An answer the server ends sooner than this wasn't kept open: something in between (a proxy)
/// doesn't let it be, and asking again at once would only be refused again, and again.
#[cfg(not(test))]
const SHORTEST: Duration = Duration::from_secs(20);
#[cfg(test)]
const SHORTEST: Duration = Duration::from_millis(300);
/// A new mail told of this long after the server had it (by its clock, to the second) was held
/// back by the server or something in between, whenever in the answer it came (a server that
/// sends its notifications in batches, as the one of a test lab did: three to five minutes late,
/// in the middle of ten-minute answers): answers of [`HELD_MINUTES`] from then on.
#[cfg(not(test))]
pub const LATE_AFTER_SECS: f64 = 30.0;
#[cfg(test)]
pub const LATE_AFTER_SECS: f64 = 2.0;
/// Most folders of a shared mailbox one subscription is for, and most told of at once.
const MAX_LISTENED: usize = 300;
const MAX_HEARD: usize = 1000;

/// An answer asked for: its status and headers to come, the machine that gave an NTLM challenge
/// (the sign-in is NTLM's), and the Kerberos sign-in waiting for the AP-REP to be checked.
struct Opened {
    opening: http::Opening,
    challenged_by: Option<Vec<(String, String)>>,
    kerberos: Option<super::requests::KerberosPending>,
}

/// A subscription to a mailbox's changes, and the answer carrying them.
pub struct Listener {
    /// The shared mailbox told of (its address); `None` for the account's own.
    pub mailbox: Option<String>,
    subscription: String,
    /// The server the subscription lives on, as it named it (`X-BackEndOverrideCookie`): the
    /// answer is asked of the same one.
    cookie: Option<String>,
    body: Option<http::BodyStream<Stream>>,
    /// The answer asked for, its status and headers not in yet.
    opening: Option<http::Opening>,
    /// When the answer was opened, and when something last came on it.
    opened: Instant,
    last: Instant,
    /// How long the answer was asked to stay open (minutes); when its first envelope came, and
    /// whether it told of anything.
    minutes: u64,
    first: Option<Instant>,
    told: bool,
    /// An answer was seen to hold what it told until its end ([`Listener::take_held`]).
    held: bool,
    /// The answer asked for answered an NTLM challenge: its status says whether the server took
    /// the password.
    signed: bool,
    /// How the machine that gave that challenge named itself (its `X-FEServer` and `Server`
    /// headers): a refusal from another is a proxy's doing (issue #372).
    challenged_by: Vec<(String, String)>,
    /// The notifications' sign-ins a proxy split between two of the server's machines in a row,
    /// done again ([`super::requests::SPLIT_TRIES`] at most).
    splits: usize,
    /// The answer was asked for without the NTLM sign-in it could have had (behind a proxy that
    /// pools its connections, [`Client::open_stream`]); told to sign in, the next one signs in
    /// (`sign_next`).
    unsigned: bool,
    sign_next: bool,
    /// Its sign-in is one done again, once, for a password the server took
    /// ([`super::requests::Gate::retry`]); held until its status comes (another refused once its
    /// answer is sent is done again too: [`super::requests::Retry::sent`]).
    retrying: Option<super::requests::Retry>,
    /// The Kerberos context of this answer's own sign-in, waiting for its AP-REP to be checked once
    /// the head is read ([`super::requests::stream_token`]); never logged. It lives with the answer
    /// asked for: let go when that is, so it never outlasts the opening it belongs to.
    kerberos_pending: Option<super::requests::KerberosPending>,
}

/// What the server told of: the folders whose content changed, and the folders a change of the
/// folder tree touched (one made, deleted or moved, and its parents) — by their ids; and when
/// the newest mail it told of came, by its clock (seconds since 1970).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Heard {
    pub folders: BTreeSet<String>,
    pub tree: BTreeSet<String>,
    pub new_mail: Option<i64>,
}

impl Heard {
    pub fn is_empty(&self) -> bool {
        self.folders.is_empty() && self.tree.is_empty()
    }
}

impl Client {
    /// Ask to be told of every change in a mailbox: the account's own (`mailbox` `None`: all of
    /// its folders), or a shared one (its folders, by id). Refused by a server that can't tell
    /// (older than Exchange 2010 SP1, or with it turned off).
    pub fn listen(&self, mailbox: Option<&str>, folders: &[String]) -> Result<Listener> {
        let request = match mailbox {
            None => format!("<m:StreamingSubscriptionRequest SubscribeToAllFolders=\"true\">{EVENT_TYPES}</m:StreamingSubscriptionRequest>"),
            Some(_) => {
                let ids: String = folders.iter().take(MAX_LISTENED).map(|id| format!("<t:FolderId Id=\"{}\"/>", esc(id))).collect();
                format!("<m:StreamingSubscriptionRequest><t:FolderIds>{ids}</t:FolderIds>{EVENT_TYPES}</m:StreamingSubscriptionRequest>")
            }
        };
        // Where the subscription lives: the mailbox's own server, which says which it is.
        let anchor = mailbox.unwrap_or(&self.email).to_string();
        let resp = self.post_with(
            envelope(&format!("<m:Subscribe>{request}</m:Subscribe>")).into_bytes(),
            &[("X-AnchorMailbox", &anchor), ("X-PreferServerAffinity", "true")],
        )?;
        let cookie = resp
            .headers
            .iter()
            .filter(|(k, _)| k.eq_ignore_ascii_case("Set-Cookie"))
            .filter_map(|(_, v)| v.split(';').next().map(str::trim))
            .find(|c| c.starts_with("X-BackEndOverrideCookie="))
            .map(str::to_string);
        let doc = self.answer(&resp).map_err(|b| match b {
            Busy::Wait(_) => NetError::Later("Exchange is busy".into()),
            Busy::Failed(e) | Busy::Unknown(e) => e,
        })?;
        let m = operation(&doc, "SubscribeResponse")?;
        check_message(m)?;
        let subscription = m
            .text_of("SubscriptionId")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| NetError::Protocol("the server gave no subscription".into()))?
            .to_string();
        let now = Instant::now();
        Ok(Listener {
            mailbox: mailbox.map(str::to_string),
            subscription,
            cookie,
            body: None,
            opening: None,
            kerberos_pending: None,
            opened: now,
            last: now,
            minutes: STREAM_MINUTES,
            first: None,
            told: false,
            held: false,
            signed: false,
            challenged_by: Vec::new(),
            splits: 0,
            unsigned: false,
            sign_next: false,
            retrying: None,
        })
    }

    /// Whether this session asks for answers of [`HELD_MINUTES`].
    pub fn streams_held(&self) -> bool {
        self.learnt.streams_held()
    }

    /// The server holds its notifications back (seen now, or before this start): answers of
    /// [`HELD_MINUTES`] from now on. `true` when this session didn't know it yet.
    pub fn note_streams_held(&self) -> bool {
        let known = self.learnt.streams_held();
        self.learnt.note_streams_held();
        !known
    }

    /// The ids of the account's own calendar, contacts and tasks, each with its distinguished
    /// name: a change told in them is for their sync, not a mail folder's. Those the server won't
    /// name are left out (their changes wait for the next full sync).
    pub fn pim_folders(&self) -> Vec<(&'static str, String)> {
        // Tasks too: one made in Outlook showed here only at the next full sync, a quarter of an
        // hour on (27/10).
        const NAMES: [&str; 3] = ["calendar", "contacts", "tasks"];
        let ids: String = NAMES.iter().map(|d| format!("<t:DistinguishedFolderId Id=\"{d}\"/>")).collect();
        let doc = match self.call(&format!(
            "<m:GetFolder><m:FolderShape><t:BaseShape>IdOnly</t:BaseShape></m:FolderShape><m:FolderIds>{ids}</m:FolderIds></m:GetFolder>"
        )) {
            Ok(doc) => doc,
            Err(e) => {
                log::info!("the calendar's, contacts' and tasks' folders weren't found: {e}");
                return Vec::new();
            }
        };
        // Answered in the order asked.
        messages(&doc)
            .iter()
            .zip(NAMES)
            .filter(|(m, _)| m.attr("ResponseClass") != Some("Error"))
            .filter_map(|(m, name)| m.find("FolderId").and_then(|f| f.attr("Id")).map(|id| (name, id.to_string())))
            .collect()
    }

    /// The answer carrying a subscription's notifications asked for, on a connection of its own,
    /// signed in for it unless `sign` is false: its status and headers come later ([`answered`]);
    /// and, when it answered an NTLM challenge, how the machine that gave it named itself
    /// (`X-FEServer`, `Server`). Behind a proxy that pools its connections, the
    /// proxy passes it on over one of the server's connections, most likely one the account's
    /// requests signed in already: asked for without a sign-in, which would hold the server's
    /// other requests back until those out are answered ([`super::requests::Gate::sign_in`]),
    /// every minute when the answers are held till their end.
    fn open_stream(&self, l: &Listener, sign: bool) -> Result<Opened> {
        let body = envelope(&format!(
            "<m:GetStreamingEvents><m:SubscriptionIds><t:SubscriptionId>{}</t:SubscriptionId></m:SubscriptionIds>\
             <m:ConnectionTimeout>{}</m:ConnectionTimeout></m:GetStreamingEvents>",
            esc(&l.subscription),
            l.minutes
        ));
        let anchor = l.mailbox.clone().unwrap_or_else(|| self.email.clone());
        let mut req = Request::post(&self.url, "text/xml; charset=utf-8", body.into_bytes(), MAX_ANSWER)
            .header("Accept", "text/xml")
            .header("X-AnchorMailbox", &anchor);
        if let Some(cookie) = &l.cookie {
            req = req.header("Cookie", cookie);
        }
        if let Some(agent) = &self.user_agent {
            req = req.header("User-Agent", agent);
        }
        if self.with_session() {
            super::requests::session::secure_only(&self.url)?;
        }
        let scheme = *self.scheme.borrow();
        // Opened first: a sign-in holds the others back from its first message only.
        let mut conn = Conn::open(&self.url)?;
        // Its NTLM sign-in goes through the server's gate as a request's does
        // ([`super::requests::Gate`]), held until its answer to the challenge is sent: the
        // notifications' answer may wait for something to tell (grommunio sends nothing until it
        // ends), and holds nothing up meanwhile.
        let gate = self.gate.clone();
        let signing = if matches!(scheme, Scheme::Ntlm(_) | Scheme::Kerberos) && sign {
            Some(gate.sign_in())
        } else {
            // Not out for a sign-in to wait for: the notifications' answer may last a minute.
            drop(gate.request());
            None
        };
        let mut signed = None;
        let mut kerberos = None;
        let req = match scheme {
            // The streaming answer carries the same bearer token as every request.
            Scheme::Bearer => self.with_bearer(req)?,
            Scheme::Basic => req.header("Authorization", &self.basic()?),
            Scheme::Ntlm(name) if sign => {
                let negotiate = Request { body: Default::default(), ..req.clone() }
                    .header("Authorization", &format!("{name} {}", b64(&crate::ntlm::negotiate())));
                let first = conn.send(&negotiate)?;
                if first.status == 401 {
                    let binding = conn.channel_binding().map(|b| crate::stream::binding::ntlm_hash(&b));
                    let answer = self.ntlm_answer(&first, name, binding.as_ref())?;
                    let named = |k: &str| ["X-FEServer", "Server"].iter().any(|n| k.eq_ignore_ascii_case(n));
                    signed = Some(first.headers.into_iter().filter(|(k, _)| named(k)).take(4).collect());
                    req.header("Authorization", &answer)
                } else {
                    req
                }
            }
            // A Kerberos sign-in on the stream's own connection: the token is made first
            // (Kerberos needs no server challenge) and the request carries it; the answer's
            // AP-REP is checked when the head is read ([`Listener::heard`]).
            Scheme::Kerberos if sign => match super::requests::stream_token(self, &conn) {
                Ok((header, pending)) => {
                    kerberos = Some(pending);
                    req.header("Authorization", &header)
                }
                Err(e) => return Err(e),
            },
            Scheme::Ntlm(_) | Scheme::Kerberos | Scheme::Unknown => req,
        };
        let opening = conn.stream(&req);
        // Its verdict comes with the notifications' first answer, which may wait for something
        // to tell: not awaited.
        if let Some(s) = signing {
            drop(s.sent());
        }
        let opening = opening?;
        // A sign-in done again: its verdict may come minutes later (grommunio sends the status
        // with the answer's end), and another refused meanwhile isn't kept waiting for it.
        if signed.is_some()
            && let Some(again) = &l.retrying
        {
            again.sent();
        }
        Ok(Opened { opening, challenged_by: signed, kerberos })
    }
}

/// The body of an answer of notifications, from its status.
fn answered(answer: http::Streamed) -> Result<http::BodyStream<Stream>> {
    match answer.status {
        200 => Ok(answer.body),
        401 => Err(NetError::Auth("the server refused to sign in its notifications".into())),
        s => Err(NetError::Protocol(super::requests::answered_http(s))),
    }
}

impl Listener {
    /// What the server told of, waiting at most `wait` for something to come. The answer is
    /// asked for again when the server ended it (it does every few minutes) or it went silent;
    /// an error when the subscription is gone (it's made again then) or the server won't.
    pub fn heard(&mut self, c: &Client, wait: Duration) -> Result<Heard> {
        let silent_max = Duration::from_secs(self.minutes.saturating_mul(60).saturating_add(60));
        if (self.body.is_some() || self.opening.is_some()) && self.last.elapsed() > silent_max {
            self.body = None;
            self.let_go_opening();
        }
        if self.body.is_none() && self.opening.is_none() {
            self.minutes = if c.learnt.streams_held() { HELD_MINUTES } else { STREAM_MINUTES };
            // Behind a proxy that pools its connections, without a sign-in unless told to sign in
            // ([`Client::open_stream`]); a sign-in done again is one.
            let unsigned =
                matches!(*c.scheme.borrow(), Scheme::Ntlm(_)) && c.gate.pooled() && !std::mem::take(&mut self.sign_next) && self.retrying.is_none();
            let Opened { opening, challenged_by, kerberos } = c.open_stream(self, !unsigned)?;
            self.opening = Some(opening);
            self.kerberos_pending = kerberos;
            self.signed = challenged_by.is_some();
            self.challenged_by = challenged_by.unwrap_or_default();
            self.unsigned = unsigned;
            self.opened = Instant::now();
            self.last = self.opened;
            self.first = None;
            self.told = false;
        }
        let mut heard = Heard::default();
        let mut wait = wait;
        // Its status and headers, which a server may keep until it has something to tell: waited
        // for a slice at a time, as what comes after, so the account can stop meanwhile.
        if let Some(opening) = self.opening.as_mut() {
            let began = Instant::now();
            match opening.head(wait) {
                Ok(None) => return Ok(heard),
                Ok(Some(answer)) => {
                    self.opening = None;
                    let mut retrying = self.retrying.take();
                    if self.signed && answer.status == 401 {
                        log::warn!("{}", super::requests::refusal_note(&self.challenged_by, &answer.headers, true));
                        // A proxy passed its sign-in's answer to another of the server's machines
                        // than its challenge's, which refuses any (issue #372): not the password's
                        // fault, which stays taken. Signed in again on a new connection at the
                        // next look, as the account's requests are, then said.
                        if let Some(said) = super::requests::split_sign_in(&self.challenged_by, &answer.headers) {
                            if let Some(again) = retrying.take() {
                                again.spare();
                            }
                            if self.splits < super::requests::SPLIT_TRIES {
                                self.splits += 1;
                                self.sign_next = true;
                                log::info!("ews: a proxy passed the notifications' sign-in to another server than its challenge's; signing in again");
                                return Ok(heard);
                            }
                            return Err(NetError::Split(said));
                        }
                    }
                    // The stream's own Kerberos sign-in: the AP-REP in the answer's
                    // `WWW-Authenticate` is checked now that the head is read; a false one is
                    // a refusal. A kept ticket the server refused (401) is gone, and the stream
                    // is opened again at the next look, with the controller's ticket.
                    if let Some(pending) = self.kerberos_pending.take() {
                        let status = answer.status;
                        if super::requests::stream_answered(c, pending, status, &answer.headers)? {
                            return Ok(heard);
                        }
                        // « The server took the password » only on a success status.
                        if (200..300).contains(&status) {
                            c.took_sign_in();
                        }
                    }
                    let body = match answered(answer) {
                        Ok(body) => body,
                        // Its sign-in refused: done again once, on a new connection at the next
                        // look, when the server took that password before in this run (a proxy
                        // may have passed the answer to another connection than its
                        // challenge's). Else, or refused again, listening ends with the refusal:
                        // asked for again with the same password, each refusal would count
                        // toward locking the account.
                        // Asked for without a sign-in, it reached a connection of the server's
                        // not signed in: asked for again at the next look, signed in.
                        Err(NetError::Auth(_)) if self.unsigned => {
                            self.sign_next = true;
                            return Ok(heard);
                        }
                        Err(e @ NetError::Auth(_)) => {
                            if retrying.is_none()
                                && self.signed
                                && let Some(again) = c.retry_sign_in()
                            {
                                log::info!(
                                    "ews: the notifications' sign-in with the password the server took earlier was refused; signing in again once"
                                );
                                self.retrying = Some(again);
                                return Ok(heard);
                            }
                            return Err(e);
                        }
                        Err(e) => return Err(e),
                    };
                    if self.signed {
                        c.took_sign_in();
                        self.splits = 0;
                    }
                    drop(retrying);
                    self.body = Some(body);
                    self.last = Instant::now();
                    wait = wait.saturating_sub(began.elapsed());
                }
                Err(e) => {
                    self.let_go_opening();
                    return Err(e);
                }
            }
        }
        loop {
            let Some(body) = self.body.as_mut() else { return Ok(heard) };
            while let Some(doc) = take_envelope(body.text(), Some(c)) {
                self.first.get_or_insert_with(Instant::now);
                let was = heard.folders.len() + heard.tree.len();
                let ends = told(&doc, &mut heard);
                self.told |= heard.folders.len() + heard.tree.len() > was;
                match ends {
                    Ok(false) => {}
                    Ok(true) => return self.ended(c, heard),
                    Err(e) => {
                        self.body = None;
                        return Err(e);
                    }
                }
            }
            match body.fill(wait) {
                Ok(true) => {
                    self.last = Instant::now();
                    wait = Duration::ZERO;
                }
                Ok(false) => return Ok(heard),
                Err(NetError::Closed(_)) => return self.ended(c, heard),
                Err(e) => {
                    self.body = None;
                    return Err(e);
                }
            }
        }
    }

    /// The server ended the answer: asked for again at the next look, unless it ended it at once.
    /// One that told of something, all of it at its end and nothing before (grommunio's, behind
    /// its proxy), was held until it ended: a new mail could wait as long as an answer lasts, so
    /// the answers asked from then on last a minute ([`HELD_MINUTES`]).
    fn ended(&mut self, c: &Client, heard: Heard) -> Result<Heard> {
        self.body = None;
        let held = self.first.is_some_and(|f| f.saturating_duration_since(self.opened) >= HELD_AFTER && f.elapsed() <= AT_ONCE);
        if self.told && held {
            self.held = true;
            if c.note_streams_held() {
                log::info!("ews: the server sends its notifications only when an answer ends: answers of {HELD_MINUTES} minute from now on");
            }
        }
        if self.opened.elapsed() < SHORTEST && heard.is_empty() {
            return Err(NetError::Later("the server ended its notifications as soon as they began".into()));
        }
        Ok(heard)
    }
}

impl Listener {
    /// Whether an answer was seen holding what it told until its end since this was last asked.
    pub fn take_held(&mut self) -> bool {
        std::mem::take(&mut self.held)
    }

    /// Whether a Kerberos sign-in waits for its answer's head, to check its AP-REP (tests).
    #[cfg(test)]
    pub(crate) fn kerberos_waits(&self) -> bool {
        self.kerberos_pending.is_some()
    }

    /// The answer open now, asked for longer than [`HELD_MINUTES`], is let go: the next look asks
    /// for one of a minute (what the server holds back comes with it; its subscription keeps it).
    pub fn ask_shorter(&mut self) {
        if self.minutes > HELD_MINUTES {
            self.body = None;
            self.let_go_opening();
        }
    }

    /// The answer asked for, its head not read, is let go, and its Kerberos sign-in with it: what
    /// was made to check an AP-REP that will never be read isn't kept.
    fn let_go_opening(&mut self) {
        self.opening = None;
        self.kerberos_pending = None;
    }
}

/// The first whole envelope that came, taken from `text`: the answer is envelopes one after the
/// other, cut wherever the connection cut them. `c` cuts this session's sign-in secrets out
/// before the envelope is read (a server may reflect the `Authorization` header in a fault).
fn take_envelope(text: &mut Vec<u8>, c: Option<&Client>) -> Option<El> {
    let mut from = 0;
    loop {
        let at = from + text.get(from..)?.windows(9).position(|w| w == b"Envelope>")?;
        let end = at + 9;
        // Its closing tag: `</Envelope>` or `</prefix:Envelope>`.
        let open = text.get(..at)?.iter().rposition(|b| *b == b'<')?;
        let between = text.get(open + 1..at)?;
        let closing = between.first() == Some(&b'/')
            && (between.len() == 1 || between.last() == Some(&b':'))
            && between.iter().skip(1).all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'_' | b'-' | b'.'));
        if closing {
            let raw = String::from_utf8_lossy(text.get(..end)?);
            let read = match c {
                Some(c) => c.redact(&raw),
                None => raw.into_owned(),
            };
            let mut doc = parse(&read);
            if let Some(c) = c {
                c.scrub(&mut doc);
            }
            text.drain(..end);
            return Some(doc);
        }
        from = end;
    }
}

/// Read one envelope into `heard`; `true` when it ends the answer (the server closes it).
fn told(doc: &El, heard: &mut Heard) -> Result<bool> {
    if let Some(fault) = doc.find("Fault") {
        let why = fault.text_of("faultstring").unwrap_or("the server refused its notifications");
        return Err(NetError::No(masked(why)));
    }
    let mut closed = false;
    for m in messages(doc) {
        check_message(m)?;
        closed |= m.text_of("ConnectionStatus").is_some_and(|s| s.trim() == "Closed");
        let mut notes = Vec::new();
        m.all("Notification", &mut notes);
        for e in notes.iter().flat_map(|n| n.kids.iter()) {
            if !e.name.ends_with("Event") || e.name == "StatusEvent" {
                continue;
            }
            if e.name == "NewMailEvent"
                && let Some(t) = e.text_of("TimeStamp").and_then(quatrelle_jmap::utc_date)
            {
                heard.new_mail = heard.new_mail.max(Some(t));
            }
            let id = |name: &str| e.child(name).and_then(|f| f.attr("Id")).map(str::to_string);
            match id("FolderId") {
                // A folder's own counts changed.
                Some(folder) if e.name == "ModifiedEvent" => {
                    heard.folders.insert(folder);
                }
                // The tree did: a folder made, deleted, moved or copied.
                Some(folder) => heard.tree.extend([Some(folder), id("ParentFolderId"), id("OldParentFolderId")].into_iter().flatten()),
                // A message: the folder it's in, and the one it left.
                None => heard.folders.extend([id("ParentFolderId"), id("OldParentFolderId")].into_iter().flatten()),
            }
        }
    }
    if heard.folders.len() + heard.tree.len() > MAX_HEARD {
        return Err(NetError::Protocol("told of too many folders at once".into()));
    }
    Ok(closed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::fake_ews::{self, DOMAIN, Data, PASSWORD, USER};

    /// Found in review: the notifications' sign-in refused and done again (a proxy lost its
    /// challenge), its verdict comes with the answer's status, which grommunio sends only when the
    /// answer ends, minutes later. Another sign-in refused meanwhile waited for it 10 s, then was
    /// taken for a wrong password, and the account asked for it. Once the notifications' answer
    /// is sent, another is done again at once.
    #[test]
    fn another_refusal_while_the_notifications_sign_in_again_is_done_again() {
        let mut d = Data::default();
        (d.streaming, d.stream_head_held, d.stream_for) = (true, true, Duration::from_secs(3));
        d.folder("Inbox", None, Some("inbox"), "IPF.Note");
        let server = fake_ews::serve(d);
        let c = Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "riley@contoso.example").unwrap();
        let mut ear = c.listen(None, &[]).unwrap();
        // The notifications' sign-in refused once (as when a proxy loses its challenge).
        server.data.lock().unwrap().password_changed = true;
        let began = Instant::now();
        while ear.retrying.is_none() && began.elapsed() < Duration::from_secs(5) {
            ear.heard(&c, Duration::from_millis(50)).unwrap();
        }
        assert!(ear.retrying.is_some(), "done again");
        server.data.lock().unwrap().password_changed = false;
        // Done again: its answer sent, its status held.
        while server.data.lock().unwrap().stream_timeouts.is_empty() && began.elapsed() < Duration::from_secs(5) {
            ear.heard(&c, Duration::from_millis(50)).unwrap();
        }
        let asked = Instant::now();
        let again = c.retry_sign_in();
        assert!(again.is_some(), "another refused meanwhile isn't done again: taken for a wrong password");
        assert!(asked.elapsed() < Duration::from_secs(1), "waited {:?}", asked.elapsed());
    }

    fn envelope_of(inner: &str) -> String {
        format!(
            "<Envelope xmlns=\"http://schemas.xmlsoap.org/soap/envelope/\"><soap11:Header xmlns:soap11=\"s\"/><soap11:Body xmlns:soap11=\"s\">\
             <m:GetStreamingEventsResponse xmlns:m=\"m\" xmlns:t=\"t\"><m:ResponseMessages><m:GetStreamingEventsResponseMessage ResponseClass=\"Success\">\
             <m:ResponseCode>NoError</m:ResponseCode>{inner}</m:GetStreamingEventsResponseMessage></m:ResponseMessages>\
             </m:GetStreamingEventsResponse></soap11:Body></Envelope>"
        )
    }

    /// The envelopes of an answer are read one by one however the connection cut them, and what
    /// each tells of is the folders that changed — a message's, the one it left, a folder's own
    /// counts — or the tree, and when a new mail came; keep-alives and the server's goodbye tell
    /// of nothing.
    #[test]
    fn notifications_are_read_as_they_come() {
        let new_mail = envelope_of(
            "<m:ConnectionStatus>OK</m:ConnectionStatus><m:Notifications><m:Notification><t:SubscriptionId>S1</t:SubscriptionId>\
             <t:NewMailEvent><t:TimeStamp>2026-10-24T08:00:00Z</t:TimeStamp><t:ItemId Id=\"I1\" ChangeKey=\"k\"/><t:ParentFolderId Id=\"INBOX\" ChangeKey=\"k\"/></t:NewMailEvent>\
             <t:MovedEvent><t:ItemId Id=\"I2\"/><t:ParentFolderId Id=\"FILED\"/><t:OldItemId Id=\"I1\"/><t:OldParentFolderId Id=\"INBOX\"/></t:MovedEvent>\
             <t:ModifiedEvent><t:FolderId Id=\"FILED\"/><t:ParentFolderId Id=\"ROOT\"/><t:UnreadCount>3</t:UnreadCount></t:ModifiedEvent>\
             <t:StatusEvent><t:Watermark>w</t:Watermark></t:StatusEvent></m:Notification></m:Notifications>",
        );
        let made = envelope_of(
            "<m:Notifications><m:Notification><t:CreatedEvent><t:FolderId Id=\"NEW\"/><t:ParentFolderId Id=\"ROOT\"/></t:CreatedEvent></m:Notification></m:Notifications>",
        );
        let alive = envelope_of("<m:ConnectionStatus>OK</m:ConnectionStatus>");
        let goodbye = envelope_of("<m:ConnectionStatus>Closed</m:ConnectionStatus>");
        let all = format!("{alive}\n{new_mail}{made}{goodbye}");
        for cut in [1, 7, 100, all.len()] {
            let mut text = Vec::new();
            let mut heard = Heard::default();
            let mut ends = Vec::new();
            for piece in all.as_bytes().chunks(cut) {
                text.extend_from_slice(piece);
                while let Some(doc) = take_envelope(&mut text, None) {
                    ends.push(told(&doc, &mut heard).unwrap());
                }
            }
            assert_eq!(ends, [false, false, false, true], "cut every {cut}");
            assert_eq!(heard.folders.iter().map(String::as_str).collect::<Vec<_>>(), ["FILED", "INBOX"]);
            assert_eq!(heard.tree.iter().map(String::as_str).collect::<Vec<_>>(), ["NEW", "ROOT"]);
            assert_eq!(heard.new_mail, quatrelle_jmap::utc_date("2026-10-24T08:00:00Z"), "when the new mail came, by the server's clock");
        }
        // A subscription the server no longer has is an error (it's made again).
        let gone = "<Envelope><Body><m:GetStreamingEventsResponse><m:ResponseMessages><m:GetStreamingEventsResponseMessage ResponseClass=\"Error\">\
                    <m:MessageText>The subscription was not found.</m:MessageText><m:ResponseCode>ErrorSubscriptionNotFound</m:ResponseCode>\
                    </m:GetStreamingEventsResponseMessage></m:ResponseMessages></m:GetStreamingEventsResponse></Body></Envelope>";
        let mut text = gone.as_bytes().to_vec();
        let doc = take_envelope(&mut text, None).unwrap();
        assert!(told(&doc, &mut Heard::default()).is_err());
        // Half an envelope waits for the rest; an opening tag isn't an end.
        let mut text = b"<s:Envelope><s:Body>".to_vec();
        assert!(take_envelope(&mut text, None).is_none());
        assert_eq!(text.len(), 20, "nothing taken");
    }

    /// A hostile server can reflect the `Bearer` in a streaming `Fault` or a response message:
    /// the session's token is cut out of the envelope before it's read, and the fault's words
    /// are masked before they become the error the worker logs.
    #[test]
    fn a_reflected_token_in_a_streaming_answer_never_reaches_the_error() {
        let token = "eyJhbGciOiJub25lIn0.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U";
        let c = crate::ews::Client::bearer_client("https://example.org/EWS/Exchange.asmx", "ana@example.org", token, "ana@example.org")
            .expect("a client");
        let mut fault = format!("<Envelope><Body><Fault><faultstring>denied for {token}</faultstring></Fault></Body></Envelope>").into_bytes();
        let doc = take_envelope(&mut fault, Some(&c)).expect("an envelope");
        assert_eq!(doc.find("faultstring").map(|f| f.text.as_str()), Some("denied for <redacted>"), "cut out before parsing");
        let mut fault = format!("<Envelope><Body><Fault><faultstring>denied for {token}</faultstring></Fault></Body></Envelope>").into_bytes();
        let doc = take_envelope(&mut fault, None).expect("an envelope");
        let e = told(&doc, &mut Heard::default()).unwrap_err();
        assert!(!e.to_string().contains(token), "masked before the error: {e}");
    }
}
