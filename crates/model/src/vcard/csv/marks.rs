// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The apostrophe that has a spreadsheet keep as text what it would read as a formula: put as a
//! cell is written, taken off as it's read.
//!
//! A spreadsheet cuts the lines at its own separator, whatever ours: a French one cuts at `;`,
//! and our quotes, no longer at a cell's start, hold nothing together. So a formula can begin
//! after a `;`, a tab or a line break inside a value as well as at its start, and each of these
//! pieces is marked on its own. One that begins as a formula does and can't be one, a number or
//! a line of a list, is left as it is: Outlook and Google keep the apostrophe.

use std::borrow::Cow;

/// Where a spreadsheet can cut inside a value.
fn cuts(c: char) -> bool {
    c == ';' || breaks(c)
}

/// What a spreadsheet can also take for a formula's start, before anything else.
fn breaks(c: char) -> bool {
    matches!(c, '\t' | '\r' | '\n')
}

/// Whether a piece begins as a formula does, past the quotes and spaces that can be taken off it.
fn begins(piece: &str) -> bool {
    piece.trim_start_matches(['"', ' ']).starts_with(['=', '+', '-', '@'])
}

/// `+33 2 40 00 00 01`, `-12.5`, `---`: signs and digits, nothing that could name or run anything.
fn number(piece: &str) -> bool {
    piece
        .strip_prefix(['+', '-'])
        .is_some_and(|rest| rest.chars().all(|c| c.is_ascii_digit() || c.is_whitespace() || matches!(c, '.' | '-' | '/' | '(' | ')')))
}

/// A line of a list, `- like this one`: words, with none of what a formula needs to do something
/// (a call's bracket, a program's `|`, another file's quotes, an `=`).
fn listed(piece: &str) -> bool {
    let Some(rest) = piece.trim_start_matches(' ').strip_prefix('-').filter(|rest| rest.starts_with(char::is_whitespace)) else { return false };
    let mut before = ' ';
    let mut chars = rest.chars().peekable();
    while let Some(c) = chars.next() {
        let after = chars.peek().copied().unwrap_or(' ');
        // Every sign a formula has is ASCII, or its full-width form.
        let other = !c.is_ascii() && !('\u{ff00}'..='\u{ffef}').contains(&c);
        let word = c.is_ascii_alphanumeric() || c.is_ascii_whitespace() || matches!(c, '.' | ',' | ':' | '?' | '-' | '/' | '+' | '*' | '%' | '&');
        // An apostrophe inside a word, an address's `@`, and an exclamation mark that ends one.
        let inside = matches!(c, '\'' | '@') && before.is_alphanumeric() && after.is_alphanumeric();
        let ends = c == '!' && (after.is_whitespace() || matches!(after, '!' | '?' | '.'));
        if !(other || word || inside || ends) {
            return false;
        }
        before = c;
    }
    true
}

/// Whether what follows a piece's apostrophes is something the mark can be for: said of more than
/// is marked, so an apostrophe someone else put before a number is taken off too.
fn after_marks(piece: &str, first: bool) -> bool {
    let bare = piece.trim_start_matches('\'');
    begins(bare) || (first && bare.starts_with(breaks))
}

/// The column a value is written in. A spreadsheet that cuts elsewhere than at our commas has the
/// line's first value at a cell's start, and the columns that follow in the same cell as a
/// value's last piece: only the last column's pieces are all theirs.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum At {
    First,
    Between,
    Last,
}

/// Whether a piece is written with a mark: it could be a formula, or its own apostrophe would be
/// taken for one.
fn marked(piece: &str, first: bool, at: At) -> bool {
    if piece.starts_with('\'') {
        return after_marks(piece, first);
    }
    if first && piece.starts_with(breaks) {
        return true;
    }
    let cut = piece.strip_suffix(cuts);
    let text = cut.unwrap_or(piece);
    // Whether the piece is the whole of a cell, however the line is cut.
    let whole = cut.is_some() || at == At::Last || (first && at == At::Between);
    begins(text) && !(whole && (number(text) || listed(text)))
}

/// `value` with the mark before each piece that needs one.
pub(super) fn protect(value: &str, at: At) -> Cow<'_, str> {
    let pieces = || value.split_inclusive(cuts).enumerate().map(|(i, piece)| (piece, i == 0));
    if !pieces().any(|(piece, first)| marked(piece, first, at)) {
        return Cow::Borrowed(value);
    }
    let mut out = String::with_capacity(value.len().saturating_add(8));
    for (piece, first) in pieces() {
        if marked(piece, first, at) {
            out.push('\'');
        }
        out.push_str(piece);
    }
    Cow::Owned(out)
}

/// Whether a piece begins with a mark [`protect`] put.
fn unmarked((i, piece): (usize, &str)) -> Option<&str> {
    piece.strip_prefix('\'').filter(|_| after_marks(piece, i == 0))
}

/// `value` without the marks [`protect`] puts.
pub(super) fn unprotect(value: &str) -> Cow<'_, str> {
    if !value.split_inclusive(cuts).enumerate().any(|piece| unmarked(piece).is_some()) {
        return Cow::Borrowed(value);
    }
    Cow::Owned(value.split_inclusive(cuts).enumerate().map(|(i, piece)| unmarked((i, piece)).unwrap_or(piece)).collect())
}
