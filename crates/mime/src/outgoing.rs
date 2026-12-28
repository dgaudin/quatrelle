// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! An outgoing message: the draft being written ([`Draft`], with its files, its formatted text
//! and its pictures) and the RFC 5322 bytes it's built into ([`build`]); what's changed in a
//! built one before it goes (its date, the voting header taken out); photos, which leave
//! without saying where they were taken ([`without_location`]); and messages attached, which leave without
//! what was their writer's alone ([`given_on`]).

mod given;
mod photos;
mod ruled;
pub(crate) use given::is_message;
pub use given::{given_on, without_own_fields};
pub use photos::without_location;
pub use ruled::{Ruled, redirected, ruled, sent_by_rule};

use super::*;

/// A file attached to an outgoing message.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutAttachment {
    pub name: String,
    pub mime: String,
    pub data: Vec<u8>,
    /// The `Content-ID` it had where it came from (a data file's attachment), kept on the file:
    /// it stays an attachment, listed, and whatever refers to it by that id still finds it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub content_id: String,
}

/// A meeting's invitation, answer or cancellation (iTIP, RFC 5546) carried in a message.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutCalendar {
    /// The iTIP method (`REQUEST`, `REPLY`, `CANCEL`...), as in the calendar's `METHOD`.
    pub method: String,
    /// The iCalendar text (RFC 5545).
    pub data: String,
}

/// An outgoing message being written.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Draft {
    /// Where replies go, when not to the sender (Outlook's "Have replies sent to").
    #[serde(default)]
    pub reply_to: Vec<EmailAddress>,
    pub to: Vec<EmailAddress>,
    pub cc: Vec<EmailAddress>,
    pub bcc: Vec<EmailAddress>,
    pub subject: String,
    pub body: String,
    #[serde(default)]
    pub in_reply_to: String,
    #[serde(default)]
    pub references: Vec<String>,
    #[serde(default)]
    pub attachments: Vec<OutAttachment>,
    /// A formatted version of `body`: sent as `multipart/alternative` next to the text.
    #[serde(default)]
    pub html: Option<String>,
    /// Pictures the HTML shows by `cid:` (sent inline, `multipart/related`).
    #[serde(default)]
    pub inline: Vec<InlinePicture>,
    /// A meeting's calendar, sent as iMIP says (RFC 6047 section 2.4): a `text/calendar` part with
    /// its `method` and `charset`, inline beside the text in `multipart/alternative`, as Outlook and
    /// Thunderbird send it. Exchange takes a calendar attached as a file for a file, not a meeting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calendar: Option<OutCalendar>,
    /// High (1) or low (-1) importance; 0 sends no header.
    #[serde(default)]
    pub importance: i8,
    /// Ask for a read receipt (RFC 8098 `Disposition-Notification-To`, to the sender).
    #[serde(default)]
    pub read_receipt: bool,
    /// How it asks to be treated (`Sensitivity`, RFC 2156); a normal one says nothing.
    #[serde(default)]
    pub sensitivity: Sensitivity,
    /// When it stops being worth reading (`Expires`, Unix seconds; 0: never).
    #[serde(default)]
    pub expires: i64,
    /// Voting buttons offered, separated by `;` (Outlook's "Approve;Reject"). Carried to the
    /// account's connection in a header of Quatrelle's own, [`VOTING_HEADER`], which turns it
    /// into Exchange's verb stream and takes the header out before the message goes.
    #[serde(default)]
    pub voting: String,
    /// Every part 7-bit (an attached message in base64 when it has 8-bit text), as a signed
    /// message must be to arrive byte for byte (RFC 8551 §3.1.2).
    #[serde(skip)]
    pub seven_bit: bool,
}

/// The header carrying voting buttons from the message written to the connection sending it:
/// the choices, `;`-separated, in UTF-8 as hex (plain ASCII whatever the language).
pub const VOTING_HEADER: &str = "X-Quatrelle-Voting";

/// Take the voting buttons out of a message: the message without [`VOTING_HEADER`], and the
/// choices it carried (none when it carried none).
pub fn take_voting(raw: &[u8]) -> (Vec<u8>, Vec<String>) {
    let head_end = raw.windows(4).position(|w| w == b"\r\n\r\n").map_or(raw.len(), |i| i + 2);
    let Some(head) = raw.get(..head_end) else { return (raw.to_vec(), Vec::new()) };
    let want = format!("{}:", VOTING_HEADER.to_ascii_lowercase());
    let mut out = Vec::with_capacity(raw.len());
    let mut choices = Vec::new();
    for line in head.split_inclusive(|b| *b == b'\n') {
        let text = String::from_utf8_lossy(line);
        if text.to_ascii_lowercase().starts_with(&want) {
            let hex = text.get(want.len()..).unwrap_or("").trim();
            let bytes: Vec<u8> = (0..hex.len() / 2).filter_map(|i| hex.get(i * 2..i * 2 + 2).and_then(|h| u8::from_str_radix(h, 16).ok())).collect();
            choices = String::from_utf8_lossy(&bytes).split(';').map(|c| c.trim().to_string()).filter(|c| !c.is_empty()).take(32).collect();
        } else {
            out.extend_from_slice(line);
        }
    }
    out.extend_from_slice(raw.get(head_end..).unwrap_or_default());
    (out, choices)
}

