// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What must hold of a server's words once they are said, whatever they are: looked at by the tests
//! and by the `sip` fuzz target.

use super::super::{line_asked, server_asked, user_asked};
use super::{LONG_NUMBER, LONGEST, PIECE, Words, is_apart};

/// The masks: what is in them isn't of a name.
const MASKS: [&str; 10] = ["<server>", "<line>", "<user>", "<device>", "<certificate>", "<issuer>", "<address>", "<name>", "<number>", "<...>"];

/// A hostile server's words, about names as they may be typed: `data` is a line, a user, a server, a
/// certificate's name and the words, parted by `~`; in the words, `$0` to `$3` are those names, and
/// `$4` to `$7` the end of them. `Err` says what doesn't hold.
pub fn fuzz_words(data: &[u8]) -> Result<(), String> {
    let data = String::from_utf8_lossy(data);
    let mut parts = data.splitn(5, '~');
    let mut next = || parts.next().unwrap_or_default();
    let names = [
        (line_asked(next()).unwrap_or_default(), "<line>"),
        (user_asked(next()).unwrap_or_default(), "<user>"),
        (server_asked(next()).map(|s| s.host).unwrap_or_default(), "<server>"),
        // As a certificate's names are its owner's: anything.
        (next().to_string(), "<certificate>"),
    ];
    let mut text = next().to_string();
    for (n, (name, _)) in names.iter().enumerate() {
        let half = name.char_indices().nth(name.chars().count() / 2).map_or(0, |(i, _)| i);
        text = text.replace(&format!("${n}"), name).replace(&format!("${}", n + names.len()), name.get(half..).unwrap_or_default());
    }
    holds(&names, &text).map(|_| ())
}

/// What is said of `text` by whoever knows `names`, once it was looked at: one short line, without a
/// name known nor [`PIECE`] characters of one in a row, nor a long number, nor an address of mail.
pub(super) fn holds(names: &[(String, &'static str)], text: &str) -> Result<String, String> {
    let mut words = Words::new(false);
    for (name, word) in names {
        words.hide(name, word);
    }
    let said = words.theirs(text);
    if !said.is_ascii() || said.len() > LONGEST + 4 || said.bytes().any(|b| b.is_ascii_control()) {
        return Err(format!("not one short line: {said:?}"));
    }
    if said.contains('@') || said.as_bytes().windows(LONG_NUMBER).any(|w| w.iter().all(u8::is_ascii_digit)) {
        return Err(format!("a number or an address: {said:?}"));
    }
    match names.iter().find_map(|(name, _)| left_of(name, &said).map(|left| (name, left))) {
        Some((name, left)) => Err(format!("{left:?} of {name:?} is left of {text:?}: {said:?}")),
        None => Ok(said),
    }
}

/// What of `name` is found in `said`, in either's case.
pub(super) fn left_of(name: &str, said: &str) -> Option<String> {
    let mut said = said.to_ascii_lowercase();
    for mask in MASKS {
        said = said.replace(mask, "\n");
    }
    let parts = |t: &str| t.split(is_apart).filter(|p| !p.is_empty()).map(str::to_string).collect::<Vec<_>>();
    let (said, name) = (parts(&said), parts(&name.to_ascii_lowercase()));
    // Nothing could be said of one without a letter or a digit.
    if !name.iter().any(|p| p.bytes().any(|b| b.is_ascii_alphanumeric())) {
        return None;
    }
    if let [name] = &name[..]
        && let Some(whole) = said.iter().find(|w| w.contains(name.as_str()))
    {
        return Some(whole.clone());
    }
    let pieces = name.iter().flat_map(|p| p.as_bytes().windows(PIECE)).filter_map(|p| std::str::from_utf8(p).ok());
    pieces.map(str::to_string).find(|p| said.iter().any(|w| w.contains(p.as_str())))
}
