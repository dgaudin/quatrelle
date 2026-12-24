// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What of names and of a server's words is said: the check's output is made to be sent back, so
//! what names a person, a line or a computer is a word in its place (`<line>`, `<server>`), unless
//! the person at the screen asked to see it.
//!
//! A server may say a name we know in any way it likes, and names, numbers and addresses nobody told
//! us of. So a word of its goes whole when it holds a name known, or four characters of one in a row,
//! whatever is written between them; and when it looks like a number of six digits or more, an
//! address, a computer's name or a person's. Days, hours and the short codes of a refusal stay.

use std::collections::HashSet;
use std::net::IpAddr;

use quatrelle_model::search::fold_word;

use super::super::assumed;

mod held;

#[doc(hidden)]
pub use held::fuzz_words;

/// The longest text of a server's shown, before the dots that say it was cut; and how much of one is
/// read.
const LONGEST: usize = 200;
const READ: usize = LONGEST * 4;
/// A word this long is no word: a nonce, a key, an identifier.
const WORD_MAX: usize = 24;
/// This many characters of a name, in a row, say it nearly as well as the whole.
const PIECE: usize = 4;
/// A number this long may be a telephone's, and one with this many digits is one, whatever is among
/// them.
const NUMBER: usize = 4;
const LONG_NUMBER: usize = 6;
/// What parts words, with blanks.
const APART: [char; 16] = [',', ';', '/', '=', '"', '\'', '(', ')', '<', '>', '[', ']', '{', '}', '|', '`'];
/// What stands for a character that isn't ASCII, while words are looked at.
const OTHER: char = '\u{1}';

const ADDRESS: &str = "<address>";
const NUMBERED: &str = "<number>";
const NAMED: &str = "<name>";
const DEVICE: &str = "<device>";
const UNSAID: &str = "<...>";

/// The names known, and whether they are shown.
pub(super) struct Words {
    shown: bool,
    /// The longest first: a name holds others.
    known: Vec<Known>,
    /// Every [`PIECE`] of them.
    pieces: HashSet<[u8; PIECE]>,
}

/// A name known, and the word said in its place.
struct Known {
    word: &'static str,
    parts: Vec<Shape>,
    address: bool,
}

/// A word as it is compared, in lower case: as it is written, and its letters and digits alone, so
/// that `20-01` is `2001`.
struct Shape {
    whole: String,
    bare: String,
}

impl Shape {
    fn of(word: &str) -> Shape {
        let whole = word.to_ascii_lowercase();
        let bare = whole.chars().filter(char::is_ascii_alphanumeric).collect();
        Shape { whole, bare }
    }

    fn holds(&self, part: &Shape) -> bool {
        self.whole.contains(&part.whole) || !part.bare.is_empty() && self.bare.contains(&part.bare)
    }

    fn pieces(&self) -> impl Iterator<Item = [u8; PIECE]> {
        [&self.whole, &self.bare].into_iter().flat_map(|t| t.as_bytes().windows(PIECE)).filter_map(|p| p.try_into().ok())
    }
}

impl Known {
    fn is_in(&self, word: &Shape) -> bool {
        let short = self.parts.iter().all(|p| p.whole.len() < 2);
        self.parts.iter().any(|p| {
            if self.parts.len() == 1 || p.whole.len() >= PIECE {
                word.holds(p)
            } else {
                // One of several, too short to be looked for within words: the `Al` of `Al O'Brien`.
                (p.whole.len() > 1 || short) && !p.bare.is_empty() && word.bare == p.bare
            }
        })
    }
}

impl Words {
    pub(super) fn new(shown: bool) -> Words {
        Words { shown, known: Vec::new(), pieces: HashSet::new() }
    }

    /// `name` is never said from now on, but as `word`.
    pub(super) fn hide(&mut self, name: &str, word: &'static str) {
        self.learn(name, word);
        if !name.is_ascii() {
            // As it is written where there are no accents.
            self.learn(&fold_word(name), word);
        }
    }

