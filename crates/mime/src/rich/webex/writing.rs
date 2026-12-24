// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message written for Webex. What was typed never becomes a mention or a look its writer didn't give
//! it: without any look it goes as plain text; with one, as Markdown whose every character that could
//! mean something has a `\` before it. `<@` is only ever written here for a mention that was picked, by a
//! usable id.
//!
//! Markdown can't always mark a part of a word (`a**(b)**c`). The marks are moved past the punctuation at
//! the edges, and a line with a look is read back before it's kept: where the marks would show, or fall
//! elsewhere, it goes with fewer of them. Its words never change.
//!
//! Nor does its layout, as far as Markdown can keep it: a margin, spaces in a row and a blank line would be
//! lost, so spaces that don't break stand for them (U+00A0; four for a tab). Whoever copies such a message
//! elsewhere copies those; Quatrelle reads them back as spaces.

use std::panic::catch_unwind;

use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use quatrelle_model::pim::teams::{Block, BlockKind, ChatText, Mention, Run};
use quatrelle_model::pim::webex::assumed::{BREAK, EVERYONE, LONGEST, PERSON};
use quatrelle_model::pim::webex::webex_id_ok;

use super::{TooLong, WebexOut, name_of};
use crate::html::web_address;
use crate::rich::rewrite::write_code;

/// A space that Markdown and a page keep wherever it is, and what stands for a tab.
const NO_BREAK: &str = "\u{a0}";
const TAB: usize = 4;
/// What Markdown could read anywhere in a line.
const MARKS: &str = "\\`*_[]<>&~|";

/// `body` and its `mentions` as they are sent. A mention is one only when `mentions` has it with an id
/// Webex could have given ([`EVERYONE`] for everyone): any other is its words. Underlining and striking
/// have no Markdown in Webex: their text stays.
pub fn webex_write(body: &ChatText, mentions: &[Mention]) -> Result<WebexOut, TooLong> {
    let words: String = body.plain().chars().filter(|&c| matches!(c, '\n' | '\t') || !c.is_control()).collect();
    // Far too long as it is: not worth writing.
    if words.len() > LONGEST.saturating_mul(2) {
        return Err(TooLong);
    }
    let looks = |r: &Run| {
        (r.bold || r.italic || r.code || linked(r).is_some_and(|to| to != r.text) || whose(r, mentions).is_some()) && !r.text.trim().is_empty()
    };
    let markdown = body.blocks.iter().any(|b| b.kind != BlockKind::Paragraph || b.runs.iter().any(looks));
    let words = if markdown { page(body, mentions) } else { words };
    if words.len() > LONGEST { Err(TooLong) } else { Ok(WebexOut { markdown, words }) }
}

/// Who `run` mentions, when it can be written so.
fn whose<'a>(run: &Run, mentions: &'a [Mention]) -> Option<&'a str> {
    let id = run.mention?;
    mentions.iter().find(|m| m.id == id)?.user_id.as_deref().filter(|who| webex_id_ok(who))
}

fn linked(run: &Run) -> Option<String> {
    run.link.as_deref().and_then(web_address)
}

/// The blocks, each a paragraph of lines, a quote, an item or a fence.
fn page(body: &ChatText, mentions: &[Mention]) -> String {
    let mut out = String::new();
    // What the last line written belongs to.
    let mut last: Option<BlockKind> = None;
    // How deep the item before this block is; 0 after anything else.
    let mut above = 0u8;
    // The blank lines since then.
    let mut blanks = 0usize;
    for block in &body.blocks {
        if let Some(fence) = fence(block) {
            apart(&mut out);
            out.push_str(&fence);
            last = Some(BlockKind::Code);
            (above, blanks) = (0, 0);
            continue;
        }
        let kind = if block.kind == BlockKind::Code { BlockKind::Paragraph } else { block.kind };
        let mut depth = 0u8;
        // What starts the block's first line, and the others.
        let (first, others) = match kind {
            BlockKind::Quote => ("> ".to_string(), "> ".to_string()),
            BlockKind::Item { ordered, depth: wanted } => {
                // One deeper than the item before at most: further in, it would be read as code.
                depth = wanted.clamp(1, above.saturating_add(1));
                let indent = "    ".repeat(usize::from(depth.saturating_sub(1)));
                (format!("{indent}{}", if ordered { "1. " } else { "- " }), format!("{indent}    "))
            }
            _ => (String::new(), String::new()),
        };
        let item = matches!(kind, BlockKind::Item { .. });
        let mut begun = false;
        for pieces in lines(block, mentions) {
            let line = written(&pieces);
            if line.is_empty() {
                // An item's or a quote's would end it.
                blanks = blanks.saturating_add(usize::from(kind == BlockKind::Paragraph));
                continue;
            }
            match last {
                Some(BlockKind::Item { .. }) if item && !begun => out.push('\n'),
                Some(before) if before == kind && (!item || begun) => {
                    out.push_str(BREAK);
                    out.extend(std::iter::repeat_n([NO_BREAK, BREAK], blanks).flatten());
                }
                _ => apart(&mut out),
            }
            blanks = 0;
            out.push_str(if begun { &others } else { &first });
            out.push_str(&line);
            last = Some(kind);
            above = depth;
            begun = true;
        }
    }
    out
}

