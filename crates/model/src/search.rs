// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Search: the query language of the search box and an inverted index for fast offline search.
//!
//! The syntax follows the familiar mail-client form: bare words match anywhere (as word
//! prefixes, so `proj` finds "project"), `"quoted phrases"` match as written, and keywords narrow
//! the field: `from:`, `to:` (also `cc:`), `subject:`, `body:`, `attachment:` (the name of a file attached), `infile:` (what's
//! written in the files attached), `has:attachment` /
//! `hasattachments:yes`, `is:unread` / `is:read`, `is:flagged`, `is:complete` (a follow-up
//! marked complete), `is:awaiting` (sent and not
//! answered yet), `larger:` / `smaller:` (a size: `100KB`, `2MB`, bytes alone), and dates:
//! `received:` (also `sent:`, `date:`) a day, month or year, `today`, `"last week"`, a range
//! `2024-01-01..2024-03-31` or `>=2024-03-01`; `after:X` is from X's start on and `before:X`
//! before it ([`dates`]; the names are read in English and French). A leading `-`
//! negates a term. `from:` and `to:` take a list,
//! `from:ana,jun`, matching any of them (terms otherwise must all match). `OR` (in capitals)
//! between two terms matches either, and binds closer than the terms around it: `a b OR c` is
//! a and (b or c), as Gmail reads it. Brackets group terms, `-( … )` negates a group:
//! `(from:ana is:unread) OR -(subject:x body:y)` ([`grouping`]).
//!
//! [`Index`] maps every word of every message to the messages containing it (a `BTreeMap`, so a
//! prefix is one range scan). A query asks the index for candidates and then checks each
//! candidate with [`Query::matches`], so the index may over-approximate but never misses. Words
//! are read [folded](fold_word) on both sides: `resume` finds "Résumé", `résumé` "resume"; a
//! server is asked for what was typed.

use std::borrow::Cow;

use unicode_segmentation::UnicodeSegmentation;

use crate::{EmailAddress, Summary};

mod advanced;
pub mod dates;
mod excerpt;
mod fold;
mod fold_table;
mod grouping;
mod index;
mod matching;
mod parse;

pub use advanced::Advanced;
pub use dates::{DateBound, DatePoint, DateSpec, Edge, Relative};
pub use excerpt::{Excerpt, asked_of_files, file_excerpt, holds};
pub(crate) use fold::words_and_parts;
pub use fold::{MAX_TOKEN_CHARS, fold_mapped, fold_word, index_tokens, is_number, parts, tokens};
#[cfg(test)]
use index::put_varint;
pub use index::{Beside, FolderIndex, Index};
pub use parse::from_people;
use parse::split_tokens;
pub(crate) use parse::split_tokens_with;

/// Lower-cased words of a text (UAX #29 word boundaries), as typed: what a server is asked for.
/// Search itself reads them [folded](fold_word).
pub fn words(text: &str) -> impl Iterator<Item = String> + '_ {
    text.unicode_words().map(str::to_lowercase)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Field {
    Any,
    From,
    To,
    Subject,
    Body,
    /// The names of the files attached, each on its own ([`Doc::names`]).
    Attachment,
    /// What the files attached say ([`Doc::files`]), their names aside.
    Files,
}

/// What one attached file says, as it was read for search.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FileText {
    /// Its name, as the reading pane lists it; a file of an attached message after that message's
    /// (`Minutes.eml › plan.pdf`).
    pub name: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Term {
    /// Words that must all occur as word prefixes in the field.
    Words(Field, Vec<String>),
    /// A phrase that must occur as written (case-insensitive).
    Phrase(Field, String),
    HasAttachment(bool),
    Unread(bool),
    Flagged(bool),
    /// Carries a keyword (`keyword:x`; `category:` names are mapped to keywords by the caller,
    /// and match the keyword spelled as the name too). `is:pinned` is the `$Pinned` keyword.
    Keyword(String),
    /// Its follow-up marked complete and not flagged again since (`is:complete`:
    /// [`Flags::follow_up_complete`](crate::Flags::follow_up_complete)).
    Complete,
    /// Marked high importance by its sender (`is:important`).
    Important,
    /// Carries one of these keywords (`is:categorized`: the caller fills in its categories'
    /// keywords; left empty, any keyword that isn't a system one, `$…`, counts).
    Categorized(Vec<String>),
    /// Bigger than this many bytes (`larger:`), or (`false`) smaller (`smaller:`).
    Size(bool, u64),
    /// Any one of these (`from:ana,jun`, `a OR b`). A negated one is an [`All`](Term::All) of it.
    AnyOf(Vec<Term>),
    /// All of these (a bracketed group, `(from:ana is:unread)`).
    All(Vec<Clause>),
    /// Mail the user sent that nobody has answered yet (`is:awaiting`): the caller works out
    /// which, from every conversation ([`Doc::awaiting`]).
    Awaiting,
    /// Dated within a period (`received:2024`, `after:`, `before:`): named until
    /// [resolved](Query::resolve) against the clock, and matching nothing before.
    Date(DateSpec),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clause {
    pub term: Term,
    pub negated: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub clauses: Vec<Clause>,
    /// What was typed but couldn't be read, in the order typed.
    pub problems: Vec<Problem>,
}

/// Something typed that couldn't be read: left out of the search, or, when it wasn't meant as
/// one (`before: launch`), looked for as the words typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// A date that isn't one (`received:2024-13`, `after:party`): the term as typed.
    Date(String),
}

