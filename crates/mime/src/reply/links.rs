// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Files of the user's Nextcloud sent as public links: how a draft's copy keeps each link (one
//! [`LINK_HEADER`] per link, written only in a draft's copy, never in mail sent), and the block
//! that tells the people it goes to about them, written into the message's text and HTML when it
//! is sent.
//!
//! A draft comes from the mail server, so its headers are hostile: [`link_headers`] keeps at most
//! [`MAX_LINK_HEADERS`] of them, each one bounded and checked field by field (the token, the
//! path, the name, the server's origin), and counts the ones it refuses. A link's password is
//! never in either.

use quatrelle_model::job::cloud::{valid_date, valid_share_token};
use quatrelle_model::valid_nextcloud_base;

use super::*;

/// The header a draft's copy keeps a Nextcloud link in, one per link: the standard base64 of the
/// compact JSON of a [`LinkHeader`], folded at 76 columns. Never in mail sent.
pub const LINK_HEADER: &str = "X-Quatrelle-Nextcloud-Link";

/// The class of the `<div>` the block of links goes out in ([`links_block`]).
pub const LINKS_CLASS: &str = "quatrelle-links";

/// The most links a draft's copy keeps (the rest are refused).
pub const MAX_LINK_HEADERS: usize = 20;

/// The longest JSON of a link, once its base64 is undone.
const LINK_JSON_MAX: usize = 8 << 10;
/// The longest value of a link's header as written: its base64, folding and all.
const LINK_FIELD_MAX: usize = 16 << 10;
/// The longest path of a file kept, in bytes.
const PATH_MAX: usize = 4_096;
/// The longest name of a file, in bytes.
const NAME_MAX: usize = 255;
/// The longest account id kept.
const ACCOUNT_MAX: usize = 1_024;
/// How wide a header's lines are written.
const FOLD_AT: usize = 76;

/// A link as a draft's copy keeps it: the account and the Nextcloud (its origin) that made it,
/// the share's id and token, the file's path from the user's root and its name, and its size.
/// Never its password, nor its full address (made again from the server configured).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkHeader {
    pub account: String,
    /// `https://host[:port]`.
    pub origin: String,
    pub id: u64,
    pub token: String,
    /// `/Plans/site.pdf`.
    pub path: String,
    pub name: String,
    pub size: Option<u64>,
}

/// `raw` (a draft's copy, as [`draft_copy`] writes it) with one [`LINK_HEADER`] per link (at most
/// [`MAX_LINK_HEADERS`]), before its blank line. `raw` as it was when it has no blank line.
pub fn with_link_headers(raw: Vec<u8>, links: &[LinkHeader]) -> Vec<u8> {
    if links.is_empty() {
        return raw;
    }
    let Some(end) = header_end(&raw).map(|r| r.start) else { return raw };
    let mut head = String::new();
    for l in links.iter().take(MAX_LINK_HEADERS) {
        let Ok(json) = serde_json::to_string(l) else { continue };
        folded_field(&mut head, LINK_HEADER, &encodify::base64::STANDARD.encode(json));
    }
    let mut out = Vec::with_capacity(raw.len().saturating_add(head.len()));
    out.extend_from_slice(raw.get(..end).unwrap_or_default());
    out.extend_from_slice(head.as_bytes());
    out.extend_from_slice(raw.get(end..).unwrap_or_default());
    out
}

/// A field `name` with `value` (base64: ASCII, no space), its lines at most
/// [`FOLD_AT`] long, each one after the first starting with a space.
pub(super) fn folded_field(out: &mut String, name: &str, value: &str) {
    out.push_str(name);
    out.push_str(": ");
    let mut room = FOLD_AT.saturating_sub(name.len() + 2).max(1);
    let mut rest = value;
    while !rest.is_empty() {
        let cut = room.min(rest.len());
        let (line, after) = rest.split_at_checked(cut).unwrap_or((rest, ""));
        out.push_str(line);
        rest = after;
        if !rest.is_empty() {
            out.push_str("\r\n ");
            room = FOLD_AT - 1;
        }
    }
    out.push_str("\r\n");
}

/// The links a draft's copy carries ([`with_link_headers`]), in their order, and how many of its
/// [`LINK_HEADER`]s were refused: past [`MAX_LINK_HEADERS`], not base64 of a link's JSON, too
/// long, or a field that fails its rule ([`valid_link`]). Only the header is read.
pub fn link_headers(raw: &[u8]) -> (Vec<LinkHeader>, usize) {
    let head = header_end(raw).and_then(|r| raw.get(..r.end)).unwrap_or(raw);
    let Some(m) = MessageParser::default().parse(head) else { return (Vec::new(), 0) };
    let (mut kept, mut refused) = (Vec::new(), 0usize);
    for (n, h) in m.root().headers().all(LINK_HEADER).enumerate() {
        match (n < MAX_LINK_HEADERS).then(|| read_link(h.raw_value())).flatten() {
            Some(l) => kept.push(l),
            None => refused = refused.saturating_add(1),
        }
    }
    (kept, refused)
}

