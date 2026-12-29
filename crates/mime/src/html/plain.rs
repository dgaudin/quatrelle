// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! HTML mail as plain text: its words for a preview, its readable text, a short piece of it shown
//! as is (a MailTip), the web addresses it links to.

use super::*;

/// An HTML body's words for a preview, in reading order: each table cell after the one before
/// (raw mode: cells side by side came out interleaved line by line, "[[Picture ## Title 0]]"),
/// with no marks at all (no `[…]` around links and pictures, no `#` before titles, no `**`).
/// It is made for each message downloaded: raw mode lays out no columns.
pub(crate) fn html_to_words(html: &str) -> String {
    let html = flat_if_too_deep(html);
    let html = html.as_ref();
    let html = footers_last(html);
    let html = html.as_ref();
    let result = std::panic::catch_unwind(|| {
        html2text::config::with_decorator(html2text::render::TrivialDecorator::new()).raw_mode(true).string_from_read(html.as_bytes(), 400)
    });
    match result {
        Ok(Ok(s)) => as_text(&s),
        _ => String::new(),
    }
}

/// How much of an HTML body is read for its preview, in characters, from its `<body>`: a first
/// look, then more only when that holds too few words (the first look is what most need, and
/// reading costs in proportion to what is read, for each message downloaded).
const PREVIEW_READS: [usize; 2] = [16 * 1024, 64 * 1024];

/// HTML read for a short piece of text shown as is (a MailTip), in characters.
const TIP_HTML_MAX: usize = 16 * 1024;

/// An HTML body's preview ([`crate::preview`] of [`html_to_words`]): read from its `<body>`
/// (what comes before is styles and the like), a little first, more when that is too short;
/// without the pictures whose description only names them ([`names_itself`]: a row of spacers
/// read `spacer-FFFFFF spacer-FFFFFF…`).
pub(crate) fn html_preview(html: &str) -> String {
    // Where `<body` starts, in any case (an ASCII `<` starts a character).
    let from = html.as_bytes().windows(5).position(|w| w.eq_ignore_ascii_case(b"<body")).unwrap_or(0);
    let body = html.get(from..).unwrap_or(html);
    let mut out = String::new();
    for n in PREVIEW_READS {
        let cut = body.char_indices().nth(n).map(|(i, _)| i);
        let read = pictures::without_named_pictures(body.get(..cut.unwrap_or(body.len())).unwrap_or(body));
        out = crate::preview(&html_to_words(&read));
        if cut.is_none() || out.chars().count() >= crate::PREVIEW_CHARS {
            break;
        }
    }
    out
}

/// What the converter wrote, tidied ([`tidy_text`]) and without control characters: a link's address,
/// written whole as a footnote, can hold some, which a terminal takes for orders (RUSTSEC-2026-0736).
fn as_text(s: &str) -> String {
    let of_text = |c: char| !c.is_control() || matches!(c, '\n' | '\t');
    if s.chars().all(of_text) { tidy_text(s) } else { tidy_text(&s.chars().filter(|c| of_text(*c)).collect::<String>()) }
}

/// HTML → readable text. Never panics; returns an empty string when conversion fails.
pub fn html_to_text(html: &str) -> String {
    let html = match html.char_indices().nth(HTML_MAX) {
        Some((i, _)) => html.get(..i).unwrap_or(html),
        None => html,
    };
    let html = flat_if_too_deep(html);
    let html = html.as_ref();
    let html = footers_last(html);
    let html = html.as_ref();
    // Without table borders: mail lays itself out with tables, which came out boxed in `─` and
    // `│` rules (issue #41).
    let result = std::panic::catch_unwind(|| html2text::config::plain().no_table_borders().string_from_read(html.as_bytes(), 400));
    match result {
        Ok(Ok(s)) => as_text(&s),
        _ => String::new(),
    }
}

/// HTML → words for a short piece of text shown as is (a MailTip's automatic reply): no
/// Markdown decoration (`**` around bold words), no links as footnotes, bounded. Never panics;
/// returns an empty string when conversion fails.
pub fn html_to_plain(html: &str) -> String {
    html_to_plain_max(html, TIP_HTML_MAX)
}

/// [`html_to_plain`], reading `max` characters at most.
pub(crate) fn html_to_plain_max(html: &str, max: usize) -> String {
    let html = match html.char_indices().nth(max) {
        Some((i, _)) => html.get(..i).unwrap_or(html),
        None => html,
    };
    let html = flat_if_too_deep(html);
    let html = html.as_ref();
    let result = std::panic::catch_unwind(|| html2text::config::plain_no_decorate().string_from_read(html.as_bytes(), 400));
    match result {
        Ok(Ok(s)) => as_text(&s),
        _ => String::new(),
    }
}

/// The web addresses an HTML body links to (`href`), once each and in order: whole, however
/// long, where [`html_to_text`] keeps them as footnotes it wraps at its line width (a long Teams
/// join link came out cut). Only `http` and `https`; bounded in what it reads and returns.
pub fn html_links(html: &str) -> Vec<String> {
    let html = match html.char_indices().nth(HTML_MAX) {
        Some((i, _)) => html.get(..i).unwrap_or(html),
        None => html,
    };
    let lower = html.to_ascii_lowercase();
    let mut out: Vec<String> = Vec::new();
    let mut at = 0;
    while out.len() < 50 {
        let Some(rel) = lower.get(at..).and_then(|r| r.find("href")) else { break };
        let mut i = at + rel + 4;
        at = i;
        let rest = html.get(i..).unwrap_or("");
        let trimmed = rest.trim_start();
        let Some(after_eq) = trimmed.strip_prefix('=') else { continue };
        i += rest.len() - trimmed.len() + 1;
        let value = after_eq.trim_start();
        i += after_eq.len() - value.len();
        let (quote, body) = match value.chars().next() {
            Some(q @ ('"' | '\'')) => (Some(q), value.get(1..).unwrap_or("")),
            _ => (None, value),
        };
        let end = match quote {
            Some(q) => body.find(q),
            None => body.find(|c: char| c.is_whitespace() || c == '>'),
        }
        .unwrap_or(body.len());
        at = i + end.max(1);
        let raw = body.get(..end).unwrap_or("").trim();
        if raw.len() > 8192 {
            continue;
        }
        // Read once, as every other pass reads an address ([`decode_refs`]): the chain of
        // replacements read `&amp;#38;` twice, as `&`.
        let url = decode_refs(raw, Refs::Value).into_owned();
        let lower_url = url.to_ascii_lowercase();
        if (lower_url.starts_with("https://") || lower_url.starts_with("http://")) && !url.contains(char::is_whitespace) && !out.contains(&url) {
            out.push(url);
        }
    }
    out
}
