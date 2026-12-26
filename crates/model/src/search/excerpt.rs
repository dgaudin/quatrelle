// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a search found inside an attached file, as the list shows it: the file, and the words
//! around the one looked for.

use super::matching::{has_phrase, has_words, text_words};
use super::*;
use crate::pim::teams::{is_invisible, one_line};

/// Characters shown before the word found, and in all.
const BEFORE: usize = 30;
const SHOWN: usize = 160;

/// Words found in a file attached to a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Excerpt {
    /// The file's name ([`FileText::name`]).
    pub file: String,
    /// Its text around the first word found, on one line, `…` where it's cut.
    pub text: String,
}

/// What a query asks that a message's files may answer: its terms for them, less those the message
/// answers by itself (`own`: whether its summary or its text hold a term).
pub fn asked_of_files(q: &Query, mut own: impl FnMut(&Term) -> bool) -> Vec<Term> {
    let mut terms = Vec::new();
    q.clauses.iter().filter(|c| !c.negated).for_each(|c| looked_for(&c.term, &mut terms));
    terms.retain(|t| match t {
        Term::Words(Field::Any, _) | Term::Phrase(Field::Any, _) => !own(t),
        _ => true,
    });
    terms.into_iter().cloned().collect()
}

/// Where a message's files answer these `terms` ([`asked_of_files`]): the first file holding the
/// most of them, and its words around the first of them. `None` when no file has any.
pub fn file_excerpt(terms: &[Term], files: &[FileText]) -> Option<Excerpt> {
    let held = |f: &FileText| terms.iter().filter(|t| holds(t, &f.text)).count();
    // The first of those that hold the most.
    let (n, file) = files.iter().map(|f| (held(f), f)).rev().max_by_key(|(n, _)| *n)?;
    if n == 0 {
        return None;
    }
    let at = terms.iter().filter(|t| holds(t, &file.text)).filter_map(|t| place(t, &file.text)).min()?;
    Some(Excerpt { file: one_line(&file.name), text: around(&file.text, at) })
}

/// The terms a file's text may answer, in groups and lists too.
fn looked_for<'a>(t: &'a Term, out: &mut Vec<&'a Term>) {
    match t {
        Term::Words(Field::Any | Field::Files, _) | Term::Phrase(Field::Any | Field::Files, _) => out.push(t),
        Term::AnyOf(ts) => ts.iter().for_each(|t| looked_for(t, out)),
        Term::All(cs) => cs.iter().filter(|c| !c.negated).for_each(|c| looked_for(&c.term, out)),
        _ => {}
    }
}

/// Whether a text holds a term's words, or its phrase.
pub fn holds(t: &Term, text: &str) -> bool {
    match t {
        Term::Words(_, ws) => has_words(text, ws),
        Term::Phrase(_, p) => has_phrase(text, p),
        _ => false,
    }
}

/// Where in a text a term's first word is, or its phrase begins.
fn place(t: &Term, text: &str) -> Option<usize> {
    let words = text_words(t);
    let first = words.first()?;
    let mut fallback = None;
    for (at, w) in text.unicode_word_indices() {
        let w = fold_word(w);
        if !(w.starts_with(first.as_str()) || parts(&w).any(|p| p.starts_with(first.as_str()))) {
            continue;
        }
        let Term::Phrase(_, p) = t else { return Some(at) };
        fallback = fallback.or(Some(at));
        // As many characters as the phrase has, and room for a line break's spaces.
        let here: String = text.get(at..)?.chars().take(p.chars().count() * 2 + 8).collect();
        if has_phrase(&here, p) {
            return Some(at);
        }
    }
    fallback
}

/// A text around the byte `at`, on one line.
fn around(text: &str, at: usize) -> String {
    let (before, after) = text.split_at_checked(at).unwrap_or(("", text));
    let mut start = before.len();
    // From a word's beginning.
    for (n, (i, c)) in before.char_indices().rev().enumerate() {
        if n >= BEFORE {
            break;
        }
        if c.is_whitespace() {
            start = i + c.len_utf8();
        }
        if i == 0 {
            start = 0;
        }
    }
    let mut out = String::new();
    if start > 0 {
        out.push('…');
    }
    let mut left = SHOWN;
    let mut space = false;
    for c in before.get(start..).unwrap_or_default().chars().chain(after.chars()) {
        if left == 0 {
            out.push('…');
            break;
        }
        if c.is_whitespace() {
            space = true;
            continue;
        }
        if is_invisible(c) {
            continue;
        }
        if std::mem::take(&mut space) {
            out.push(' ');
        }
        out.push(c);
        left -= 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, text: &str) -> FileText {
        FileText { name: name.into(), text: text.into() }
    }

    fn of(q: &str, own: &str, files: &[FileText]) -> Option<(String, String)> {
        file_excerpt(&asked_of_files(&Query::parse(q), |t| holds(t, own)), files).map(|e| (e.file, e.text))
    }

    #[test]
    fn the_file_and_its_words_around_the_one_found() {
        let long = "word ".repeat(60);
        let files = [file("a.txt", "nothing here"), file("Lease.pdf", &format!("{long}\nthe Résumé of\nthe lease {long}"))];
        let (name, text) = of("resume", "See attached", &files).unwrap();
        assert_eq!(name, "Lease.pdf");
        assert!(text.starts_with("…word word") && text.contains("the Résumé of the lease word") && text.ends_with('…'), "{text}");
        assert!(text.chars().count() < 210);
        assert_eq!(of("lease", "the lease", &files), None, "the message says it itself");
        assert_eq!(of("infile:lease", "the lease", &files).unwrap().0, "Lease.pdf", "asked of the files");
        assert_eq!(of("absent", "", &files), None);
        assert_eq!(of("-lease", "", &files), None, "nothing to show for a word left out");
        assert!(of("\"of the lease\"", "", &files).unwrap().1.contains("of the lease"));
        // What turns the reading round, in a name or a text, isn't shown.
        let turned = [file("lease\u{202E}fdp\n.exe", "the \u{202E}deposit\u{2066} paid")];
        assert_eq!(of("deposit", "", &turned).unwrap(), ("leasefdp .exe".into(), "the deposit paid".into()));
        // The word the message lacks is the one shown.
        assert_eq!(of("ana budget", "from ana", &[file("b.txt", "ana, then the budget")]).unwrap().1, "ana, then the budget");
    }
}
