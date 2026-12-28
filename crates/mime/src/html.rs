// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! HTML mail as text and as rich text: pasted and received HTML, its pictures, headings, links.

use super::*;
use std::collections::{HashMap, HashSet, VecDeque};

mod clipboard;
mod deep;
pub(crate) use deep::{attributes, tag_end, tags, void};
mod entities;
pub(crate) use entities::{Refs, decode_refs};
pub(crate) mod fonts;
mod footers;
pub(crate) use footers::footers_last;
pub(crate) mod links;
mod markdown;
pub use clipboard::windows_clipboard_html;
pub use markdown::{
    MARKDOWN_HTML_MAX, MARKDOWN_MAX, code_block_markdown, is_markdown, looks_like_markdown, markdown_html, markdown_page, pasted_markdown,
    read_markdown,
};
mod pairs;
mod paragraphs;
pub(crate) use paragraphs::word_paragraphs;
pub(crate) mod pictures;
mod plain;
pub use plain::{html_links, html_to_plain, html_to_text};
pub(crate) use plain::{html_preview, html_to_plain_max};
mod rules;
mod sizes;
pub use sizes::{ImageSize, LineAlign, MAX_MARGIN};
use sizes::{picture_sizes, size_pictures};
mod teams;
mod to_markdown;
pub use pairs::html_link_pairs;
pub(crate) use pictures::{Pictures, tiny_picture, tiny_size};
pub use pictures::{html_images, names_itself, spacer_described};
use rules::{RULE_MARK, mark_rules};
pub use teams::web_address;
pub(crate) use teams::webex_html;
pub use teams::{
    TEAMS_DEPTH, TEAMS_HTML_MAX, TEAMS_RUNS, TooLong, Typed, html_escape, teams_compose, teams_compose_typed, teams_foreign_markup, teams_html,
    teams_text, teams_typed, teams_write, teams_write_mentions, teams_write_parts,
};
pub use to_markdown::{MARKDOWN_WRITTEN_MAX, html_markdown, rich_markdown};

/// Most lines kept of a rich rendering (the rest is shown as text).
pub(super) const RICH_MAX_LINES: usize = 20_000;

/// HTML pasted from another program (a signature copied from Outlook or Word, part of a web
/// page) as text and styles to put into a message: its formatting and links, without pictures
/// (they'd point at the other program's files or the web) or the empty lines around it.
pub fn pasted_html(html: &str) -> (String, rich::Styles) {
    pasted_html_at(html, 2000, false)
}

/// [`pasted_html`] at a given render width: 2000 columns keeps its paragraphs on one line, and a
/// rewrite's reader passes more so that no paragraph is ever cut in two.
pub(crate) fn pasted_html_at(html: &str, width: usize, keep_box_lines: bool) -> (String, rich::Styles) {
    // Sizes and typefaces come with the spans (`html_to_rich` reads them).
    let mut lines = html_to_rich_at(&word_paragraphs(html), width, keep_box_lines);
    for line in &mut lines {
        line.retain(|sp| sp.image.is_none());
    }
    let blank = |l: &Vec<Span>| !l.iter().any(|sp| sp.rule) && l.iter().all(|sp| sp.text.trim().is_empty());
    while lines.last().is_some_and(blank) {
        lines.pop();
    }
    let first = lines.iter().position(|l| !blank(l)).unwrap_or(lines.len());
    lines.drain(..first);
    rich::from_rich(&lines)
}

/// Most pictures taken from pasted HTML, and the most each may weigh.
const PASTED_PICTURES: usize = 20;
const PASTED_PICTURE_MAX: usize = 5 << 20;