/// A blank line after what is written, if anything is.
fn apart(out: &mut String) {
    if !out.is_empty() {
        out.push_str("\n\n");
    }
}

/// A block of code between fences longer than any in it. None when it holds what could be read as a
/// mention, which nothing in code can escape: it is written as text.
fn fence(block: &Block) -> Option<String> {
    let text: String = block.runs.iter().flat_map(|r| r.text.chars()).filter(|&c| matches!(c, '\n' | '\t') || !c.is_control()).collect();
    if block.kind != BlockKind::Code || text.trim().is_empty() || text.contains("<@") {
        return None;
    }
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest.saturating_add(1).max(3));
    Some(format!("{fence}\n{text}\n{fence}"))
}

/// A character typed, or something that goes whole.
enum What {
    Char(char),
    /// A link, `out` as it is sent, whose words are `shown`.
    Link {
        out: String,
        shown: String,
    },
    Code(String),
    /// A mention, as it is sent.
    Mention(String),
}

/// What stands for a mention in a line read back: Webex may read the marks beside one before it takes it
/// for a mention, or after.
const TRIALS: [&str; 2] = ["<@x>", "x"];

struct Piece {
    what: What,
    bold: bool,
    italic: bool,
}

impl Piece {
    fn is_space(&self) -> bool {
        matches!(self.what, What::Char(c) if c.is_whitespace())
    }

    /// Markdown may take it for punctuation, or for part of a word: some characters are one or the other by
    /// the reader's version, and are held for both.
    fn may_be_mark(&self) -> bool {
        !matches!(self.what, What::Char(c) if c.is_alphanumeric() || c.is_whitespace())
    }

    fn may_be_word(&self) -> bool {
        matches!(self.what, What::Mention(_))
            || matches!(self.what, What::Char(c) if !c.is_ascii_punctuation() && (!c.is_whitespace() || matches!(c, '\u{2028}' | '\u{2029}')))
    }
}

/// A block's lines, without the white space at their ends.
fn lines(block: &Block, mentions: &[Mention]) -> Vec<Vec<Piece>> {
    let mut lines: Vec<Vec<Piece>> = vec![Vec::new()];
    for run in &block.runs {
        let whole = |what: What| Piece { what, bold: run.bold, italic: run.italic };
        if let Some(who) = whose(run, mentions) {
            let name = name_of(&run.text);
            let out = match (who == EVERYONE, name.is_empty()) {
                (true, _) => format!("<@{EVERYONE}>"),
                (_, true) => format!("<@{PERSON}{who}>"),
                _ => format!("<@{PERSON}{who}|{name}>"),
            };
            if let Some(line) = lines.last_mut() {
                line.push(whole(What::Mention(out)));
            }
            continue;
        }
        for (n, text) in run.text.split('\n').enumerate() {
            if n > 0 {
                lines.push(Vec::new());
            }
            let text: String = text.chars().filter(|&c| c == '\t' || !c.is_control()).collect();
            let Some(line) = lines.last_mut() else { continue };
            if text.trim().is_empty() {
                line.extend(text.chars().map(|c| whole(What::Char(c))));
            } else if let Some(to) = linked(run).filter(|to| *to != text) {
                line.push(whole(link(&text, &to)));
            } else if run.code && !text.contains("<@") {
                match line.last_mut() {
                    // Beside other code, it goes on with it: their marks would be read together. But not
                    // when that would make what could be read as a mention.
                    Some(Piece { what: What::Code(before), .. }) if before.ends_with('<') && text.starts_with('@') => {
                        typed(&text, |what| line.push(whole(what)));
                    }
                    Some(Piece { what: What::Code(before), bold, italic }) => {
                        before.push_str(&text);
                        (*bold, *italic) = (*bold && run.bold, *italic && run.italic);
                    }
                    _ => line.push(whole(What::Code(text))),
                }
            } else {
                typed(&text, |what| line.push(whole(what)));
            }
        }
    }
    for line in &mut lines {
        while line.last().is_some_and(Piece::is_space) {
            line.pop();
        }
    }
    lines
}

