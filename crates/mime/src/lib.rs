// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Quatrelle MIME handling.
//!
//! * [`summary_from_header`] turns a header block (what sync downloads for every message) into
//!   the message-list [`Summary`].
//! * [`parse`] turns a full message into what the reading pane shows: text (HTML converted to
//!   plain text, so no remote content is ever loaded), the attachment list, and the header
//!   fields needed for replies.
//! * [`build`] serialises a [`Draft`] to RFC 5322 bytes; [`reply`] and [`forward`] prepare drafts
//!   from a message.
//!
//! Parsing uses `mail-parser`, which never panics on malformed input; HTML conversion is
//! additionally fenced with `catch_unwind` and size caps, since mail is hostile input.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod css;
use html::fonts;
pub mod layout;
use html::links;
pub use layout::{Pasted, PastedTable, TABLE_CLASS, TABLE_CODE_MAX, pasted_tables};
pub use links::{find_links, link_written_addresses, share_link, share_parts, share_runs_code};
pub mod markup;
pub mod office;
pub mod rich;

use mail_builder::MessageBuilder;
use mail_builder::headers::content_type::ContentType;
use mail_builder::mime::MimePart;
use mail_parser::{AddressList, Charset, Message, MessageParser, PartKind, TextList};
use quatrelle_model::dates::Clock;
use quatrelle_model::thread::norm_id;
use quatrelle_model::{EmailAddress, Flags, MessageKey, Summary};
use serde::{Deserialize, Serialize};

mod attachments;
mod files;
mod hidden;
mod html;
mod photos;
mod reply;
pub mod smime;
mod subject;
pub use smime::pgp;
mod trackers;
pub use attachments::uuencode::{UuFile, files as uuencoded_files};
pub use attachments::{
    AttachmentInfo, AttachmentKind, HtmlRefs, IndexDoc, MAX_INDEX_CHARS, MAX_WANTED, MOST_PENDING_FILES, PendingFile, Tnef, TnefBody, TnefFile,
    attachment_data, attachment_data_moved, attachment_out, attachment_text, attachments_data, attachments_moved, byte_code_page, craft_app_for,
    decode_code_page, decompress_rtf, draft_carries_files, index_doc, is_outlook_message_file, is_protected_file, kind_of, known_code_page,
    parse_text_first, part_name, quoted_pictures, quoted_pictures_given, read_tnef, rtf_body, rtf_wraps_html, text_first, text_preview_kind,
    unsupported_code_page, utf16_code_page,
};
#[doc(hidden)]
pub use attachments::{IndexStats, index_doc_stats};
pub use attachments::{MAX_KIND_PART, MeetingMail, Report, meeting_mail, message_kind, report_of_status};
use attachments::{attached, body_html, body_text, dmarc_failed, files_of, has_real_attachments, header_raw, html_is_real};
use files::attachment_name;
pub use files::{OpenRisk, mime_from_name, open_risk, runs_code, sanitize_filename, title_filename};
pub use hidden::{HIDDEN_WORDS_MIN, hidden_text};
use html::*;
pub use html::*;
pub use photos::without_location;
use reply::forward_of;
pub use reply::{
    BlockLink, LINK_HEADER, LINKS_CLASS, LinkHeader, LinkWords, MAX_LINK_HEADERS, QUOTE_CLASS, QuoteWords, ReplyMode, SIGNATURE_CLASS, SOURCE_HEADER,
    draft_copy, insert_links, link_headers, links_block, quoted_body, quoted_part, reply, reply_doc, reply_head_doc, sending_options, split_marked,
    with_link_headers,
};
pub use subject::{SUBJECT_MAX, clean_subject, header_end, is_copy_of, same_but_subject, same_source, with_subject, written_message_id};
pub use trackers::{Trackers, clean_link, link_destination, trackers, tracks_click};

/// `bytes` read in the character set `charset` names (`iso-8859-1`, `shift_jis`), when it's one
/// known: for showing a source's text that isn't UTF-8 (View message source, issue #27).
pub fn decode_in(charset: &str, bytes: &[u8]) -> Option<String> {
    Charset::from_label(charset.trim().as_bytes()).map(|c| c.decode(bytes).into_owned())
}

/// Longest preview kept in a summary, in characters.
pub const PREVIEW_CHARS: usize = 200;
/// HTML larger than this, in characters, is cut before conversion (the rest is rarely more than
/// markup): a message's, and the clipboard's before it's pasted.
pub const HTML_MAX: usize = 4 << 20;

