// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Another program's automatic replies, read from its Sieve script (issue #243): a webmail's
//! filters (SOGo's `sogo` script, for one) can hold a `vacation` action (RFC 5230) that runs in
//! place of Quatrelle's script, or with it when Quatrelle's includes theirs. The server sends one
//! reply at a time: a script that would send two stops (Pigeonhole: "duplicate vacation action
//! not allowed"), and the mail is only kept, none of the rules run.
//!
//! Only what's needed: the subject and text of the first `vacation` command, wherever it sits,
//! and the scripts of the user's it includes (RFC 6609), which run with it. The script is the
//! server's, so hostile: read token by token in one pass, never recursing (nesting costs
//! nothing), within caps on its length, its words, the text kept and the scripts it names; past
//! one of them, what it runs can't be told, and it says so. The scripts it includes are followed
//! each once (they can loop), at most a few.

use super::*;

/// The most of a reply's text or subject kept, in bytes.
const MAX_KEPT: usize = 64 << 10;
/// A longer script isn't read (the client takes no longer one from the server anyway).
const MAX_SCRIPT: usize = MAX_LITERAL;
/// The words read in one script.
const MAX_WORDS: usize = 200_000;
/// The scripts one script includes, each named once.
const MAX_INCLUDES: usize = 32;
/// The scripts read from another program's, through what they include.
const MAX_WALK: usize = 16;

/// What Quatrelle reads of another program's script.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Theirs {
    /// Its first automatic reply: the subject (empty when it has none) and the text.
    pub reply: Option<(String, String)>,
    /// The user's own scripts it includes (`include :personal`, the default), in order, once each.
    pub includes: Vec<String>,
    /// It couldn't be read whole (too long, too many words or includes, a global script included,
    /// an include without a name): what it runs can't be told.
    pub unsure: bool,
}

/// The first automatic reply in `script`: its subject (empty when it has none) and its text.
pub fn vacation_in(script: &str) -> Option<(String, String)> {
    read_theirs(script).reply
}

/// Another program's script, read for its first automatic reply and the scripts it includes.
pub fn read_theirs(script: &str) -> Theirs {
    let mut out = Theirs::default();
    if script.len() > MAX_SCRIPT {
        out.unsure = true;
        return out;
    }
    let mut t = Tokens { s: script, at: 0, words: 0, capped: false };
    // At the start of a command: `vacation` there is the action, elsewhere a word of another.
    let mut start = true;
    while let Some(tok) = t.next() {
        match tok {
            Tok::Word(w) if start && w.eq_ignore_ascii_case("vacation") => {
                let reply = arguments(&mut t);
                if out.reply.is_none() {
                    out.reply = reply;
                }
                start = false;
            }
            Tok::Word(w) if start && w.eq_ignore_ascii_case("include") => {
                include(&mut t, &mut out);
                start = false;
            }
            Tok::Punct(';' | '{' | '}') => start = true,
            _ => start = false,
        }
    }
    out.unsure |= t.capped;
    out
}

/// `vacation`'s arguments (RFC 5230 §4): its tags, then the reason.
fn arguments(t: &mut Tokens<'_>) -> Option<(String, String)> {
    let mut subject = String::new();
    loop {
        match t.next()? {
            Tok::Tag(tag) => match tag.as_str() {
                "subject" => match t.next()? {
                    Tok::Str(s) => subject = s,
                    _ => return None,
                },
                // A value each, not shown.
                "days" | "seconds" | "from" | "handle" => {
                    t.next()?;
                }
                "addresses" => skip_list(t)?,
                // `:mime`, and tags of extensions: no value.
                _ => {}
            },
            Tok::Str(reason) => return Some((clean(&subject), clean_text(&reason))),
            _ => return None,
        }
    }
}

/// `include`'s arguments (RFC 6609 §3.2): where the script is, `:once`, `:optional`, then its
/// name. A global script can't be read through ManageSieve: what it runs can't be told.
fn include(t: &mut Tokens<'_>, out: &mut Theirs) {
    let mut global = false;
    loop {
        match t.next() {
            Some(Tok::Tag(tag)) => global |= tag == "global",
            Some(Tok::Str(_)) if global => {
                out.unsure = true;
                return;
            }
            Some(Tok::Str(name)) => {
                if out.includes.contains(&name) {
                    return;
                }
                if out.includes.len() >= MAX_INCLUDES {
                    out.unsure = true;
                    return;
                }
                out.includes.push(name);
                return;
            }
            // No name where one belongs: not read as the server reads it.
            _ => {
                out.unsure = true;
                return;
            }
        }
    }
}

/// A string, or a list of them in brackets.
fn skip_list(t: &mut Tokens<'_>) -> Option<()> {
    match t.next()? {
        Tok::Str(_) => Some(()),
        Tok::Punct('[') => loop {
            if let Tok::Punct(']') = t.next()? {
                return Some(());
            }
        },
        _ => None,
    }
}