/// A picture inside a formatted message.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InlinePicture {
    /// The `Content-ID` the HTML refers to (`<img src="cid:…">`).
    pub cid: String,
    pub name: String,
    pub mime: String,
    pub data: Vec<u8>,
}

impl Draft {
    /// Every envelope recipient (To, Cc and Bcc), deduplicated case-insensitively.
    pub fn recipients(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for a in self.to.iter().chain(&self.cc).chain(&self.bcc) {
            let e = a.email.trim().to_string();
            if !e.is_empty() && !out.iter().any(|o| o.eq_ignore_ascii_case(&e)) {
                out.push(e);
            }
        }
        out
    }
}

pub(super) fn b_addr(a: &EmailAddress) -> mail_builder::headers::address::Address<'static> {
    if a.name.trim().is_empty() { a.email.clone().into() } else { (a.name.trim().to_string(), a.email.clone()).into() }
}

pub(super) fn b_list(v: &[EmailAddress]) -> mail_builder::headers::address::Address<'static> {
    v.iter().map(b_addr).collect::<Vec<_>>().into()
}

/// A fresh Message-ID: `<time.seed@domain>`. The caller supplies the randomness (`seed`), so this
/// stays deterministic and wasm-safe.
pub fn new_message_id(from_email: &str, time: i64, seed: u64) -> String {
    let domain = from_email.rsplit_once('@').map(|(_, d)| d).filter(|d| !d.is_empty()).unwrap_or("quatrelle.invalid");
    format!("{:x}.{:016x}@{}", time.max(0), seed, domain)
}

/// Serialise a draft to RFC 5322 bytes. Bcc is never written into the message (it travels only
/// in the SMTP envelope).
/// The message with its `Date:` set to `date` (a message held back to be sent later is dated
/// when it goes, as Outlook dates delayed mail). Messages without a header block come back as
/// they were.
pub fn with_date(raw: &[u8], date: i64) -> Vec<u8> {
    let Some(end) = raw.windows(4).position(|w| w == b"\r\n\r\n") else { return raw.to_vec() };
    let head = &raw[..end + 2];
    let mut out = Vec::with_capacity(raw.len() + 40);
    let mut skipping = false;
    let mut replaced = false;
    for line in head.split_inclusive(|b| *b == b'\n') {
        let folded = line.first().is_some_and(|b| *b == b' ' || *b == b'\t');
        if skipping && folded {
            continue;
        }
        skipping = false;
        if !replaced && !folded && line.len() >= 5 && line[..5].eq_ignore_ascii_case(b"date:") {
            out.extend_from_slice(format!("Date: {}\r\n", mail_builder::headers::date::Date::new(date.max(0)).to_rfc822()).as_bytes());
            skipping = true;
            replaced = true;
            continue;
        }
        out.extend_from_slice(line);
    }
    out.extend_from_slice(&raw[end + 2..]);
    out
}

