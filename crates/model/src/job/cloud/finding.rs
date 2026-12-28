// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Where the user looks for a file of their Nextcloud ([`Place`]): one folder, or across them
//! all the files last changed, the ones marked with a star, or those whose name holds what was
//! typed; and how a name is compared with what was typed: word by word, neither case nor accents
//! counting ([`name_marks`]).
//!
//! What was typed is the user's own words: a [`Place`] never shows it in `Debug`, so that no log
//! has it. It is one line, [`TERM_MIN`] to [`TERM_MAX`] characters ([`search_term`]).

use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::search::{fold_mapped, fold_word};

/// The fewest characters looked for across all the folders: with one, nearly every name holds it.
pub const TERM_MIN: usize = 2;
/// The most characters looked for.
pub const TERM_MAX: usize = 100;
/// The most words of it that count: the others are left out.
const WORDS_MAX: usize = 8;
/// The most files and folders found by their name that are kept ([`super::Listing::more`] says
/// there were more).
pub const FOUND_MAX: usize = 200;
/// The most files last changed that are asked for.
pub const RECENT_MAX: usize = 50;
/// Why nothing could be looked for across the folders: the server has no such search.
pub const NO_SEARCH: &str = "This Nextcloud server doesn't offer to search for files";
/// Why the favorites couldn't be listed: the server has no such list.
pub const NO_FAVORITES: &str = "This Nextcloud server doesn't offer the list of favorites";

/// What is listed of a user's files.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Place {
    /// What this folder holds (`/`, `/Folder`).
    Folder(String),
    /// The files last changed, the newest first.
    Recent,
    /// The files and folders marked with a star.
    Favorites,
    /// The files and folders whose name holds these words ([`search_term`]).
    Named(String),
}

impl Default for Place {
    fn default() -> Self {
        Place::Folder("/".into())
    }
}

impl std::fmt::Debug for Place {
    // What was typed never goes into a log.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Place::Folder(path) => f.debug_tuple("Folder").field(path).finish(),
            Place::Recent => f.write_str("Recent"),
            Place::Favorites => f.write_str("Favorites"),
            Place::Named(term) => write!(f, "Named({} characters)", term.chars().count()),
        }
    }
}

/// The three ways in of the Nextcloud window, the one last chosen kept for next time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum View {
    /// The files last changed: what is looked for most often.
    #[default]
    Recent,
    Favorites,
    /// The folders, from the one last seen.
    Files,
}

impl View {
    /// The view called `code` ([`View::code`]); `None` for any other word.
    pub fn from_code(code: &str) -> Option<View> {
        [View::Recent, View::Favorites, View::Files].into_iter().find(|v| v.code() == code)
    }

    pub fn code(self) -> &'static str {
        match self {
            View::Recent => "recent",
            View::Favorites => "favorites",
            View::Files => "files",
        }
    }
}

/// What was typed as it is looked for: its words, one space between them, without control or
/// direction characters. `None` when it is too short or too long, or holds no letter to look for.
pub fn search_term(typed: &str) -> Option<String> {
    let hidden = |c: char| c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let kept: String = typed.chars().filter(|c| c.is_whitespace() || !hidden(*c)).collect();
    let term = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    ((TERM_MIN..=TERM_MAX).contains(&term.chars().count()) && !name_words(&term).is_empty()).then_some(term)
}

/// The words of `term`, each looked for on its own, once: "quote 2026" is found in
/// "2026-Quote.pdf".
pub fn name_words(term: &str) -> Vec<&str> {
    let mut seen: Vec<String> = Vec::new();
    let mut words = Vec::new();
    for word in term.split_whitespace() {
        let folded = fold_word(word).into_owned();
        // An accent on its own folds to nothing.
        if folded.is_empty() || seen.contains(&folded) {
            continue;
        }
        seen.push(folded);
        words.push(word);
        if words.len() >= WORDS_MAX {
            break;
        }
    }
    words
}

