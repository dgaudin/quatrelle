// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Text limits and name cleaning, shared by reading and writing.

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
