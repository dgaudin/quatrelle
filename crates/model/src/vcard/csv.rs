// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Contacts CSV (RFC 4180): Outlook, Google Contacts and Thunderbird, read and written safely.

mod categories;
mod columns;
mod dates;
mod decode;
mod grid;
mod marks;
mod people;
mod places;
mod row;
mod text;
mod writing;

pub use people::{MAX_LIST_COLUMNS, NotAList, rows};
pub use places::whole;
pub use writing::{line, write, write_bounded};

use super::Card;

/// Largest input read, before decoding. The rest is never scanned or allocated.
pub const MAX_INPUT_BYTES: usize = 16 << 20;
/// Largest output accepted by [`write_bounded`], aligned with what this reader accepts.
pub const MAX_OUTPUT_BYTES: usize = MAX_INPUT_BYTES;
/// Largest case kept, in UTF-8 bytes. A record with a longer case is counted as unread.
pub const MAX_FIELD_BYTES: usize = 1 << 20;
/// Largest number of columns kept in a record.
pub const MAX_COLUMNS: usize = 256;
/// Largest number of data records read, the blank ones aside.
pub const MAX_ROWS: usize = 100_000;
/// Largest number of cards returned, and written.
pub const MAX_CARDS: usize = 50_000;
/// Largest number of columns left out returned.
pub const MAX_IGNORED: usize = 256;

/// The most bytes of columns' names said again in the cards' notes, in all: a file of short rows
/// under long names would otherwise grow a hundredfold. The rows past it are counted as unread.
const MAX_SAID: usize = MAX_INPUT_BYTES;

/// What a contacts CSV gave: cards, data rows without one, and the columns left out of a card
/// though they hold something (an empty one loses nothing; one without a name is `#` and its
/// number).
#[derive(Debug, Default)]
pub struct Read {
    pub cards: Vec<Card>,
    pub unread: usize,
    pub ignored: Vec<String>,
}

/// The delimiter Excel is told on a first line of its own (`sep=;`), and the text after it.
fn told(text: &str) -> Option<(char, &str)> {
    let (line, rest) = text.split_once('\n')?;
    let line = line.trim_end_matches('\r').trim_matches('"');
    let mut told = line.get(4..).filter(|_| line.get(..4).is_some_and(|word| word.eq_ignore_ascii_case("sep=")))?.chars();
    let delimiter = told.next().filter(|c| !c.is_alphanumeric() && *c != '"')?;
    told.next().is_none().then_some((delimiter, rest))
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

/// How the file writes a date that can be read two ways: a look at every line's dates, before any
/// is read (a big file comes in over several times, and says the same each time).
fn date_order(text: &str, delimiter: char, header: &[String]) -> Option<dates::Order> {
    let (places, french) = columns::dated(header);
    if places.is_empty() {
        return None;
    }
    let mut said = dates::Said::default();
    let mut names = true;
    grid::walk(text, delimiter, |row| {
        if std::mem::take(&mut names) || row.malformed || row.overflow {
            return true;
        }
        places.iter().filter_map(|at| row.fields.get(*at)).all(|value| said.by(value))
    });
    said.order(french)
}

/// Read a contacts CSV. `None` means that no header names a contact field we know.
pub fn read(bytes: &[u8]) -> Option<Read> {
    read_on(bytes, None)
}

/// [`read`] on a day (year, month, day): a date whose year has two digits is the last one that
/// isn't to come.
pub fn read_on(bytes: &[u8], today: Option<(u32, u32, u32)>) -> Option<Read> {
    if bytes.len() > MAX_INPUT_BYTES {
        return None;
    }
    let text = decode::text(bytes);
    let (said_so, text) = told(&text).map_or((None, text.as_str()), |(delimiter, rest)| (Some(delimiter), rest));
    let (delimiter, header) = said_so
        .and_then(|delimiter| Some((delimiter, grid::header(text, delimiter)?)))
        .filter(|(_, header)| columns::recognized(&header.fields) > 0)
        .or_else(|| delimiter(text))?;
    let columns = columns::columns(&header.fields);
    if columns.iter().all(Option::is_none) {
        return None;
    }
    let dates = dates::Dates { order: date_order(text, delimiter, &header.fields), today };
    let mut read = Read { cards: Vec::new(), unread: 0, ignored: Vec::new() };
    // The columns, by their place, that hold something no card has.
    let mut left = [false; MAX_COLUMNS];
    let mut said = 0usize;
    let mut rows = 0usize;
    grid::walk(text, delimiter, |row| {
        rows = rows.saturating_add(1);
        if rows == 1 {
            return true;
        }
        // Past the most, a row is only counted.
        if row.malformed || row.overflow || read.cards.len() >= MAX_CARDS || rows > MAX_ROWS.saturating_add(1) {
            read.unread = read.unread.saturating_add(row.unread());
            return true;
        }
        match row::card(&row.fields, &columns, dates) {
            Some((card, record)) if said.saturating_add(record.said) <= MAX_SAID => {
                said = said.saturating_add(record.said);
                read.cards.push(card);
                record.left.iter().for_each(|at| left.get_mut(*at).into_iter().for_each(|left| *left = true));
            }
            _ => read.unread = read.unread.saturating_add(1),
        }
        true
    });
    for place in left.iter().enumerate().filter_map(|(place, left)| left.then_some(place)) {
        let name = header.fields.get(place).map(|name| columns::said(name)).unwrap_or_default();
        let name = if name.is_empty() { format!("#{}", place.saturating_add(1)) } else { name };
        if !read.ignored.contains(&name) && read.ignored.len() < MAX_IGNORED {
            read.ignored.push(name);
        }
    }
    Some(read)
}
