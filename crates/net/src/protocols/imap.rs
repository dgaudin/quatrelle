// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A small IMAP4rev1 client (RFC 3501).
//!
//! Framing is done here: a response is one line plus any `{n}` literals it announces, and it is
//! only taken off the buffer once complete, so a read that times out (IDLE waits in short slices)
//! never loses half a response. Parsing is `imap-proto`'s. Server input is hostile: line and
//! literal sizes are capped and nothing indexes unchecked.

use std::collections::HashSet;
use std::io::{Read, Write};
use std::time::{Duration, Instant};

use imap_proto::{AttributeValue, Capability, MailboxDatum, NameAttribute, Response, ResponseCode, Status, StatusAttribute};
use quatrelle_model::{Folder, FolderRole, ServerConfig};

use crate::stream::{self, IO_TIMEOUT, Stream, Timeouts};
use crate::{NetError, Result};

mod conn;
mod folders;
mod gmail;
mod text_first;
use conn::check_unknown;
#[cfg(test)]
use conn::literal_len;
pub use conn::{Conn, Limits};
pub use gmail::{LABELS_MAX, label_arg};

/// Largest literal accepted (a message source).
pub const MAX_LITERAL: usize = 64 << 20;

/// Most folders kept as said to have changed between looks (NOTIFY): past that, the rest wait
/// for the next full sync.
const MAX_NOTIFIED: usize = 200;

/// What the server is asked to tell (RFC 5465 §5): new and expunged mail and flags in the
/// selected folder, as IDLE does; new and expunged mail in every other folder of the user's, as
/// an untagged `STATUS`.
const NOTIFY_SET: &str = "NOTIFY SET (selected (MessageNew (UID) MessageExpunge FlagChange)) (personal (MessageNew MessageExpunge))";

/// A piece of a command: plain text, or a literal sent after the server's `+` go-ahead.
pub enum Part<'a> {
    Text(&'a str),
    Literal(&'a [u8]),
}

/// An IMAP `astring` argument: quoted when printable ASCII, else a literal (8-bit allowed).
pub fn quoted(s: &str) -> Option<String> {
    if s.chars().all(|c| (' '..='~').contains(&c)) { Some(format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))) } else { None }
}

/// Mailbox names are already 7-bit (modified UTF-7); quote them, or fall back to a literal.
/// Whether a `STATUS` answer is of `folder`: its name as sent, or the Inbox's in any case (RFC
/// 3501 §5.1: "INBOX" is case-insensitive, and a server may answer it as it spells it).
fn names(mailbox: &str, folder: &str) -> bool {
    mailbox == folder || (mailbox.eq_ignore_ascii_case("INBOX") && folder.eq_ignore_ascii_case("INBOX"))
}

fn mailbox_arg(name: &str) -> String {
    quoted(name).unwrap_or_else(|| format!("\"{}\"", name.chars().filter(|c| (' '..='~').contains(c) && *c != '"' && *c != '\\').collect::<String>()))
}

/// Compress UIDs into an IMAP sequence set (`1:4,7,9:12`).
pub fn uid_set(uids: &[u32]) -> String {
    let mut v: Vec<u32> = uids.iter().copied().filter(|u| *u > 0).collect();
    v.sort_unstable();
    v.dedup();
    let mut out = String::new();
    let mut i = 0;
    while let Some(&start) = v.get(i) {
        let mut end = start;
        while v.get(i + 1).is_some_and(|&n| Some(n) == end.checked_add(1)) {
            i += 1;
            end = v.get(i).copied().unwrap_or(end);
        }
        if !out.is_empty() {
            out.push(',');
        }
        if start == end {
            out.push_str(&start.to_string());
        } else {
            out.push_str(&format!("{start}:{end}"));
        }
        i += 1;
    }
    out
}

/// Split UIDs into chunks whose sets stay short (servers limit command length).
pub fn uid_chunks(uids: &[u32], per: usize) -> Vec<Vec<u32>> {
    uids.chunks(per.max(1)).map(<[u32]>::to_vec).collect()
}