fn addrs(a: Option<AddressList<'_>>) -> Vec<EmailAddress> {
    a.map(|a| a.mailboxes().filter_map(|x| x.address().map(|e| EmailAddress::new(x.name().unwrap_or_default().trim(), e.trim()))).collect())
        .unwrap_or_default()
}

/// Like [`addrs`], a name alone stays too (an empty `email`: not known yet); one with neither is dropped.
fn addrs_with_names(a: Option<AddressList<'_>>) -> Vec<EmailAddress> {
    a.map(|a| {
        a.mailboxes()
            .map(|x| EmailAddress::new(x.name().unwrap_or_default().trim(), x.address().unwrap_or_default().trim()))
            .filter(|x| !x.name.is_empty() || !x.email.is_empty())
            .collect()
    })
    .unwrap_or_default()
}

fn ids(v: Option<TextList<'_>>) -> Vec<String> {
    v.iter().flat_map(|l| l.iter()).map(norm_id).filter(|s| !s.is_empty()).collect()
}

/// Whether a part is HTML (not text standing in for it).
fn is_html(p: &mail_parser::MessagePart<'_>) -> bool {
    matches!(p.kind(), PartKind::Html)
}

/// Collapse whitespace and skip quoted lines and signatures, for the one-line preview.
pub fn preview(text: &str) -> String {
    let mut out = String::with_capacity(PREVIEW_CHARS + 8);
    let mut n = 0usize;
    for line in text.lines() {
        let t = line.trim();
        if t == "--" || t == "-- " {
            break;
        }
        if t.starts_with('>') || t.is_empty() {
            continue;
        }
        for w in t.split_whitespace() {
            if n > 0 {
                out.push(' ');
                n += 1;
            }
            for c in w.chars() {
                if n >= PREVIEW_CHARS {
                    out.push('…');
                    return out;
                }
                out.push(c);
                n += 1;
            }
        }
    }
    out
}

/// Build a summary from a message's header (or its whole source). `fallback_date` is the
/// server's INTERNALDATE (when it received the message), used when the `Date` header is
/// missing or unparseable, and kept as `received`.
pub fn summary_from_header(raw: &[u8], key: MessageKey, flags: Flags, size: u32, fallback_date: i64) -> Summary {
    let Some(m) = MessageParser::default().parse(raw) else {
        return Summary { key, flags, size, date: fallback_date, received: fallback_date, subject: String::new(), ..Default::default() };
    };
    summary_from_message(&m, key, flags, size, fallback_date)
}

fn summary_from_message(m: &Message<'_>, key: MessageKey, flags: Flags, size: u32, fallback_date: i64) -> Summary {
    let from = addrs(m.from()).into_iter().next().or_else(|| addrs(m.sender()).into_iter().next()).unwrap_or_default();
    let date = m.date().map(|d| d.to_timestamp()).filter(|t| *t > 0).unwrap_or(fallback_date);
    let content_type_multipart_mixed = m
        .root_part()
        .content_type()
        .is_some_and(|c| c.ctype().eq_ignore_ascii_case("multipart") && c.subtype().is_some_and(|s| s.eq_ignore_ascii_case("mixed")));
    let has_attachments =
        has_real_attachments(m) || (files_of(m.root()).next().is_none() && content_type_multipart_mixed && m.text_body().next().is_none());
    // Mail in HTML only: its text as the reading pane's plain text makes it (mail-parser's own
    // runs one table cell into the next: "BANNERFirst block", issue #41), from its start.
    let html_only = m.text_body().next().is_some_and(|p| is_html(&p));
    let preview = match body_html(m.root(), 0).filter(|_| html_only) {
        Some(h) => html::html_preview(&h),
        // Files written into it (uuencode) aren't its words.
        None => preview(&attachments::uuencode::without(&body_text(m.root(), 0).unwrap_or_default())),
    };
    Summary {
        key,
        message_id: m.message_id().map(norm_id).unwrap_or_default(),
        in_reply_to: ids(m.in_reply_to()).into_iter().next().unwrap_or_default(),
        references: ids(m.references()),
        subject: m.subject().unwrap_or_default().trim().to_string(),
        from,
        to: addrs(m.to()),
        cc: addrs(m.cc()),
        date,
        // What every server gives here is when it received the message.
        received: fallback_date,
        size,
        flags,
        has_attachments,
        preview,
        modseq: 0,
        bulk: is_bulk(m),
        list_id: list_id(m),
        smime: m.root_part().content_type().map_or(quatrelle_model::Smime::None, |c| {
            quatrelle_model::Smime::from_content_type(
                c.ctype(),
                c.subtype().unwrap_or_default(),
                c.attribute("protocol"),
                c.attribute("smime-type"),
                c.attribute("name"),
            )
        }),
        importance: importance(m),
        voting: Vec::new(),
        voted: String::new(),
        forward_of: forward_of(m),
        kind: attachments::from_header(m),
        // Set from the source when it came ([`Session::mentioned_arrived`]), not from the header.
        mentioned: false,
    }
}