/// `text` character by character, but an address of the web that has something to escape: as a link to
/// itself, since an escaped address may not be known for one.
fn typed(text: &str, mut push: impl FnMut(What)) {
    let mut rest = text;
    let mut before: Option<char> = None;
    while let Some(c) = rest.chars().next() {
        let begins = |scheme: &str| rest.get(..scheme.len()).is_some_and(|start| start.eq_ignore_ascii_case(scheme));
        if !before.is_some_and(char::is_alphanumeric) && (begins("https://") || begins("http://")) {
            let end = rest.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>')).unwrap_or(rest.len());
            let address = rest.get(..end).unwrap_or_default().trim_end_matches(['.', ',', ';', ':', '!', '?', ')', '\'', '"', '*', '_']);
            if address.contains(|c| MARKS.contains(c))
                && let Some(to) = web_address(address)
            {
                push(link(address, &to));
                before = address.chars().next_back();
                rest = rest.get(address.len()..).unwrap_or_default();
                continue;
            }
        }
        push(What::Char(c));
        before = Some(c);
        rest = rest.get(c.len_utf8()..).unwrap_or_default();
    }
}

/// `[text](to)`, the text escaped and, of the address, what could end it or be read in it.
fn link(text: &str, to: &str) -> What {
    let mut out = String::from("[");
    let mut before = None;
    for c in text.chars() {
        escape(c, before, false, &mut out);
        before = Some(c);
    }
    out.push_str("](");
    for c in to.chars() {
        match c {
            '(' | ')' | '<' | '>' | '\\' | '`' | '|' | '"' => out.push_str(&format!("%{:02X}", u32::from(c))),
            '&' => out.push_str("&amp;"),
            c => out.push(c),
        }
    }
    out.push(')');
    What::Link { out, shown: text.to_string() }
}

/// `c` with a `\` before it when Markdown, or Webex, could read something in it: `starts` where it
/// could start a list, a title, a rule or a picture.
fn escape(c: char, before: Option<char>, starts: bool, out: &mut String) {
    if MARKS.contains(c) || (c == '@' && before == Some('<')) || starts {
        out.push('\\');
    }
    out.push(c);
}

/// A line as it is sent, with as much of its look as reads back right.
fn written(line: &[Piece]) -> String {
    let bold = edges(line, |p| p.bold);
    let italic = edges(line, |p| p.italic);
    let none = vec![false; line.len()];
    for (bold, italic) in [(&bold, &italic), (&bold, &none)] {
        if (bold.contains(&true) || italic.contains(&true)) && TRIALS.iter().all(|trial| reads_back(line, bold, italic, trial)) {
            return marked(line, bold, italic, None);
        }
    }
    marked(line, &none, &none, None)
}

/// Where a look is on in `line`, each stretch of it brought in from the white space at its ends, and from
/// the punctuation that touches a word there: its marks wouldn't be read.
fn edges(line: &[Piece], on: impl Fn(&Piece) -> bool) -> Vec<bool> {
    let mut kept: Vec<bool> = line.iter().map(on).collect();
    let mut from = 0;
    while let Some(start) = kept.iter().skip(from).position(|k| *k).map(|n| n + from) {
        let end = kept.iter().skip(start).position(|k| !*k).map_or(kept.len(), |n| n + start);
        let word = |n: Option<usize>| n.and_then(|n| line.get(n)).is_some_and(Piece::may_be_word);
        let (mut a, mut b) = (start, end);
        while a < b && line.get(a).is_some_and(|p| p.is_space() || (p.may_be_mark() && word(a.checked_sub(1)))) {
            a += 1;
        }
        while a < b && line.get(b - 1).is_some_and(|p| p.is_space() || (p.may_be_mark() && word(Some(b)))) {
            b -= 1;
        }
        for (n, k) in kept.iter_mut().enumerate().take(end).skip(start) {
            *k = (a..b).contains(&n);
        }
        from = end;
    }
    kept
}