/// [`pasted_html`] keeping the pictures that come along: those embedded in the HTML (`data:`
/// addresses, which web pages and some apps copy) become pictures of the message, each where
/// a [`rich::PICTURE`] stands; those named by `cid:` (text copied from this editor, whose
/// message has them) keep their id. Pictures on the web or in another program's files go, and
/// those past the [`MAX_PICTURES`](pictures::MAX_PICTURES) first.
pub fn pasted_html_with_pictures(html: &str) -> (String, rich::Styles, Vec<InlinePicture>) {
    const MARK: char = '\u{E000}';
    // Sizes and typefaces come with the spans (`html_to_rich` reads them).
    let mut lines = html_to_rich(&word_paragraphs(html));
    let mut pictures: Vec<InlinePicture> = Vec::new();
    let mut cids: Vec<String> = Vec::new();
    for line in &mut lines {
        let mut kept: Vec<Span> = Vec::with_capacity(line.len());
        for mut sp in line.drain(..) {
            let Some(src) = sp.image.take() else {
                kept.push(sp);
                continue;
            };
            // At most as many as a message's pictures are listed: past them, a picture goes (and
            // one embedded isn't kept for nothing).
            if cids.len() >= pictures::MAX_PICTURES {
                continue;
            }
            let cid = match src.strip_prefix("cid:") {
                Some(cid) if !cid.is_empty() => Some(cid.to_string()),
                _ => data_picture(&src).filter(|_| pictures.len() < PASTED_PICTURES).map(|p| {
                    let cid = p.cid.clone();
                    if !pictures.iter().any(|x| x.cid == cid) {
                        pictures.push(p);
                    }
                    cid
                }),
            };
            if let Some(cid) = cid {
                cids.push(cid);
                sp.text = MARK.to_string();
                kept.push(sp);
            }
        }
        *line = kept;
    }
    let blank = |l: &Vec<Span>| !l.iter().any(|sp| sp.rule) && l.iter().all(|sp| sp.text.trim().is_empty());
    while lines.last().is_some_and(blank) {
        lines.pop();
    }
    let first = lines.iter().position(|l| !blank(l)).unwrap_or(lines.len());
    lines.drain(..first);
    let (mut text, mut styles) = rich::from_rich(&lines);
    let marks: Vec<usize> = text.chars().enumerate().filter(|(_, c)| *c == MARK).map(|(i, _)| i).collect();
    text = text.replace(MARK, &rich::PICTURE.to_string());
    // Each its picture's style, in one pass (one restyle each walked the whole text again).
    styles.fit(&text);
    for (at, cid) in marks.into_iter().zip(cids) {
        let id = styles.intern(rich::Style { picture: Some(cid), ..styles.style(at) });
        if let Some(c) = styles.chars.get_mut(at) {
            *c = id;
        }
    }
    (text, styles, pictures)
}

/// A picture embedded in HTML (`data:image/png;base64,…`) as a picture of the message, its id
/// made from its bytes (the same picture twice is one). `None` for anything else, or one too
/// big.
fn data_picture(src: &str) -> Option<InlinePicture> {
    use std::hash::{Hash, Hasher};
    let rest = src.trim().strip_prefix("data:")?;
    let (head, body) = rest.split_once(',')?;
    let mut parts = head.split(';');
    let mime = parts.next().unwrap_or("").trim().to_ascii_lowercase();
    if !mime.starts_with("image/") || !parts.any(|p| p.trim().eq_ignore_ascii_case("base64")) || body.len() > PASTED_PICTURE_MAX / 3 * 4 + 4 {
        return None;
    }
    let data = base64_decode(body)?;
    if data.is_empty() || data.len() > PASTED_PICTURE_MAX {
        return None;
    }
    let ext = match mime.as_str() {
        "image/jpeg" | "image/jpg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/bmp" => "bmp",
        "image/svg+xml" => "svg",
        _ => "png",
    };
    let mut h = std::hash::DefaultHasher::new();
    data.hash(&mut h);
    let cid = format!("{:016x}@pasted.quatrelle", h.finish());
    Some(InlinePicture { cid, name: format!("picture.{ext}"), mime, data })
}