/// Where `name` holds the words of `term`, in order and apart, to be shown in bold: nothing for a
/// term without words; `None` when a word isn't there. Neither case nor accents count.
pub fn name_marks(name: &str, term: &str) -> Option<Vec<Range<usize>>> {
    let words = name_words(term);
    if words.is_empty() {
        return Some(Vec::new());
    }
    let (folded, from) = fold_mapped(name);
    // Where the letter a byte of the fold comes from starts in `name`; its end past the last.
    let letter = |at: usize| from.get(at).and_then(|o| usize::try_from(*o).ok()).unwrap_or(name.len());
    let mut marks: Vec<Range<usize>> = Vec::new();
    for word in words {
        let word = fold_word(word);
        let before = marks.len();
        for (at, found) in folded.match_indices(&*word) {
            // A letter that folds to several ("œ" to "oe") is marked whole, found by one of them.
            let mut end = at.saturating_add(found.len());
            let last = letter(end.saturating_sub(1));
            while end < from.len() && letter(end) == last {
                end = end.saturating_add(1);
            }
            marks.push(letter(at)..letter(end));
        }
        if marks.len() == before {
            return None;
        }
    }
    marks.sort_by_key(|m| (m.start, m.end));
    let mut apart: Vec<Range<usize>> = Vec::with_capacity(marks.len());
    for mark in marks {
        match apart.last_mut() {
            Some(last) if mark.start <= last.end => last.end = last.end.max(mark.end),
            _ => apart.push(mark),
        }
    }
    Some(apart)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_typed_is_looked_for_on_one_line() {
        assert_eq!(search_term("  site   plan\t2026 ").as_deref(), Some("site plan 2026"));
        assert_eq!(search_term("50%_net").as_deref(), Some("50%_net"));
        assert_eq!(search_term("a\u{0}b\u{202e}c\nd").as_deref(), Some("abc d"), "no control nor direction character");
        for short in ["", " ", "a", " a ", "\u{0}\u{0}\u{0}", "\u{301}\u{301}"] {
            assert_eq!(search_term(short), None, "{short:?}: every name would do");
        }
        assert!(search_term(&"é".repeat(TERM_MAX)).is_some());
        assert_eq!(search_term(&"é".repeat(TERM_MAX + 1)), None);
    }

    #[test]
    fn a_name_is_found_by_its_words_whatever_the_case_and_accents() {
        let marked = |name: &str, term: &str| {
            name_marks(name, term).map(|m| m.into_iter().map(|r| name.get(r).expect("on characters").to_string()).collect::<Vec<_>>())
        };
        assert_eq!(marked("Contrat Dupont.pdf", "contrat"), Some(vec!["Contrat".into()]));
        assert_eq!(marked("Été à Orléans.odt", "ete orleans"), Some(vec!["Été".into(), "Orléans".into()]));
        assert_eq!(marked("2026-Devis.pdf", "devis 2026"), Some(vec!["2026".into(), "Devis".into()]), "in any order");
        assert_eq!(marked("Devis.pdf", "devis 2026"), None, "every word");
        assert_eq!(marked("50%_net.ods", "50%_net"), Some(vec!["50%_net".into()]));
        assert_eq!(marked("50 net.ods", "50%_net"), None, "no wildcard");
        assert_eq!(marked("anything", "  "), Some(vec![]), "nothing asked: every name");
        // Accents written apart (macOS), and words that overlap are marked once.
        assert_eq!(marked("e\u{301}te\u{301}.txt", "été"), Some(vec!["e\u{301}te\u{301}".into()]));
        assert_eq!(marked("contrat", "contr ntrat"), Some(vec!["contrat".into()]));
        // A letter that folds to two is marked whole.
        assert_eq!(marked("Bœuf", "boe"), Some(vec!["Bœ".into()]));
        assert_eq!(marked("Bœuf", "bo"), Some(vec!["Bœ".into()]));
        assert_eq!(marked("Bœuf", "euf"), Some(vec!["œuf".into()]));
    }

    #[test]
    fn what_is_looked_for_never_shows_in_debug() {
        let shown = format!("{:?} {:?}", Place::Named("salary of Zoe".into()), Place::Folder("/Plans".into()));
        assert!(!shown.contains("salary") && !shown.contains("Zoe"), "{shown}");
        assert!(shown.contains("Plans"));
    }

    #[test]
    fn a_view_is_kept_by_its_name() {
        for v in [View::Recent, View::Favorites, View::Files] {
            assert_eq!(View::from_code(v.code()), Some(v));
        }
        assert_eq!(View::from_code("junk"), None);
        assert_eq!(View::default(), View::Recent);
    }
}
