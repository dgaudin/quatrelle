// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The pages laid out: the title, the header under it, a rule, the text, then the blocks, and
//! each page's number; what's drawn where, in points from a page's bottom left.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use crate::face::Face;
use crate::picture::Image;
use crate::setup::{MARK_SIZE, Room};
use crate::visual;
use crate::{Doc, Line, MAX_PAGES};

/// The height of the line saying the rest was left out.
const CUT_LEAD: f32 = 18.0;

/// Something drawn on a page, in points from its bottom left.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Op {
    /// Text in one font (0 regular, 1 bold), its baseline at `y`; black when no colour.
    Text {
        font: usize,
        size: f32,
        x: f32,
        y: f32,
        text: String,
        color: Option<[u8; 3]>,
        italic: bool,
    },
    /// A rectangle filled, from its bottom left.
    Fill {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: [u8; 3],
    },
    Line {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        width: f32,
        color: [u8; 3],
    },
    /// A picture in a rectangle, from its bottom left; `turned`, a quarter turn.
    Picture {
        image: Image,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        turned: bool,
    },
    /// A box with round corners, from its bottom left: filled, a line around it.
    Round {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        fill: Option<[u8; 3]>,
        line: Option<Line>,
    },
    /// A picture covering a rectangle, from its bottom left, its own shape kept: what's past the
    /// rectangle is left out, and what's not between the heights `from` and `to`.
    Cover {
        image: Image,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        from: f32,
        to: f32,
    },
}

impl Op {
    /// The same `dy` higher.
    pub(crate) fn shifted(self, dy: f32) -> Op {
        match self {
            Op::Text { font, size, x, y, text, color, italic } => Op::Text { font, size, x, y: y + dy, text, color, italic },
            Op::Fill { x, y, w, h, color } => Op::Fill { x, y: y + dy, w, h, color },
            Op::Line { x1, y1, x2, y2, width, color } => Op::Line { x1, y1: y1 + dy, x2, y2: y2 + dy, width, color },
            Op::Picture { image, x, y, w, h, turned } => Op::Picture { image, x, y: y + dy, w, h, turned },
            Op::Round { x, y, w, h, radius, fill, line } => Op::Round { x, y: y + dy, w, h, radius, fill, line },
            Op::Cover { image, x, y, w, h, from, to } => Op::Cover { image, x, y: y + dy, w, h, from: from + dy, to: to + dy },
        }
    }
}

/// The pages as they fill: what's on each, and where what comes next goes.
pub(crate) struct Pages {
    pub(crate) list: Vec<Vec<Op>>,
    /// The top of what goes next, from the page's bottom.
    pub(crate) y: f32,
    /// Where things go on each.
    pub(crate) at: Room,
    /// The document is in a language written from the right: lists and headers go from there.
    pub(crate) rtl: bool,
    /// Pages that are one picture each (by index): nothing is said over or under them.
    pub(crate) bare: Vec<usize>,
    /// Most pages there can be.
    pub(crate) most: usize,
    /// The pages ran out: what's left isn't laid out.
    pub(crate) full: bool,
    /// The typefaces a message's words can be in, by name: the fonts after the first two, two each.
    pub(crate) families: Vec<String>,
    /// Set, what's being laid out is of no use any more.
    pub(crate) stop: Option<Arc<AtomicBool>>,
    /// How many letters of messages can still be measured; some message was printed as its text
    /// alone, and the words that say so there.
    pub(crate) work: usize,
    pub(crate) alone: bool,
    pub(crate) why_alone: String,
}

/// What's to be told of a document laid out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Told {
    /// The pages ran out before its end.
    pub(crate) cut: bool,
    /// A message of it is there as its text alone.
    pub(crate) alone: bool,
}

impl Pages {
    pub(crate) fn new(at: Room) -> Pages {
        Pages {
            list: vec![Vec::new()],
            y: at.top,
            at,
            rtl: false,
            bare: Vec::new(),
            most: MAX_PAGES,
            full: false,
            families: Vec::new(),
            stop: None,
            work: crate::message::ALL_WORK,
            alone: false,
            why_alone: String::new(),
        }
    }

    /// Where a page's first line goes.
    pub(crate) fn top(&self) -> f32 {
        self.at.top
    }

    /// How low a line may go (what's said under the page is under it).
    pub(crate) fn bottom(&self) -> f32 {
        self.at.bottom
    }