/// Base64 (standard or URL-safe alphabet, whitespace skipped) as bytes; `None` on any other
/// character.
pub(crate) fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let (mut buf, mut bits) = (0u32, 0u8);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return None,
        };
        buf = (buf << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(u8::try_from((buf >> bits) & 0xFF).unwrap_or(0));
            buf &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// HTML → lines of formatted spans: paragraphs, emphasis, links, list bullets, quotes, tables
/// laid out as text, and pictures by reference. No scripts, styles or remote loads: what comes
/// out is plain data. Never panics; empty when conversion fails.
pub fn html_to_rich(html: &str) -> RichText {
    html_to_rich_at(html, 2000, false)
}

/// Whether `c` is one of the marks this pipeline writes into HTML while it becomes text: the
/// heading's, picture's, rule line's and signature's (U+E000–U+E005), a typeface's start or end
/// and its index (U+E020, U+E021, U+E100 and up). The block is one mail doesn't use. Not the
/// code block's marks (U+E038, U+E039): the markdown pass writes those itself, and its output
/// comes through here.
fn is_our_mark(c: char) -> bool {
    ('\u{E000}'..='\u{E02F}').contains(&c) || ('\u{E100}'..='\u{EFFF}').contains(&c)
}

/// `s` without the marks this pipeline writes ([`is_our_mark`]), written as a character or as a
/// numeric reference (`&#xE002;`, `&#57346;`, with or without `;`): `s` itself when it has none.
/// One pass over it.
pub(crate) fn without_marks(s: &str) -> std::borrow::Cow<'_, str> {
    if !s.contains('&') && !s.chars().any(is_our_mark) {
        return std::borrow::Cow::Borrowed(s);
    }
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0usize;
    while i < b.len() {
        if b[i] == b'&'
            && let Some((value, took)) = numeric_ref(b, i + 1)
            && char::from_u32(value).is_some_and(is_our_mark)
        {
            i += 1 + took;
            continue;
        }
        let c = s.get(i..).and_then(|r| r.chars().next()).unwrap_or('\u{fffd}');
        if !is_our_mark(c) {
            out.push(c);
        }
        i += c.len_utf8();
    }
    std::borrow::Cow::Owned(out)
}

/// The numeric reference at `at` in `b` (just past its `&`): `#`, decimal digits or `x` and hex
/// digits of any length, its `;` or not — its value and how many bytes it takes after the `&`.
fn numeric_ref(b: &[u8], at: usize) -> Option<(u32, usize)> {
    if b.get(at) != Some(&b'#') {
        return None;
    }
    let mut i = at + 1;
    let hex = matches!(b.get(i), Some(b'x' | b'X'));
    if hex {
        i += 1;
    }
    let digits = i;
    let mut n: u64 = 0;
    while let Some(&d) = b.get(i) {
        match (d as char).to_digit(if hex { 16 } else { 10 }) {
            Some(d) => {
                n = n.saturating_mul(u64::from(if hex { 16u32 } else { 10u32 })).saturating_add(u64::from(d));
                i += 1;
            }
            None => break,
        }
    }
    if i == digits || n > u64::from(u32::MAX) {
        return None;
    }
    if b.get(i) == Some(&b';') {
        i += 1;
    }
    Some((n as u32, i - at))
}

