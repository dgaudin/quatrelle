// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A received message's subject changed (issue #392), as Outlook lets one be changed to keep mail
//! in order: the `Subject:` field written anew in its source, the rest byte for byte. The subject
//! is a stranger's text and the source a stranger's message: the field is one line of plain
//! text (no line break nor control character reaches the header), bounded, written as RFC 2047
//! encoded words when it isn't ASCII; and what tells a copy from the message it replaces
//! ([`same_but_subject`]) reads both headers the same way, whatever their line ends.

use std::ops::Range;

/// The most characters a subject given to [`with_subject`] keeps.
pub const SUBJECT_MAX: usize = 2000;

/// How much of a source is read for its `Message-ID` ([`written_message_id`]).
const MAX_ID_HEAD: usize = 64 * 1024;

/// The longest encoded word's text before it's encoded: 45 bytes are 60 characters of base64,
/// and `=?utf-8?B?…?=` keeps the word within RFC 2047's 75.
const WORD_BYTES: usize = 45;

/// A subject as [`with_subject`] writes it: each control character (a line break, a tab, the C1
/// ones such as NEL) and each Unicode line or paragraph separator a space, trimmed, and cut at
/// [`SUBJECT_MAX`] characters (never inside one).
pub fn clean_subject(subject: &str) -> String {
    let one_line: String =
        subject.chars().map(|c| if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') { ' ' } else { c }).take(SUBJECT_MAX).collect();
    one_line.trim().to_string()
}

/// A received message with its `Subject:` changed to `subject` ([`clean_subject`]; issue #392):
/// the first `Subject:` field replaced and any others taken out, or one added at the header's end
/// when it has none. Written as RFC 2047 encoded words when it isn't plain ASCII (or holds text
/// that a reader would take for one), folded, its lines ending as the header's first line does.
/// The rest of the source stays byte for byte (the body, a signature over it).
pub fn with_subject(raw: &[u8], subject: &str) -> Vec<u8> {
    let head_len = header_end(raw).map_or(raw.len(), |blank| blank.start);
    let head = raw.get(..head_len).unwrap_or_default();
    // A header of bare LFs gets its new lines that way too.
    let crlf = head.iter().position(|b| *b == b'\n').is_none_or(|i| i > 0 && head.get(i - 1) == Some(&b'\r'));
    let eol: &[u8] = if crlf { b"\r\n" } else { b"\n" };
    let mut field = subject_field(&clean_subject(subject));
    if !crlf {
        field.retain(|b| *b != b'\r');
    }
    let spans = field_spans(head, "Subject");
    let mut out = raw.to_vec();
    let Some(first) = spans.first().cloned() else {
        // None: added at the header's end, after its last line (one without a line end given one).
        let mut added = Vec::with_capacity(field.len().saturating_add(4));
        if !head.is_empty() && !head.ends_with(b"\n") {
            added.extend_from_slice(eol);
        }
        added.extend_from_slice(&field);
        added.extend_from_slice(eol);
        out.splice(head_len..head_len, added);
        return out;
    };
    // The others taken out from the last, each with its line's end.
    for span in spans.iter().skip(1).rev() {
        let end = with_line_end(head, span.end);
        if span.start <= end && end <= out.len() {
            out.drain(span.start..end);
        }
    }
    if first.end <= out.len() {
        out.splice(first, field);
    }
    out
}

/// The `Subject:` field for `subject` (already one line), without its last line's end, its folds
/// CRLF. Plain ASCII as it is (folded at its spaces); else, or when it holds `=?` (which a reader
/// takes for the start of an encoded word), as UTF-8 encoded words, one a line.
fn subject_field(subject: &str) -> Vec<u8> {
    let mut field = b"Subject: ".to_vec();
    let plain = subject.bytes().all(|b| (0x20..0x7f).contains(&b)) && !subject.contains("=?");
    if plain {
        let column = field.len();
        mail_builder::headers::Header::write_header(&mail_builder::headers::text::Text::new(subject), &mut field, column);
        // Written with CRLF, ending in one: the last one left off.
        return field.strip_suffix(b"\r\n").map(<[u8]>::to_vec).unwrap_or(field);
    }
    let mut first = true;
    let mut rest = subject;
    while !rest.is_empty() {
        // The longest run of whole characters that fits a word.
        let mut cut = rest.len().min(WORD_BYTES);
        while !rest.is_char_boundary(cut) {
            cut = cut.saturating_sub(1);
        }
        if cut == 0 {
            cut = rest.chars().next().map_or(rest.len(), char::len_utf8);
        }
        let (word, after) = rest.split_at(cut);
        if !first {
            field.extend_from_slice(b"\r\n ");
        }
        field.extend_from_slice(b"=?utf-8?B?");
        field.extend_from_slice(base64(word.as_bytes()).as_bytes());
        field.extend_from_slice(b"?=");
        first = false;
        rest = after;
    }
    field
}

/// Standard base64 with padding (RFC 4648 §4), as an encoded word's `B` takes it.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let letter = |n: u32| char::from(ALPHABET.get(usize::try_from(n & 63).unwrap_or(0)).copied().unwrap_or(b'A'));
    let mut out = String::with_capacity(bytes.len().div_ceil(3).saturating_mul(4));
    for chunk in bytes.chunks(3) {
        let b = |i: usize| u32::from(chunk.get(i).copied().unwrap_or(0));
        let n = (b(0) << 16) | (b(1) << 8) | b(2);
        out.push(letter(n >> 18));
        out.push(letter(n >> 12));
        out.push(if chunk.len() > 1 { letter(n >> 6) } else { '=' });
        out.push(if chunk.len() > 2 { letter(n) } else { '=' });
    }
    out
}

