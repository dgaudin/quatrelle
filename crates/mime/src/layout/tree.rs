// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A message's HTML read into the layout's tree with html5ever's tokenizer: its elements, their
//! attributes and their text, the elements a new cell, row or paragraph ends closed as a browser
//! closes them; sizes, depth and counts capped.

use std::cell::RefCell;

use html5ever::TokenizerResult;
use html5ever::tendril::StrTendril;
use html5ever::tokenizer::{BufferQueue, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts};

use super::*;

/// Builds the tree from tokens.
struct Sink {
    stack: RefCell<Vec<Node>>,
    nodes: RefCell<usize>,
}

impl Sink {
    fn close_to(stack: &mut Vec<Node>, depth: usize) {
        while stack.len() > depth.max(1) {
            if let Some(n) = stack.pop()
                && let Some(parent) = stack.last_mut()
            {
                parent.kids.push(Kid::El(n));
            }
        }
    }

    /// Close the open elements down to (and including) the nearest `tag`, stopping at `stop`.
    fn close(stack: &mut Vec<Node>, tags: &[&str], stop: &[&str]) {
        let found = stack.iter().rposition(|n| tags.contains(&n.tag.as_str()));
        let barrier = stack.iter().rposition(|n| stop.contains(&n.tag.as_str()));
        if let Some(i) = found
            && barrier.is_none_or(|b| b < i)
        {
            Sink::close_to(stack, i);
        }
    }

    /// A `<head>` left open ends at what isn't a head's: a tag ([`in_head`]) or words straight in
    /// it (#389: a help desk's lines before the description's `<body>` were read as the head's,
    /// and hidden with it). Only one open just there: words in its `<title>` or `<style>` are
    /// theirs.
    fn close_head(stack: &mut Vec<Node>) {
        if stack.len() > 1 && stack.last().is_some_and(|n| n.tag == "head") {
            Sink::close_to(stack, stack.len() - 1);
        }
    }
}

/// Elements a `<head>` holds (as HTML has them, and Office's settings: `<xml>`, `<o:…>`); any other
/// ends one left open ([`Sink::close_head`]).
fn in_head(tag: &str) -> bool {
    matches!(tag, "meta" | "link" | "style" | "script" | "title" | "base" | "noscript" | "template" | "basefont" | "bgsound" | "xml" | "head")
        || tag.contains(':')
}

impl TokenSink for Sink {
    type Handle = ();

    fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
        let mut stack = self.stack.borrow_mut();
        match token {
            Token::TagToken(tag) => {
                let name = tag.name.to_string().to_ascii_lowercase();
                match tag.kind {
                    TagKind::StartTag => {
                        let mut count = self.nodes.borrow_mut();
                        *count += 1;
                        if *count > MAX_NODES {
                            return TokenSinkResult::Continue;
                        }
                        // What isn't a head's ends a head left open, as a browser reads it.
                        if !in_head(&name) {
                            Sink::close_head(&mut stack);
                        }
                        // What a new cell, row or table part implies: the open one ends.
                        match name.as_str() {
                            "td" | "th" => Sink::close(&mut stack, &["td", "th"], &["tr", "table"]),
                            "tr" => Sink::close(&mut stack, &["tr"], &["table"]),
                            "tbody" | "thead" | "tfoot" => Sink::close(&mut stack, &["tbody", "thead", "tfoot"], &["table"]),
                            "p" | "li" => Sink::close(&mut stack, &[name.as_str()], &["td", "th", "table", "ul", "ol", "div"]),
                            _ => {}
                        }
                        let node = Node {
                            tag: name.clone(),
                            attrs: tag.attrs.iter().map(|a| (a.name.local.to_string().to_ascii_lowercase(), a.value.to_string())).collect(),
                            kids: Vec::new(),
                        };
                        if void(&name) || tag.self_closing {
                            if let Some(parent) = stack.last_mut() {
                                parent.kids.push(Kid::El(node));
                            }
                        } else if stack.len() < MAX_OPEN {
                            stack.push(node);
                        }
                        // Their content is text, not markup.
                        return match name.as_str() {
                            "style" | "title" | "textarea" | "xmp" | "iframe" | "noembed" | "noframes" => {
                                TokenSinkResult::RawData(html5ever::tokenizer::states::RawKind::Rawtext)
                            }
                            "script" => TokenSinkResult::RawData(html5ever::tokenizer::states::RawKind::ScriptData),
                            _ => TokenSinkResult::Continue,
                        };
                    }
                    TagKind::EndTag => {
                        let stop: &[&str] = match name.as_str() {
                            "td" | "th" | "tr" | "tbody" | "thead" | "tfoot" => &["table"],
                            "table" => &[],
                            _ => &["td", "th", "table"],
                        };
                        Sink::close(&mut stack, &[name.as_str()], stop);
                    }
                }
            }
            Token::CharacterTokens(t) => {
                // Words straight in a head left open end it, as a browser reads it.
                if !t.trim().is_empty() {
                    Sink::close_head(&mut stack);
                }
                if let Some(top) = stack.last_mut() {
                    match top.kids.last_mut() {
                        Some(Kid::Text(s)) => s.push_str(&t),
                        _ => top.kids.push(Kid::Text(t.to_string())),
                    }
                }
            }
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

pub(super) fn parse(html: &str) -> Node {
    let sink = Sink { stack: RefCell::new(vec![Node { tag: "#root".into(), ..Default::default() }]), nodes: RefCell::new(0) };
    let tok = Tokenizer::new(sink, TokenizerOpts::default());
    let queue = BufferQueue::default();
    queue.push_back(StrTendril::from(html));
    while let TokenizerResult::Script(()) = tok.feed(&queue) {}
    tok.end();
    let mut stack = tok.sink.stack.take();
    Sink::close_to(&mut stack, 1);
    stack.pop().unwrap_or_default()
}

#[cfg(test)]
thread_local! {
    /// The tokenizer's reads by [`first_attr_value`] on this thread: what a message costs to read.
    pub(crate) static TOKENIZED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The value of the first attribute of the first element of `html` as the tokenizer reads it: its
/// character references decoded as a browser decodes them (`&#38;`, `&quest;`).
pub(crate) fn first_attr_value(html: &str) -> Option<String> {
    #[cfg(test)]
    TOKENIZED.with(|n| n.set(n.get() + 1));
    // A third-party parser: a panic in it reads no value, rather than ending the program (on a
    // network thread too, where messages are read without a guard).
    let root = std::panic::catch_unwind(|| parse(html)).ok()?;
    root.kids.into_iter().find_map(|k| match k {
        Kid::El(n) => n.attrs.into_iter().next().map(|(_, v)| v),
        Kid::Text(_) => None,
    })
}
