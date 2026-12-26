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
use quatrelle_model::{EmailAddress, Flags, MessageKey, Sensitivity, Summary};
use serde::{Deserialize, Serialize};

mod attachments;
mod files;
mod hidden;
mod html;
mod outgoing;
mod reply;
pub mod smime;
mod subject;
pub use smime::pgp;
mod trackers;
pub use attachments::pdf;
pub use attachments::uuencode::{UuFile, files as uuencoded_files};
pub use attachments::{
    AttachmentInfo, AttachmentKind, HtmlRefs, INDEX_RULE, IndexDoc, MAX_INDEX_CHARS, MAX_WANTED, MOST_PENDING_FILES, PendingFile, Tnef, TnefBody,
    TnefFile, attachment_data, attachment_data_moved, attachment_out, attachment_text, attachments_data, attachments_moved, attachments_out,
    byte_code_page, craft_app_for, data_url, decode_code_page, decompress_rtf, draft_carries_files, index_doc, is_outlook_message_file,
    is_protected_file, kind_of, known_code_page, parse_text_first, part_name, quoted_pictures, quoted_pictures_given, read_tnef, rtf_body,
    rtf_wraps_html, text_first, text_preview_kind, unsupported_code_page, utf16_code_page,
};
pub use attachments::{DeliveryReport, MAX_IDS, MAX_REPORTED, Reported, delivery_report};
pub use attachments::{DeliveryReport, MAX_REPORTED, Reported, delivery_report};
pub use attachments::{FILES_RULE, FileText, FilesText, MAX_FILES_SOURCE, files_text};
pub use attachments::{FileSizes, Files, file_sizes, files_by};
#[doc(hidden)]
pub use attachments::{IndexStats, index_doc_stats};
pub use attachments::{MAX_KIND_PART, MeetingMail, Report, meeting_mail, message_kind, report_of_status};
pub use attachments::{SentSays, note_delivery_receipt, read_receipt, sender_unconfirmed, sent_says};
use attachments::{attached, body_html, body_text, dmarc_failed, files_of, has_real_attachments, header_raw, html_is_real};
use files::attachment_name;
pub use files::{OpenRisk, mime_from_name, open_risk, runs_code, sanitize_filename, title_filename};
pub use hidden::{HIDDEN_WORDS_MIN, hidden_text, without_hidden};
use html::*;
pub use html::*;
pub use outgoing::*;
use outgoing::{b_addr, b_list, fnv};
pub use reply::{
    BlockLink, DraftOptions, LINK_HEADER, LINKS_CLASS, LinkHeader, LinkWords, MAX_LINK_HEADERS, OPTIONS_HEADER, QUOTE_CLASS, QUOTE_SIGN, QuoteWords,
    ReplyMode, SIGNATURE_CLASS, SOURCE_HEADER, SetOff, draft_copy, draft_options, insert_links, link_headers, links_block, quote_sign, quoted_body,
    quoted_part, reply, reply_doc, reply_head_doc, sending_options, split_marked, with_draft_options, with_link_headers, written_properties,
};
use reply::{expires_of, forward_of, sensitivity_of};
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
        marked_junk: marked_junk(m),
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
        sensitivity: sensitivity_of(m),
        expires: expires_of(m),
        voting: Vec::new(),
        voted: String::new(),
        vote: String::new(),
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

/// Whether the receiving server's junk filter says the message is junk, in the fields SpamAssassin
/// and those that follow it write (`X-Spam-Flag: YES`, `X-Spam-Status: Yes, score=…`:
/// <https://spamassassin.apache.org/full/4.0.x/doc/Mail_SpamAssassin_Conf.html>). A sender who
/// writes them harms only their own mail.
fn marked_junk(m: &Message<'_>) -> bool {
    ["X-Spam-Flag", "X-Spam-Status"].iter().any(|name| {
        header_raw(m.root(), name).is_some_and(|v| {
            let first = v.trim_start().split(|c: char| !c.is_ascii_alphabetic()).next().unwrap_or_default();
            first.eq_ignore_ascii_case("yes")
        })
    })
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
    /// How its sender asked for it to be treated ([`Summary::sensitivity`]).
    #[serde(default, skip_serializing_if = "Sensitivity::is_normal")]
    pub sensitivity: Sensitivity,
    /// Until when it's worth reading ([`Summary::expires`]; 0: always).
    #[serde(default, skip_serializing_if = "is_never")]
    pub expires: i64,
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

fn is_never(t: &i64) -> bool {
    *t == 0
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
        sensitivity: sensitivity_of(&m),
        expires: expires_of(&m),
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
