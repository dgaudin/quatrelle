// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A small RFC 4180 reader. It keeps one record in memory, not the whole file.

use std::iter::Peekable;
use std::str::Chars;

use super::{MAX_COLUMNS, MAX_FIELD_BYTES};

/// One record. `overflow` says a case was capped; `malformed` says its quoting was not RFC 4180.
pub(super) struct Row {
    pub(super) fields: Vec<String>,
    pub(super) overflow: bool,
    pub(super) malformed: bool,
    /// The lines of the file it is made of, the blank ones aside: more than one in a cell of
    /// several, or when a quote never closed took the next ones in.
    pub(super) lines: usize,
}

impl Row {
    /// How many of the file's lines can't be read when this one can't: each of those a quote took
    /// in was someone's.
    pub(super) fn unread(&self) -> usize {
        if self.malformed { self.lines.max(1) } else { 1 }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Start,
    Unquoted,
    Quoted,
    Closed,
}

struct Parser<'a> {
    chars: Peekable<Chars<'a>>,
    delimiter: char,
    state: State,
    fields: Vec<String>,
    field: String,
    field_bytes: usize,
    field_overflow: bool,
    overflow: bool,
    malformed: bool,
    lines: usize,
    /// Whether the line being read has something, and is counted.
    counted: bool,
}

impl<'a> Parser<'a> {
    fn new(text: &'a str, delimiter: char) -> Self {
        Self {
            chars: text.chars().peekable(),
            delimiter,
            state: State::Start,
            fields: Vec::new(),
            field: String::new(),
            field_bytes: 0,
            field_overflow: false,
            overflow: false,
            malformed: false,
            lines: 0,
            counted: false,
        }
    }

    /// Count the lines a record is made of, as they're read.
    fn count(&mut self, c: char) {
        if matches!(c, '\r' | '\n') {
            self.counted = false;
        } else if !self.counted && !c.is_whitespace() {
            self.counted = true;
            self.lines = self.lines.saturating_add(1);
        }
    }

    fn push(&mut self, c: char) {
        if self.field_overflow {
            return;
        }
        let width = c.len_utf8();
        if self.field_bytes.saturating_add(width) > MAX_FIELD_BYTES {
            self.field_overflow = true;
            self.overflow = true;
            return;
        }
        self.field.push(c);
        self.field_bytes = self.field_bytes.saturating_add(width);
    }

    fn end_field(&mut self) {
        if self.fields.len() < MAX_COLUMNS {
            self.fields.push(std::mem::take(&mut self.field));
        } else {
            self.field.clear();
        }
        self.field_bytes = 0;
        self.field_overflow = false;
        self.state = State::Start;
    }

    fn end_row(&mut self) -> Row {
        self.end_field();
        self.counted = false;
        Row {
            fields: std::mem::take(&mut self.fields),
            overflow: std::mem::take(&mut self.overflow),
            malformed: std::mem::take(&mut self.malformed),
            lines: std::mem::take(&mut self.lines),
        }
    }
}

/// The first record that says something, used to choose the delimiter and read the column names.
pub(super) fn header(text: &str, delimiter: char) -> Option<Row> {
    let mut header = None;
    walk(text, delimiter, |row| {
        header = Some(row);
        false
    });
    header
}

impl Row {
    /// Whether it holds nothing at all: a spreadsheet writes such lines (`;;;;`) after the last.
    fn blank(&self) -> bool {
        !self.overflow && !self.malformed && self.fields.iter().all(|field| field.trim().is_empty())
    }
}

/// Read the records until `on_row` says to stop, the blank ones passed over.
pub(super) fn walk(text: &str, delimiter: char, mut on_row: impl FnMut(Row) -> bool) {
    let mut parser = Parser::new(text, delimiter);
    while let Some(c) = parser.chars.next() {
        // An empty line costs nothing: a file can have millions.
        if matches!(c, '\r' | '\n') && parser.state == State::Start && parser.fields.is_empty() {
            continue;
        }
        parser.count(c);
        if parser.state == State::Quoted {
            match c {
                '"' if parser.chars.peek() == Some(&'"') => {
                    parser.chars.next();
                    parser.push('"');
                }
                '"' => parser.state = State::Closed,
                _ => parser.push(c),
            }
            continue;
        }
        match c {
            '\r' | '\n' => {
                if c == '\r' && parser.chars.peek() == Some(&'\n') {
                    parser.chars.next();
                }
                let row = parser.end_row();
                if !row.blank() && !on_row(row) {
                    return;
                }
            }
            c if c == parser.delimiter => parser.end_field(),
            '"' => match parser.state {
                State::Start => parser.state = State::Quoted,
                State::Closed => {
                    parser.malformed = true;
                    parser.push('"');
                    parser.state = State::Unquoted;
                }
                _ => parser.push('"'),
            },
            _ => {
                if parser.state == State::Closed {
                    parser.malformed = true;
                }
                parser.push(c);
                parser.state = State::Unquoted;
            }
        }
    }
    if parser.state == State::Quoted {
        parser.malformed = true;
    }
    if parser.state != State::Start || !parser.fields.is_empty() {
        let row = parser.end_row();
        if !row.blank() {
            on_row(row);
        }
    }
}