/// One [`LINK_HEADER`]'s value read back, when it is a valid link's.
fn read_link(value: &[u8]) -> Option<LinkHeader> {
    if value.len() > LINK_FIELD_MAX {
        return None;
    }
    let b64: Vec<u8> = value.iter().copied().filter(|b| !b.is_ascii_whitespace()).collect();
    let json = encodify::base64::STANDARD.decode(&b64).ok()?;
    if json.len() > LINK_JSON_MAX {
        return None;
    }
    let l: LinkHeader = serde_json::from_slice(&json).ok()?;
    valid_link(&l).then_some(l)
}

/// Whether a link read from a draft keeps to the rules: an account named; the server's origin
/// `https://host[:port]` and nothing else; a share's token; a path from the root (`/a/b.pdf`) with
/// no empty, `.` or `..` part, no control character or `\`, at most [`PATH_MAX`] bytes; a name of
/// one to [`NAME_MAX`] bytes with no control character, `/` or `\`.
fn valid_link(l: &LinkHeader) -> bool {
    let account = !l.account.is_empty() && l.account.len() <= ACCOUNT_MAX && !l.account.chars().any(char::is_control);
    let name = !l.name.is_empty() && l.name.len() <= NAME_MAX && !l.name.chars().any(|c| c.is_control() || c == '/' || c == '\\');
    account && name && valid_origin(&l.origin) && valid_share_token(&l.token) && valid_path(&l.path)
}

/// Whether `o` is a server's origin, `https://host[:port]`, with no path, credentials, query or
/// trailing slash.
fn valid_origin(o: &str) -> bool {
    valid_nextcloud_base(o).is_some_and(|b| b.eq_ignore_ascii_case(o) && b.strip_prefix("https://").is_some_and(|h| !h.contains('/')))
}

/// Whether `p` is a file's path from the user's root ([`valid_link`]).
fn valid_path(p: &str) -> bool {
    let Some(rest) = p.strip_prefix('/') else { return false };
    p.len() <= PATH_MAX && !p.chars().any(|c| c.is_control() || c == '\\') && rest.split('/').all(|s| !s.is_empty() && s != "." && s != "..")
}

/// The words the block of links is written with, in the language of the message (the
/// interface's: the app fills them from its catalogs). English by default.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkWords {
    /// Above the links.
    pub title: String,
    /// The link lets those who have it change the file.
    pub editable: String,
    /// The link asks for a password (never written).
    pub protected: String,
    /// The link's last day, from `{date}`.
    pub expires: String,
    /// A day written out, from `{day}`, `{month}` and `{year}` (in figures).
    pub date: String,
    /// The folder of the user's Nextcloud big files are put up in.
    pub folder: String,
    /// Kilobytes, after a number.
    pub kb: String,
    /// Megabytes, after a number.
    pub mb: String,
}

impl Default for LinkWords {
    fn default() -> Self {
        LinkWords {
            title: "Files shared as links:".into(),
            editable: "can be edited".into(),
            protected: "protected by a password".into(),
            expires: "link ends on {date}".into(),
            date: "{day}/{month}/{year}".into(),
            folder: "Sent attachments".into(),
            kb: "KB".into(),
            mb: "MB".into(),
        }
    }
}

/// A link as the block tells of it: the file's name and size, the link's address (made from the
/// server configured and its token), and what the link lets do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlockLink {
    pub name: String,
    pub size: Option<u64>,
    pub url: String,
    pub editable: bool,
    /// The last day (`YYYY-MM-DD`).
    pub expires: Option<String>,
    /// It asks for a password (which the block never holds).
    pub protected: bool,
}

/// The block of links (at most [`MAX_LINK_HEADERS`]), as text and as HTML: a title, then a line
/// per link, its name (in HTML the only thing linked, escaped), its size and its address (in
/// text), then what the link lets do. No picture. Both empty when there's no link.
pub fn links_block(links: &[BlockLink], words: &LinkWords) -> (String, String) {
    if links.is_empty() {
        return (String::new(), String::new());
    }
    let mut text = clean(&words.title, usize::MAX);
    let mut html = format!("<div class=\"{LINKS_CLASS}\">\n<div><b>{}</b></div>\n", html_escape(&clean(&words.title, usize::MAX)));
    for l in links.iter().take(MAX_LINK_HEADERS) {
        let name = clean(&l.name, NAME_MAX);
        let url = clean(&l.url, PATH_MAX);
        let size = l.size.map(|s| size_text(s, words));
        let notes = notes(l, words);
        text.push('\n');
        text.push_str(&name);
        if let Some(s) = &size {
            text.push_str(&format!(" ({s})"));
        }
        text.push_str(&format!(": {url}"));
        if !notes.is_empty() {
            text.push_str(&format!("\n    {notes}"));
        }
        html.push_str("<div>");
        if is_web(&url) {
            html.push_str(&format!("<a href=\"{}\">{}</a>", html_escape(&url), html_escape(&name)));
        } else {
            html.push_str(&format!("{}: {}", html_escape(&name), html_escape(&url)));
        }
        if let Some(s) = &size {
            html.push_str(&format!(" ({})", html_escape(s)));
        }
        if !notes.is_empty() {
            html.push_str(&format!("<br>{}", html_escape(&notes)));
        }
        html.push_str("</div>\n");
    }
    html.push_str("</div>\n");
    (text, html)
}

