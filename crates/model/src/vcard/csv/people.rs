// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A list of people to write to, from a CSV file a spreadsheet saved ([`crate::merge`]): its rows
//! as they are, whatever its columns are called, not contacts. The file is hostile: what's read of
//! it is bounded as a contacts file's is, and a row that can't be read is said, never left out
//! unsaid.

use super::{MAX_INPUT_BYTES, columns, decode, delimiter, grid, marks, told};
use crate::addr::is_valid_email;
use crate::merge::{self, Detail, PEOPLE_MAX, Rows};

/// The most columns kept, each a field.
pub const MAX_LIST_COLUMNS: usize = 64;

/// Why a file isn't a list to write to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotAList {
    TooBig,
    /// A spreadsheet's own file (Excel's, LibreOffice's), not its rows saved as text.
    Spreadsheet,
    /// No row, or only the columns' names.
    Empty,
    /// No column has an address.
    NoAddress,
    /// This many rows: more than one merge writes to. None is taken, rather than the first ones.
    TooMany(usize),
}

/// The rows of `bytes`, a file called `name`.
pub fn rows(name: &str, bytes: &[u8]) -> Result<Rows, NotAList> {
    if bytes.len() > MAX_INPUT_BYTES {
        return Err(NotAList::TooBig);
    }
    // A zip archive (`.xlsx`, `.ods`), or Excel's older file.
    if bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(&[0xd0, 0xcf, 0x11, 0xe0]) {
        return Err(NotAList::Spreadsheet);
    }
    let text = decode::text(bytes);
    let (said_so, text) = told(&text).map_or((None, text.as_str()), |(delimiter, rest)| (Some(delimiter), rest));
    let delimiter = said_so.or_else(|| delimiter(text).map(|(delimiter, _)| delimiter)).ok_or(NotAList::Empty)?;
    let first = grid::header(text, delimiter).ok_or(NotAList::Empty)?;
    // Addresses in the first row: it's someone, and the columns have no names.
    let named = !first.fields.iter().any(|cell| is_valid_email(cell));
    let width = first.fields.len();
    let mut out = Rows { name: name.to_string(), columns_left: width.saturating_sub(MAX_LIST_COLUMNS), ..Default::default() };
    for (at, cell) in first.fields.iter().take(MAX_LIST_COLUMNS).enumerate() {
        let name = if named { merge::field_name(&marks::unprotect(cell)) } else { String::new() };
        let name = if name.is_empty() { format!("#{}", at.saturating_add(1)) } else { name };
        out.columns.push(another(&out.columns, name));
        if named && let Some(detail) = columns::says(cell) {
            out.details.entry(detail).or_insert(at);
        }
    }
    let mut count = 0usize;
    grid::walk(text, delimiter, |row| {
        count = count.saturating_add(1);
        if named && count == 1 {
            return true;
        }
        if row.malformed || row.overflow {
            // Each of the lines a quote never closed took in was someone's.
            let lines = row.unread().min(PEOPLE_MAX.saturating_add(1).saturating_sub(out.unread.len()));
            out.unread.extend(std::iter::repeat_n(count, lines));
        } else if out.rows.len() < PEOPLE_MAX {
            let cells = row.fields.iter().take(out.columns.len());
            out.rows.push(cells.map(|cell| kept(&marks::unprotect(cell))).collect());
            out.lines.push(count);
        }
        true
    });
    let people = count.saturating_sub(usize::from(named));
    if people == 0 {
        return Err(NotAList::Empty);
    }
    if people > PEOPLE_MAX || out.unread.len() > PEOPLE_MAX {
        return Err(NotAList::TooMany(people.max(out.unread.len())));
    }
    out.address = addresses(&out).ok_or(NotAList::NoAddress)?;
    Ok(out)
}

/// A cell as it's kept: a little more than a value's most, for one that's cut to be said so.
fn kept(cell: &str) -> String {
    cell.chars().take(merge::VALUE_MAX.saturating_mul(2)).collect()
}

/// `name`, or `name 2`, `name 3`… when a column has it already: each names one field, no longer
/// than a text's is looked for ([`merge::NAME_MAX`]).
fn another(there: &[String], name: String) -> String {
    let mut n = 2usize;
    let mut out = name.clone();
    while there.contains(&out) {
        let number = format!(" {n}");
        let room = merge::NAME_MAX.saturating_sub(number.len());
        out = name.chars().take(room).collect::<String>() + &number;
        n = n.saturating_add(1);
    }
    out
}

/// The column of the addresses: the first whose name says so and that has one, else the one with
/// the most.
fn addresses(rows: &Rows) -> Option<usize> {
    let count = |at: usize| rows.rows.iter().filter(|row| row.get(at).is_some_and(|cell| crate::addr::parse_one(cell).is_some())).count();
    if let Some(at) = rows.details.get(&Detail::Email).copied().filter(|at| count(*at) > 0) {
        return Some(at);
    }
    let most = (0..rows.columns.len()).map(|at| (count(at), at)).max_by_key(|(n, at)| (*n, std::cmp::Reverse(*at)))?;
    (most.0 > 0).then_some(most.1)
}