/// Whether two message sources are the same message, byte for byte but for their line ends (a
/// server keeps CRLF where the source had bare LFs): how a copy put by an earlier try is told
/// from another message alike (issue #392).
pub fn same_source(a: &[u8], b: &[u8]) -> bool {
    a.iter().filter(|c| **c != b'\r').eq(b.iter().filter(|c| **c != b'\r'))
}

/// Whether two sources are the same message but for their `Subject:` fields: the same bytes
/// after the header, and the same header once every `Subject:` field (with its line's end) is
/// taken out of each, a last line's end aside. What a copy made by [`with_subject`] is checked
/// against before the message it replaces is ever deleted: anything else changed, a byte of the
/// body or another field, and it isn't that message.
pub fn same_but_subject(a: &[u8], b: &[u8]) -> bool {
    let (head_a, body_a) = split_header(a);
    let (head_b, body_b) = split_header(b);
    body_a == body_b && without_line_end(&without_subject(head_a)) == without_line_end(&without_subject(head_b))
}

/// Whether `read`, a message read back from a server, is the copy `put` there with the subject
/// `subject` (issue #392): `put` byte for byte but for its `Subject:` fields, and its subject
/// reads as the one given. What's checked before the message it replaces is ever deleted.
pub fn is_copy_of(put: &[u8], read: &[u8], subject: &str) -> bool {
    let head = &read[..header_end(read).map_or(read.len(), |blank| blank.start)];
    let said = crate::summary_from_header(head, quatrelle_model::MessageKey::default(), quatrelle_model::Flags::default(), 0, 0).subject;
    same_but_subject(put, read) && said.trim() == clean_subject(subject)
}

/// A source's header (its last line's end with it) and what follows it, the blank line first.
fn split_header(raw: &[u8]) -> (&[u8], &[u8]) {
    let at = header_end(raw).map_or(raw.len(), |blank| blank.start);
    (raw.get(..at).unwrap_or(raw), raw.get(at..).unwrap_or_default())
}

/// A header with every `Subject:` field taken out, each with its line's end.
fn without_subject(head: &[u8]) -> Vec<u8> {
    let mut out = head.to_vec();
    for span in field_spans(head, "Subject").iter().rev() {
        let end = with_line_end(head, span.end);
        if span.start <= end && end <= out.len() {
            out.drain(span.start..end);
        }
    }
    out
}