/// The list a message came through, as its `List-Id` says (RFC 2919), on one line: at most
/// [`LIST_ID_MAX`] characters of it (a hostile header's length aside).
fn list_id(m: &Message<'_>) -> String {
    let v = header_raw(m.root(), "List-Id").unwrap_or_default();
    v.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(LIST_ID_MAX).collect()
}

/// The most of a `List-Id` kept (RFC 2919's list id is at most 255 characters, a name before it).
const LIST_ID_MAX: usize = 400;

/// How important the sender marked a message: 1 high, -1 low, 0 normal. `Importance` (RFC 2156),
/// else the de-facto `X-Priority` (1–2 high, 4–5 low), else `Priority` (urgent, non-urgent).
pub(crate) fn importance(m: &Message<'_>) -> i8 {
    let h = |name: &str| header_raw(m.root(), name).map(|v| v.trim().to_ascii_lowercase()).unwrap_or_default();
    match h("Importance").as_str() {
        "high" => return 1,
        "low" => return -1,
        "normal" => return 0,
        _ => {}
    }
    match h("X-Priority").chars().find(char::is_ascii_digit) {
        Some('1' | '2') => return 1,
        Some('4' | '5') => return -1,
        Some(_) => return 0,
        None => {}
    }
    match h("Priority").as_str() {
        "urgent" => 1,
        "non-urgent" => -1,
        _ => 0,
    }
}

/// Mail sent in bulk: lists, newsletters, notifications (RFC 2369 `List-*`, RFC 2919 `List-Id`,
/// RFC 3834 `Auto-Submitted`, the de-facto `Precedence: bulk|list|junk`, and no-reply senders),
/// and reports (RFC 6522 `multipart/report`: delivery reports, receipts), automatic whether or not
/// they say `Auto-Submitted`.
fn is_bulk(m: &Message<'_>) -> bool {
    let has = |name: &str| header_raw(m.root(), name).is_some_and(|v| !v.trim().is_empty());
    let precedence = header_raw(m.root(), "Precedence").map(|v| v.trim().to_ascii_lowercase()).unwrap_or_default();
    let auto = header_raw(m.root(), "Auto-Submitted").map(|v| v.trim().to_ascii_lowercase()).unwrap_or_default();
    let from = m.from().and_then(|a| a.first()).and_then(|a| a.address()).unwrap_or_default().to_ascii_lowercase();
    has("List-Id")
        || has("List-Unsubscribe")
        || matches!(precedence.as_str(), "bulk" | "list" | "junk")
        || (!auto.is_empty() && auto != "no")
        || from.starts_with("noreply@")
        || from.starts_with("no-reply@")
        || from.starts_with("donotreply@")
        || attachments::is_report(m)
}

