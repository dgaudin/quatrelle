// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The pages laid out: the title, the header under it, a rule, the text, then the blocks, and
//! each page's number; what's drawn where, in points from a page's bottom left.

use crate::face::Face;
use crate::{Doc, MARGIN, MAX_PAGES};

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
}

impl Op {
    /// The same `dy` higher.
    pub(crate) fn shifted(self, dy: f32) -> Op {
        match self {
            Op::Text { font, size, x, y, text, color } => Op::Text { font, size, x, y: y + dy, text, color },
            Op::Fill { x, y, w, h, color } => Op::Fill { x, y: y + dy, w, h, color },
            Op::Line { x1, y1, x2, y2, width, color } => Op::Line { x1, y1: y1 + dy, x2, y2: y2 + dy, width, color },
        }
    }
}

/// The pages as they fill: what's on each, and where what comes next goes.
pub(crate) struct Pages {
    pub(crate) list: Vec<Vec<Op>>,
    /// The top of what goes next, from the page's bottom.
    pub(crate) y: f32,
    /// The paper's width and height.
    pub(crate) w: f32,
    pub(crate) h: f32,
    /// The pages ran out: what's left isn't laid out.
    pub(crate) full: bool,
}

impl Pages {
    pub(crate) fn new(w: f32, h: f32) -> Pages {
        Pages { list: vec![Vec::new()], y: h - MARGIN, w, h, full: false }
    }

    /// Where a page's first line goes.
    pub(crate) fn top(&self) -> f32 {
        self.h - MARGIN
    }

    /// How low a line may go (the page number is under it).
    pub(crate) fn bottom(&self) -> f32 {
        MARGIN + 20.0
    }

    /// The room left on this page (on the last there can be, less what the words saying the
    /// rest was left out take).
    pub(crate) fn room(&self) -> f32 {
        let kept = if self.list.len() >= MAX_PAGES { CUT_LEAD } else { 0.0 };
        self.y - self.bottom() - kept
    }

    /// The width between the margins.
    pub(crate) fn width(&self) -> f32 {
        (self.w - 2.0 * MARGIN).max(1.0)
    }

    /// On to a new page; false when there can be no more (then [`Pages::full`]).
    pub(crate) fn next_page(&mut self) -> bool {
        if self.list.len() >= MAX_PAGES {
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

    /// A line of text `lead` high at `x`, its baseline at the bottom of it; false when the
    /// pages ran out.
    fn line(&mut self, font: usize, size: f32, lead: f32, x: f32, text: String) -> bool {
        if !self.make_room(lead) {
            return false;
        }
        self.y -= lead;
        let y = self.y;
        self.push(Op::Text { font, size, x, y, text, color: None });
        true
    }
}

/// The document on pages `w` by `h` points.
pub(crate) fn lay_out(doc: &Doc, faces: &[Face<'_>], w: f32, h: f32) -> Vec<Vec<Op>> {
    let (regular, bold) = match faces {
        [r, b, ..] => (r, b),
        _ => return vec![Vec::new()],
    };
    let mut pages = Pages::new(w, h);
    let width = pages.width();
    for line in wrap(bold, &crate::title_of(doc), 16.0, width) {
        pages.line(1, 16.0, 21.0, MARGIN, line);
    }
    pages.y -= 6.0;
    let label_w = doc.header.iter().map(|(k, _)| bold.text_width(&format!("{k}:"), 9.5)).fold(0.0f32, f32::max) + 6.0;
    for (k, v) in &doc.header {
        for (i, line) in wrap(regular, v, 9.5, (width - label_w).max(1.0)).into_iter().enumerate() {
            if i == 0 {
                if pages.line(1, 9.5, 13.0, MARGIN, format!("{k}:")) {
                    let y = pages.y;
                    pages.push(Op::Text { font: 0, size: 9.5, x: MARGIN + label_w, y, text: line, color: None });
                }
            } else {
                pages.line(0, 9.5, 13.0, MARGIN + label_w, line);
            }
        }
    }
    pages.y -= 8.0;
    let y = pages.y;
    pages.push(Op::Line { x1: MARGIN, y1: y, x2: w - MARGIN, y2: y, width: 0.6, color: [191, 191, 191] });
    pages.y -= 6.0;
    let mut truncated = false;
    if !doc.body.is_empty() {
        for line in wrap(regular, &doc.body, 11.0, width) {
            if !pages.line(0, 11.0, 14.5, MARGIN, line) {
                truncated = true;
                break;
            }
        }
    }
    if !truncated {
        for block in &doc.blocks {
            crate::blocks::lay(&mut pages, faces, block);
            if pages.full {
                truncated = true;
                break;
            }
        }
    }
    if truncated {
        let cut = if doc.cut.trim().is_empty() { "(The rest of the message didn't fit in this document.)" } else { doc.cut.as_str() };
        // In the room the last page keeps for it.
        pages.y -= CUT_LEAD;
        let y = pages.y;
        pages.push(Op::Text { font: 1, size: 11.0, x: MARGIN, y, text: cut.to_string(), color: None });
    }
    // Each page's number, under it.
    let n = pages.list.len();
    for (i, page) in pages.list.iter_mut().enumerate() {
        let footer = format!("{} / {n}", i + 1);
        let fw = regular.text_width(&footer, 8.0);
        page.push(Op::Text { font: 0, size: 8.0, x: (w - fw) / 2.0, y: MARGIN / 2.0, text: footer, color: Some([115, 115, 115]) });
    }
    pages.list
}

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
        for w in words {
            let candidate = if line.trim().is_empty() { format!("{line}{w}") } else { format!("{line} {w}") };
            if face.text_width(&candidate, size) <= width {
                line = candidate;
                continue;
            }
            if !line.trim().is_empty() {
                out.push(std::mem::take(&mut line));
            }
            // A word wider than the line is cut by characters.
            let mut piece = String::new();
            for cluster in clusters(w) {
                if !piece.is_empty() && face.text_width(&piece, size) + face.text_width(cluster, size) > width {
                    out.push(std::mem::take(&mut piece));
                }
                piece.push_str(cluster);
            }
            line = piece;
        }
        out.push(line);
    }
    out
}
