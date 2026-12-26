// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A line in the order it's seen: a PDF draws its characters from the left, one after the other,
//! so Hebrew and Arabic are put in the order they're read in (the Unicode Bidirectional Algorithm,
//! UAX #9), brackets turned, and Arabic letters given the forms they take beside each other
//! (Unicode's presentation forms, where the font has them). Written as they come, a line of
//! Hebrew printed backwards.

use unicode_bidi::{BidiClass, BidiInfo, Level, bidi_class};

/// Longest line ordered (a line of the pages is far shorter).
const MAX_LINE: usize = 20_000;

/// Whether `text` starts in a script written from the right (its first letter does); `None` for
/// one with no letter.
pub(crate) fn is_rtl(text: &str) -> Option<bool> {
    text.chars().find_map(|c| match bidi_class(c) {
        BidiClass::R | BidiClass::AL => Some(true),
        BidiClass::L => Some(false),
        _ => None,
    })
}

/// A character of a script written from the right, or something only such text has.
fn from_right(c: char) -> bool {
    matches!(u32::from(c), 0x0590..=0x08FF | 0x200F | 0x202B | 0x202E | 0x2067 | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF)
}

/// The line `text`, of a paragraph read from the right or not, in the order it's drawn from the
/// left. `has` says whether the font has a character.
pub(crate) fn line(text: &str, rtl: bool, has: impl Fn(char) -> bool) -> String {
    if text.len() > MAX_LINE || (!rtl && !text.chars().any(from_right)) {
        return text.to_string();
    }
    let text = joined(text, has);
    let info = BidiInfo::new(&text, Some(if rtl { Level::rtl() } else { Level::ltr() }));
    let mut out = String::with_capacity(text.len());
    for para in &info.paragraphs {
        let (levels, runs) = info.visual_runs(para, para.range.clone());
        for run in runs {
            let Some(piece) = text.get(run.clone()) else { continue };
            if levels.get(run.start).is_some_and(Level::is_rtl) {
                // Backwards, a mark kept after its letter; what opens to the right opens to the left.
                for cluster in crate::layout::clusters(piece).into_iter().rev() {
                    out.extend(cluster.chars().map(turned));
                }
            } else {
                out.push_str(piece);
            }
        }
    }
    out
}

/// Whether some of `text` is read from the right.
pub(crate) fn has_rtl(text: &str) -> bool {
    text.chars().any(from_right)
}

/// The stretches of a line in the order they're drawn from the left, and whether each is read from
/// the right: for a line whose looks change, each stretch then drawn by [`line`].
pub(crate) fn stretches(text: &str, rtl: bool) -> Vec<(std::ops::Range<usize>, bool)> {
    if text.len() > MAX_LINE {
        return vec![(0..text.len(), false)];
    }
    let info = BidiInfo::new(text, Some(if rtl { Level::rtl() } else { Level::ltr() }));
    let mut out = Vec::new();
    for para in &info.paragraphs {
        let (levels, runs) = info.visual_runs(para, para.range.clone());
        out.extend(runs.into_iter().map(|r| {
            let back = levels.get(r.start).is_some_and(Level::is_rtl);
            (r, back)
        }));
    }
    out
}

/// A bracket as it looks in text read from the right.
fn turned(c: char) -> char {
    const PAIRS: [(char, char); 6] = [('(', ')'), ('[', ']'), ('{', '}'), ('<', '>'), ('«', '»'), ('‹', '›')];
    PAIRS.iter().find_map(|(a, b)| if c == *a { Some(*b) } else { (c == *b).then_some(*a) }).unwrap_or(c)
}

/// The Arabic letters that change with their neighbours: each with its form alone in Unicode's
/// presentation forms, the one after a letter, at a word's start and in its middle following it;
/// and whether it joins the letter after it too (four forms) or not (two).
const LETTERS: [(char, u32, bool); 41] = [
    ('\u{622}', 0xFE81, false),
    ('\u{623}', 0xFE83, false),
    ('\u{624}', 0xFE85, false),
    ('\u{625}', 0xFE87, false),
    ('\u{626}', 0xFE89, true),
    ('\u{627}', 0xFE8D, false),
    ('\u{628}', 0xFE8F, true),
    ('\u{629}', 0xFE93, false),
    ('\u{62A}', 0xFE95, true),
    ('\u{62B}', 0xFE99, true),
    ('\u{62C}', 0xFE9D, true),
    ('\u{62D}', 0xFEA1, true),
    ('\u{62E}', 0xFEA5, true),
    ('\u{62F}', 0xFEA9, false),
    ('\u{630}', 0xFEAB, false),
    ('\u{631}', 0xFEAD, false),
    ('\u{632}', 0xFEAF, false),
    ('\u{633}', 0xFEB1, true),
    ('\u{634}', 0xFEB5, true),
    ('\u{635}', 0xFEB9, true),
    ('\u{636}', 0xFEBD, true),
    ('\u{637}', 0xFEC1, true),
    ('\u{638}', 0xFEC5, true),
    ('\u{639}', 0xFEC9, true),
    ('\u{63A}', 0xFECD, true),
    ('\u{641}', 0xFED1, true),
    ('\u{642}', 0xFED5, true),
    ('\u{643}', 0xFED9, true),
    ('\u{644}', 0xFEDD, true),
    ('\u{645}', 0xFEE1, true),
    ('\u{646}', 0xFEE5, true),
    ('\u{647}', 0xFEE9, true),
    ('\u{648}', 0xFEED, false),
    ('\u{649}', 0xFEEF, false),
    ('\u{64A}', 0xFEF1, true),
    ('\u{67E}', 0xFB56, true),
    ('\u{686}', 0xFB7A, true),
    ('\u{698}', 0xFB8A, false),
    ('\u{6A9}', 0xFB8E, true),
    ('\u{6AF}', 0xFB92, true),
    ('\u{6CC}', 0xFBFC, true),
];