/// A message ready for the reading pane.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Parsed {
    pub subject: String,
    pub from: EmailAddress,
    pub reply_to: Vec<EmailAddress>,
    pub to: Vec<EmailAddress>,
    pub cc: Vec<EmailAddress>,
    /// A sent or draft copy's Bcc.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bcc: Vec<EmailAddress>,
    pub date: i64,
    pub message_id: String,
    #[serde(default)]
    pub in_reply_to: String,
    pub references: Vec<String>,
    /// The body as plain text (from the text part, or converted from HTML).
    pub text: String,
    /// Whether the original had an HTML body (shown converted).
    pub had_html: bool,
    /// The HTML body, formatted (empty for plain-text mail).
    #[serde(default)]
    pub rich: RichText,
    /// The HTML body's columns, for mail laid out with tables (empty otherwise: `rich` flows).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layout: Vec<layout::Block>,
    /// Every picture the HTML body shows (`cid:` and web addresses).
    #[serde(default)]
    pub images: Vec<String>,
    pub attachments: Vec<AttachmentInfo>,
    /// Text the HTML body hides from its reader, when there's a lot of it ([`hidden_text`]), and
    /// how many words.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hidden_text: String,
    #[serde(default, skip_serializing_if = "is_none")]
    pub hidden_words: usize,
    /// Tracking pictures and links that report clicks, in the HTML body.
    #[serde(default, skip_serializing_if = "Trackers::is_empty")]
    pub trackers: Trackers,
    /// `List-Unsubscribe` target, when the sender offers one.
    pub unsubscribe: Option<String>,
    /// Sent in bulk (a list, a newsletter, an automatic message), as [`Summary::bulk`] says,
    /// from this message's own header: whatever account it came through.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bulk: bool,
    /// The receiving server wrote that the message failed its sender's domain's check
    /// (`dmarc=fail` in an `Authentication-Results` field): who it says it's from isn't
    /// confirmed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dmarc_failed: bool,
}

/// A run of text in a rich (HTML) message, with its formatting.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub text: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bold: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub italic: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub strike: bool,
    /// Underlined (`<u>`, `<ins>`, `text-decoration: underline`); a link is drawn as a link
    /// whether or not its style says so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub underline: bool,
    /// Code or preformatted text (shown in a monospace font).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub code: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    /// A picture (`src`: `cid:…` for one in the message, `https:` for one on the web); the text
    /// is its description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// Part of a heading (`1` for `<h1>` … `6`), shown larger.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub heading: u8,
    /// The text's colour and its background (a highlight), as the message set them (`style`,
    /// `<font color>`, `<style>` rules). The reader adjusts them so the text stays readable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<[u8; 3]>,
    /// Its size in points and its typeface, as the message set them (`font-size`, `font-family`,
    /// `<font size face>`, `<style>` rules): a signature in 10-point Arial reads as Outlook
    /// shows it. `None`: the reader's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    /// A picture's size as the message sets it (issue #10).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_size: Option<ImageSize>,
    /// A line across the message, alone on its line, its text empty: an `<hr>`, or the top
    /// border Outlook draws over each message a reply quotes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rule: bool,
}

fn is_none(v: &usize) -> bool {
    *v == 0
}

fn is_zero(v: &u8) -> bool {
    *v == 0
}

/// Lines of a rich message, each a list of spans.
pub type RichText = Vec<Vec<Span>>;

/// Parse a full message for display. `None` only for input that isn't a message at all.
pub fn parse(raw: &[u8]) -> Option<Parsed> {
    parse_as(raw, addrs)
}