/// `line` written with its marks; `trial` in place of each mention, to be read back.
fn marked(line: &[Piece], bold: &[bool], italic: &[bool], trial: Option<&str>) -> String {
    let on = |look: &[bool], n: usize| look.get(n).copied().unwrap_or(false);
    let length = |look: &[bool], n: usize| look.iter().skip(n).take_while(|k| **k).count();
    let mut out = String::new();
    // The marks open, the last inside the others.
    let mut open: Vec<&str> = Vec::new();
    let mut before: Option<char> = None;
    // Nothing but white space so far; then nothing but digits.
    let (mut blank, mut digits) = (true, false);
    for n in 0..=line.len() {
        let wanted = |mark: &str| on(if mark == "**" { bold } else { italic }, n);
        if let Some(first) = open.iter().position(|mark| !wanted(mark)) {
            for mark in open.drain(first..).rev() {
                out.push_str(mark);
            }
        }
        // The longer one outside.
        let both = open.is_empty() && wanted("**") && wanted("*");
        let marks = if both && length(bold, n) < length(italic, n) { ["*", "**"] } else { ["**", "*"] };
        for mark in marks {
            if wanted(mark) && !open.contains(&mark) {
                out.push_str(mark);
                open.push(mark);
            }
        }
        let Some(piece) = line.get(n) else { break };
        match &piece.what {
            // White space that leads, or that goes before more of it, would be lost, or read as code.
            What::Char(c @ (' ' | '\t')) => {
                let more = line.get(n + 1).is_some_and(|next| matches!(next.what, What::Char(' ' | '\t')));
                let wide = if *c == '\t' { TAB } else { 1 };
                let kept = if blank || more { wide } else { wide - 1 };
                out.extend(std::iter::repeat_n(NO_BREAK, kept));
                if kept < wide {
                    out.push(' ');
                }
                (digits, before) = (false, Some(*c));
            }
            What::Char(c) if blank && c.is_whitespace() => out.push(*c),
            What::Char(c) => {
                // Before a link, it would make a picture of it.
                let pictures = *c == '!' && matches!(line.get(n + 1), Some(Piece { what: What::Link { .. }, .. }));
                let starts = pictures || (blank && matches!(c, '#' | '+' | '-' | '=')) || (digits && matches!(c, '.' | ')'));
                escape(*c, before, starts, &mut out);
                digits = (blank || digits) && c.is_ascii_digit();
                blank = false;
                before = Some(*c);
            }
            What::Link { out: sent, .. } => out.push_str(sent),
            What::Mention(sent) => out.push_str(trial.unwrap_or(sent)),
            What::Code(text) => write_code(text, &mut out),
        }
        if !matches!(piece.what, What::Char(_)) {
            (blank, digits, before) = (false, false, None);
        }
    }
    out
}

/// Whether the line written so says the same words, each in the look it is to have.
fn reads_back(line: &[Piece], bold: &[bool], italic: &[bool], trial: &str) -> bool {
    let text = marked(line, bold, italic, Some(trial));
    let mut wanted: Vec<(char, bool, bool)> = Vec::new();
    for ((piece, bold), italic) in line.iter().zip(bold).zip(italic) {
        match &piece.what {
            What::Char(c) => wanted.push((*c, *bold, *italic)),
            What::Link { shown, .. } | What::Code(shown) => wanted.extend(shown.chars().map(|c| (c, *bold, *italic))),
            What::Mention(_) => wanted.extend(trial.chars().map(|c| (c, *bold, *italic))),
        }
    }
    wanted.retain(|(c, ..)| !c.is_whitespace());
    let read = catch_unwind(|| {
        let (mut bold, mut italic) = (0usize, 0usize);
        let mut read: Vec<(char, bool, bool)> = Vec::new();
        for event in Parser::new(&text) {
            match event {
                Event::Start(Tag::Strong) => bold += 1,
                Event::End(TagEnd::Strong) => bold = bold.saturating_sub(1),
                Event::Start(Tag::Emphasis) => italic += 1,
                Event::End(TagEnd::Emphasis) => italic = italic.saturating_sub(1),
                Event::Text(t) | Event::Code(t) => read.extend(t.chars().filter(|c| !c.is_whitespace()).map(|c| (c, bold > 0, italic > 0))),
                _ => {}
            }
        }
        read
    });
    read.is_ok_and(|read| read == wanted)
}
