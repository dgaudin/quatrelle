// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Character decoding for a contacts CSV. Every path is capped before it allocates.

use super::super::written::western;
use super::MAX_INPUT_BYTES;

/// Decode UTF-8 (with or without its mark), marked UTF-16, or Windows-1252.
pub(super) fn text(bytes: &[u8]) -> String {
    let capped = bytes.get(..bytes.len().min(MAX_INPUT_BYTES)).unwrap_or_default();
    if let Some(rest) = capped.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        return utf8(rest).unwrap_or_else(|| windows_1252(rest));
    }
    if let Some(rest) = capped.strip_prefix(&[0xff, 0xfe]) {
        return utf16(rest, true);
    }
    if let Some(rest) = capped.strip_prefix(&[0xfe, 0xff]) {
        return utf16(rest, false);
    }
    utf8(capped).unwrap_or_else(|| windows_1252(capped))
}

/// UTF-8, accepting a cap that ends in the middle of a character but no other damage.
fn utf8(bytes: &[u8]) -> Option<String> {
    match std::str::from_utf8(bytes) {
        Ok(text) => Some(text.to_string()),
        Err(error) if error.error_len().is_none() => std::str::from_utf8(bytes.get(..error.valid_up_to())?).ok().map(str::to_string),
        Err(_) => None,
    }
}

/// Marked UTF-16, with an odd byte or an unpaired surrogate replaced rather than fatal.
fn utf16(bytes: &[u8], little_endian: bool) -> String {
    let units = bytes.chunks(2).map(|chunk| {
        if chunk.len() != 2 {
            return 0xfffd;
        }
        let first = chunk.first().copied().unwrap_or(0);
        let second = chunk.get(1).copied().unwrap_or(0);
        if little_endian { u16::from_le_bytes([first, second]) } else { u16::from_be_bytes([first, second]) }
    });
    char::decode_utf16(units).map(|r| r.unwrap_or(char::REPLACEMENT_CHARACTER)).collect()
}

/// Windows-1252, including the punctuation Outlook writes in place of C1 controls.
fn windows_1252(bytes: &[u8]) -> String {
    bytes.iter().copied().map(western).collect()
}