pub fn build<'d>(d: &'d Draft, from: &EmailAddress, date: i64, message_id: &str) -> Result<Vec<u8>, String> {
    let mut b = MessageBuilder::new().from(b_addr(from)).subject(d.subject.clone()).date(date.max(0)).message_id(message_id.to_string());
    if !d.to.is_empty() {
        b = b.to(b_list(&d.to));
    }
    if !d.cc.is_empty() {
        b = b.cc(b_list(&d.cc));
    }
    if !d.reply_to.is_empty() {
        b = b.reply_to(b_list(&d.reply_to));
    }
    // Ids written as they're kept (a draft's could come from anywhere): no line breaks.
    let in_reply_to = quatrelle_model::thread::norm_id(&d.in_reply_to);
    if !in_reply_to.is_empty() {
        b = b.in_reply_to(in_reply_to);
    }
    let references: Vec<String> = d.references.iter().map(|r| quatrelle_model::thread::norm_id(r)).filter(|r| !r.is_empty()).collect();
    if !references.is_empty() {
        b = b.references(references);
    }
    b = b.header("X-Mailer", mail_builder::headers::raw::Raw::new(format!("Quatrelle {}", env!("CARGO_PKG_VERSION"))));
    // Importance as RFC 2156 says, and as X-Priority, which most mail programs read.
    let raw = mail_builder::headers::raw::Raw::new;
    match d.importance.signum() {
        1 => b = b.header("Importance", raw("high")).header("X-Priority", raw("1")),
        -1 => b = b.header("Importance", raw("low")).header("X-Priority", raw("5")),
        _ => {}
    }
    if let Some(word) = d.sensitivity.header() {
        b = b.header("Sensitivity", raw(word));
    }
    let expires = quatrelle_model::expiry(d.expires);
    if expires != 0 {
        b = b.header("Expires", mail_builder::headers::date::Date::new(expires));
    }
    let voting: Vec<&str> = d.voting.split(';').map(str::trim).filter(|c| !c.is_empty()).collect();
    if !voting.is_empty() {
        let hex: String = voting.join(";").bytes().map(|b| format!("{b:02x}")).collect();
        b = b.header(VOTING_HEADER, mail_builder::headers::raw::Raw::new(hex));
    }
    if d.read_receipt && !from.email.trim().is_empty() {
        b = b.header(
            "Disposition-Notification-To",
            mail_builder::headers::address::Address::new_address(None::<String>, from.email.trim().to_string()),
        );
    }
    // Boundaries come from the message itself: unique per message and part, the same every time
    // (mail-builder would read the clock, which the browser doesn't have).
    let seed = format!("{:016x}", fnv(&format!("{message_id}\u{0}{date}")));
    let multipart = |kind: &str, n: u32, parts: Vec<MimePart<'d>>| {
        MimePart::new(ContentType::new(kind.to_string()).attribute("boundary", format!("=_mc{seed}_{n}")), parts)
    };
    // The parts borrow the draft's files and texts: each is read where it is, not copied first
    // (an imported message's attachments can be tens of megabytes).
    let files: Vec<MimePart<'d>> = d
        .attachments
        .iter()
        .map(|a| {
            let mime = if a.mime.is_empty() { mime_from_name(&a.name).to_string() } else { a.mime.clone() };
            // An attached message goes as it is (RFC 2046 §5.2.1: 7bit or 8bit, never base64).
            if mime.eq_ignore_ascii_case("message/rfc822") {
                // In a signed message: encoded (base64) by mail-builder, as binary.
                if d.seven_bit && !a.data.is_ascii() {
                    return MimePart::new(mime, a.data.as_slice()).attachment(sanitize_filename(&a.name));
                }
                let cte = if a.data.is_ascii() { "7bit" } else { "8bit" };
                // Its lines end CR LF as it goes: a message saved with bare line feeds went
                // with them, which mail servers refuse outright (and a line of one dot in it
                // wasn't doubled, so the message ended there for a server that takes them).
                let part = if crate::smime::bare_line_ends(&a.data) {
                    MimePart::new(mime, crate::smime::crlf(&a.data))
                } else {
                    MimePart::new(mime, a.data.as_slice())
                };
                return part.attachment(sanitize_filename(&a.name)).header("Content-Transfer-Encoding", mail_builder::headers::raw::Raw::new(cte));
            }
            // A report's status goes as it is when it can (RFC 3464 §2.1: 7bit, so it stays
            // readable); one that can't is encoded as any other file.
            let as_is = REPORT_STATUS.iter().any(|s| mime.eq_ignore_ascii_case(s)) && seven_bit(&a.data);
            let part = MimePart::new(mime, a.data.as_slice()).attachment(sanitize_filename(&a.name));
            let part = if as_is { part.header("Content-Transfer-Encoding", mail_builder::headers::raw::Raw::new("7bit")) } else { part };
            // A kept Content-ID goes into a header line as it is: one with spaces, line breaks or
            // brackets inside, or too long for the line, is left off.
            let cid = a.content_id.trim().trim_start_matches('<').trim_end_matches('>');
            let fits = !cid.is_empty() && cid.len() <= MAX_CID && !cid.chars().any(|c| c.is_control() || c.is_whitespace() || c == '<' || c == '>');
            if fits { part.cid(cid.to_string()) } else { part }
        })
        .collect();
    // The text with bare line ends (mail-builder writes CR LF): copied only when it has others.
    let body: std::borrow::Cow<'d, str> = if d.body.contains("\r\n") { d.body.replace("\r\n", "\n").into() } else { d.body.as_str().into() };
    let text = MimePart::new("text/plain", body);
    // A meeting's calendar: the last alternative, the one a calendar program reads (RFC 6047).
    let calendar = d.calendar.as_ref().map(calendar_part);
    let root = match &d.html {
        None => {
            let body = match calendar {
                Some(c) => multipart("multipart/alternative", 3, vec![text, c]),
                None => text,
            };
            if files.is_empty() { body } else { multipart("multipart/mixed", 1, std::iter::once(body).chain(files).collect()) }
        }
        Some(html) => {
            // mixed( related( alternative(text, html), pictures… ), attachments… ): the pictures
            // belong with the HTML that shows them (RFC 2387), the files with the message.
            let alt = multipart(
                "multipart/alternative",
                3,
                std::iter::once(text).chain(std::iter::once(MimePart::new("text/html", html.as_str()))).chain(calendar).collect(),
            );
            let mut related = vec![alt];
            for p in &d.inline {
                let mime = if p.mime.is_empty() { mime_from_name(&p.name).to_string() } else { p.mime.clone() };
                // A text (a file the HTML refers to) keeps its own line ends: encoded here, as
                // mail-builder gives one shown inline those of a message.
                let text = mime.to_ascii_lowercase().starts_with("text/");
                let data: mail_builder::mime::BodyPart<'d> =
                    if text { encodify::base64::MIME.encode(&p.data).into_bytes().into() } else { p.data.as_slice().into() };
                // A named picture keeps its name (`filename=` and `name=`, as Outlook writes them),
                // so a saved copy or another client's list shows it: still inline, and not a file
                // while the HTML shows it.
                let part = match files::picture_name(&p.name, &mime) {
                    Some(name) => MimePart::new(ContentType::new(mime).attribute("name", name.clone()), data)
                        .header("Content-Disposition", ContentType::new("inline").attribute("filename", name)),
                    None => MimePart::new(mime, data).inline(),
                };
                let part = if text { part.header("Content-Transfer-Encoding", mail_builder::headers::raw::Raw::new("base64")) } else { part };
                related.push(part.cid(p.cid.clone()));
            }
            let root = if related.len() == 1 { related.remove(0) } else { multipart("multipart/related", 2, related) };
            if files.is_empty() { root } else { multipart("multipart/mixed", 1, std::iter::once(root).chain(files).collect()) }
        }
    };
    b.body(root).write_to_vec().map_err(|e| e.to_string())
}

