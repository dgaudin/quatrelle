// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The original under a reply or forward written in HTML, kept as it came, as Outlook keeps it:
//! shown under the text as the reading pane shows it (its columns, colours and pictures) and
//! changed where it stands, each block of its text (a table's cell, a box over a picture) a text
//! of its own. It goes out after the text: as its own HTML while nothing in it was changed, else
//! its layout written out again around the changed text.

use std::collections::{BTreeMap, BTreeSet};

use mime::layout::{Block, all_blocks, cell_text, text_blocks};
use mime::rich::{self, Styles};

use super::*;

mod across;
mod original;
pub use across::{QuotePoint, Written};
pub(in crate::session) use original::attached;

/// The original under a reply or forward, as it came.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quote {
    /// The message quoted: the pictures behind its boxes are shown from it.
    pub key: MessageKey,
    /// That message as the reading pane shows it.
    pub parsed: Arc<mime::Parsed>,
    /// Its parts as laid out (its tables and the text in them, or its text as one block), the
    /// pictures in its text under this message's `cid:`s ([`Compose::inline`]).
    pub blocks: Vec<Block>,
    /// Its HTML as it goes out while nothing in it is changed ([`mime::layout::quote_html`]).
    pub html: String,
    /// Each picture's address in the message, and the `cid:` it goes under.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub given: Vec<(String, String)>,
    /// The blocks of text changed here, by their place ([`text_blocks`]): text and styles.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub edits: BTreeMap<usize, (String, Styles)>,
    /// The blocks taken out of it here (a paragraph, a table and all it holds), by their place
    /// in reading order ([`all_blocks`]): they aren't shown and don't go out.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub removed: BTreeSet<usize>,
    /// How it's set off from what's written above it (File › Options › Mail), who sent it to whom
    /// and when in it then; and the sign before each of its lines in plain text (empty: `>`).
    #[serde(default, skip_serializing_if = "mime::SetOff::is_no")]
    pub set_off: mime::SetOff,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sign: String,
}

impl Quote {
    /// The quote of message `key` (`shown` as the reading pane shows it, `parsed` its copy whose
    /// pictures were given this message's `cid:`s for the addresses in `given`), from its HTML
    /// as written; `None` for mail with no HTML.
    pub fn of(key: MessageKey, shown: Arc<mime::Parsed>, parsed: &mime::Parsed, given: &[(String, String)], html: &str) -> Option<Quote> {
        if !parsed.had_html || parsed.rich.is_empty() || html.trim().is_empty() {
            return None;
        }
        Some(Quote {
            key,
            parsed: shown,
            blocks: blocks_of(parsed),
            html: mime::layout::quote_html(html, given, &parsed.trackers.pictures),
            given: given.to_vec(),
            ..Default::default()
        })
    }

    /// The quote a saved message carries (`html`, the part it went out in), the message being at
    /// `key`: its pictures are that message's own.
    pub fn saved(key: MessageKey, p: &mime::Parsed, html: String) -> Quote {
        let (set_off, inside) = mime::SetOff::open(&html);
        let parsed = mime::quoted_part(p, inside);
        Quote { key, blocks: blocks_of(&parsed), parsed: Arc::new(parsed), html: inside.to_string(), set_off, ..Default::default() }
    }

    /// Text as HTML put before it all, as the first of its blocks: its header, when the original
    /// is set off with it.
    pub(super) fn put_first(&mut self, html: &str) {
        self.blocks.insert(0, Block::Text(mime::html_to_rich(html)));
        self.html.insert_str(0, html);
    }

    /// An original that came in plain text, its header over it, as the one block of it: `text` as
    /// it is, its spaces, its tabs and its blank lines (read back from its HTML, they weren't the
    /// same), and the bold of the header's labels; `html`, the same as it goes out.
    pub(super) fn put_plain(&mut self, text: &str, styles: &Styles, html: String) {
        let mut at = 0usize;
        let mut lines: mime::RichText = Vec::new();
        for line in text.split('\n') {
            let mut spans: Vec<mime::Span> = Vec::new();
            for c in line.chars() {
                let bold = styles.style(at).bold;
                at = at.saturating_add(1);
                match spans.last_mut().filter(|s| s.bold == bold) {
                    Some(s) => s.text.push(c),
                    None => spans.push(mime::Span { text: c.to_string(), bold, ..Default::default() }),
                }
            }
            at = at.saturating_add(1);
            lines.push(spans);
        }
        (self.blocks, self.html) = (vec![Block::Text(lines)], html);
    }

    /// How many blocks of text it has.
    pub fn cells(&self) -> usize {
        text_blocks(&self.blocks).len()
    }

    /// Block of text `n` as text and styles to edit: as changed here, else as it came.
    pub fn cell(&self, n: usize) -> Option<(String, Styles)> {
        if let Some(e) = self.edits.get(&n) {
            return Some(e.clone());
        }
        text_blocks(&self.blocks).get(n).map(|(lines, align)| cell_text(lines, *align))
    }

    /// The blocks taken out of it, as laid out (a table stands for all it holds).
    pub fn removed_blocks(&self) -> Vec<&Block> {
        if self.removed.is_empty() {
            return Vec::new();
        }
        all_blocks(&self.blocks).into_iter().enumerate().filter(|(o, _)| self.removed.contains(o)).map(|(_, b)| b.block).collect()
    }

    /// The blocks of text taken out of it (their own, or with the table they're in).
    pub fn gone(&self) -> BTreeSet<usize> {
        if self.removed.is_empty() {
            return BTreeSet::new();
        }
        all_blocks(&self.blocks).into_iter().enumerate().filter(|(o, _)| self.removed.contains(o)).flat_map(|(_, b)| b.texts).collect()
    }