    fn learn(&mut self, name: &str, word: &'static str) {
        let name = on_one_line(name.chars());
        let parts: Vec<Shape> = name.split(is_apart).map(Shape::of).filter(|p| !p.whole.is_empty()).collect();
        // What has neither letters nor digits says nothing; what isn't ASCII is never said.
        if parts.iter().any(|p| !p.bare.is_empty()) {
            self.pieces.extend(parts.iter().flat_map(Shape::pieces));
            self.known.push(Known { word, parts, address: name.parse::<IpAddr>().is_ok() });
            self.known.sort_by_key(|k| std::cmp::Reverse(k.parts.iter().map(|p| p.whole.len()).sum::<usize>()));
        }
    }

    /// A name of the check's own, or the word for it.
    pub(super) fn name(&self, name: &str, word: &str) -> String {
        if self.shown { shortened(clean(name)) } else { word.to_string() }
    }

    /// Words of the server's, on one line and short, without what they name.
    pub(super) fn theirs(&self, text: &str) -> String {
        if self.shown {
            return shortened(clean(text));
        }
        let text = read(text);
        let mut out = String::with_capacity(text.len());
        let mut rest = text.as_str();
        while let Some(c) = rest.chars().next() {
            // Only ASCII is left: each byte is a character.
            let taken = if is_apart(c) {
                out.push(c);
                1
            } else if let Some((taken, said)) = self.groups(rest) {
                out.push_str(said);
                taken
            } else {
                let word = word_of(rest);
                out.push_str(&self.word(word));
                word.len()
            };
            rest = rest.get(taken..).unwrap_or_default();
        }
        shortened(out)
    }

    /// A word, or what is said in its place.
    fn word(&self, word: &str) -> String {
        let Some(said) = self.instead(word) else { return word.to_string() };
        // `<server>:5061`: the ports of telephones say nothing of anyone, and matter.
        if let Some((host, port)) = word.rsplit_once(':')
            && port.parse::<u16>().is_ok_and(|p| [assumed::SECURE_PORT, assumed::CLEAR_PORT].contains(&p))
            && self.known.iter().any(|k| matches!(&k.parts[..], [p] if p.whole.eq_ignore_ascii_case(host)))
            && !self.is_known(&Shape::of(&format!(":{port}")))
        {
            return format!("{said}:{port}");
        }
        let end = word.chars().last().filter(|c| matches!(c, '.' | ':' | '!' | '?'));
        end.map_or(said.to_string(), |c| format!("{said}{c}"))
    }

    /// What is said in the place of a word, if it isn't to be said.
    fn instead(&self, word: &str) -> Option<&'static str> {
        let (shape, looks) = (Shape::of(word), looks_like(word));
        // `2001:db8::1` isn't the line 2001.
        let known = self.known.iter().find(|k| (k.address || looks != Some(ADDRESS)) && k.is_in(&shape));
        known.map(|k| k.word).or(looks).or_else(|| self.is_known(&shape).then_some(UNSAID))
    }

    /// Whether a word holds a name known, or a piece of one.
    fn is_known(&self, word: &Shape) -> bool {
        word.pieces().any(|p| self.pieces.contains(&p)) || self.known.iter().any(|k| k.is_in(word))
    }

    /// A number written in groups (`01 23 45 67 89`, `+44 (0)20 7946`) at the beginning of `text`: its
    /// length, and what is said in its place, if it isn't to be said.
    fn groups(&self, text: &str) -> Option<(usize, &'static str)> {
        let is_group = |w: &str| {
            w.bytes().any(|b| b.is_ascii_digit())
                && w.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.'))
                && looks_like(w) != Some(ADDRESS)
                && !is_moment(w)
        };
        let (mut digits, mut groups, mut at, mut end) = (String::new(), 0, 0, 0);
        while let Some(word) = text.get(at..).map(word_of).filter(|w| is_group(w)) {
            digits.extend(word.chars().filter(char::is_ascii_digit));
            groups += 1;
            end = at + word.len();
            at = end + text.get(end..)?.bytes().take_while(|b| matches!(b, b' ' | b'(' | b')' | b'/')).count();
        }
        let shape = Shape::of(&digits);
        if groups < 2 {
            None
        } else if let Some(k) = self.known.iter().find(|k| k.is_in(&shape)) {
            Some((end, k.word))
        } else {
            (digits.len() >= LONG_NUMBER || self.is_known(&shape)).then_some((end, NUMBERED))
        }
    }
}