/// Where the line that ends at `at` (before its line's end) really ends: after its `\r\n` or `\n`.
fn with_line_end(head: &[u8], at: usize) -> usize {
    let mut end = at;
    for b in *b"\r\n" {
        if head.get(end) == Some(&b) {
            end = end.saturating_add(1);
        }
    }
    end
}

/// The `Message-ID` a message was written with, from its header (never its body), without its
/// brackets; empty when it has none. Its lines may end in CRLF or a bare LF.
pub fn written_message_id(raw: &[u8]) -> String {
    let end = header_end(raw).map_or(raw.len(), |blank| blank.start).min(MAX_ID_HEAD);
    let head = raw.get(..end).unwrap_or(raw);
    let Some(span) = fields(head).find(|(n, _)| n.eq_ignore_ascii_case(b"message-id")).map(|(_, at)| at) else { return String::new() };
    let field = head.get(span).unwrap_or_default();
    let value = field.iter().position(|b| *b == b':').and_then(|colon| field.get(colon.saturating_add(1)..)).unwrap_or_default();
    let pieces: Vec<&[u8]> = value.split(|b| *b == b'\n').map(<[u8]>::trim_ascii).filter(|p| !p.is_empty()).collect();
    quatrelle_model::thread::norm_id(&String::from_utf8_lossy(&pieces.join(&b' ')))
}

/// The blank line that ends a message's header (RFC 5322 §2.1), as the range from where it starts
/// (the header's length, its last line's end included) to where the body starts. A line is blank
/// when it is empty before its `\n` or its `\r\n`, whatever the other lines end with. `None` when
/// there is none: all of `raw` is header.
pub fn header_end(raw: &[u8]) -> Option<Range<usize>> {
    let mut at = 0usize;
    loop {
        let rest = raw.get(at..)?;
        if rest.starts_with(b"\n") {
            return Some(at..at.saturating_add(1));
        }
        if rest.starts_with(b"\r\n") {
            return Some(at..at.saturating_add(2));
        }
        at = at.saturating_add(memchr::memchr(b'\n', rest)?).saturating_add(1);
    }
}

/// A header block without its last line's end (`\r\n` or `\n`).
fn without_line_end(head: &[u8]) -> &[u8] {
    let head = head.strip_suffix(b"\n").unwrap_or(head);
    head.strip_suffix(b"\r").unwrap_or(head)
}

/// Each field of a header block: its name as written (trailing white space taken off) and where
/// it is, from its name to the end of its last folded line, that line's end left out. A line
/// that starts with a space or a tab continues the field above it; a line with no colon, or with
/// nothing before it, is no field and ends the one above.
fn fields(head: &[u8]) -> impl Iterator<Item = (&[u8], Range<usize>)> {
    let mut lines = head.split_inclusive(|b| *b == b'\n').scan(0usize, |at, line| {
        let start = *at;
        *at = at.saturating_add(line.len());
        Some((start, without_line_end(line)))
    });
    let mut next = lines.next();
    std::iter::from_fn(move || {
        loop {
            let (start, line) = next.take()?;
            next = lines.next();
            let folded = line.first().is_some_and(|b| *b == b' ' || *b == b'\t');
            let name = line.iter().position(|b| *b == b':').and_then(|colon| line.get(..colon)).map(<[u8]>::trim_ascii_end);
            let Some(name) = name.filter(|n| !folded && !n.is_empty()) else { continue };
            let mut end = start.saturating_add(line.len());
            while let Some((more_start, more)) = next.filter(|(_, l)| l.first().is_some_and(|b| *b == b' ' || *b == b'\t')) {
                end = more_start.saturating_add(more.len());
                next = lines.next();
            }
            return Some((name, start..end));
        }
    })
}

/// Where every field named `name` (any case) is in a header block, in order ([`fields`]).
fn field_spans(head: &[u8], name: &str) -> Vec<Range<usize>> {
    fields(head).filter(|(n, _)| n.eq_ignore_ascii_case(name.as_bytes())).map(|(_, at)| at).collect()
}
