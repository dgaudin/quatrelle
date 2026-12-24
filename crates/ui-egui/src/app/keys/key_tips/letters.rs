// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The letters of a ribbon's buttons: taken from each one's name in the language shown, no two
//! alike and none the start of another's, so a code is done as its last letter is typed. The same
//! names in the same order always get the same letters. Where the language isn't written in Latin
//! letters, they come from the name's English: every keyboard types those.

use std::collections::HashSet;

use crate::i18n::{self, Lang};

/// The letters that begin the longer codes, never one alone: `Z` and `Y` one more, `X` two more.
const TWO: [char; 2] = ['Z', 'Y'];
const THREE: char = 'X';
/// What is read of a name, at most: a Quick Step's or a view's is the user's.
const NAME_CHARS: usize = 80;

/// A button's name without the keys said after it: `Bold (Ctrl+B)` is Bold.
pub(crate) fn bare(label: &str) -> &str {
    let label = label.trim();
    match label.strip_suffix([')', '）']).and_then(|l| l.rfind(['(', '（'])) {
        Some(i) if i > 0 => label.get(..i).map_or(label, str::trim_end),
        _ => label,
    }
}

/// Whether the language's names are written in other letters than a keyboard's A to Z.
fn other_script(lang: Lang) -> bool {
    lang.cjk() || lang.rtl() || lang.code() == "ru"
}

/// The letters A to Z of a name, its words' first ones first, each once.
fn candidates(name: &str) -> Vec<char> {
    let cut: String = bare(name).chars().take(NAME_CHARS).collect();
    let folded = quatrelle_engine::model::search::fold_word(&cut).to_uppercase();
    let mut firsts = Vec::new();
    let mut others = Vec::new();
    let mut inside = false;
    for c in folded.chars() {
        if c.is_ascii_uppercase() {
            if inside { others.push(c) } else { firsts.push(c) }
        }
        // An apostrophe ends a word: the A of "l'archive" begins one.
        inside = c.is_alphanumeric();
    }
    let mut seen = HashSet::new();
    firsts.into_iter().chain(others).filter(|c| seen.insert(*c)).collect()
}

/// A code for each of `names`, in their order.
pub(crate) fn assign<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let lang = i18n::current();
    let mut taken: HashSet<String> = HashSet::new();
    names
        .into_iter()
        .map(|name| {
            let english = other_script(lang).then(|| i18n::english_of(name).or_else(|| i18n::english_of(bare(name)))).flatten();
            let own = candidates(english.as_deref().unwrap_or(name));
            let code = free(&own, &taken);
            taken.insert(code.clone());
            code
        })
        .collect()
}

/// The first code nobody has: one of the name's letters, two with one of them, then any.
fn free(own: &[char], taken: &HashSet<String>) -> String {
    let single = |c: &char| !TWO.contains(c) && *c != THREE;
    let ones = own.iter().filter(|c| single(c)).map(char::to_string);
    let twos = |letters: Vec<char>| TWO.into_iter().flat_map(move |p| letters.clone().into_iter().map(move |c| format!("{p}{c}")));
    let all = || ('A'..='Z').collect::<Vec<char>>();
    let threes = all().into_iter().flat_map(|a| ('A'..='Z').map(move |b| format!("{THREE}{a}{b}")));
    ones.chain(twos(own.to_vec()))
        .chain(all().into_iter().filter(|_| own.is_empty()).filter(|c| single(c)).map(|c| c.to_string()))
        .chain(twos(all()))
        .chain(threes)
        .find(|code| !taken.contains(code))
        // Past 700 buttons in a tab: no letter, the mouse still has it.
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(names: &[&str]) -> Vec<String> {
        assign(names.iter().copied())
    }

    /// The first letter of a word, then another of the name's, then two: never the same, never one
    /// that begins another, whatever the names.
    #[test]
    fn no_two_alike_and_none_begins_another() {
        assert_eq!(codes(&["Reply", "Reply all", "Delete", "Rules"]), ["R", "A", "D", "U"]);
        assert_eq!(codes(&["Bold (Ctrl+B)", "Zoom", "Yes"]), ["B", "O", "E"]);
        let same = vec!["Same"; 400];
        for names in [same, vec![""; 90], vec!["日本", "…", "7", "(x)", "()"]] {
            let got = codes(&names);
            assert!(got.iter().all(|c| !c.is_empty()));
            for (i, a) in got.iter().enumerate() {
                assert!(got.iter().enumerate().all(|(j, b)| i == j || !b.starts_with(a.as_str())), "{a} begins another");
            }
            assert_eq!(got, codes(&names), "the same again");
        }
    }

    /// A name's accents and its keys don't count; a hostile one is read a little way.
    #[test]
    fn letters_are_a_keyboards() {
        assert_eq!(codes(&["Écrire", "Étendre à tout"]), ["E", "A"]);
        assert_eq!(bare("Gras (Ctrl+B)"), "Gras");
        assert_eq!(bare("(seul)"), "(seul)");
        assert_eq!(codes(&["é".repeat(1_000_000).as_str()]), ["E"]);
    }
}