/// [`parse`], reading the sender's and the recipients' addresses with `read` (see [`parse_text_first`]).
fn parse_as(raw: &[u8], read: fn(Option<AddressList<'_>>) -> Vec<EmailAddress>) -> Option<Parsed> {
    let m = MessageParser::default().parse(raw)?;
    // mail-parser lists text parts among the HTML bodies too (converted); only real HTML counts.
    let real_html = html_is_real(m.root());
    // A `winmail.dat` gives its files, and its rich body when the message has no HTML (issue #18).
    let (attached, tnef_body) = attached(&m);
    let tnef_html = match &tnef_body {
        TnefBody::Html(h) if !real_html => Some(h.as_str()),
        _ => None,
    };
    let html = body_html(m.root(), 0).filter(|_| real_html).or(tnef_html.map(std::borrow::Cow::Borrowed));
    // The pictures as shown, and those of them that report back: asked of each of their tags in
    // the message as it came and once its style sheet is written on its elements, and of each box
    // they're behind (`html::Pictures`).
    let links = html.as_ref().map_or(0, |h| trackers::tracking_links(h));
    let mut pictures = html::Pictures::default();
    let mut hidden = None;
    let (rich, layout) = match &html {
        Some(raw) => {
            // Style sheet rules as inline styles, so cells keep their colours and titles their size.
            let h = layout::inline_css(raw);
            hidden = hidden_text(&h);
            let (layout, behind) = layout::laid_out(&h);
            // A pixel sized or hidden by a class is one too; and as it came, since writing the
            // sheet on a picture keeps one value of each property and drops the tag's
            // `!important` (`width:1px !important; width:300px`).
            pictures.read(&h, true);
            if h.as_str() != raw.as_ref() {
                pictures.read(raw, false);
            }
            // Pictures behind boxes are shown, or held back, like the others.
            pictures.behind(layout::background_pictures(&layout), behind);
            (html_to_rich(&h), layout)
        }
        None => (Vec::new(), Vec::new()),
    };
    let tracking = Trackers { pictures: pictures.trackers(), links };
    let images = pictures.images;
    let (text, had_html) = match (m.text_body().next().is_some(), body_text(m.root(), 0), body_html(m.root(), 0)) {
        _ if let Some(h) = tnef_html => (html_to_text(h), true),
        // Prefer the HTML version when the text part is an auto-generated stub.
        (_, Some(t), Some(h)) if t.trim().is_empty() => (html_to_text(&h), true),
        (true, Some(t), _) if !m.text_body().next().is_some_and(|p| is_html(&p)) => (tidy_text(&attachments::uuencode::without(&t)), real_html),
        // Files written with uuencode are looked for in plain text parts only: an HTML part's
        // text keeps every line its sender wrote.
        (_, _, Some(h)) => (html_to_text(&h), true),
        (_, Some(t), None) => (tidy_text(&attachments::uuencode::without(&t)), false),
        _ => (String::new(), false),
    };
    // Plain text Outlook wrapped, when the message has none of its own.
    let text = match &tnef_body {
        TnefBody::Text(t) if text.trim().is_empty() => tidy_text(t),
        _ => text,
    };
    let attachments = attached.into_iter().map(|a| a.info).collect();
    let unsubscribe = m.list_unsubscribe().and_then(|a| a.first()).and_then(|x| x.address()).map(|t| t.trim_matches(['<', '>']).to_string());
    Some(Parsed {
        subject: m.subject().unwrap_or_default().trim().to_string(),
        from: read(m.from()).into_iter().next().unwrap_or_default(),
        reply_to: read(m.reply_to()),
        to: read(m.to()),
        cc: read(m.cc()),
        bcc: read(m.bcc()),
        date: m.date().map(|d| d.to_timestamp()).unwrap_or(0),
        message_id: m.message_id().map(norm_id).unwrap_or_default(),
        in_reply_to: ids(m.in_reply_to()).into_iter().next().unwrap_or_default(),
        references: ids(m.references()),
        text,
        had_html,
        rich,
        layout,
        images,
        attachments,
        hidden_words: hidden.as_ref().map_or(0, |(_, n)| *n),
        hidden_text: hidden.map(|(t, _)| t).unwrap_or_default(),
        trackers: tracking,
        unsubscribe,
        bulk: is_bulk(&m),
        dmarc_failed: dmarc_failed(raw),
    })
}

/// A message's words for search: its text (HTML as text) and its files' names, as one text
/// ([`index_doc`], which never decodes the files themselves).
pub fn search_text(raw: &[u8]) -> String {
    index_doc(raw).joined()
}

/// The summary for a fully downloaded message (preview from the real body, HTML included).
pub fn summary_from_full(raw: &[u8], key: MessageKey, flags: Flags, size: u32, fallback_date: i64) -> Summary {
    let mut s = summary_from_header(raw, key, flags, size, fallback_date);
    if s.preview.is_empty()
        && let Some(p) = parse(raw)
    {
        s.preview = preview(&p.text);
    }
    s
}

/// A message's preview from its source, the one [`summary_from_full`] gives it: for a list row
/// that came without one. Much less than [`parse`] (which lays the message out).
pub fn preview_from_source(raw: &[u8]) -> String {
    summary_from_full(raw, MessageKey::default(), Flags::default(), 0, 0).preview
}

/// The HTML body as written, for a message that has one: its own, or the one Outlook wrapped in
/// a `winmail.dat` (issue #18).
pub fn html_body(raw: &[u8]) -> Option<String> {
    let m = MessageParser::default().parse(raw)?;
    if !html_is_real(m.root()) {
        return match attached(&m).1 {
            TnefBody::Html(h) => Some(h),
            _ => None,
        };
    }
    body_html(m.root(), 0).map(|h| h.into_owned())
}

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
    /// High (1) or low (-1) importance; 0 sends no header.
    #[serde(default)]
    pub importance: i8,
    /// Ask for a read receipt (RFC 8098 `Disposition-Notification-To`, to the sender).
    #[serde(default)]
    pub read_receipt: bool,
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

fn b_addr(a: &EmailAddress) -> mail_builder::headers::address::Address<'static> {
    if a.name.trim().is_empty() { a.email.clone().into() } else { (a.name.trim().to_string(), a.email.clone()).into() }
}

