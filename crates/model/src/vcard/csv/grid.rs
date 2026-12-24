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
    touched: bool,
    overflow: bool,
    malformed: bool,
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
            touched: false,
            overflow: false,
            malformed: false,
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
        self.touched = false;
        Row { fields: std::mem::take(&mut self.fields), overflow: std::mem::take(&mut self.overflow), malformed: std::mem::take(&mut self.malformed) }
    }
}

/// The first record, used to choose the delimiter and read the column names.
pub(super) fn header(text: &str, delimiter: char) -> Option<Row> {
    let mut header = None;
    walk(text, delimiter, 1, |row| {
        header = Some(row);
        false
    });
    header
}

/// Read at most `limit` records, calling `on_row` for each. The answer says whether input was
/// left unread, either because the limit was reached or the callback stopped the walk.
pub(super) fn walk(text: &str, delimiter: char, limit: usize, mut on_row: impl FnMut(Row) -> bool) -> bool {
    let mut parser = Parser::new(text, delimiter);
    let mut rows = 0usize;
    while let Some(c) = parser.chars.next() {
        parser.touched = true;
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
                rows = rows.saturating_add(1);
                let more = parser.chars.peek().is_some();
                if !on_row(row) {
                    return more;
                }
                if rows >= limit {
                    return more;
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
    if parser.touched || !parser.fields.is_empty() || !parser.field.is_empty() || parser.state != State::Start {
        if rows >= limit {
            return true;
        }
        let row = parser.end_row();
        on_row(row);
    }
    false
}