    /// Its text, for the plain-text twin: each block of text on lines of its own, set off as it is.
    pub fn text(&self) -> String {
        let gone = self.gone();
        let text = (0..self.cells())
            .filter(|n| !gone.contains(n))
            .filter_map(|n| self.cell(n))
            .map(|(t, s)| rich::to_text(&t, &s))
            .filter(|t| !t.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        if self.set_off.is_no() {
            return text;
        }
        self.set_off.text(text.trim_end(), if self.sign.is_empty() { mime::QUOTE_SIGN } else { &self.sign })
    }

    /// Its HTML as it goes out, set off as it is ([`Quote::inside`]).
    pub fn html(&self) -> String {
        self.set_off.wrap(self.inside())
    }

    /// Its HTML: as it came, or with its changed text written into its layout.
    fn inside(&self) -> String {
        if self.edits.is_empty() && self.removed.is_empty() {
            return self.html.clone();
        }
        let blocks = text_blocks(&self.blocks);
        let removed: Vec<*const Block> = self.removed_blocks().into_iter().map(std::ptr::from_ref).collect();
        let gone = |b: &Block| removed.iter().any(|r| std::ptr::eq(*r, b));
        let out = mime::layout::to_html_without(&self.blocks, &gone, &mut |n| {
            let (t, s) = match self.edits.get(&n) {
                Some(e) => e.clone(),
                None => blocks.get(n).map(|(lines, align)| cell_text(lines, *align)).unwrap_or_default(),
            };
            rich::to_html(&t, &s)
        });
        // The pictures behind its boxes under this message's `cid:`s, as in the HTML that came.
        mime::layout::quote_html(&out, &self.given, &[])
    }
}

/// A message's parts as a quote draws them: its layout, or its text as one block.
fn blocks_of(p: &mime::Parsed) -> Vec<Block> {
    if p.layout.is_empty() { vec![Block::Text(p.rich.clone())] } else { p.layout.clone() }
}

/// Whether two texts with their styles read and look the same (their styles' palettes may be
/// laid out differently).
fn same((a, sa): &(String, Styles), (b, sb): &(String, Styles)) -> bool {
    let n = a.chars().count();
    let lines = a.split('\n').count();
    a == b && (0..n).all(|i| sa.style(i) == sb.style(i)) && (0..lines).all(|l| sa.para(l) == sb.para(l))
}

impl Compose {
    /// What [`Compose::bodies`] gives of the text (`text`, `html`, `pictures`), with the quote
    /// after it: its HTML and pictures, and its text in the plain-text twin.
    pub(super) fn with_quote(
        &self,
        (text, html, mut pictures): (String, Option<String>, Vec<mime::InlinePicture>),
    ) -> (String, Option<String>, Vec<mime::InlinePicture>) {
        let Some(q) = &self.quote else { return (text, html, pictures) };
        // Nothing written over it (a message taken up again whole): it starts the message, no
        // empty line before it.
        let bare = self.body.is_empty();
        let text = if bare { q.text() } else { format!("{}\n\n{}", text.trim_end(), q.text()) };
        if self.plain {
            return (text, None, Vec::new());
        }
        let mut out = html.filter(|_| !bare).unwrap_or_else(|| {
            if bare {
                return String::new();
            }
            let mut styles = self.styles.clone();
            styles.fit(&self.body);
            rich::to_html_in(&self.body, &styles, self.size)
        });
        let quoted = q.html();
        // Marked, so a draft opened again (or a message taken back out of the Outbox) has it as
        // it was.
        out.push_str(&format!("<div class=\"{}\">{quoted}</div>\n", mime::QUOTE_CLASS));
        for p in self.inline.iter().filter(|p| quoted.contains(&format!("cid:{}", p.cid))) {
            if !pictures.iter().any(|x| x.cid == p.cid) {
                pictures.push(p.clone());
            }
        }
        (text, Some(out), pictures)
    }

    /// Do `f` with block of text `n` of the quote standing in for the text (as the editor and
    /// the commands change the text), then keep what it changed in it. `None` when there's no
    /// such block.
    pub fn in_quote_cell<R>(&mut self, n: usize, f: impl FnOnce(&mut Compose) -> R) -> Option<R> {
        let q = self.quote.take()?;
        let Some((text, styles)) = q.cell(n) else {
            self.quote = Some(q);
            return None;
        };
        let body = std::mem::replace(&mut self.body, text);
        let own = std::mem::replace(&mut self.styles, styles);
        let r = f(self);
        let text = std::mem::replace(&mut self.body, body);
        let styles = std::mem::replace(&mut self.styles, own);
        self.quote = Some(q);
        self.set_quote_cell(n, text, styles);
        Some(r)
    }

    /// Block of text `n` of the quote is now `text` with `styles` (kept only when it changed).
    pub fn set_quote_cell(&mut self, n: usize, text: String, mut styles: Styles) {
        let Some(q) = self.quote.as_mut() else { return };
        styles.fit(&text);
        let now = (text, styles);
        if q.cell(n).is_some_and(|was| !same(&was, &now)) {
            Arc::make_mut(q).edits.insert(n, now);
        }
    }
}

impl Session {
    /// Whether the pictures on the web of message `key` may be shown (it's the one read, and
    /// its pictures are allowed): those behind the boxes of a reply's original.
    pub fn pictures_allowed_for(&self, key: &MessageKey) -> bool {
        self.reading.as_ref().is_some_and(|r| r.key == *key) && self.pictures_allowed()
    }
}
