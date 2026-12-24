// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Contacts CSV (RFC 4180): Outlook, Google Contacts and Thunderbird, read and written safely.

mod columns;
mod decode;
mod grid;
mod row;
mod text;
mod writing;

pub use writing::{write, write_bounded};

use super::Card;

/// Largest input read, before decoding. The rest is never scanned or allocated.
pub const MAX_INPUT_BYTES: usize = 16 << 20;
/// Largest output accepted by [`write_bounded`], aligned with what this reader accepts.
pub const MAX_OUTPUT_BYTES: usize = MAX_INPUT_BYTES;
/// Largest case kept, in UTF-8 bytes. A record with a longer case is counted as unread.
pub const MAX_FIELD_BYTES: usize = 1 << 20;
/// Largest number of columns kept in a record.
pub const MAX_COLUMNS: usize = 256;
/// Largest number of data records read.
pub const MAX_ROWS: usize = 100_000;
/// Largest number of cards returned, and written.
pub const MAX_CARDS: usize = 50_000;
/// Largest number of unknown column names returned.
pub const MAX_IGNORED: usize = 256;

/// What a contacts CSV gave: cards, data rows without one, and columns nobody recognized.
#[derive(Debug, Default)]
pub struct Read {
    pub cards: Vec<Card>,
    pub unread: usize,
    pub ignored: Vec<String>,
}

/// Choose the delimiter with the most recognized headers, then the most columns. Ties keep the
/// order comma, semicolon, tab.
fn delimiter(text: &str) -> Option<(char, grid::Row)> {
    let mut best: Option<(char, grid::Row)> = None;
    let mut best_score = (0, 0);
    for delimiter in [',', ';', '\t'] {
        let Some(header) = grid::header(text, delimiter) else { continue };
        if header.malformed {
            continue;
        }
        let score = (columns::recognized(&header.fields), header.fields.len());
        if best.is_none() || score > best_score {
            best_score = score;
            best = Some((delimiter, header));
        }
    }
    best
}

/// Read a contacts CSV. `None` means that no header names a contact field we know.
pub fn read(bytes: &[u8]) -> Option<Read> {
    if bytes.len() > MAX_INPUT_BYTES {
        return None;
    }
    let text = decode::text(bytes);
    let (delimiter, header) = delimiter(&text)?;
    let columns = columns::columns(&header.fields);
    if columns.iter().all(Option::is_none) {
        return None;
    }
    let mut ignored = Vec::new();
    for (name, column) in header.fields.iter().zip(&columns) {
        if column.is_some() {
            continue;
        }
        let name = text::clean(text::unprotect(name), false);
        if !name.is_empty() && !ignored.contains(&name) && ignored.len() < MAX_IGNORED {
            ignored.push(name);
        }
    }
    let mut read = Read { cards: Vec::new(), unread: 0, ignored };
    let mut number = 0usize;
    let truncated = grid::walk(&text, delimiter, MAX_ROWS.saturating_add(1), |row| {
        let current = number;
        number = number.saturating_add(1);
        if current == 0 {
            return true;
        }
        if row.malformed || row.overflow || read.cards.len() >= MAX_CARDS {
            read.unread = read.unread.saturating_add(1);
            return true;
        }
        match row::card(&row.fields, &columns) {
            Some(card) => read.cards.push(card),
            None => read.unread = read.unread.saturating_add(1),
        }
        true
    });
    if truncated {
        read.unread = read.unread.saturating_add(1);
    }
    Some(read)
}