    /// The left of what's on the pages.
    pub(crate) fn left(&self) -> f32 {
        self.at.left
    }

    /// The room left on this page (on the last there can be, less what the words saying the
    /// rest was left out take).
    pub(crate) fn room(&self) -> f32 {
        let kept = if self.list.len() >= self.most { CUT_LEAD } else { 0.0 };
        self.y - self.bottom() - kept
    }

    /// The width between the margins.
    pub(crate) fn width(&self) -> f32 {
        (self.at.right - self.at.left).max(1.0)
    }

    /// On to a new page; false when there can be no more (then [`Pages::full`]).
    pub(crate) fn next_page(&mut self) -> bool {
        if self.list.len() >= self.most {
            self.full = true;
            return false;
        }
        self.list.push(Vec::new());
        self.y = self.top();
        true
    }

    /// Room for `h` more, on this page or the next; false when the pages ran out.
    pub(crate) fn make_room(&mut self, h: f32) -> bool {
        if self.full {
            return false;
        }
        self.room() >= h || self.next_page()
    }

    pub(crate) fn push(&mut self, op: Op) {
        if let Some(p) = self.list.last_mut() {
            p.push(op);
        }
    }

    /// A line of text `lead` high between `left` and `right`, its baseline at the bottom of it,
    /// against the side it's read from; false when the pages ran out.
    fn line(&mut self, face: &Face<'_>, (font, size, lead): (usize, f32, f32), sides: (f32, f32), text: &str, way: Way) -> bool {
        if !self.make_room(lead) {
            return false;
        }
        self.y -= lead;
        let y = self.y;
        self.set(face, (font, size, None), sides, y, text, way);
        true
    }

    /// Text on the baseline `y`, against the left or the right of `left` to `right`.
    fn set(&mut self, face: &Face<'_>, (font, size, color): Style, (left, right): (f32, f32), y: f32, text: &str, way: Way) {
        let text = visual::line(text, way.rtl, |c| face.has(c));
        let x = if way.at_right { (right - face.text_width(&text, size)).max(left) } else { left };
        self.push(Op::Text { font, size, x, y, text, color, italic: false });
    }
}

/// How a line goes: read from the right or not, and against which side.
#[derive(Clone, Copy)]
struct Way {
    rtl: bool,
    at_right: bool,
}

impl Way {
    /// A paragraph's: against the side it's read from, `rtl` for one with no letters.
    fn of(text: &str, rtl: bool) -> Way {
        let rtl = visual::is_rtl(text).unwrap_or(rtl);
        Way { rtl, at_right: rtl }
    }

    /// Something of a document written from the right (or not): against that side, whatever it's
    /// written in, as an address beside its label.
    fn within(self, rtl: bool) -> Way {
        Way { at_right: rtl, ..self }
    }
}

/// A text's font (0 regular, 1 bold), size and colour.
type Style = (usize, f32, Option<[u8; 3]>);

