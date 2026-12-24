// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A Webex message read: its HTML if it has any, else its Markdown, else its plain text.
//!
//! All of it is a stranger's. A mention is one only of someone the message says it mentions, whatever
//! the text claims; no picture is offered; and what is read is as long as what came in, at most.

use std::panic::catch_unwind;

use quatrelle_model::pim::teams::{BlockKind, ChatText, MAX_MENTIONS, Mention, Run, one_line};
use quatrelle_model::pim::webex::assumed::{EVERYONE, PERSON, mentioned};

use super::{WebexBody, WebexText, cut, name_of};
use crate::html::{markdown_html, teams_text, webex_html};

/// In a Markdown text being read, where its mentions start (this plus the mention's number) and where they
/// end: private characters, taken out of what came in, written as they are or by their numbers
/// (`&#xF0000;`).
const MENTION: u32 = 0xF_0000;
const MENTION_END: char = '\u{F0FFF}';
/// The longest mention written in Markdown, in bytes.
const MENTION_MAX: usize = 1_024;

/// `body` read as a chat text: the first of its forms that says something. A form the reader fails on is
/// passed over.
pub fn webex_text(body: &WebexBody) -> WebexText {
    let html = body.html.map(cut).and_then(|html| catch_unwind(|| webex_html(html, body.people, body.everyone)).ok());
    let read = html.filter(says).or_else(|| {
        let markdown = body.markdown.map(cut)?;
        catch_unwind(|| of_markdown(markdown, body.people, body.everyone)).ok().filter(says)
    });
    match read {
        Some((text, whose)) => settled(text, whose),
        None => WebexText { body: teams_text(cut(body.text.unwrap_or_default())), mentions: Vec::new() },
    }
}

/// Whether a form read has words: more than white space of any kind.
fn says((text, _): &(ChatText, Vec<String>)) -> bool {
    text.blocks.iter().flat_map(|b| &b.runs).any(|r| !r.text.trim().is_empty())
}

/// A Markdown text, and whose each of its mentions is.
fn of_markdown(markdown: &str, people: &[String], everyone: bool) -> (ChatText, Vec<String>) {
    let (marked, whose) = marked(markdown, people, everyone);
    let (mut text, _) = webex_html(&markdown_html(&marked), &[], false);
    for block in &mut text.blocks {
        block.runs = std::mem::take(&mut block.runs).into_iter().flat_map(unmarked).collect();
    }
    (text, whose)
}

/// `markdown` with each mention in it as its name between marks ([`MENTION`]), or its name alone when the
/// message doesn't mention that person; and whose they are. One escaped is text, and stays.
fn marked(markdown: &str, people: &[String], everyone: bool) -> (String, Vec<String>) {
    let clean: String = markdown.chars().filter(|c| !is_mark(*c)).collect();
    let mut out = String::with_capacity(clean.len());
    let mut whose: Vec<String> = Vec::new();
    let mut rest = clean.as_str();
    while let Some(at) = rest.find(['\\', '<', '&']) {
        let (before, from) = rest.split_at(at);
        out.push_str(before);
        if let Some((inner, after)) = written_mention(from) {
            rest = after;
            let (id, name) = match inner.split_once('|') {
                Some((id, name)) => (id, name),
                None => (inner, ""),
            };
            let id = id.strip_prefix(PERSON).unwrap_or(id);
            // What Markdown would read in the name is out of it.
            let name = name_of(if name.is_empty() && id == EVERYONE { EVERYONE } else { name });
            let name = if name.is_empty() { "@" } else { &name };
            let mark = u32::try_from(whose.len()).ok().and_then(|n| char::from_u32(MENTION.saturating_add(n)));
            match (mentioned(id, people, everyone).filter(|_| whose.len() < MAX_MENTIONS), mark) {
                (Some(who), Some(mark)) => {
                    whose.push(who.to_string());
                    out.push(mark);
                    out.push_str(name);
                    out.push(MENTION_END);
                }
                _ => out.push_str(name),
            }
            continue;
        }
        if let Some(after) = numbered_mark(from) {
            rest = after;
            continue;
        }
        // This character as it is, and after a backslash the one it escapes.
        let taken = if from.starts_with('\\') { 2 } else { 1 };
        let end = from.char_indices().nth(taken).map_or(from.len(), |(i, _)| i);
        let (kept, after) = from.split_at(end);
        out.push_str(kept);
        rest = after;
    }
    out.push_str(rest);
    (out, whose)
}