/// A reply's text as it can be shown: its lines kept, other control characters and the marks
/// that turn text around out (they would only serve to spoof what's shown).
fn clean_text(s: &str) -> String {
    s.chars()
        .filter(|c| matches!(c, '\n' | '\t') || !c.is_control())
        .filter(|c| !matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'))
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
enum Tok {
    /// An identifier: a command, a test, a word.
    Word(String),
    /// `:name`, lowercased.
    Tag(String),
    /// A quoted string or a `text:` one, as it reads.
    Str(String),
    Number,
    Punct(char),
}

struct Tokens<'a> {
    s: &'a str,
    /// Always at a character's start: moved by whole characters or to just past an ASCII one.
    at: usize,
    /// The words read so far: past the cap, the rest of the script isn't (`capped`).
    words: usize,
    capped: bool,
}

impl Tokens<'_> {
    fn rest(&self) -> &str {
        self.s.get(self.at..).unwrap_or("")
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.at = self.at.saturating_add(c.len_utf8());
        Some(c)
    }

    /// Past the end of this line.
    fn skip_line(&mut self) {
        self.at = match self.rest().find('\n') {
            Some(i) => self.at.saturating_add(i + 1),
            None => self.s.len(),
        };
    }

    fn skip_space(&mut self) {
        loop {
            match self.peek() {
                Some(c) if c.is_whitespace() => {
                    self.bump();
                }
                Some('#') => self.skip_line(),
                Some('/') if self.rest().starts_with("/*") => {
                    self.at = match self.rest().find("*/") {
                        Some(i) => self.at.saturating_add(i + 2),
                        None => self.s.len(),
                    };
                }
                _ => return,
            }
        }
    }

    fn word(&mut self) -> String {
        let mut w = String::new();
        while let Some(c) = self.peek().filter(|c| c.is_ascii_alphanumeric() || *c == '_') {
            keep(&mut w, c);
            self.bump();
        }
        w
    }

    /// A quoted string's text, after its opening quote: `\` keeps the next character as it is.
    fn quoted(&mut self) -> String {
        let mut out = String::new();
        while let Some(c) = self.bump() {
            match c {
                '"' => break,
                '\\' => {
                    if let Some(n) = self.bump() {
                        keep(&mut out, n);
                    }
                }
                c => keep(&mut out, c),
            }
        }
        out
    }

    /// A `text:` string, after `text:`: the lines up to one that's a lone dot, a dot that starts
    /// one doubled (RFC 5228 §2.4.2).
    fn multiline(&mut self) -> String {
        // The rest of the `text:` line: spaces, perhaps a comment.
        self.skip_line();
        let mut out = String::new();
        while self.at < self.s.len() {
            let end = self.rest().find('\n').map_or(self.s.len(), |i| self.at.saturating_add(i));
            let line = self.s.get(self.at..end).unwrap_or("").trim_end_matches('\r');
            self.at = end.saturating_add(1).min(self.s.len());
            if line == "." {
                break;
            }
            let line = if line.starts_with("..") { line.get(1..).unwrap_or("") } else { line };
            for c in line.chars() {
                keep(&mut out, c);
            }
            keep(&mut out, '\n');
        }
        if out.ends_with('\n') {
            out.pop();
        }
        out
    }

    fn next(&mut self) -> Option<Tok> {
        self.skip_space();
        let c = self.peek()?;
        if self.words >= MAX_WORDS {
            self.capped = true;
            return None;
        }
        self.words += 1;
        Some(match c {
            '"' => {
                self.bump();
                Tok::Str(self.quoted())
            }
            ':' => {
                self.bump();
                Tok::Tag(self.word().to_ascii_lowercase())
            }
            c if c.is_ascii_digit() => {
                self.word();
                Tok::Number
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                let w = self.word();
                if w.eq_ignore_ascii_case("text") && self.peek() == Some(':') {
                    self.bump();
                    Tok::Str(self.multiline())
                } else {
                    Tok::Word(w)
                }
            }
            c => {
                self.bump();
                Tok::Punct(c)
            }
        })
    }
}

/// `c` added, while what's kept is short enough.
fn keep(out: &mut String, c: char) {
    if out.len() < MAX_KEPT {
        out.push(c);
    }
}

impl<S: Read + Write> Client<S> {
    /// The automatic reply another program's script `name` sends, itself or through the user's
    /// scripts it includes (each read once: they can loop; at most a few; Quatrelle's own left
    /// out), with the name of the script that holds it, cleaned to be shown. `names`: the
    /// scripts the server lists (an include of one it doesn't list runs nothing).
    ///
    /// `strict`: what can't be told (a script the server won't give, one past the caps, a global
    /// script included) is an error, as nothing may be written beside it; else it's taken for no
    /// reply, to show what can be read.
    pub(super) fn their_reply(&mut self, name: &str, names: &[String], strict: bool) -> Result<Option<(String, (String, String))>> {
        let unsure = |n: &str| {
            NetError::No(format!(
                "your other filters on the server (“{}”) couldn't be read whole, so Quatrelle can't tell whether they send automatic replies of their own: nothing was changed",
                clean(n)
            ))
        };
        let mut todo = vec![name.to_string()];
        let mut seen: Vec<String> = Vec::new();
        while let Some(n) = todo.pop() {
            if n == SCRIPT || seen.contains(&n) || !names.contains(&n) {
                continue;
            }
            if seen.len() >= MAX_WALK {
                return if strict { Err(unsure(name)) } else { Ok(None) };
            }
            seen.push(n.clone());
            let text = match self.get(&n) {
                Ok(text) => text,
                Err(NetError::No(_)) if strict => return Err(unsure(&n)),
                Err(e) if strict => return Err(e),
                Err(_) => continue,
            };
            let t = read_theirs(&text);
            if let Some(reply) = t.reply {
                return Ok(Some((clean(&n), reply)));
            }
            if t.unsure && strict {
                return Err(unsure(&n));
            }
            // The first one included is read next.
            todo.extend(t.includes.into_iter().rev());
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests;