/// [`html_to_rich`] rendered at `width` columns, keeping a line made only of box-drawing
/// characters as text (`keep_box_lines`) rather than taking it for a table's border.
pub(crate) fn html_to_rich_at(html: &str, width: usize, keep_box_lines: bool) -> RichText {
    let html = match html.char_indices().nth(HTML_MAX) {
        Some((i, _)) => html.get(..i).unwrap_or(html),
        None => html,
    };
    // The marks the passes write are private-use characters mail doesn't carry: one the HTML
    // has itself is taken out here, before any pass marks, so it isn't read as ours (a typeface
    // or rule mark in a message or pasted text was).
    let html = without_marks(html);
    let html = html.as_ref();
    let html = flat_if_too_deep(html);
    let html = html.as_ref();
    let html = footers_last(html);
    let html = html.as_ref();
    // Paragraphs of no margin (Word's, Outlook's) one under the other, as a browser shows them.
    let html = paragraphs::tight_paragraphs(html);
    let html = html.as_ref();
    // Wide enough that paragraphs stay one line each (the UI wraps them to the pane). Sizes,
    // typefaces and CSS bold are marked first: the converter keeps none of them.
    // Lines across it (an `<hr>`, Outlook's border over a quoted message) are marked first.
    let ruled = mark_rules(html);
    let (fonts_marked, fonts) = crate::fonts::mark(&ruled);
    let marked = close_css_rules(&mark_pictures(&mark_headings(&fonts_marked)));
    // The message's own CSS is read for colours and hidden parts (`display: none`), nothing else.
    let result = std::panic::catch_unwind(|| html2text::config::rich().use_doc_css().lines_from_read(marked.as_bytes(), width));
    let Ok(Ok(lines)) = result else { return Vec::new() };
    let mut out: RichText = Vec::new();
    let mut blank = 0;
    // The line kept last was an empty paragraph the message wrote (see `written`).
    let mut written_before = false;
    let mut open: Vec<usize> = Vec::new();
    // The title level of the line before (0: not a title's).
    let mut title = 0u8;
    for line in lines.into_iter().take(RICH_MAX_LINES) {
        let mut spans: Vec<Span> = Vec::new();
        // A line that held only marks (where a sized paragraph starts, alone before a picture or
        // a table) isn't a line of the message: it goes, not left as a blank one.
        let only_marks = line.tagged_strings().any(|ts| crate::fonts::has_marks(&ts.s))
            && line
                .tagged_strings()
                .all(|ts| crate::fonts::only_marks(&ts.s) && !ts.tag.iter().any(|a| matches!(a, html2text::render::RichAnnotation::Image(_))));
        let mut start = crate::fonts::LineStart::default();
        for ts in line.tagged_strings() {
            // Preformatted text keeps its spaces where its line starts.
            let s = if ts.tag.iter().any(|a| matches!(a, html2text::render::RichAnnotation::Code | html2text::render::RichAnnotation::Preformat(_))) {
                start = crate::fonts::LineStart::Words;
                std::borrow::Cow::Borrowed(ts.s.as_str())
            } else {
                crate::fonts::without_spaces_after_marks(&ts.s, &mut start)
            };
            for (text, font) in crate::fonts::runs(&s, &mut open, &fonts) {
                let mut sp = Span {
                    text,
                    bold: font.bold,
                    italic: font.italic,
                    underline: font.underline,
                    size: font.size,
                    font: font.family,
                    ..Default::default()
                };
                for a in &ts.tag {
                    match a {
                        html2text::render::RichAnnotation::Strong => sp.bold = true,
                        html2text::render::RichAnnotation::Emphasis => sp.italic = true,
                        html2text::render::RichAnnotation::Strikeout => sp.strike = true,
                        html2text::render::RichAnnotation::Code | html2text::render::RichAnnotation::Preformat(_) => sp.code = true,
                        html2text::render::RichAnnotation::Link(l) => sp.link = Some(l.clone()),
                        html2text::render::RichAnnotation::Image(src) => sp.image = Some(src.clone()),
                        html2text::render::RichAnnotation::Colour(c) => sp.color = Some([c.r, c.g, c.b]),
                        html2text::render::RichAnnotation::BgColour(c) => sp.background = Some([c.r, c.g, c.b]),
                        _ => {}
                    }
                }
                // Merge with the previous span when the formatting is the same.
                match spans.last_mut() {
                    Some(last) if Span { text: String::new(), ..last.clone() } == Span { text: String::new(), ..sp.clone() } => {
                        last.text.push_str(&sp.text)
                    }
                    _ => spans.push(sp),
                }
            }
        }
        // A line of no-break spaces alone (its marks gone): an empty paragraph the message wrote
        // (`&nbsp;`), not the room the converter leaves between two paragraphs.
        let written = spans.iter().any(|s| s.text.contains('\u{a0}')) && spans.iter().all(|s| s.text.trim().is_empty() && s.image.is_none());
        if let Some(last) = spans.last_mut() {
            let trimmed = last.text.trim_end().len();
            last.text.truncate(trimmed);
        }
        // Headings come out as `## <mark>Title` (see `mark_headings`): drop both, keep the level.
        let mut level = 0u8;
        for sp in &mut spans {
            if let Some(i) = sp.text.find(HEADING_MARK) {
                let before = sp.text.get(..i).unwrap_or("");
                level = u8::try_from(before.chars().filter(|c| *c == '#').count().clamp(1, 6)).unwrap_or(1);
                sp.text = sp.text.get(i + HEADING_MARK.len_utf8()..).unwrap_or("").to_string();
            }
        }
        // A title's next lines (`<h3>Alpha<br>Beta</h3>`) come out `### Beta`, the mark on its
        // first line only: they're the title's too, and one with nothing more (the line break
        // that ends it, in a template's sized greeting) is no line at all.
        let mut more_of_title = false;
        if level == 0
            && title > 0
            && let Some(first) = spans.iter_mut().find(|s| !s.text.is_empty())
        {
            let marks = "#".repeat(usize::from(title));
            // In a quote, after its `> `.
            let trimmed = first.text.trim_start();
            let lead = first.text.len() - trimmed.trim_start_matches(['>', ' ']).len();
            let body = first.text.get(lead..).unwrap_or("");
            let rest = body.strip_prefix(marks.as_str()).filter(|r| r.is_empty() || r.starts_with(' '));
            if let Some(rest) = rest {
                let prefix = first.text.get(..lead).unwrap_or("");
                first.text = format!("{prefix}{}", rest.trim_start());
                level = title;
                more_of_title = true;
            }
        }
        title = level;
        if more_of_title && spans.iter().all(|s| s.text.trim().is_empty() && s.image.is_none()) {
            // The heading's empty line (`<br><br>` in an `<h3>`): blank, its level kept for the
            // next — where it showed the heading's marks, `###` (issue #271).
            blank += 1;
            if blank <= 1 && !out.is_empty() {
                out.push(Vec::new());
            }
            continue;
        }
        if level > 0 {
            for sp in &mut spans {
                sp.heading = level;
            }
        }
        // A line across the message: alone on its line, drawn by the reader.
        if spans.iter().map(|s| s.text.as_str()).collect::<String>().trim() == RULE_MARK.to_string() {
            out.push(vec![Span { rule: true, ..Default::default() }]);
            blank = 0;
            continue;
        }
        for sp in &mut spans {
            sp.text = sp.text.replace([HEADING_MARK, PICTURE_MARK, RULE_MARK], "");
        }
        // List bullets (`* item`, indented when nested) as real bullets; a title's text is
        // text, even when it begins like one.
        if level == 0
            && !keep_box_lines
            && let Some(first) = spans.first_mut()
        {
            let indent = first.text.len() - first.text.trim_start_matches(' ').len();
            if first.text.get(indent..).is_some_and(|r| r.starts_with("* ")) {
                first.text = format!("{}• {}", " ".repeat(indent), first.text.get(indent + 2..).unwrap_or(""));
            }
        }
        // Tables come laid out with box-drawing borders. A layout table (one column) only adds
        // rules around its text: drop those. A data table's rows line up only in a monospace font.
        let whole: String = spans.iter().map(|s| s.text.as_str()).collect();
        if !keep_box_lines && !whole.trim().is_empty() && whole.chars().all(|c| matches!(c, '─' | '━' | '═' | ' ')) {
            spans.clear();
        } else if whole.contains(['│', '┼', '┬', '┴']) {
            for sp in &mut spans {
                sp.code = true;
            }
        }
        spans.retain(|s| !s.text.is_empty() || s.image.is_some());
        // Addresses written out without a link (`www.…`, `https://…`, `name@host`) open as links.
        let mut spans = crate::links::link_written_addresses(spans);
        // White space alone beside a picture (the indent of the markup around it): it made the
        // line wider than the picture's box, and the picture went to the next line.
        if spans.iter().any(|s| s.image.is_some()) {
            spans.retain(|s| s.image.is_some() || !s.text.trim().is_empty());
        }
        if spans.is_empty() && only_marks {
            // A heading's empty line carries its marks alone: blank, its level kept for the
            // next, where it showed `###` (issue #271) — not dropped like a sized paragraph's.
            if level > 0 {
                blank += 1;
                if blank <= 1 && !out.is_empty() {
                    out.push(Vec::new());
                }
                title = level;
            }
            continue;
        }
        if spans.is_empty() {
            blank += 1;
            // Empty lines run together, but for empty paragraphs one after the other (Word's
            // `<p class=MsoNormal>&nbsp;</p>` twice): as many lines, as a browser shows them.
            if (blank > 1 && !(written && written_before)) || out.is_empty() {
                continue;
            }
            written_before = written;
        } else {
            blank = 0;
            written_before = false;
        }
        out.push(spans);
    }
    while out.last().is_some_and(Vec::is_empty) {
        out.pop();
    }
    size_pictures(&mut out, picture_sizes(html));
    out
}