/// The line drawn on both sides of a letter to make a word longer: it joins what's around it.
const TATWEEL: char = '\u{640}';

fn letter(c: char) -> Option<(u32, bool)> {
    LETTERS.iter().find(|(l, ..)| *l == c).map(|(_, first, both)| (*first, *both))
}

/// A vowel or another mark over or under a letter: what's around it joins past it.
fn passed_over(c: char) -> bool {
    matches!(u32::from(c), 0x610..=0x61A | 0x64B..=0x65F | 0x670 | 0x6D6..=0x6DC | 0x6DF..=0x6E4 | 0x6E7..=0x6E8 | 0x6EA..=0x6ED)
}

/// What a lam and the alef after it are drawn as together, alone (the form after a letter is the
/// next one).
fn lam_with(alef: char) -> Option<u32> {
    match alef {
        '\u{622}' => Some(0xFEF5),
        '\u{623}' => Some(0xFEF7),
        '\u{625}' => Some(0xFEF9),
        '\u{627}' => Some(0xFEFB),
        _ => None,
    }
}

/// `text`, its Arabic letters in the forms they take beside each other, as far as `has` says the
/// font has them.
fn joined(text: &str, has: impl Fn(char) -> bool) -> String {
    let chars: Vec<char> = text.chars().collect();
    if !chars.iter().any(|c| letter(*c).is_some()) {
        return text.to_string();
    }
    let next = |i: usize| chars.iter().skip(i + 1).copied().find(|c| !passed_over(*c));
    let mut out = String::with_capacity(text.len());
    // Whether the letter before joins the one after it.
    let mut before = false;
    let mut i = 0;
    while let Some(c) = chars.get(i).copied() {
        i += 1;
        if passed_over(c) {
            out.push(c);
            continue;
        }
        let Some((first, both)) = letter(c) else {
            before = c == TATWEEL;
            out.push(c);
            continue;
        };
        // A lam and its alef are one shape (with no mark between them).
        if c == '\u{644}'
            && let Some(alone) = chars.get(i).copied().and_then(lam_with)
            && let Some(shape) = char::from_u32(alone + u32::from(before)).filter(|s| has(*s))
        {
            out.push(shape);
            i += 1;
            before = false;
            continue;
        }
        let after = both && next(i - 1).is_some_and(|n| n == TATWEEL || letter(n).is_some());
        // Alone, after a letter, before one, between two.
        let form = match (before, after) {
            (false, false) => 0,
            (true, false) => 1,
            (false, true) => 2,
            (true, true) => 3,
        };
        out.push(char::from_u32(first + form).filter(|f| has(*f)).unwrap_or(c));
        before = after;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(text: &str, rtl: bool) -> String {
        line(text, rtl, |_| true)
    }

    /// Hebrew printed backwards: its letters were drawn from the left in the order they're typed.
    #[test]
    fn hebrew_is_drawn_from_the_right() {
        assert_eq!(seen("שלום", true), "םולש");
        assert_eq!(seen("Hello שלום", false), "Hello םולש");
        assert_eq!(seen("פגישה 14:30 (חדר 5)", true), "(5 רדח) 14:30 השיגפ", "numbers as they're read, brackets turned");
        assert_eq!(seen("plain", false), "plain");
        assert_eq!(seen("end.", true), ".end", "the full stop where the line ends");
        assert_eq!(is_rtl("12 שלום"), Some(true));
        assert_eq!(is_rtl("– Hello שלום"), Some(false));
        assert_eq!(is_rtl("12:30"), None);
        // A mark stays with its letter.
        assert_eq!(seen("שָׁב", true), "בשָׁ");
    }

    #[test]
    fn arabic_letters_join() {
        // Beh-yeh-teh ("house"): at the start, in the middle, at the end; drawn from the right.
        assert_eq!(seen("بيت", true), "\u{FE96}\u{FEF4}\u{FE91}");
        // Dal joins what's before it only.
        assert_eq!(seen("بدب", true), "\u{FE8F}\u{FEAA}\u{FE91}");
        // Lam and alef are one shape, alone and after a letter.
        assert_eq!(seen("لا", true), "\u{FEFB}");
        assert_eq!(seen("بلا", true), "\u{FEFC}\u{FE91}");
        // A vowel doesn't part two letters.
        assert_eq!(seen("بَب", true), "\u{FE90}\u{FE91}\u{64E}");
        // A font without the forms: the letters as they are.
        assert_eq!(line("بيت", true, |_| false), "تيب");
    }

    #[test]
    fn hostile_lines_are_left_as_they_are_or_ordered() {
        let long = "ש".repeat(MAX_LINE);
        assert_eq!(seen(&long, true), long);
        for odd in ["\u{202E}\u{202D}\u{2067}abc", "\u{200F}", "\n", "", "(((((", "\u{64E}\u{64E}"] {
            let _ = seen(odd, true);
            let _ = seen(odd, false);
        }
    }
}