/// Parse an INTERNALDATE (`14-Oct-2026 09:30:00 +0200`) to Unix seconds.
pub fn parse_internal_date(s: &str) -> Option<i64> {
    // Digits only: `parse` alone takes a sign, and an unbounded year overflowed the day count.
    let num = |x: &str| -> Option<i64> { (!x.is_empty() && x.len() <= 4 && x.bytes().all(|b| b.is_ascii_digit())).then(|| x.parse().ok())? };
    let s = s.trim();
    // A real one is 26 characters; anything long is hostile.
    if s.len() > 40 {
        return None;
    }
    let (date, rest) = s.split_once(' ')?;
    let mut d = date.trim().split('-');
    let day = num(d.next()?.trim())?;
    let mon = d.next()?;
    let year = num(d.next()?)?;
    let month =
        ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"].iter().position(|m| m.eq_ignore_ascii_case(mon))? as u32
            + 1;
    let mut parts = rest.split_whitespace();
    let time = parts.next()?;
    let zone = parts.next().unwrap_or("+0000");
    let mut t = time.split(':');
    let h = num(t.next()?)?;
    let m = num(t.next()?)?;
    let sec = num(t.next().unwrap_or("0"))?;
    let sign = if zone.starts_with('-') { -1 } else { 1 };
    let z = zone.trim_start_matches(['+', '-']);
    let zh = num(z.get(..2)?)?;
    let zm = num(z.get(2..4)?)?;
    if !(1..=31).contains(&day) || !(1..=9999).contains(&year) || h > 23 || m > 59 || sec > 60 || zm > 59 {
        return None;
    }
    let day = u32::try_from(day).ok()?;
    let days = quatrelle_model::dates::days_from_civil(year, month, day);
    Some(days * 86_400 + h * 3600 + m * 60 + sec - sign * (zh * 3600 + zm * 60))
}

fn auth_error(e: NetError) -> NetError {
    match e {
        NetError::No(m) | NetError::Bad(m) => NetError::Auth(if m.is_empty() { "the sign-in was refused".into() } else { m }),
        other => other,
    }
}

fn info(o: &imap_proto::Outcome<'_>) -> String {
    o.information.as_deref().unwrap_or("").to_string()
}

/// What a `NO` means: for later when it is passing (response codes `UNAVAILABLE`, `SERVERBUG`,
/// `INUSE` and `LIMIT` of RFC 5530, or Gmail's `System Error`, which carries no code), the server's
/// words kept; the server's final word otherwise. imap-proto doesn't know those codes, so they
/// are the start of the text.
fn refusal(o: &imap_proto::Outcome<'_>) -> NetError {
    let text = info(o);
    let upper = text.trim_start().to_ascii_uppercase();
    let passing = ["[UNAVAILABLE", "[SERVERBUG", "[INUSE", "[LIMIT"].iter().any(|c| upper.starts_with(c)) || upper.starts_with("SYSTEM ERROR");
    if passing { NetError::Later(text) } else { NetError::No(text) }
}

/// The destination UIDs of a `COPYUID` code among a command's responses (at most 100,000).
fn copied_uids(rs: &[Response<'_>]) -> Vec<u32> {
    let mut out = Vec::new();
    for r in rs {
        let outcome = match r {
            Response::Data { status: Status::Ok, outcome } | Response::Done { status: Status::Ok, outcome, .. } => outcome,
            _ => continue,
        };
        if let Some(ResponseCode::CopyUid(_, _, to)) = &outcome.code {
            for m in to {
                match m {
                    imap_proto::rfc4315::UidSetMember::Uid(u) => out.push(*u),
                    imap_proto::rfc4315::UidSetMember::UidRange(r) => out.extend(r.clone().take(100_000usize.saturating_sub(out.len()))),
                }
                if out.len() >= 100_000 {
                    return out;
                }
            }
        }
    }
    out
}

/// One message from a `UID FETCH`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fetched {
    pub uid: u32,
    pub flags: Option<Vec<String>>,
    pub size: u32,
    pub internal_date: Option<i64>,
    pub header: Option<Vec<u8>>,
    pub body: Option<Vec<u8>>,
    pub modseq: u64,
}

/// What `SELECT` reports.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SelectInfo {
    pub exists: u32,
    pub validity: u32,
    pub uid_next: u32,
    pub highest_modseq: u64,
    pub read_only: bool,
}

/// What a QRESYNC `SELECT` reports: the usual data, the UID ranges expunged since the cached
/// state, and the messages whose flags changed.
pub type Resync = (SelectInfo, Vec<std::ops::RangeInclusive<u32>>, Vec<Fetched>);

/// An authenticated or not-yet-authenticated IMAP session.
pub struct Client<S> {
    conn: Conn<S>,
    caps: HashSet<String>,
    selected: Option<String>,
    /// QRESYNC is enabled on this connection (RFC 7162 §3.2.3).
    qresync: bool,
    /// What the last `SELECT` of each folder reported on this connection.
    seen: std::collections::HashMap<String, SelectInfo>,
    /// The selected folder's message count, as the server last said.
    exists: u32,
    /// The server said the selected folder grew (an untagged `EXISTS` with a new count) during a
    /// command since it was selected: new mail no command has looked at yet.
    news: bool,
    /// The server tells of changes in every folder of the user's (NOTIFY, RFC 5465), not only the
    /// selected one: asked once on this connection (issue #232).
    notifying: bool,
    /// The folders it said changed since asked ([`Client::take_notified`]).
    notified: Vec<String>,
}