/// Marks where a heading starts, so a paragraph that just begins with `#` isn't taken for one.
pub(super) const HEADING_MARK: char = '\u{E000}';

/// The description given to pictures that have none (a report's charts, a logo), which the
/// converter would otherwise leave out: removed again once they're pictures.
pub(super) const PICTURE_MARK: char = '\u{E001}';

/// An attribute's value in a tag's text (`<img alt="x" …>`), as written, read as a browser reads
/// the tag ([`deep::attributes`]: a value in quotes that reads like another attribute,
/// `alt=" width=500"`, isn't one); its first, as a browser keeps; `Some("")` when it's there
/// and empty.
pub(super) fn tag_attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    // Past `<` (or `</`, either can be left out) and the element's name.
    let named = tag.strip_prefix('<').unwrap_or(tag);
    let named = named.strip_prefix('/').unwrap_or(named);
    let from = tag.len() - named.len() + named.find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>').unwrap_or(named.len());
    let mut found = None;
    deep::attributes(tag, from, |n, v| {
        if n.eq_ignore_ascii_case(name) {
            found = Some(v);
        }
        found.is_none()
    });
    found
}

/// `html` with a description on every picture that has none, except tracking pixels and spacers
/// ([`tiny_picture`]).
pub(super) fn mark_pictures(html: &str) -> String {
    let html = html.replace(PICTURE_MARK, "");
    let mut out = String::with_capacity(html.len() + 64);
    let mut last = 0;
    pictures::img_tags(&html, |tag, range| {
        let described = tag_attr(tag, "alt").is_some_and(|a| !a.trim().is_empty());
        if !described && !tiny_picture(tag) && tag_attr(tag, "src").is_some_and(|s| !s.trim().is_empty()) {
            // After the element's name (`<img`, `<image`).
            let named = range.start + 1 + tag.get(1..).and_then(|t| t.find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')).unwrap_or(0);
            out.push_str(html.get(last..named).unwrap_or(""));
            out.push_str(&format!(" alt=\"{PICTURE_MARK}\""));
            last = named;
        }
        true
    });
    out.push_str(html.get(last..).unwrap_or(""));
    out
}

/// The attachment a picture of the HTML is, by its address: `cid:` (RFC 2392, %-escapes
/// decoded) matched to a `Content-ID`, or to a file name when there's no such id; any other
/// address that isn't on the web (`logo.png`, `images/chart.png`) matched to a part's
/// `Content-Location` (RFC 2557) or its file name, as Outlook finds them.
pub fn picture_attachment(p: &Parsed, src: &str) -> Option<usize> {
    let src = src.trim();
    let lower = src.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("data:") || src.is_empty() || src.len() > 4096 {
        return None;
    }
    // The one decoder ([`quatrelle_model::mailto::percent_decode`]), as the paperclip's: `%+X`
    // stays as written (it was read as byte 15 before).
    let decoded = |s: &str| quatrelle_model::mailto::percent_decode(s);
    let last_part = |s: &str| s.rsplit(['/', '\\']).next().unwrap_or(s).to_string();
    let name_is = |a: &AttachmentInfo, n: &str| !n.is_empty() && a.name.eq_ignore_ascii_case(n);
    if let Some(cid) = src.get(..4).filter(|s| s.eq_ignore_ascii_case("cid:")).and_then(|_| src.get(4..)) {
        let cid = cid.trim().trim_matches(['<', '>']);
        let plain = decoded(cid);
        let by_id = |id: &str| p.attachments.iter().find(|a| a.content_id.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(id)));
        return by_id(cid)
            .or_else(|| by_id(&plain))
            .or_else(|| p.attachments.iter().find(|a| name_is(a, &plain)))
            .or_else(|| p.attachments.iter().find(|a| a.content_location.as_deref().is_some_and(|l| l.eq_ignore_ascii_case(&plain))))
            .map(|a| a.index);
    }
    let path = decoded(src.split(['?', '#']).next().unwrap_or(src));
    let file = last_part(&path);
    p.attachments
        .iter()
        .find(|a| a.content_location.as_deref().is_some_and(|l| l.eq_ignore_ascii_case(&path) || last_part(l).eq_ignore_ascii_case(&file)))
        .or_else(|| p.attachments.iter().find(|a| name_is(a, &file) || a.content_id.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(&file))))
        .map(|a| a.index)
}