fn is_mark(c: char) -> bool {
    (MENTION..=u32::from(MENTION_END)).contains(&u32::from(c))
}

/// What follows, in `text`, the number of a mark it starts with (`&#xF0000;`, `&#983040;`).
fn numbered_mark(text: &str) -> Option<&str> {
    let (number, after) = text.strip_prefix("&#")?.split_once(';').filter(|(number, _)| number.len() <= 12)?;
    let number = match number.strip_prefix(['x', 'X']) {
        Some(hex) => u32::from_str_radix(hex, 16),
        None => number.parse(),
    };
    number.ok().and_then(char::from_u32).filter(|c| is_mark(*c)).map(|_| after)
}

/// What a mention written at the start of `text` holds (`<@…>`), and what follows it.
fn written_mention(text: &str) -> Option<(&str, &str)> {
    let inner = text.strip_prefix("<@")?;
    let end = inner.bytes().take(MENTION_MAX).position(|b| matches!(b, b'>' | b'\n'))?;
    let (inner, after) = (inner.get(..end)?, inner.get(end..)?.strip_prefix('>')?);
    (!inner.is_empty()).then_some((inner, after))
}

/// `run` split where a mention starts and ends. In code a mention is its name.
fn unmarked(run: Run) -> Vec<Run> {
    if !run.text.contains(is_mark) {
        return vec![run];
    }
    if run.code {
        return vec![Run { text: run.text.replace(is_mark, ""), ..run }];
    }
    let mut runs = vec![Run { text: String::new(), ..run.clone() }];
    for c in run.text.chars() {
        if is_mark(c) {
            let mention = u32::from(c).checked_sub(MENTION).filter(|_| c != MENTION_END);
            runs.push(Run { text: String::new(), mention, ..run.clone() });
        } else if let Some(last) = runs.last_mut() {
            last.text.push(c);
        }
    }
    runs.retain(|r| !r.text.is_empty());
    runs
}

/// A blank line is written with a space that doesn't break, or it would be lost: read, it is blank.
fn blank_lines(run: &mut Run) {
    while let Some(at) = run.text.find("\n \n") {
        run.text.remove(at.saturating_add(1));
    }
}

/// `text` with each mention one run on one line, linking nowhere, and the mentions that are in it.
fn settled(mut text: ChatText, whose: Vec<String>) -> WebexText {
    let mut mentions: Vec<Mention> = Vec::new();
    for block in &mut text.blocks {
        if block.kind == BlockKind::Code {
            block.runs.iter_mut().for_each(|r| r.mention = None);
            continue;
        }
        block.runs.iter_mut().for_each(blank_lines);
        let mut runs: Vec<Run> = Vec::with_capacity(block.runs.len());
        for run in std::mem::take(&mut block.runs) {
            match runs.last_mut() {
                Some(last) if run.mention.is_some() && last.mention == run.mention => last.text.push_str(&run.text),
                _ => runs.push(run),
            }
        }
        for run in runs {
            let Some(id) = run.mention else {
                block.runs.push(run);
                continue;
            };
            let plain = Run { mention: None, link: None, ..run };
            let name = one_line(&plain.text);
            let who = usize::try_from(id).ok().and_then(|n| whose.get(n));
            // Nothing to show, or the rest of one already met in another paragraph: its words alone.
            let Some(who) = who.filter(|_| !name.is_empty() && !mentions.iter().any(|m| m.id == id)) else {
                block.runs.push(plain);
                continue;
            };
            let space = |there: bool| there.then(|| Run { text: " ".to_string(), ..plain.clone() });
            let (before, after) = (space(plain.text.starts_with(char::is_whitespace)), space(plain.text.ends_with(char::is_whitespace)));
            mentions.push(Mention { id, text: name.clone(), user_id: Some(who.clone()) });
            block.runs.extend(before);
            block.runs.push(Run { text: name, mention: Some(id), ..plain.clone() });
            block.runs.extend(after);
        }
    }
    WebexText { body: text, mentions }
}