fn caps_from(list: &[Capability<'_>]) -> HashSet<String> {
    list.iter()
        .map(|c| match c {
            Capability::Imap4rev1 => "IMAP4REV1".to_string(),
            Capability::Auth(a) => format!("AUTH={}", a.to_ascii_uppercase()),
            Capability::Atom(a) => a.to_ascii_uppercase(),
        })
        .collect()
}

impl Client<Stream> {
    /// Connect and read the greeting, upgrading with STARTTLS when configured.
    pub fn connect(cfg: &ServerConfig) -> Result<Client<Stream>> {
        let began = Instant::now();
        let sock = stream::tcp(&cfg.host, cfg.port)?;
        let reached = began.elapsed();
        let c = Client::secured(cfg, sock)?;
        if began.elapsed() > stream::SLOW_CONNECT {
            log::info!(
                "{}: connected in {:.1} s ({:.1} s to reach it, {:.1} s for encryption and its greeting)",
                cfg.host,
                began.elapsed().as_secs_f32(),
                reached.as_secs_f32(),
                (began.elapsed().saturating_sub(reached)).as_secs_f32()
            );
        }
        Ok(c)
    }

    fn secured(cfg: &ServerConfig, sock: std::net::TcpStream) -> Result<Client<Stream>> {
        match cfg.security {
            quatrelle_model::Security::Tls => Client::from_stream(stream::tls_account_server(sock, &cfg.host)?),
            quatrelle_model::Security::None => Client::from_stream(Stream::Plain(sock)),
            quatrelle_model::Security::StartTls => {
                let mut c = Client::from_stream(Stream::Plain(sock))?;
                if !c.has("STARTTLS") {
                    c.capability()?;
                }
                if !c.has("STARTTLS") {
                    return Err(NetError::Tls("the server does not offer STARTTLS".into()));
                }
                c.conn.run(&[Part::Text("STARTTLS")])?;
                if c.conn.pos != c.conn.buf.len() {
                    // Plain-text data after STARTTLS would be an injection attempt (RFC 3207 §4.2 analogue).
                    return Err(NetError::Tls("unexpected data before TLS negotiation".into()));
                }
                let Stream::Plain(sock) = c.conn.into_inner() else {
                    return Err(NetError::Tls("connection already encrypted".into()));
                };
                let mut c = Client {
                    conn: Conn::new(stream::tls(sock, &cfg.host)?),
                    caps: HashSet::new(),
                    selected: None,
                    qresync: false,
                    seen: Default::default(),
                    exists: 0,
                    news: false,
                    notifying: false,
                    notified: Vec::new(),
                };
                // Capabilities learned before TLS must be discarded (RFC 3501 §6.2.1).
                c.capability()?;
                Ok(c)
            }
        }
    }
}

impl<S: Read + Write> Client<S> {
    /// Wrap a connected stream and read the server greeting.
    pub fn from_stream(s: S) -> Result<Client<S>> {
        let mut c = Client {
            conn: Conn::new(s),
            caps: HashSet::new(),
            selected: None,
            qresync: false,
            seen: Default::default(),
            exists: 0,
            news: false,
            notifying: false,
            notified: Vec::new(),
        };
        match c.conn.read()? {
            Ok(Response::Data { status: Status::Ok | Status::PreAuth, outcome }) => {
                if let Some(ResponseCode::Capabilities(list)) = &outcome.code {
                    c.caps = caps_from(list);
                }
                Ok(c)
            }
            Ok(Response::Data { status: Status::Bye, outcome }) => Err(NetError::Closed(info(&outcome))),
            Ok(other) => Err(NetError::Protocol(format!("unexpected greeting: {other:?}"))),
            Err(raw) => Err(NetError::Protocol(format!("unexpected greeting: {}", String::from_utf8_lossy(&raw).trim()))),
        }
    }

    pub fn conn_mut(&mut self) -> &mut Conn<S> {
        &mut self.conn
    }

    pub fn has(&self, cap: &str) -> bool {
        self.caps.contains(&cap.to_ascii_uppercase())
    }

    pub fn capability(&mut self) -> Result<()> {
        let rs = self.cmd(&[Part::Text("CAPABILITY")])?;
        for r in rs {
            if let Response::Capabilities(list) = r {
                self.caps = caps_from(&list);
            }
        }
        Ok(())
    }

    /// Sign in: `AUTHENTICATE PLAIN` with SASL-IR when offered, else `LOGIN`.
    pub fn login(&mut self, user: &str, pass: &str) -> Result<()> {
        let as_auth = |e: NetError| match e {
            NetError::No(m) | NetError::Bad(m) => {
                NetError::Auth(if m.is_empty() { "the server rejected the user name or password".into() } else { m })
            }
            other => other,
        };
        let res = if self.has("AUTH=PLAIN") && self.has("SASL-IR") {
            let token = base64(format!("\0{user}\0{pass}").as_bytes());
            self.cmd(&[Part::Text("AUTHENTICATE PLAIN "), Part::Text(&token)])
        } else if self.has("LOGINDISABLED") {
            return Err(NetError::Auth("the server does not allow sign-in on this connection (use TLS)".into()));
        } else {
            let (u, p) = (quoted(user), quoted(pass));
            let mut parts = vec![Part::Text("LOGIN ")];
            match &u {
                Some(q) => parts.push(Part::Text(q)),
                None => parts.push(Part::Literal(user.as_bytes())),
            }
            parts.push(Part::Text(" "));
            match &p {
                Some(q) => parts.push(Part::Text(q)),
                None => parts.push(Part::Literal(pass.as_bytes())),
            }
            self.cmd(&parts)
        };
        let rs = res.map_err(as_auth)?;
        self.after_login(&rs)
    }

    /// Sign in with an OAuth access token (SASL XOAUTH2, as Gmail and Microsoft 365 take it).
    pub fn login_xoauth2(&mut self, user: &str, token: &str) -> Result<()> {
        let ir = crate::oauth::xoauth2(user, token);
        let tag = self.conn.next_tag();
        let mut collected = Vec::new();
        if self.has("SASL-IR") {
            self.conn.send(format!("{tag} AUTHENTICATE XOAUTH2 {ir}\r\n").as_bytes())?;
        } else {
            self.conn.send(format!("{tag} AUTHENTICATE XOAUTH2\r\n").as_bytes())?;
            self.conn.wait_continue(&tag, &mut collected).map_err(auth_error)?;
            self.conn.send(format!("{ir}\r\n").as_bytes())?;
        }
        // A refused token comes back as a challenge carrying the error: answer it empty, then
        // the server says NO.
        loop {
            match self.conn.read()? {
                Ok(Response::Continue(_)) => self.conn.send(b"\r\n")?,
                Ok(Response::Done { tag: t, status, outcome }) if t.0 == tag => {
                    if status != Status::Ok {
                        return Err(NetError::Auth(if info(&outcome).is_empty() { "the sign-in token was refused".into() } else { info(&outcome) }));
                    }
                    collected.push(Response::Done { tag: t, status, outcome });
                    break;
                }
                Ok(Response::Data { status: Status::Bye, outcome }) => return Err(NetError::Closed(info(&outcome))),
                Ok(other) => collected.push(other),
                Err(raw) => check_unknown(&tag, &raw).map_err(auth_error)?,
            }
        }
        self.after_login(&collected)
    }

    /// After signing in: the new capabilities, and the extensions sync uses.
    fn after_login(&mut self, rs: &[Response<'static>]) -> Result<()> {
        // Capabilities often change after login; take them from the completion or ask.
        let mut got = false;
        for r in rs {
            if let Response::Done { outcome, .. } = r
                && let Some(ResponseCode::Capabilities(list)) = &outcome.code
            {
                self.caps = caps_from(list);
                got = true;
            }
        }
        if !got {
            self.capability()?;
        }
        if self.has("ENABLE") && self.has("QRESYNC") {
            // QRESYNC implies CONDSTORE. Only an ENABLED reply naming it turns it on.
            if let Ok(rs) = self.cmd(&[Part::Text("ENABLE QRESYNC")]) {
                self.qresync = rs.iter().any(|r| {
                    matches!(r, Response::Capabilities(list) if list.iter().any(|c| matches!(c, Capability::Atom(a) if a.eq_ignore_ascii_case("QRESYNC"))))
                });
            }
        } else if self.has("ENABLE") && self.has("CONDSTORE") {
            let _ = self.cmd(&[Part::Text("ENABLE CONDSTORE")]);
        }
        Ok(())
    }

    /// Whether QRESYNC is on for this connection.
    pub fn qresync(&self) -> bool {
        self.qresync
    }

    /// `SELECT` (or `EXAMINE` when `read_only`), asking for CONDSTORE data when supported.
    pub fn select(&mut self, folder: &str, read_only: bool) -> Result<SelectInfo> {
        let verb = if read_only { "EXAMINE " } else { "SELECT " };
        let arg = mailbox_arg(folder);
        let condstore = if self.has("CONDSTORE") || self.qresync { " (CONDSTORE)" } else { "" };
        let cmd = format!("{verb}{arg}{condstore}");
        let rs = self.cmd(&[Part::Text(&cmd)])?;
        let (info, _, _) = self.selected_from(folder, rs);
        Ok(info)
    }

    /// `SELECT … (QRESYNC (validity modseq known-uids))` (RFC 7162 §3.2.5): besides the usual
    /// data, the server reports what was expunged (`VANISHED (EARLIER)`, as UID ranges) and the
    /// flags that changed since `modseq`, in one round trip. Only for a cache whose UIDVALIDITY
    /// is `validity`: when the server's differs it sends neither, and the caller starts over.
    pub fn select_qresync(&mut self, folder: &str, validity: u32, modseq: u64, known: &str) -> Result<Resync> {
        let known = if known.is_empty() { String::new() } else { format!(" {known}") };
        let cmd = format!("SELECT {} (QRESYNC ({validity} {modseq}{known}))", mailbox_arg(folder));
        let rs = self.cmd(&[Part::Text(&cmd)])?;
        Ok(self.selected_from(folder, rs))
    }

    fn selected_from(&mut self, folder: &str, rs: Vec<Response<'static>>) -> Resync {
        let mut info = SelectInfo::default();
        let mut vanished = Vec::new();
        let mut changed = Vec::new();
        for r in rs {
            match r {
                Response::Vanished { uids, .. } => vanished.extend(uids),
                Response::Fetch(_, attrs) => {
                    let f = fetched(attrs);
                    if f.uid != 0 {
                        changed.push(f);
                    }
                }
                Response::MailboxData(MailboxDatum::Exists(n)) => info.exists = n,
                Response::Data { outcome, .. } | Response::Done { outcome, .. } => match outcome.code {
                    Some(ResponseCode::UidValidity(v)) => info.validity = v,
                    Some(ResponseCode::UidNext(v)) => info.uid_next = v,
                    Some(ResponseCode::HighestModSeq(v)) => info.highest_modseq = v,
                    Some(ResponseCode::ReadOnly) => info.read_only = true,
                    _ => {}
                },
                _ => {}
            }
        }
        self.selected = Some(folder.to_string());
        self.exists = info.exists;
        self.news = false;
        self.seen.insert(folder.to_string(), info.clone());
        (info, vanished, changed)
    }

    /// What the last `SELECT` of `folder` on this connection reported (a sync's, say).
    pub fn seen(&self, folder: &str) -> Option<&SelectInfo> {
        self.seen.get(folder)
    }

    /// Whether the selected folder grew during a command since it was selected (and since the
    /// last time this was asked).
    pub fn take_news(&mut self) -> bool {
        std::mem::take(&mut self.news)
    }

    /// A folder the server says changed (an untagged `STATUS` once NOTIFY is on), noted.
    fn note_notified(&mut self, r: &Response<'_>) {
        if !self.notifying {
            return;
        }
        if let Response::MailboxData(MailboxDatum::Status { mailbox, .. }) = r
            && self.notified.len() < MAX_NOTIFIED
            && !self.notified.iter().any(|f| f == mailbox.as_ref())
        {
            self.notified.push(mailbox.to_string());
        }
    }

    /// Ask the server to tell of changes in every folder of the user's (NOTIFY), once on this
    /// connection, when it offers it. Whether it does: a server that refuses it (or hasn't it)
    /// tells of the selected folder alone, as before.
    pub fn notify(&mut self) -> Result<bool> {
        if self.notifying || !self.has("NOTIFY") {
            return Ok(self.notifying);
        }
        match self.cmd(&[Part::Text(NOTIFY_SET)]) {
            Ok(_) => {
                self.notifying = true;
                Ok(true)
            }
            // Refused (NO, BAD): left off, and not asked again on this connection.
            Err(NetError::No(e) | NetError::Bad(e) | NetError::Protocol(e)) => {
                log::info!("NOTIFY refused: {e}");
                self.caps.remove("NOTIFY");
                Ok(false)
            }
            Err(e) => Err(e),
        }
    }

    /// The folders the server said changed since this was last asked (NOTIFY), the selected one's
    /// aside.
    pub fn take_notified(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notified)
    }

    /// Run a command, noting what it says about the selected folder's size (RFC 3501 §7.3.1:
    /// any command's answer may carry `EXISTS` for mail that just arrived).
    fn cmd(&mut self, parts: &[Part<'_>]) -> Result<Vec<Response<'static>>> {
        let rs = self.conn.run(parts)?;
        for r in &rs {
            self.note_notified(r);
        }
        if self.selected.is_some() {
            for r in &rs {
                match r {
                    Response::MailboxData(MailboxDatum::Exists(n)) => {
                        self.news |= *n > self.exists;
                        self.exists = *n;
                    }
                    Response::Expunge(_) => self.exists = self.exists.saturating_sub(1),
                    _ => {}
                }
            }
        }
        Ok(rs)
    }

    pub fn selected(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    /// `STATUS` counts for a folder that isn't selected: (messages, unseen).
    pub fn status(&mut self, folder: &str) -> Result<(u32, u32)> {
        let cmd = format!("STATUS {} (MESSAGES UNSEEN)", mailbox_arg(folder));
        let rs = self.cmd(&[Part::Text(&cmd)])?;
        // Asked for: not a change the server told of (NOTIFY sends others' unasked).
        self.notified.retain(|f| f != folder);
        let (mut total, mut unseen) = (0, 0);
        for r in rs {
            if let Response::MailboxData(MailboxDatum::Status { mailbox, status }) = r
                && names(&mailbox, folder)
            {
                for s in status {
                    match s {
                        StatusAttribute::Messages(n) => total = n,
                        StatusAttribute::Unseen(n) => unseen = n,
                        _ => {}
                    }
                }
            }
        }
        Ok((total, unseen))
    }

    /// `STATUS` of a folder that isn't selected, as its `SELECT` would say it: (validity, next
    /// UID, messages); `None` when the answer said nothing of it (zeros read as a change at
    /// every look).
    pub fn status_next(&mut self, folder: &str) -> Result<Option<(u32, u32, u32)>> {
        let cmd = format!("STATUS {} (MESSAGES UIDNEXT UIDVALIDITY)", mailbox_arg(folder));
        let rs = self.cmd(&[Part::Text(&cmd)])?;
        self.notified.retain(|f| f != folder);
        let mut told = None;
        for r in rs {
            if let Response::MailboxData(MailboxDatum::Status { mailbox, status }) = r
                && names(&mailbox, folder)
            {
                let (v, next, n) = told.get_or_insert((0, 0, 0));
                for s in status {
                    match s {
                        StatusAttribute::UidValidity(x) => *v = x,
                        StatusAttribute::UidNext(x) => *next = x,
                        StatusAttribute::Messages(x) => *n = x,
                        _ => {}
                    }
                }
            }
        }
        Ok(told)
    }

    /// `UID SEARCH` with these arguments: strings quoted, or sent as literals in UTF-8 (with
    /// `CHARSET UTF-8`, RFC 3501 §6.4.4) when they aren't plain ASCII.
    pub fn uid_search_args(&mut self, args: &[crate::sync::SearchArg]) -> Result<Vec<u32>> {
        use crate::sync::SearchArg;
        let utf8 = args.iter().any(|a| matches!(a, SearchArg::Str(s) if quoted(s).is_none()));
        // The command's text between its literals, and the literals.
        let mut texts: Vec<String> = vec![if utf8 { "UID SEARCH CHARSET UTF-8".into() } else { "UID SEARCH".into() }];
        let mut literals: Vec<&[u8]> = Vec::new();
        for a in args {
            let (SearchArg::Atom(x) | SearchArg::Str(x)) = a;
            let text = match (a, quoted(x)) {
                (SearchArg::Atom(_), _) => format!(" {x}"),
                (SearchArg::Str(_), Some(q)) => format!(" {q}"),
                (SearchArg::Str(_), None) => {
                    if let Some(t) = texts.last_mut() {
                        t.push(' ');
                    }
                    literals.push(x.as_bytes());
                    texts.push(String::new());
                    continue;
                }
            };
            if let Some(t) = texts.last_mut() {
                t.push_str(&text);
            }
        }
        let mut parts: Vec<Part<'_>> = Vec::new();
        for (i, t) in texts.iter().enumerate() {
            if !t.is_empty() {
                parts.push(Part::Text(t));
            }
            if let Some(l) = literals.get(i) {
                parts.push(Part::Literal(l));
            }
        }
        let rs = self.cmd(&parts)?;
        let mut out = Vec::new();
        for r in rs {
            if let Response::MailboxData(MailboxDatum::Search(v)) = r {
                out.extend(v);
            }
        }
        out.sort_unstable();
        out.dedup();
        Ok(out)
    }

    pub fn uid_search(&mut self, criteria: &str) -> Result<Vec<u32>> {
        let cmd = format!("UID SEARCH {criteria}");
        let rs = self.cmd(&[Part::Text(&cmd)])?;
        let mut out = Vec::new();
        for r in rs {
            if let Response::MailboxData(MailboxDatum::Search(v)) = r {
                out.extend(v);
            }
        }
        out.sort_unstable();
        out.dedup();
        Ok(out)
    }

    /// The messages of the folder marked `\Deleted` besides those of `set` (`UID SEARCH DELETED NOT
    /// UID set`; all of them when `set` is empty, as a set holds at least one number). A server
    /// that answers without saying what it found isn't taken to have found nothing: an `EXPUNGE`
    /// may go by this.
    pub fn others_deleted(&mut self, set: &str) -> Result<Vec<u32>> {
        let cmd = if set.is_empty() { "UID SEARCH DELETED".to_string() } else { format!("UID SEARCH DELETED NOT UID {set}") };
        let rs = self.cmd(&[Part::Text(&cmd)])?;
        if !rs.iter().any(|r| matches!(r, Response::MailboxData(MailboxDatum::Search(_)))) {
            return Err(NetError::No("the server didn't say which messages are marked deleted".into()));
        }
        let mut out = Vec::new();
        for r in rs {
            if let Response::MailboxData(MailboxDatum::Search(v)) = r {
                out.extend(v);
            }
        }
        out.sort_unstable();
        out.dedup();
        Ok(out)
    }

    /// `UID FETCH set (items)` with an optional modifier (`(CHANGEDSINCE n)`).
    pub fn uid_fetch(&mut self, set: &str, items: &str, modifier: &str) -> Result<Vec<Fetched>> {
        if set.is_empty() {
            return Ok(Vec::new());
        }
        let cmd = if modifier.is_empty() { format!("UID FETCH {set} ({items})") } else { format!("UID FETCH {set} ({items}) {modifier}") };
        let rs = self.cmd(&[Part::Text(&cmd)])?;
        let mut out: Vec<Fetched> = Vec::new();
        for r in rs {
            let Response::Fetch(_, attrs) = r else { continue };
            let f = fetched(attrs);
            // Unsolicited FETCHes without a UID (flag pushes for other messages) are skipped.
            if f.uid == 0 {
                continue;
            }
            if let Some(existing) = out.iter_mut().find(|e| e.uid == f.uid) {
                existing.flags = f.flags.or(existing.flags.take());
                existing.header = f.header.or(existing.header.take());
                existing.body = f.body.or(existing.body.take());
                existing.size = existing.size.max(f.size);
                existing.modseq = existing.modseq.max(f.modseq);
                existing.internal_date = existing.internal_date.or(f.internal_date);
            } else {
                out.push(f);
            }
        }
        Ok(out)
    }

    /// Add (`add`) or remove flags, silently.
    pub fn uid_store(&mut self, set: &str, add: bool, flags: &str) -> Result<()> {
        if set.is_empty() {
            return Ok(());
        }
        let cmd = format!("UID STORE {set} {}FLAGS.SILENT ({flags})", if add { "+" } else { "-" });
        self.cmd(&[Part::Text(&cmd)]).map(|_| ())
    }

    /// Move messages: `UID MOVE` (RFC 6851) or COPY + `\Deleted` + expunge.
    pub fn uid_move(&mut self, set: &str, dest: &str) -> Result<()> {
        self.uid_move_to(set, dest).map(drop)
    }

    /// Move messages and say their UIDs in `dest`, when the server does (UIDPLUS `COPYUID`, sent
    /// with MOVE's untagged OK or COPY's tagged one); empty when it doesn't.
    pub fn uid_move_to(&mut self, set: &str, dest: &str) -> Result<Vec<u32>> {
        if set.is_empty() {
            return Ok(Vec::new());
        }
        let dest = mailbox_arg(dest);
        if self.has("MOVE") {
            let cmd = format!("UID MOVE {set} {dest}");
            return self.cmd(&[Part::Text(&cmd)]).map(|rs| copied_uids(&rs));
        }
        let cmd = format!("UID COPY {set} {dest}");
        let uids = copied_uids(&self.cmd(&[Part::Text(&cmd)])?);
        self.uid_store(set, true, "\\Deleted")?;
        self.expunge(set)?;
        Ok(uids)
    }

    /// Expunge exactly `set` (UIDPLUS), or everything marked `\Deleted` without it.
    pub fn expunge(&mut self, set: &str) -> Result<()> {
        let cmd = if self.has("UIDPLUS") { format!("UID EXPUNGE {set}") } else { "EXPUNGE".to_string() };
        self.cmd(&[Part::Text(&cmd)]).map(|_| ())
    }

    /// Space used on the server and its limit, in bytes (`GETQUOTAROOT`, RFC 9208); `None` when the
    /// server has no QUOTA extension or no storage limit for the Inbox.
    pub fn quota(&mut self) -> Result<Option<(u64, u64)>> {
        if !self.has("QUOTA") && !self.caps.iter().any(|c| c.starts_with("QUOTA=")) {
            return Ok(None);
        }
        let rs = self.cmd(&[Part::Text("GETQUOTAROOT INBOX")])?;
        for r in rs {
            if let Response::Quota(q) = r
                && let Some(res) = q.resources.iter().find(|r| r.name == imap_proto::rfc2087::QuotaResourceName::Storage)
            {
                // Units of 1024 octets.
                return Ok(Some((res.usage.saturating_mul(1024), res.limit.saturating_mul(1024))));
            }
        }
        Ok(None)
    }

    /// Store a message in a folder; returns its UID when the server says (UIDPLUS `APPENDUID`).
    pub fn append(&mut self, folder: &str, flags: &str, raw: &[u8]) -> Result<Option<u32>> {
        self.append_dated(folder, flags, None, raw)
    }

    /// [`Client::append`], the message given the time `received` (Unix seconds) as its internal
    /// date, when one is set: what a client that files mail it kept sets (RFC 3501 §6.3.11).
    pub fn append_dated(&mut self, folder: &str, flags: &str, received: Option<i64>, raw: &[u8]) -> Result<Option<u32>> {
        let date = received.filter(|t| *t > 0).map(|t| format!("\"{}\" ", crate::sync::imap_datetime(t))).unwrap_or_default();
        let head = format!("APPEND {} ({flags}) {date}", mailbox_arg(folder));
        let rs = self.cmd(&[Part::Text(&head), Part::Literal(raw)])?;
        for r in rs {
            if let Response::Done { outcome, .. } = r
                && let Some(ResponseCode::AppendUid(_, uids)) = outcome.code
            {
                return Ok(uids.first().map(|m| match m {
                    imap_proto::rfc4315::UidSetMember::Uid(u) => *u,
                    imap_proto::rfc4315::UidSetMember::UidRange(r) => *r.start(),
                }));
            }
        }
        Ok(None)
    }

    pub fn noop(&mut self) -> Result<Vec<Response<'static>>> {
        self.cmd(&[Part::Text("NOOP")])
    }

    pub fn logout(&mut self) {
        let _ = self.cmd(&[Part::Text("LOGOUT")]);
    }
}

impl<S: Read + Write + Timeouts> Client<S> {
    /// IDLE (RFC 2177) on the selected folder for up to `max`, checking `stop` about twice a
    /// second, and ending early when another folder changed (NOTIFY: [`Client::take_notified`]).
    /// Returns whether the server reported a change in the selected folder (new, expunged or
    /// changed mail).
    pub fn idle(&mut self, max: Duration, mut stop: impl FnMut() -> bool) -> Result<bool> {
        let tag = self.conn.next_tag();
        self.conn.begin();
        self.conn.send(format!("{tag} IDLE\r\n").as_bytes())?;
        let mut ignored = Vec::new();
        self.conn.wait_continue(&tag, &mut ignored)?;
        let mut changed = ignored.iter().any(is_change);
        drop(ignored);
        self.conn.waiting();
        let start = Instant::now();
        self.conn.get_mut().set_read_timeout(Some(Duration::from_millis(500)))?;
        let mut err = None;
        while !changed && self.notified.is_empty() && start.elapsed() < max && !stop() {
            match self.conn.read() {
                Ok(Ok(r)) => {
                    if let Response::Data { status: Status::Bye, outcome } = &r {
                        err = Some(NetError::Closed(info(outcome)));
                        break;
                    }
                    changed |= is_change(&r);
                    // Another folder changed (NOTIFY): the wait ends, to read it.
                    self.note_notified(&r);
                }
                Ok(Err(_)) => {}
                Err(NetError::Io(e)) if stream::nothing_yet(&e) => {}
                Err(e) => {
                    err = Some(e);
                    break;
                }
            }
        }
        self.conn.get_mut().set_read_timeout(Some(IO_TIMEOUT))?;
        if let Some(e) = err {
            return Err(e);
        }
        self.conn.begin();
        self.conn.send(b"DONE\r\n")?;
        let rs = self.conn.finish(&tag, Vec::new())?;
        Ok(changed || rs.iter().any(is_change))
    }
}

/// One FETCH response's attributes.
fn fetched(attrs: Vec<AttributeValue<'_>>) -> Fetched {
    let mut f = Fetched::default();
    for a in attrs {
        match a {
            AttributeValue::Uid(u) => f.uid = u,
            AttributeValue::Flags(fl) => f.flags = Some(fl.iter().map(|x| x.to_string()).collect()),
            AttributeValue::Rfc822Size(n) => f.size = n,
            AttributeValue::InternalDate(d) => f.internal_date = parse_internal_date(&d),
            AttributeValue::ModSeq(m) => f.modseq = m,
            AttributeValue::BodySection { section: None, data, .. } | AttributeValue::Rfc822(data) => f.body = data.map(|d| d.into_owned()),
            AttributeValue::BodySection { section: Some(_), data, .. } | AttributeValue::Rfc822Header(data) => {
                f.header = data.map(|d| d.into_owned())
            }
            _ => {}
        }
    }
    f
}

fn is_change(r: &Response<'_>) -> bool {
    matches!(
        r,
        Response::MailboxData(MailboxDatum::Exists(_) | MailboxDatum::Recent(_))
            | Response::Expunge(_)
            | Response::Vanished { .. }
            | Response::Fetch(..)
    )
}

/// Standard base64 (for SASL).
pub fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk.first().copied().unwrap_or(0), chunk.get(1).copied().unwrap_or(0), chunk.get(2).copied().unwrap_or(0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for (i, shift) in [18u32, 12, 6, 0].into_iter().enumerate() {
            if i <= chunk.len() {
                out.push(char::from(T.get(((n >> shift) & 63) as usize).copied().unwrap_or(b'A')));
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests;