/// End every CSS declaration block in `<style>` elements with a `;` (the last declaration may
/// lack one, which html2text's parser would otherwise skip with the whole rule), and every
/// `<style>` with an empty rule: html2text 0.17 panics on a style sheet that stops inside an
/// attribute selector (`[s=`), which a cut-off or hostile message can end with.
pub(super) fn close_css_rules(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len() + 64);
    let mut at = 0;
    while let Some(start) = lower.get(at..).and_then(|r| r.find("<style")).map(|i| i + at) {
        // An unclosed `<style>` runs to the end of the document.
        let end = lower.get(start..).and_then(|r| r.find("</style")).map_or(html.len(), |i| i + start);
        out.push_str(html.get(at..start).unwrap_or(""));
        out.push_str(&html.get(start..end).unwrap_or("").replace('}', ";}"));
        out.push_str("\n*{}");
        at = end;
    }
    out.push_str(html.get(at..).unwrap_or(""));
    out
}

/// `html` with a mark after every `<h1>`…`<h6>` start tag (and any mark already in it removed).
pub(super) fn mark_headings(html: &str) -> String {
    let html = html.replace(HEADING_MARK, "");
    let mut out = String::with_capacity(html.len() + 64);
    let mut last = 0;
    deep::tags(&html, |name, end, range| {
        if !end && matches!(name, "h1" | "h2" | "h3" | "h4" | "h5" | "h6") {
            out.push_str(html.get(last..range.end).unwrap_or(""));
            out.push(HEADING_MARK);
            last = range.end;
        }
        true
    });
    out.push_str(html.get(last..).unwrap_or(""));
    out
}

/// Web pictures a rich message refers to (`http:`/`https:` only), in order, without repeats.
pub fn remote_images(rich: &RichText) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for sp in rich.iter().flatten() {
        if let Some(src) = &sp.image
            && (src.starts_with("https://") || src.starts_with("http://"))
            && !out.contains(src)
        {
            out.push(src.clone());
        }
    }
    out
}

/// `html`, or its words and links flat when it nests deeper than any mail does
/// ([`deep::too_deep`]): the text converter's time grows with each table nested.
fn flat_if_too_deep(html: &str) -> std::borrow::Cow<'_, str> {
    if deep::too_deep(html) { std::borrow::Cow::Owned(deep::flattened(html)) } else { std::borrow::Cow::Borrowed(html) }
}

/// Whether `html` nests deeper than any mail does, and is read flat ([`deep::too_deep`]).
pub(crate) fn too_deep(html: &str) -> bool {
    deep::too_deep(html)
}

#[cfg(test)]
mod tests;

/// Trim trailing spaces and collapse runs of blank lines.
pub(super) fn tidy_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut blank = 0;
    for line in s.lines() {
        let l = line.trim_end();
        if l.is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        out.push_str(l);
        out.push('\n');
    }
    out.trim_matches('\n').to_string()
}