/// A meeting's calendar as a message part: `text/calendar; charset=utf-8; method=...`, inline (no
/// `Content-Disposition`), its line ends left to mail-builder (which writes CR LF).
fn calendar_part(c: &OutCalendar) -> MimePart<'_> {
    // The method is a token (RFC 5546 section 1.4); anything else in it is left out of the header.
    let method: String =
        c.method.trim().chars().filter(|ch| ch.is_ascii_alphanumeric() || *ch == '-').take(64).collect::<String>().to_ascii_uppercase();
    let ct = ContentType::new("text/calendar").attribute("charset", "utf-8");
    let ct = if method.is_empty() { ct } else { ct.attribute("method", method) };
    let data: std::borrow::Cow<'_, str> = if c.data.contains("\r\n") { c.data.replace("\r\n", "\n").into() } else { c.data.as_str().into() };
    MimePart::new(ct, data)
}

/// Longest `Content-ID` an attachment keeps, in bytes: its header line stays within RFC 5322's
/// 998 characters.
pub(super) const MAX_CID: usize = 900;

/// The machine-readable part of a `multipart/report` (RFC 6522): a delivery status (RFC 3464),
/// a read receipt (RFC 8098) or a feedback report (RFC 5965).
pub const REPORT_STATUS: [&str; 3] = ["message/delivery-status", "message/disposition-notification", "message/feedback-report"];

/// Whether `data` is 7bit data as RFC 2045 §2.7 says: ASCII without NUL, CR and LF only together,
/// lines of at most 998 characters. A line that starts with `--` could close the message's
/// multipart early (RFC 2046 §5.1.1), so data with one isn't sent as it is either.
pub(super) fn seven_bit(data: &[u8]) -> bool {
    let mut line = 0usize;
    for (i, &b) in data.iter().enumerate() {
        match b {
            b'\r' if data.get(i.saturating_add(1)) != Some(&b'\n') => return false,
            b'\n' if i.checked_sub(1).and_then(|j| data.get(j)) != Some(&b'\r') => return false,
            b'\r' | b'\n' => line = 0,
            0 | 0x80.. => return false,
            b'-' if line == 1 && i.checked_sub(1).and_then(|j| data.get(j)) == Some(&b'-') => return false,
            _ => {
                line += 1;
                if line > 998 {
                    return false;
                }
            }
        }
    }
    true
}

/// FNV-1a, for boundaries.
pub(super) fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}