fn b_list(v: &[EmailAddress]) -> mail_builder::headers::address::Address<'static> {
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
    let root = match &d.html {
        None if files.is_empty() => text,
        None => multipart("multipart/mixed", 1, std::iter::once(text).chain(files).collect()),
        Some(html) => {
            // mixed( related( alternative(text, html), pictures… ), attachments… ): the pictures
            // belong with the HTML that shows them (RFC 2387), the files with the message.
            let alt = multipart("multipart/alternative", 3, vec![text, MimePart::new("text/html", html.as_str())]);
            let mut related = vec![alt];
            for p in &d.inline {
                let mime = if p.mime.is_empty() { mime_from_name(&p.name).to_string() } else { p.mime.clone() };
                // A named picture keeps its name (`filename=` and `name=`, as Outlook writes them),
                // so a saved copy or another client's list shows it: still inline, and not a file
                // while the HTML shows it.
                let part = match files::picture_name(&p.name, &mime) {
                    Some(name) => MimePart::new(ContentType::new(mime).attribute("name", name.clone()), p.data.as_slice())
                        .header("Content-Disposition", ContentType::new("inline").attribute("filename", name)),
                    None => MimePart::new(mime, p.data.as_slice()).inline(),
                };
                related.push(part.cid(p.cid.clone()));
            }
            let root = if related.len() == 1 { related.remove(0) } else { multipart("multipart/related", 2, related) };
            if files.is_empty() { root } else { multipart("multipart/mixed", 1, std::iter::once(root).chain(files).collect()) }
        }
    };
    b.body(root).write_to_vec().map_err(|e| e.to_string())
}

/// Longest `Content-ID` an attachment keeps, in bytes: its header line stays within RFC 5322's
/// 998 characters.
const MAX_CID: usize = 900;

/// The machine-readable part of a `multipart/report` (RFC 6522): a delivery status (RFC 3464),
/// a read receipt (RFC 8098) or a feedback report (RFC 5965).
pub const REPORT_STATUS: [&str; 3] = ["message/delivery-status", "message/disposition-notification", "message/feedback-report"];

/// Whether `data` is 7bit data as RFC 2045 §2.7 says: ASCII without NUL, CR and LF only together,
/// lines of at most 998 characters. A line that starts with `--` could close the message's
/// multipart early (RFC 2046 §5.1.1), so data with one isn't sent as it is either.
fn seven_bit(data: &[u8]) -> bool {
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
fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

/// A signature's HTML as text and styles: as [`pasted_html`] (its sizes and typefaces kept),
/// keeping the pictures it names by `cid:` (its own, kept with the account), each where a
/// [`rich::PICTURE`] stands.
pub fn signature_html(html: &str) -> (String, rich::Styles) {
    const MARK: char = '\u{E000}';
    // Sizes and typefaces come with the spans (`html_to_rich` reads them).
    let mut lines = html_to_rich(&word_paragraphs(html));
    let mut cids = Vec::new();
    for line in &mut lines {
        line.retain(|sp| sp.image.as_deref().is_none_or(|src| src.starts_with("cid:")));
        for sp in line.iter_mut() {
            if let Some(cid) = sp.image.take().and_then(|src| src.strip_prefix("cid:").map(str::to_string)) {
                cids.push(cid);
                sp.text = MARK.to_string();
            }
        }
    }
    let blank = |l: &Vec<Span>| l.iter().all(|sp| sp.text.trim().is_empty());
    while lines.last().is_some_and(blank) {
        lines.pop();
    }
    let first = lines.iter().position(|l| !blank(l)).unwrap_or(lines.len());
    lines.drain(..first);
    let (mut text, mut styles) = rich::from_rich(&lines);
    let marks: Vec<usize> = text.chars().enumerate().filter(|(_, c)| *c == MARK).map(|(i, _)| i).collect();
    text = text.replace(MARK, &rich::PICTURE.to_string());
    for (at, cid) in marks.into_iter().zip(cids) {
        styles.restyle(&text, at..at + 1, |s| rich::Style { picture: Some(cid.clone()), ..s.clone() });
    }
    (text, styles)
}

#[cfg(test)]
mod tests;