fn is_apart(c: char) -> bool {
    c.is_whitespace() || APART.contains(&c)
}

/// The word `text` begins with.
fn word_of(text: &str) -> &str {
    text.split(is_apart).next().unwrap_or_default()
}

/// What stands for a word that names something, by the look of it.
fn looks_like(word: &str) -> Option<&'static str> {
    if word.contains([OTHER, '@', '\\']) {
        return Some(NAMED);
    }
    let encoded = |p: &[u8]| matches!(p, [b'%', a, b] if a.is_ascii_hexdigit() && b.is_ascii_hexdigit());
    if word.as_bytes().windows(3).any(encoded) {
        return Some(UNSAID);
    }
    let bare = word.trim_matches(|c: char| !c.is_ascii_alphanumeric());
    let digits = bare.bytes().filter(u8::is_ascii_digit).count();
    let letters = bare.bytes().filter(u8::is_ascii_alphabetic).count();
    if is_moment(bare) {
        None
    } else if is_device(bare) {
        Some(DEVICE)
    } else if is_address(word) || is_address(bare) {
        Some(ADDRESS)
    } else if digits >= LONG_NUMBER || digits >= NUMBER && letters == 0 {
        Some(NUMBERED)
    } else if word.len() >= WORD_MAX {
        Some(UNSAID)
    } else if is_host(bare) || digits > 0 && letters > 0 && bare.len() >= PIECE && !is_technical(bare, digits, letters) {
        Some(NAMED)
    } else {
        None
    }
}

/// A day (`2026-12-24`) or an hour (`10:30`, `10:30:59`).
fn is_moment(word: &str) -> bool {
    let two = |p: &str, most: u8| p.len() == 2 && p.bytes().all(|b| b.is_ascii_digit()) && p.parse::<u8>().is_ok_and(|n| n <= most);
    let year = |p: &str| p.split_at_checked(2).is_some_and(|(age, rest)| matches!(age, "19" | "20") && two(rest, 99));
    let (day, hour) = (word.split('-').collect::<Vec<_>>(), word.split(':').collect::<Vec<_>>());
    matches!(&day[..], [y, m, d] if year(y) && two(m, 12) && two(d, 31))
        || matches!(&hour[..], [h, m] if two(h, 23) && two(m, 59))
        || matches!(&hour[..], [h, m, s] if two(h, 23) && two(m, 59) && two(s, 59))
}

/// A MAC address, however it is written, after `SEP` or not.
fn is_device(word: &str) -> bool {
    let hex = |w: &str, len: usize| w.len() == len && w.bytes().all(|b| b.is_ascii_hexdigit());
    let named = word.get(..3).filter(|p| p.eq_ignore_ascii_case("SEP")).and_then(|_| word.get(3..)).unwrap_or(word);
    let groups: Vec<&str> = named.split([':', '-', '.']).collect();
    match groups.len() {
        // Twelve digits are a telephone's number.
        1 => hex(named, 12) && (named.len() < word.len() || named.bytes().any(|b| b.is_ascii_alphabetic())),
        3 => groups.iter().all(|g| hex(g, 4)),
        6 => groups.iter().all(|g| hex(g, 2)),
        _ => false,
    }
}

