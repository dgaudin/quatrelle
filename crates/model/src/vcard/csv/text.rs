// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Text limits, name cleaning, and the spreadsheet-formula mark shared by reading and writing.

use std::borrow::Cow;

use super::MAX_FIELD_BYTES;

/// Cut at a character boundary, never in the middle of one.
pub(super) fn bounded(value: &str) -> String {
    let mut out = String::new();
    let mut bytes = 0usize;
    for c in value.chars() {
        let width = c.len_utf8();
        if bytes.saturating_add(width) > MAX_FIELD_BYTES {
            break;
        }
        out.push(c);
        bytes = bytes.saturating_add(width);
    }
    out
}

/// Directional marks that can make a displayed name say something other than its byte order.
fn directional(c: char) -> bool {
    matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Clean one value. Names allow no controls or direction changes; other text keeps its line breaks.
pub(super) fn clean(value: &str, name: bool) -> String {
    let mut out = String::new();
    let mut bytes = 0usize;
    for c in value.chars() {
        if name && (c == '\u{feff}' || directional(c)) {
            continue;
        }
        if if name { c.is_control() } else { c.is_control() && !matches!(c, '\t' | '\r' | '\n') } {
            continue;
        }
        let width = c.len_utf8();
        if bytes.saturating_add(width) > MAX_FIELD_BYTES {
            break;
        }
        out.push(c);
        bytes = bytes.saturating_add(width);
    }
    out
}

/// The starts spreadsheets can treat as a formula, including a line break used as a prefix.
fn dangerous(c: char) -> bool {
    matches!(c, '=' | '+' | '-' | '@' | '\t' | '\r' | '\n')
}

/// Whether this value needs the apostrophe that makes a spreadsheet keep it as text.
fn needs_mark(value: &str) -> bool {
    let mut chars = value.chars();
    let Some(first) = chars.next() else { return false };
    if dangerous(first) {
        return true;
    }
    // Escape an existing mark too when reading it would otherwise remove one.
    first == '\'' && chars.next().is_some_and(|c| dangerous(c) || c == '\'')
}

/// Add the spreadsheet mark where needed. Leading apostrophes are escaped as well, so our own
/// write/read round trip is reversible even for a value that already starts with one.
pub(super) fn protect(value: &str) -> Cow<'_, str> {
    if !needs_mark(value) {
        return Cow::Borrowed(value);
    }
    let mut out = String::with_capacity(value.len().saturating_add(1).min(MAX_FIELD_BYTES));
    out.push('\'');
    for c in value.chars() {
        if out.len().saturating_add(c.len_utf8()) > MAX_FIELD_BYTES {
            break;
        }
        out.push(c);
    }
    Cow::Owned(out)
}

/// Remove one protection mark, but only where `protect` could have written one.
pub(super) fn unprotect(value: &str) -> &str {
    let mut chars = value.chars();
    if chars.next() == Some('\'') && chars.next().is_some_and(|c| dangerous(c) || c == '\'') {
        return value.strip_prefix('\'').unwrap_or(value);
    }
    value
}