/// What a link lets do, in words: editable, its last day, a password.
fn notes(l: &BlockLink, words: &LinkWords) -> String {
    let mut out: Vec<String> = Vec::new();
    if l.editable {
        out.push(clean(&words.editable, usize::MAX));
    }
    if let Some(day) = l.expires.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
        let written = match day.split('-').collect::<Vec<_>>().as_slice() {
            [y, m, d] if valid_date(day) => words.date.replace("{day}", d).replace("{month}", m).replace("{year}", y),
            _ => day.to_string(),
        };
        out.push(clean(&words.expires.replace("{date}", &written), usize::MAX));
    }
    if l.protected {
        out.push(clean(&words.protected, usize::MAX));
    }
    out.join(" · ")
}

/// A size in kilobytes (whole) or megabytes (to a tenth).
fn size_text(bytes: u64, words: &LinkWords) -> String {
    const K: u64 = 1 << 10;
    const M: u64 = 1 << 20;
    if bytes < M {
        let kb = bytes.saturating_add(K / 2) / K;
        format!("{} {}", kb.max(u64::from(bytes > 0)), words.kb)
    } else {
        let tenths = bytes.saturating_mul(10).saturating_add(M / 2) / M;
        if tenths < 1_000 { format!("{}.{} {}", tenths / 10, tenths % 10, words.mb) } else { format!("{} {}", tenths / 10, words.mb) }
    }
}

/// Whether `url` is a web address the block may link (`https://`, nothing that ends an
/// attribute or a line).
fn is_web(url: &str) -> bool {
    url.get(..8).is_some_and(|s| s.eq_ignore_ascii_case("https://")) && !url.chars().any(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>'))
}

/// `s` on one line, as it may be shown: no control character nor one that turns the text's
/// direction, at most `max` bytes (cut on a character).
fn clean(s: &str, max: usize) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}') {
            continue;
        }
        if out.len().saturating_add(c.len_utf8()) > max {
            break;
        }
        out.push(c);
    }
    out
}

/// `text` and `html` (a message's bodies, as written) with `block` ([`links_block`]) after what
/// the user wrote: before the signature (its `-- ` line in text, its [`SIGNATURE_CLASS`] in HTML)
/// or, with none, before the original under a reply (its rule, or its [`QUOTE_CLASS`] in HTML);
/// else at the end (in HTML, before `</body>`). Both as they were when the block is empty.
pub fn insert_links(text: &str, html: Option<&str>, block: &(String, String)) -> (String, Option<String>) {
    if block.0.is_empty() && block.1.is_empty() {
        return (text.to_string(), html.map(str::to_string));
    }
    let text = text_with_block(text, &block.0);
    let html = html.map(|h| html_with_block(h, &block.1));
    (text, html)
}

fn text_with_block(text: &str, block: &str) -> String {
    let mut at = 0usize;
    for line in text.split_inclusive('\n') {
        let l = line.trim_end_matches(['\r', '\n']);
        if l == "-- " || l == crate::markup::RULE {
            let before = text.get(..at).unwrap_or_default().trim_end();
            let after = text.get(at..).unwrap_or_default();
            return if before.is_empty() { format!("{block}\n\n{after}") } else { format!("{before}\n\n{block}\n\n{after}") };
        }
        at = at.saturating_add(line.len());
    }
    let before = text.trim_end();
    if before.is_empty() { block.to_string() } else { format!("{before}\n\n{block}") }
}

fn html_with_block(html: &str, block: &str) -> String {
    let marks = [format!("<div class=\"{SIGNATURE_CLASS}\">"), crate::rich::RULE_HTML.to_string(), format!("<div class=\"{QUOTE_CLASS}\">")];
    let at = marks.iter().filter_map(|m| html.find(m.as_str())).min().or_else(|| html.to_ascii_lowercase().rfind("</body>")).unwrap_or(html.len());
    let (before, after) = html.split_at_checked(at).unwrap_or((html, ""));
    format!("{before}{block}{after}")
}

#[cfg(test)]
mod tests;