/// An IP address, with a port or a network card's name, or as a host's name has it (`ip-192-0-2-1`).
fn is_address(word: &str) -> bool {
    let host = word.rsplit_once(':').filter(|(_, port)| port.bytes().all(|b| b.is_ascii_digit())).map_or(word, |(host, _)| host);
    let card = word.split('%').next().unwrap_or_default();
    let groups: Vec<bool> = word.split(['-', '_', '.', ':']).map(|g| g.parse::<u8>().is_ok()).collect();
    [word, host, card].iter().any(|w| w.parse::<IpAddr>().is_ok())
        || groups.windows(4).any(|four| four.iter().all(|g| *g))
        // An IPv6 one, or a piece of it.
        || word.bytes().filter(|b| *b == b':').count() > 1 && word.bytes().all(|b| b.is_ascii_hexdigit() || matches!(b, b':' | b'.'))
}

/// A host's name, in its domain, with a port or not.
fn is_host(word: &str) -> bool {
    let host = word.rsplit_once(':').filter(|(_, port)| port.bytes().all(|b| b.is_ascii_digit())).map_or(word, |(host, _)| host);
    host.rsplit_once('.').is_some_and(|(_, top)| {
        top.len() > 1 && top.bytes().any(|b| b.is_ascii_alphabetic()) && top.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

/// A word of letters and digits names a computer, an account or a telephone, but for those of the
/// trade: `TLSv1.2`, `SHA256`, `IPv6`, `X.509`, `v15`.
fn is_technical(word: &str, digits: usize, letters: usize) -> bool {
    const KINDS: [&str; 8] = ["tls", "tlsv", "ssl", "sslv", "sha", "aes", "ipv", "rfc"];
    let kind = word.split(|c: char| !c.is_ascii_alphabetic()).next().unwrap_or_default();
    kind.len() == letters && (letters == 1 && digits < NUMBER || digits <= NUMBER && KINDS.iter().any(|k| k.eq_ignore_ascii_case(kind)))
}

/// Text on one line: neither a control character nor one that turns the line around is left, and
/// [`OTHER`] is in the place of each that isn't ASCII.
fn on_one_line(text: impl Iterator<Item = char>) -> String {
    let seen: String = text
        .filter(|c| !quatrelle_model::pim::teams::is_invisible(*c))
        .map(|c| if c.is_whitespace() || c.is_control() { ' ' } else { c })
        .map(|c| if c.is_ascii() { c } else { OTHER })
        .collect();
    seen.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The beginning of a text, on one line; a word cut there is left out, as what is left of it could be
/// the beginning of a name.
fn read(text: &str) -> String {
    let mut out = on_one_line(text.chars().take(READ));
    let cut = |c: Option<char>| c.is_some_and(|c| !c.is_whitespace());
    if cut(text.chars().nth(READ)) && cut(text.chars().nth(READ - 1)) {
        out.truncate(out.rfind(is_apart).map_or(0, |i| i + 1));
    }
    out
}

/// Text on one line and in ASCII, all of its names left.
fn clean(text: &str) -> String {
    on_one_line(text.chars().take(READ)).replace(OTHER, "?")
}

/// A line no longer than is shown, cut between two words: neither what stands for a name nor what the
/// dots would lengthen is left in half.
fn shortened(mut line: String) -> String {
    if line.len() > LONGEST {
        let whole = line.get(LONGEST..).is_some_and(|rest| rest.starts_with(is_apart));
        line.truncate(LONGEST);
        if let Some(open) = line.rfind('<').filter(|i| !line.get(*i..).unwrap_or_default().contains('>')) {
            line.truncate(open);
        } else if let Some(last) = line.rfind(is_apart).filter(|_| !whole) {
            line.truncate(last + 1);
        }
        line.push_str(if line.ends_with(is_apart) { "..." } else { " ..." });
    }
    line
}

#[cfg(test)]
mod tests;