/// The document (and those after it) on pages of its setup's size, and what's to be told of them.
pub(crate) fn lay_out(doc: &Doc, faces: &[Face<'_>], families: Vec<String>, stop: Option<Arc<AtomicBool>>) -> (Vec<Vec<Op>>, Told) {
    let (regular, bold) = match faces {
        [r, b, ..] => (r, b),
        _ => return (vec![Vec::new()], Told::default()),
    };
    let mut pages = Pages::new(doc.setup.room());
    (pages.rtl, pages.families, pages.stop) = (doc.rtl, families, stop);
    pages.why_alone.clone_from(&doc.alone);
    let mut cut = !one(doc, faces, (regular, bold), &mut pages);
    for next in &doc.next {
        if cut || !pages.next_page() {
            cut = true;
            break;
        }
        cut = !one(next, faces, (regular, bold), &mut pages);
    }
    if cut {
        let said = if doc.cut.trim().is_empty() { "(The rest of the message didn't fit in this document.)" } else { doc.cut.as_str() };
        // In the room the last page keeps for it.
        pages.y -= CUT_LEAD;
        let y = pages.y;
        let sides = (pages.left(), pages.at.right);
        pages.set(bold, (1, 11.0, None), sides, y, said, Way::of(said, doc.rtl));
    }
    marks(doc, regular, &mut pages);
    (pages.list, Told { cut, alone: pages.alone })
}

/// One document from the top of the page the pages are at: its title, its header, its text, its
/// blocks. False when the pages ran out first.
fn one(doc: &Doc, faces: &[Face<'_>], (regular, bold): (&Face<'_>, &Face<'_>), pages: &mut Pages) -> bool {
    let rtl = pages.rtl;
    let (left, right, width) = (pages.left(), pages.at.right, pages.width());
    let title = crate::title_of(doc);
    let title_way = Way::of(&title, rtl);
    for line in wrap(bold, &title, 16.0, width) {
        pages.line(bold, (1, 16.0, 21.0), (left, right), &line, title_way);
    }
    pages.y -= 6.0;
    let label = |k: &str| format!("{k}:");
    let label_w = doc.header.iter().map(|(k, _)| bold.text_width(&label(k), 9.5)).fold(0.0f32, f32::max) + 6.0;
    // The labels down the side the language is read from, each value beside its own.
    let values = if rtl { (left, right - label_w) } else { (left + label_w, right) };
    for (k, v) in &doc.header {
        let mut first = true;
        for para in v.split('\n') {
            let way = Way::of(para, rtl).within(rtl);
            for line in wrap(regular, para, 9.5, (width - label_w).max(1.0)) {
                if !pages.line(regular, (0, 9.5, 13.0), values, &line, way) {
                    return false;
                }
                if std::mem::take(&mut first) {
                    let y = pages.y;
                    pages.set(bold, (1, 9.5, None), (left, right), y, &label(k), Way::of(k, rtl).within(rtl));
                }
            }
        }
    }
    pages.y -= 8.0;
    let y = pages.y;
    pages.push(Op::Line { x1: left, y1: y, x2: right, y2: y, width: 0.6, color: [191, 191, 191] });
    pages.y -= 6.0;
    if !doc.body.is_empty() && !text(pages, regular, &doc.body) {
        return false;
    }
    for block in &doc.blocks {
        crate::blocks::lay(pages, faces, block);
        if pages.full {
            return false;
        }
    }
    true
}

/// A text, its lines wrapped; false when the pages ran out, or it was stopped.
pub(crate) fn text(pages: &mut Pages, face: &Face<'_>, text: &str) -> bool {
    let (sides, width) = ((pages.left(), pages.at.right), pages.width());
    for para in text.replace("\r\n", "\n").split('\n') {
        if pages.stop.as_ref().is_some_and(|s| s.load(std::sync::atomic::Ordering::Relaxed)) {
            return false;
        }
        let way = Way::of(para, false);
        for line in wrap(face, para, 11.0, width) {
            if !pages.line(face, (0, 11.0, 14.5), sides, &line, way) {
                return false;
            }
        }
    }
    true
}

/// What's said over and under each page: at its left, in its middle, at its right.
fn marks(doc: &Doc, face: &Face<'_>, pages: &mut Pages) {
    let (at, n) = (pages.at, pages.list.len());
    for (marks, y) in [(&doc.setup.header, at.header), (&doc.setup.footer, at.footer)] {
        for (k, mark) in marks.iter().enumerate() {
            for (i, page) in pages.list.iter_mut().enumerate().filter(|(i, _)| !pages.bare.contains(i)) {
                let said = mark.said(i + 1, n);
                let said = crate::cut(said.trim(), MAX_MARK);
                if said.is_empty() {
                    continue;
                }
                let text = visual::line(said, visual::is_rtl(said).unwrap_or(false), |c| face.has(c));
                let w = face.text_width(&text, MARK_SIZE);
                let x = match k {
                    0 => at.left,
                    1 => (at.w - w) / 2.0,
                    _ => at.right - w,
                };
                page.push(Op::Text { font: 0, size: MARK_SIZE, x: x.max(0.0), y, text, color: Some([115, 115, 115]), italic: false });
            }
        }
    }
}

/// Most characters of what's said over or under a page.
const MAX_MARK: usize = 120;

/// `text` in the pieces a line may be cut between: a character with the marks, joiners and
/// selectors that go with it (an accent typed after its letter, an emoji's skin tone, a family
/// joined by ZWJ), never apart.
pub(crate) fn clusters(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut prev: Option<char> = None;
    for (i, c) in text.char_indices() {
        let joined = prev.is_some_and(|p| p == '\u{200D}' || extends(c));
        if i > start && !joined {
            if let Some(piece) = text.get(start..i) {
                out.push(piece);
            }
            start = i;
        }
        prev = Some(c);
    }
    if let Some(piece) = text.get(start..).filter(|p| !p.is_empty()) {
        out.push(piece);
    }
    out
}

/// A character that goes with the one before it: a combining mark (Latin, Greek, Cyrillic,
/// Hebrew, Arabic, the Indic scripts, Thai, Lao…), a joiner, a variation selector, a skin tone,
/// a tag.
fn extends(c: char) -> bool {
    matches!(
        u32::from(c),
        0x300..=0x36F | 0x483..=0x489 | 0x591..=0x5BD | 0x5BF | 0x5C1..=0x5C2 | 0x5C4..=0x5C5 | 0x5C7 | 0x610..=0x61A
            | 0x64B..=0x65F | 0x670 | 0x6D6..=0x6DC | 0x6DF..=0x6E4 | 0x6E7..=0x6E8 | 0x6EA..=0x6ED | 0x900..=0x903
            | 0x93A..=0x93C | 0x93E..=0x94F | 0x951..=0x957 | 0x962..=0x963 | 0x981..=0x983 | 0x9BC | 0x9BE..=0x9CD
            | 0x9D7 | 0x9E2..=0x9E3 | 0xA01..=0xA03 | 0xA3C..=0xA51 | 0xA70..=0xA71 | 0xA75 | 0xA81..=0xA83 | 0xABC
            | 0xABE..=0xACD | 0xAE2..=0xAE3 | 0xB01..=0xB03 | 0xB3C | 0xB3E..=0xB57 | 0xB62..=0xB63 | 0xB82
            | 0xBBE..=0xBCD | 0xBD7 | 0xC00..=0xC04 | 0xC3E..=0xC56 | 0xC62..=0xC63 | 0xC81..=0xC83 | 0xCBC
            | 0xCBE..=0xCD6 | 0xCE2..=0xCE3 | 0xD00..=0xD03 | 0xD3B..=0xD3C | 0xD3E..=0xD4D | 0xD57 | 0xD62..=0xD63
            | 0xD81..=0xD83 | 0xDCA..=0xDDF | 0xDF2..=0xDF3 | 0xE31 | 0xE34..=0xE3A | 0xE47..=0xE4E | 0xEB1
            | 0xEB4..=0xEBC | 0xEC8..=0xECD | 0x102B..=0x103E | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x200C..=0x200D
            | 0x20D0..=0x20FF | 0x302A..=0x302F | 0x3099..=0x309A | 0xFE00..=0xFE0F | 0xFE20..=0xFE2F
            | 0x1F3FB..=0x1F3FF | 0xE0020..=0xE007F | 0xE0100..=0xE01EF
    )
}

/// Split `text` into lines no wider than `width` (words, then characters for long words).
pub(crate) fn wrap(face: &Face<'_>, text: &str, size: f32, width: f32) -> Vec<String> {
    let mut out = Vec::new();
    for para in text.replace("\r\n", "\n").split('\n') {
        let para = para.replace('\t', "    ");
        let mut line = String::new();
        // Keep leading spaces (quoting, indentation).
        let lead: String = para.chars().take_while(|c| *c == ' ').collect();
        let words: Vec<&str> = para.split(' ').filter(|w| !w.is_empty()).collect();
        if words.is_empty() {
            out.push(String::new());
            continue;
        }
        line.push_str(&lead);
        // Each character is measured once (a sender's can have thousands with no width to a line).
        let space = face.text_width(" ", size);
        let mut wide = face.text_width(&line, size);
        let mut started = false;
        for w in words {
            let (between, own) = (if started { space } else { 0.0 }, face.text_width(w, size));
            if wide + between + own <= width {
                if started {
                    line.push(' ');
                }
                line.push_str(w);
                (wide, started) = (wide + between + own, true);
                continue;
            }
            if started {
                out.push(std::mem::take(&mut line));
            }
            // A word wider than the line is cut by characters.
            (line, wide, started) = (String::new(), 0.0, true);
            for cluster in clusters(w) {
                let own = face.text_width(cluster, size);
                if !line.is_empty() && wide + own > width {
                    out.push(std::mem::take(&mut line));
                    wide = 0.0;
                }
                line.push_str(cluster);
                wide += own;
            }
        }
        out.push(line);
    }
    out
}
