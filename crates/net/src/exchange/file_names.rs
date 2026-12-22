// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A search by the names of files (`attachment:`), checked: Exchange's own `attachment:` looks
//! inside the files too (its `QueryString` page: "in the attachment file name or file body"), so
//! what it finds isn't an answer until the names of the message's files say so. They're asked of
//! the server, never the files, for the messages whose source isn't here: this computer's index
//! knows the others' ([`NameCheck`]). The rules are the index's ([`Query::names_may_hold`]).
//!
//! The names are a stranger's: how many, how long, and how many messages one search asks about
//! are bounded.

use std::time::{Duration, Instant};

use quatrelle_model::MessageKey;
use quatrelle_model::job::FileNames;
use quatrelle_model::search::Query;

/// Files of one message whose names are read, the longest name kept, and the most one message's
/// names hold together, in characters.
const MAX_FILES: usize = 1_000;
const MAX_NAME: usize = 1_024;
const MAX_NAMES: usize = 64 << 10;

/// Pages of finds one search reads, messages it asks the files of, and how long it goes on
/// asking: a page whose finds mostly go isn't the end of the search, nor is a server that only
/// gives such pages asked for ever.
const MOST_PAGES: usize = 5;
const MOST_ASKED: usize = 1_000;
const LONGEST: Duration = Duration::from_secs(8);

/// A message's files' names as search reads them, a line each: none has a line break of its own
/// (two names put together aren't one, and one isn't two).
pub(crate) fn lines<S: AsRef<str>>(names: impl IntoIterator<Item = S>) -> String {
    let mut out = String::new();
    let mut left = MAX_NAMES;
    for name in names.into_iter().take(MAX_FILES) {
        let name = name.as_ref().trim();
        if name.is_empty() {
            continue;
        }
        if left == 0 {
            break;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        for c in name.chars().take(MAX_NAME.min(left)) {
            left -= 1;
            out.push(if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') { ' ' } else { c });
        }
    }
    out
}

/// An attached message's name, as the index here gives it: its subject, and `.eml`.
pub(crate) fn message_name(subject: &str) -> String {
    let subject = subject.trim();
    if subject.is_empty() || subject.to_ascii_lowercase().ends_with(".eml") { subject.to_string() } else { format!("{subject}.eml") }
}

/// One search's check of what a server found: what's left to ask, what was told, and the counts
/// for the log.
pub(crate) struct NameCheck<'a> {
    query: &'a Query,
    /// The files' names of the messages asked about, those that go too: one listed by what's here
    /// may have to go by them (`-attachment:`).
    pub names: FileNames,
    began: Instant,
    pages: usize,
    given: usize,
    kept: usize,
    here: usize,
    asked: usize,
    untold: usize,
}

impl<'a> NameCheck<'a> {
    pub fn new(query: &'a Query) -> NameCheck<'a> {
        NameCheck { query, names: Vec::new(), began: Instant::now(), pages: 0, given: 0, kept: 0, here: 0, asked: 0, untold: 0 }
    }

    /// Whether another page of finds may be read (counted).
    pub fn next_page(&mut self) -> bool {
        let more = self.pages < MOST_PAGES && !self.spent();
        self.pages += usize::from(more);
        more
    }

    /// Whether this search has asked about as many messages, or for as long, as one does.
    pub fn spent(&self) -> bool {
        self.asked >= MOST_ASKED || self.began.elapsed() >= LONGEST
    }

    /// A page gave this many messages not seen before.
    pub fn given(&mut self, n: usize) {
        self.given = self.given.saturating_add(n);
    }

    /// One whose source is here: this computer's index says whether it answers.
    pub fn here(&mut self) {
        self.here += 1;
    }

    /// Whether a message found may answer the search, its files being named so (`None`: the
    /// server didn't tell, and it's read as the index reads a message whose files aren't known).
    pub fn admits(&mut self, key: &MessageKey, names: Option<String>) -> bool {
        self.asked += 1;
        let holds = self.query.names_may_hold(names.as_deref().unwrap_or_default());
        match names {
            Some(names) => self.names.push((key.clone(), names)),
            None => self.untold += 1,
        }
        self.kept += usize::from(holds);
        holds
    }

    /// One line in the log: how many the server gave, how many stayed. Never what was searched,
    /// nor a name.
    pub fn log(&self, account: &str) {
        let NameCheck { given, kept, here, asked, untold, pages, .. } = self;
        log::info!(
            "{account}: search by files' names: the server found {given} in {pages} page(s); {kept} kept of {asked} checked \
             ({untold} not told), {here} here already"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Names a stranger wrote: a line break isn't two files, a name and a list of any length are
    /// held to their bounds, a message with nothing named has none.
    #[test]
    fn a_strangers_names_are_bounded_and_stay_apart() {
        assert_eq!(lines(["a.pdf", " ", "b\r\nreport.pdf", "c\u{2028}d"]), "a.pdf\nb  report.pdf\nc d");
        assert_eq!(lines::<&str>([]), "");
        assert_eq!(lines(["é".repeat(5_000)]).chars().count(), MAX_NAME);
        let many = lines(std::iter::repeat_n("x".repeat(2_000), 100_000));
        assert!(many.len() <= MAX_NAMES + MAX_FILES, "{}", many.len());
        assert_eq!(lines(std::iter::repeat_n("a", 5_000)).lines().count(), MAX_FILES);
    }

    /// A search ends: so many pages, so many messages asked about.
    #[test]
    fn a_search_asks_about_so_many_messages() {
        let q = Query::parse("attachment:report");
        let mut c = NameCheck::new(&q);
        assert_eq!((0..100).filter(|_| c.next_page()).count(), MOST_PAGES);
        let key = MessageKey::default();
        assert!(c.admits(&key, Some("report.pdf".into())) && !c.admits(&key, Some("annex.pdf".into())) && !c.admits(&key, None));
        assert_eq!((c.kept, c.untold, c.names.len()), (1, 1, 2));
        while !c.spent() {
            c.admits(&key, None);
        }
        assert_eq!(c.asked, MOST_ASKED);
        let q = Query::parse("-attachment:report");
        assert!(NameCheck::new(&q).admits(&key, None), "as the index: a message whose files aren't known isn't left out");
    }
}
