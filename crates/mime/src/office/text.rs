// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The text of an Office or OpenDocument file for search: everything written in it, in the order
//! its parts come, without its look. The preview ([`super::preview`]) reads the first rows and
//! slides; this reads them all, within its own caps.
//!
//! What the file is goes by what's in it, not by its name: a zip whose parts are Word's, Excel's,
//! PowerPoint's (ECMA-376) or OpenDocument's (ISO/IEC 26300). A protected one isn't such a zip
//! (Office wraps it in another container; OpenDocument's parts are enciphered): it gives nothing.

use super::*;
use crate::attachments::inside::Written;

/// Most bytes unpacked from one file, all its parts together: a zip of a megabyte can say a
/// gigabyte.
const MAX_UNPACKED: u64 = 64 << 20;
/// Most parts read in one file.
const MAX_PARTS: usize = 1_000;

/// Which kind of file a zip is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Family {
    Word,
    Excel,
    PowerPoint,
    OpenDocument,
}

/// The text of an Office or OpenDocument file added to `out`; `false` when it isn't one.
pub(crate) fn text(data: &[u8], out: &mut Written<'_>) -> bool {
    if data.len() > MAX_FILE || !data.starts_with(b"PK") {
        return false;
    }
    let Some(zip) = Zip::new(data) else { return false };
    let has = |dir: &str| zip.entries.iter().any(|e| starts_with(&e.name, dir));
    let family = if has("word/") {
        Family::Word
    } else if has("xl/") {
        Family::Excel
    } else if has("ppt/") {
        Family::PowerPoint
    } else if zip.has("content.xml") && zip.has("META-INF/manifest.xml") {
        Family::OpenDocument
    } else {
        return false;
    };
    let mut parts: Vec<(u8, u32, &Entry)> = zip.entries.iter().filter_map(|e| rank(family, &e.name).map(|r| (r, number(&e.name), e))).collect();
    parts.sort_by_key(|(rank, n, _)| (*rank, *n));
    let mut left = MAX_UNPACKED;
    for (_, _, e) in parts.into_iter().take(MAX_PARTS) {
        if left == 0 || out.full() {
            break;
        }
        let most = MAX_PART.min(left);
        let xml = zip.unpack(e, most);
        // One that goes past what's left has cost it all, for nothing.
        left = left.saturating_sub(xml.as_ref().map_or(most, |x| x.len() as u64));
        let Some(xml) = xml else { continue };
        // An enciphered part, or none of ours.
        if xml.iter().take(64).find(|b| !b.is_ascii_whitespace() && !matches!(b, 0xef | 0xbb | 0xbf)) != Some(&b'<') {
            continue;
        }
        let xml = String::from_utf8_lossy(&xml);
        if family == Family::OpenDocument {
            open_document(&xml, out)
        } else {
            office(&xml, out)
        }
        out.line();
    }
    true
}

fn starts_with(name: &str, dir: &str) -> bool {
    name.get(..dir.len()).is_some_and(|n| n.eq_ignore_ascii_case(dir))
}

/// Where a part comes in its file's text, `None` when it holds none: the document before its
/// notes, a workbook's words before its numbers, the slides before what's said over them.
fn rank(family: Family, name: &str) -> Option<u8> {
    let name = name.to_ascii_lowercase();
    if !name.ends_with(".xml") || name.contains("/_rels/") || name.contains("/theme/") {
        return None;
    }
    let file = name.rsplit('/').next().unwrap_or_default();
    match family {
        Family::Word => {
            let dressing = ["styles", "settings", "websettings", "fonttable", "numbering"].iter().any(|n| file.starts_with(n));
            (!dressing && name.starts_with("word/")).then(|| u8::from(!file.starts_with("document")))
        }
        Family::Excel if name == "xl/workbook.xml" => Some(0),
        Family::Excel if name == "xl/sharedstrings.xml" => Some(1),
        Family::Excel if name.starts_with("xl/worksheets/") => Some(2),
        Family::Excel => (file.starts_with("comments") || name.starts_with("xl/drawings/") || name.starts_with("xl/threadedcomments/")).then_some(3),
        Family::PowerPoint if name.starts_with("ppt/slides/") => Some(0),
        Family::PowerPoint => (name.starts_with("ppt/notesslides/") || name.starts_with("ppt/comments/")).then_some(1),
        Family::OpenDocument => (name == "content.xml").then_some(0),
    }
}

/// The number a part's name ends with (`slide12.xml`), so the tenth slide comes after the second.
fn number(name: &str) -> u32 {
    let stem = name.rsplit('/').next().unwrap_or_default().split('.').next().unwrap_or_default();
    let digits = stem.len() - stem.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    stem.get(stem.len() - digits..).and_then(|d| d.parse().ok()).unwrap_or(0)
}

/// What an Office part says: the text of every run (`w:t`, `a:t`, a workbook's `t`), and a
/// sheet's own values, those that are only a shared string's number aside. What a revision took
/// out (`w:delText`) isn't there any more.
fn office(xml: &str, out: &mut Written<'_>) {
    let (mut in_text, mut phonetic, mut in_value, mut shared) = (false, false, false, false);
    for t in (Tokens { rest: xml }) {
        if out.full() {
            return;
        }
        match t {
            Tok::Start { name, attrs, empty } => match local(name) {
                "t" | "text" if !empty => in_text = !phonetic,
                "rPh" if !empty => phonetic = true,
                "c" => shared = attr(attrs, "t") == Some("s"),
                "v" if !empty => in_value = !shared,
                "tab" | "br" | "cr" => out.space(),
                "sheet" => {
                    out.push(&attr(attrs, "name").map(unescape).unwrap_or_default());
                    out.line();
                }
                _ => {}
            },
            Tok::Text(s) if in_text || in_value => out.push(&s),
            Tok::Text(_) => {}
            Tok::End(name) => match local(name) {
                "t" | "text" => in_text = false,
                "v" => in_value = false,
                "rPh" => phonetic = false,
                "p" | "si" | "row" | "comment" => out.line(),
                "c" | "tc" => out.space(),
                _ => {}
            },
        }
    }
}

/// What an OpenDocument's content says: the text of its body, what a tracked change took out
/// aside.
fn open_document(xml: &str, out: &mut Written<'_>) {
    let (mut body, mut removed) = (false, 0usize);
    for t in (Tokens { rest: xml }) {
        if out.full() {
            return;
        }
        match t {
            Tok::Start { name, empty, .. } => match local(name) {
                "body" if !empty => body = true,
                "tracked-changes" if !empty => removed = removed.saturating_add(1),
                "s" | "tab" => out.space(),
                "line-break" => out.line(),
                _ => {}
            },
            Tok::Text(s) if body && removed == 0 => out.push(&s),
            Tok::Text(_) => {}
            Tok::End(name) => match local(name) {
                "body" => body = false,
                "tracked-changes" => removed = removed.saturating_sub(1),
                "p" | "h" | "table-row" => out.line(),
                "table-cell" => out.space(),
                _ => {}
            },
        }
    }
}