/// What a query is checked against: the summary and, when cached, the body text.
pub struct Doc<'a> {
    pub summary: &'a Summary,
    pub body: Option<&'a str>,
    /// The names of its files, a line each, when they're known: with its source on this computer.
    /// Unknown, `attachment:` doesn't hold.
    pub names: Option<&'a str>,
    /// What its files say, when they were read for search: words looked for anywhere are found
    /// there too, and `infile:` looks nowhere else. Unknown, `infile:` doesn't hold.
    pub files: Option<&'a [FileText]>,
    /// It came from an [`Index`] search for the query's words: words looked for anywhere are known
    /// to be there, without its body (reading a big mailbox's bodies again for every search was
    /// most of its time). Only those every candidate has: a side of an `OR` is read in the text.
    pub indexed: bool,
    /// The user sent it a while ago and no answer has come ([`Term::Awaiting`]).
    pub awaiting: bool,
}

impl Term {
    /// This term and every term inside it (in a group, in a list), to change them.
    pub fn each_mut(&mut self, f: &mut dyn FnMut(&mut Term)) {
        match self {
            Term::AnyOf(any) => any.iter_mut().for_each(|t| t.each_mut(f)),
            Term::All(all) => all.iter_mut().for_each(|c| c.term.each_mut(f)),
            _ => {}
        }
        f(self);
    }
}

impl Query {
    pub fn is_empty(&self) -> bool {
        self.clauses.is_empty()
    }

    /// Every term, however deep in groups and lists, to change them (a category's name for its
    /// keyword, a date placed in the user's zone).
    pub fn each_term_mut(&mut self, mut f: impl FnMut(&mut Term)) {
        for c in &mut self.clauses {
            c.term.each_mut(&mut f);
        }
    }
}

fn addr_text(list: &[EmailAddress]) -> String {
    let mut s = String::new();
    for a in list {
        s.push_str(&a.name);
        s.push(' ');
        s.push_str(&a.email);
        s.push(' ');
    }
    s
}

/// The text a summary contributes to the index.
pub fn summary_text(m: &Summary) -> String {
    let mut s = String::with_capacity(128 + m.preview.len());
    s.push_str(&m.subject);
    s.push(' ');
    s.push_str(&addr_text(std::slice::from_ref(&m.from)));
    s.push_str(&addr_text(&m.to));
    s.push_str(&addr_text(&m.cc));
    s.push_str(&m.preview);
    s
}

/// A sum of what a summary gives the index ([`summary_text`]) and its number, the same from one
/// run to the next (FNV-1a): a folder's kept index tells by it which messages changed.
pub fn summary_sum(m: &Summary) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut put = |bytes: &[u8]| {
        for &b in bytes.iter().chain(&[0xff]) {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    put(&m.key.uid.to_le_bytes());
    put(m.subject.as_bytes());
    for a in std::iter::once(&m.from).chain(&m.to).chain(&m.cc) {
        put(a.name.as_bytes());
        put(a.email.as_bytes());
    }
    put(m.preview.as_bytes());
    h
}

/// What [`Index::to_bytes`] writes first, and the format's version.
const INDEX_MAGIC: &[u8] = b"MCIX";
const INDEX_VERSION: u8 = 1;
/// What [`FolderIndex::to_bytes`] writes first, and the format's version.
const FOLDER_MAGIC: &[u8] = b"MCFI";
/// Raised whenever what the index holds of a text changes, so a folder kept by an older run is
/// read again (2: words folded; 3: the parts of joined words), or its format does (4: each
/// message's [`summary_sum`]). A text read otherwise from its message isn't one of these: each
/// says by which rule it was read ([`FolderIndex::read_by`]), and is read again on its own.
const FOLDER_VERSION: u8 = 4;
/// The version before, the same words without the sums: still read ([`FolderIndex::from_bytes`]).
const FOLDER_VERSION_UNSUMMED: u8 = 3;
/// Bounds read back from a file: past them the file isn't ours any more (or is damaged), and it
/// is rebuilt.
const MAX_INDEX_DOCS: usize = 8_000_000;
const MAX_INDEX_WORDS: usize = 8_000_000;
const MAX_WORD_BYTES: usize = 160;

#[cfg(test)]
mod tests;
