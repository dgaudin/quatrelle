// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What of names and of a server's words is said: the check's output is made to be sent back, so
//! what names a person, a line or a computer is a word in its place (`<line>`, `<server>`), unless
//! the person at the screen asked to see it.

use std::net::IpAddr;

/// The longest text of a server's shown.
const LONGEST: usize = 200;
/// A word this long is no word: a nonce, a key, an identifier.
const WORD_MAX: usize = 24;
/// A number this long may be a telephone's.
const NUMBER: usize = 4;

/// The names known, and whether they are shown.
pub(super) struct Words {
    shown: bool,
    known: Vec<(String, &'static str)>,
}

impl Words {
    pub(super) fn new(shown: bool) -> Words {
        Words { shown, known: Vec::new() }
    }

    /// `name` is never said from now on, but as `word`.
    pub(super) fn hide(&mut self, name: &str, word: &'static str) {
        let name = name.trim().to_ascii_lowercase();
        if !name.is_empty() && !self.known.iter().any(|(k, _)| *k == name) {
            self.known.push((name, word));
            // The longest first: a name holds others.
            self.known.sort_by_key(|(k, _)| std::cmp::Reverse(k.len()));
        }
    }

    /// A name of the check's own, or the word for it.
    pub(super) fn name(&self, name: &str, word: &str) -> String {
        if self.shown { clean(name) } else { word.to_string() }
    }

    /// Words of the server's, on one line and short, without what they name.
    pub(super) fn theirs(&self, text: &str) -> String {
        let text = clean(text);
        if self.shown {
            return text;
        }
        let mut out = String::with_capacity(text.len());
        let mut rest = text.as_str();
        while let Some(c) = rest.chars().next() {
            // Only ASCII is left: each byte is a character.
            let known = self.known.iter().find(|(k, _)| rest.get(..k.len()).is_some_and(|r| r.eq_ignore_ascii_case(k)));
            let word = if is_word(c) && !out.ends_with(is_word) { rest.split(|c| !is_word(c)).next().unwrap_or_default() } else { "" };
            // `<server>:5061`: a port says nothing, and matters.
            let port = out.ends_with('>') && word.strip_prefix(':').is_some_and(|p| p.parse::<u16>().is_ok());
            let stands = told(word).filter(|_| !port);
            let (taken, said) = match (known, stands) {
                // An address that only begins as a line's number does.
                (Some((k, _)), Some("<address>")) if k.parse::<IpAddr>().is_err() => (word.len(), "<address>"),
                (Some((k, word)), _) => (k.len(), *word),
                // One that holds a known name is looked at a character at a time.
                (None, Some(said)) if !self.known.iter().any(|(k, _)| word.to_ascii_lowercase().contains(k.as_str())) => (word.len(), said),
                _ => (1, rest.get(..1).unwrap_or_default()),
            };
            out.push_str(said);
            rest = rest.get(taken.max(1)..).unwrap_or_default();
        }
        out
    }
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | ':' | '@' | '-' | '_' | '+')
}

/// What stands for a word that names something nobody told us of.
fn told(word: &str) -> Option<&'static str> {
    let word = word.trim_matches(['.', ':', '-', '_']);
    let hex = |w: &str| w.len() == 12 && w.bytes().all(|b| b.is_ascii_hexdigit());
    let host = word.rsplit_once(':').map_or(word, |(host, port)| if port.bytes().all(|b| b.is_ascii_digit()) { host } else { word });
    if word.contains('@') {
        Some("<name>")
    } else if host.parse::<IpAddr>().is_ok() || word.parse::<IpAddr>().is_ok() {
        Some("<address>")
    } else if word.get(..3).is_some_and(|p| p.eq_ignore_ascii_case("SEP")) && word.get(3..).is_some_and(hex) || hex(word) {
        Some("<device>")
    } else if word.bytes().filter(u8::is_ascii_digit).count() >= NUMBER && word.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.'))
    {
        Some("<number>")
    } else if word.len() >= WORD_MAX {
        Some("<...>")
    } else if host.rsplit_once('.').is_some_and(|(_, top)| top.len() > 1 && top.bytes().all(|b| b.is_ascii_alphabetic())) {
        Some("<name>")
    } else {
        None
    }
}

/// Text on one line, in ASCII, of a bounded length: neither a control character nor one that turns
/// the line around is left.
fn clean(text: &str) -> String {
    let seen: String = text
        .chars()
        .take(LONGEST * 4)
        .filter(|c| !quatrelle_model::pim::teams::is_invisible(*c))
        .map(|c| if c.is_whitespace() || c.is_control() { ' ' } else { c })
        .map(|c| if c.is_ascii() { c } else { '?' })
        .collect();
    let mut out = seen.split_whitespace().collect::<Vec<_>>().join(" ");
    if out.len() > LONGEST {
        out.truncate(LONGEST);
        out.push_str("...");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(shown: bool) -> Words {
        let mut w = Words::new(shown);
        for (name, word) in
            [("cucm.example", "<server>"), ("cucm", "<server>"), ("2001", "<line>"), ("riley", "<user>"), ("02aabbccddee", "<device>")]
        {
            w.hide(name, word);
        }
        w
    }

    #[test]
    fn what_a_server_says_names_nobody() {
        for (said, kept) in [
            ("Unable to find device/user in database", "Unable to find device/user in database"),
            ("Riley on CUCM.example:5061 line 2001", "<user> on <server>:5061 line <line>"),
            ("device SEP02AABBCCDDEE at 192.0.2.4", "device SEP<device> at <address>"),
            ("device SEP0011223344FF, 0011223344ff", "device <device>, <device>"),
            ("at 192.0.2.4:5060 and 2001:db8::1", "at <address> and <address>"),
            ("ask zoe@studio.example or pub.studio.example", "ask <name> or <name>"),
            ("call +33 123456789 or 5550", "call +33 <number> or <number>"),
            ("nonce GBauADss2qoWr6k9y3hGGVDAqnLfoLk5", "nonce <...>"),
            ("cucm:5061, 192.0.2.1:5061, 2001", "<server>:5061, <address>, <line>"),
            ("a.bc 1.2 x v1.0", "<name> 1.2 x v1.0"),
            ("DB config error. Retry", "DB config error. Retry"),
        ] {
            assert_eq!(words(false).theirs(said), kept, "{said}");
        }
        assert_eq!(words(true).theirs("Riley at 192.0.2.4"), "Riley at 192.0.2.4");
        assert_eq!((words(false).name("2001", "<line>"), words(true).name("2001", "<line>")), ("<line>".into(), "2001".into()));
    }

    #[test]
    fn a_servers_words_stay_on_one_short_line() {
        for shown in [false, true] {
            let said = words(shown).theirs("a\r\nyes\u{1b}[2J\u{202E}x\u{2028}\u{200B}y \u{e9}\0");
            assert_eq!(said, "a yes [2Jx y ?");
            let long = words(shown).theirs(&"ab ".repeat(100_000));
            assert!(long.len() <= LONGEST + 3 && long.ends_with("..."));
        }
    }
}
