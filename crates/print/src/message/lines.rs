// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A paragraph's lines: its words and pictures on as many as they take, broken at spaces and
//! between the characters of scripts written without them (Chinese, Japanese), each drawn in the
//! order it's read (Hebrew and Arabic among the rest).

use super::*;
use crate::layout::clusters;
use crate::visual;

/// The size of words that say none, in points.
const TEXT: f32 = 11.0;
/// How far a quote sets its words in.
const QUOTE: f32 = 10.0;
/// The grey of a quote's line and of a line across.
const GREY: [u8; 3] = [0xA6, 0xA6, 0xA6];
/// What an empty line takes.
const BLANK: f32 = 7.0;
/// A word longer than this many characters can be cut (an address): it doesn't widen its column.
const LONG_WORD: usize = 28;

/// Words of one run, or its picture, on a line.
#[derive(Clone, Debug)]
struct Piece {
    run: usize,
    text: String,
    width: f32,
    /// A picture's size, its room aside.
    picture: Option<(f32, f32)>,
}

/// A line of words.
#[derive(Clone, Debug, Default)]
pub(super) struct Row {
    pieces: Vec<Piece>,
    /// Without the spaces at its end.
    pub(super) width: f32,
    /// How far it goes over its baseline and under it.
    up: f32,
    down: f32,
}

/// A paragraph being broken into lines.
struct Wrap<'s, 'f, 'a> {
    sheet: &'s Sheet<'f, 'a>,
    runs: &'s [Run],
    zoom: f32,
    width: f32,
    /// How far the lines after the first are set in.
    hang: f32,
    rows: Vec<Row>,
    row: Row,
    x: f32,
    /// The word being read: its pieces, how wide it is, and how much of that is spaces at its end.
    word: Vec<Piece>,
    wide: f32,
    spaces: f32,
    letters: usize,
    /// The widest thing that can't be broken.
    longest: f32,
    most: usize,
}

impl Wrap<'_, '_, '_> {
    fn room(&self) -> f32 {
        if self.rows.is_empty() { self.width } else { (self.width - self.hang).max(1.0) }
    }

    fn put(&mut self, piece: Piece) {
        self.x += piece.width;
        match self.row.pieces.last_mut() {
            Some(last) if last.run == piece.run && last.picture.is_none() && piece.picture.is_none() => {
                last.text.push_str(&piece.text);
                last.width += piece.width;
            }
            _ => self.row.pieces.push(piece),
        }
    }

    fn end_row(&mut self) {
        let mut row = std::mem::take(&mut self.row);
        self.x = 0.0;
        // As tall as its tallest letters and pictures.
        for p in row.pieces.iter().filter(|p| p.picture.is_none()) {
            let size = self.sheet.size_of(self.runs.get(p.run), self.zoom);
            (row.up, row.down) = (row.up.max(size), row.down.max(size * 0.3));
        }
        for p in &row.pieces {
            let (Some((_, h)), Some(d)) = (p.picture, self.runs.get(p.run).and_then(|r| r.picture.as_ref())) else { continue };
            let [above, _, below, _] = d.room.map(|v| length(v) * self.zoom);
            let middle = 0.3 * TEXT * self.zoom;
            let (up, down) = match d.place {
                Place::Bottom => (h + above, below),
                Place::Middle => (h / 2.0 + above + middle, h / 2.0 + below - middle),
                Place::Top => {
                    let up = row.up.max(TEXT * self.zoom);
                    (up, h + above + below - up)
                }
            };
            (row.up, row.down) = (row.up.max(up), row.down.max(down));
        }
        if row.up <= 0.0 {
            let size = self.sheet.size_of(self.runs.first(), self.zoom);
            (row.up, row.down) = (size, size * 0.3);
        }
        self.rows.push(row);
    }

    /// The word read goes on this line, or the next when there's no room for it.
    fn end_word(&mut self) {
        let word = std::mem::take(&mut self.word);
        let solid = self.wide - self.spaces;
        self.longest = self.longest.max(if self.letters > LONG_WORD { solid * LONG_WORD as f32 / self.letters as f32 } else { solid });
        if self.x > 0.0 && self.x + solid > self.room() + 0.01 {
            self.end_row();
        }
        if solid <= self.room() + 0.01 {
            let end = self.x + solid;
            word.into_iter().for_each(|p| self.put(p));
            if solid > 0.0 {
                self.row.width = end;
            }
        } else {
            // Wider than a line: as much of it as fits on each.
            for p in word {
                if p.picture.is_some() {
                    self.put(p);
                    self.row.width = self.x;
                    continue;
                }
                let run = self.runs.get(p.run);
                let (font, size) = (self.sheet.font_of(run), self.sheet.size_of(run, self.zoom));
                for c in clusters(&p.text) {
                    let width = self.sheet.wide(font, c, size);
                    if self.x > 0.0 && self.x + width > self.room() && c != " " {
                        if self.rows.len() >= self.most {
                            break;
                        }
                        self.end_row();
                    }
                    self.put(Piece { run: p.run, text: c.to_string(), width, picture: None });
                    if c != " " {
                        self.row.width = self.x;
                    }
                }
            }
        }
        (self.wide, self.spaces, self.letters) = (0.0, 0.0, 0);
    }

    fn read(&mut self) {
        let mut before: Option<char> = None;
        for (i, run) in self.runs.iter().enumerate() {
            if self.rows.len() >= self.most || !self.sheet.spend(run.text.len() + 1) {
                return;
            }
            if let Some(d) = &run.picture {
                self.end_word();
                before = None;
                let endless = !self.width.is_finite();
                let [_, right, _, left] = d.room.map(|v| length(v) * self.zoom);
                let room = if endless { self.sheet.width } else { self.room() };
                let Some((w, h)) = drawn_size(d, (room - left - right).max(1.0), self.sheet.height * 0.98, self.zoom) else { continue };
                let width = w + left + right;
                // Measured: one without a set width can be as small as its column.
                let least = if matches!(d.width, Some(Width::Pt(_))) { width } else { width.min(24.0 * self.zoom) };
                self.longest = self.longest.max(least);
                if self.x > 0.0 && self.x + width > self.room() + 0.01 {
                    self.end_row();
                }
                self.put(Piece { run: i, text: String::new(), width, picture: Some((w, h)) });
                self.row.width = self.x;
                continue;
            }
            let (font, size) = (self.sheet.font_of(Some(run)), self.sheet.size_of(Some(run), self.zoom));
            let text = run.text.replace('\t', "    ");
            for c in clusters(&text) {
                let Some(first) = c.chars().next() else { continue };
                if first == '\n' {
                    self.end_word();
                    self.end_row();
                    before = None;
                    if self.rows.len() >= self.most {
                        return;
                    }
                    continue;
                }
                let space = first == ' ' || first == '\u{200B}';
                if !space && before.is_some_and(|b| b == ' ' || b == '\u{200B}' || breaks(b, first)) {
                    self.end_word();
                }
                let width = self.sheet.wide(font, c, size);
                self.wide += width;
                if space {
                    self.spaces += width;
                } else {
                    self.spaces = 0.0;
                    self.letters += 1;
                }
                match self.word.last_mut() {
                    Some(p) if p.run == i => {
                        p.text.push_str(c);
                        p.width += width;
                    }
                    _ => self.word.push(Piece { run: i, text: c.to_string(), width, picture: None }),
                }
                before = Some(first);
            }
        }
        self.end_word();
        self.end_row();
    }
}

/// How big a picture is drawn in `room`, no taller than `tall`: as the message sets it (one side
/// alone, the other keeps its shape), else as it is; smaller when it doesn't fit. `None` when
/// there's nothing of it to see: a dot that counts who reads.
fn drawn_size(d: &Drawing, room: f32, tall: f32, zoom: f32) -> Option<(f32, f32)> {
    let own = (length(d.own.0).max(0.1), length(d.own.1).max(0.1));
    let set = d.width.is_some() || d.height.is_some();
    if !set && own.0 <= 2.3 && own.1 <= 2.3 {
        return None;
    }
    let shape = own.1 / own.0;
    let w = d.width.map(|w| match w {
        Width::Pt(p) => length(p) * zoom,
        Width::Percent(p) => room * length(p).min(100.0) / 100.0,
    });
    let h = d.height.map(|h| length(h) * zoom);
    let (mut w, mut h) = match (w, h) {
        // (A share of the room keeps its shape, whatever height was meant for another.)
        (Some(w), Some(_)) if matches!(d.width, Some(Width::Percent(_))) => (w, w * shape),
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => (w, w * shape),
        (None, Some(h)) => (h / shape, h),
        (None, None) => (own.0 * zoom, own.1 * zoom),
    };
    let most = d.most.map_or(f32::INFINITY, |m| length(m) * zoom).min(room);
    if w > most {
        h *= most / w;
        w = most;
    }
    if h > tall {
        w *= tall / h;
        h = tall;
    }
    (w >= 0.3 && h >= 0.3).then_some((w, h))
}

/// Whether a line can end between these two characters, with no space there: scripts written
/// without them, but never before what closes nor after what opens.
fn breaks(before: char, after: char) -> bool {
    let han = |c: char| matches!(u32::from(c), 0x2E80..=0x9FFF | 0xF900..=0xFAFF | 0xFF01..=0xFF9F | 0x2_0000..=0x3_FFFF);
    const CLOSE: &str = "、。，．・：；？！゛゜ヽヾゝゞ々ー）」』】〕〉》］｝〗〙ぁぃぅぇぉっゃゅょゎァィゥェォッャュョヮヵヶ…‥)]},.!?:;%’”»";
    const OPEN: &str = "（「『【〔〈《［｛〖〘([{‘“«";
    (han(before) || han(after)) && !CLOSE.contains(after) && !OPEN.contains(before)
}

impl Sheet<'_, '_> {
    /// The font a run is in: its typeface when there's one of its name, bold or not.
    fn font_of(&self, run: Option<&Run>) -> usize {
        let Some(run) = run else { return 0 };
        let own = run.family.as_deref().and_then(|f| self.families.iter().position(|n| n.eq_ignore_ascii_case(f)));
        own.map_or(0, |k| (k + 1) * 2) + usize::from(run.bold)
    }

    fn size_of(&self, run: Option<&Run>, zoom: f32) -> f32 {
        run.and_then(|r| r.size).filter(|s| s.is_finite() && *s > 0.0).map_or(TEXT, |s| s.clamp(4.0, 72.0)) * zoom
    }

    fn wide(&self, font: usize, text: &str, size: f32) -> f32 {
        self.faces.get(font).or_else(|| self.faces.first()).map_or(0.0, |f| f.text_width(text, size))
    }

    /// How far a paragraph's quotes set it in.
    fn set_in(&self, p: &Para, width: f32, zoom: f32) -> f32 {
        (f32::from(p.quotes) * QUOTE * zoom).min(width / 2.0)
    }

    /// The lines of a paragraph in `width` (none: all on one), and the widest thing in it that
    /// can't be broken.
    fn wrapped(&self, p: &Para, width: f32, zoom: f32) -> (Vec<Row>, f32) {
        let mark = p.runs.first().filter(|_| p.mark > 0).map_or(0.0, |r| {
            let head: String = r.text.chars().take(p.mark.min(60)).collect();
            self.wide(self.font_of(Some(r)), &head, self.size_of(Some(r), zoom))
        });
        let mut w = Wrap {
            sheet: self,
            runs: &p.runs,
            zoom,
            width: width.max(1.0),
            hang: mark.min(width / 2.0),
            rows: Vec::new(),
            row: Row::default(),
            x: 0.0,
            word: Vec::new(),
            wide: 0.0,
            spaces: 0.0,
            letters: 0,
            longest: 0.0,
            most: self.lines_left.max(1),
        };
        w.read();
        (w.rows, w.longest)
    }

    /// How narrow a paragraph can be, and how wide it is on one line.
    pub(super) fn widths_of(&self, p: &Para, zoom: f32) -> (f32, f32) {
        if p.rule || p.runs.is_empty() {
            return (0.0, 0.0);
        }
        let (rows, longest) = self.wrapped(p, f32::INFINITY, zoom);
        let set_in = self.set_in(p, f32::INFINITY, zoom);
        // (A little to spare: what was measured must fit once laid out.)
        (longest + set_in + 0.5, rows.iter().map(|r| r.width).fold(0.0, f32::max) + set_in + 0.5)
    }

    /// A paragraph drawn, the sheet going on under it.
    pub(super) fn para(&mut self, p: &Para, (x, width): (f32, f32), zoom: f32, side: Side, depth: usize) {
        let top = self.y;
        self.lines_left = self.lines_left.saturating_sub(1);
        let set_in = self.set_in(p, width, zoom);
        let (left, inner) = (x + set_in, (width - set_in).max(1.0));
        if p.rule {
            self.y += 4.0 * zoom;
            let line = Line { width: 0.6, color: GREY };
            self.items.push(Item::Rule { at: Area { x: left, y: self.y, w: inner, h: 0.0 }, line, above: true });
            self.y += 4.0 * zoom;
        } else if p.runs.is_empty() {
            self.y += BLANK * zoom;
            if depth == 0 && p.quotes == 0 {
                self.blanks.push((top, self.y));
            }
        } else {
            let (rows, _) = self.wrapped(p, inner, zoom);
            self.lines_left = self.lines_left.saturating_sub(rows.len());
            let rtl = p.runs.iter().find_map(|r| visual::is_rtl(&r.text)).unwrap_or(false);
            let (n, mut ends) = (rows.len(), Vec::with_capacity(rows.len()));
            for (i, row) in rows.iter().enumerate() {
                // (The lines after the first under its words, past its mark.)
                let hang = if i > 0 && p.mark > 0 { self.hang(p, inner, zoom) } else { 0.0 };
                let room = if rtl { (left, inner - hang) } else { (left + hang, inner - hang) };
                self.draw(&p.runs, row, room, zoom, side, rtl);
                self.y += row.up + row.down;
                ends.push(self.y);
            }
            // A line alone at a page's foot or at the next one's top: two of them at least.
            let mut from = top;
            for (i, end) in ends.iter().enumerate() {
                let start = if (i == 1) || (i + 1 == n && i > 0) { i.checked_sub(2).and_then(|k| ends.get(k)).copied().unwrap_or(top) } else { from };
                self.wholes.push(Whole { top: start, bottom: *end, row: false });
                from = *end;
            }
            // A title stays with what comes under it.
            if let Some(over) = self.title.take()
                && let Some(first) = ends.first()
            {
                self.wholes.push(Whole { top: over, bottom: *first, row: false });
                if p.title {
                    self.title = Some(over);
                }
            }
            if p.title && self.title.is_none() {
                self.title = Some(top);
            }
        }
        for k in 0..p.quotes {
            let at = x + (f32::from(k) * QUOTE + 1.5) * zoom;
            if at < left {
                self.items.push(Item::Rule {
                    at: Area { x: at, y: top, w: 0.0, h: self.y - top },
                    line: Line { width: 1.5 * zoom, color: GREY },
                    above: false,
                });
            }
        }
    }

    fn hang(&self, p: &Para, width: f32, zoom: f32) -> f32 {
        let Some(r) = p.runs.first() else { return 0.0 };
        let head: String = r.text.chars().take(p.mark.min(60)).collect();
        self.wide(self.font_of(Some(r)), &head, self.size_of(Some(r), zoom)).min(width / 2.0)
    }

    /// The pieces of a line in the order they're drawn from the left, each with its words as
    /// they're drawn and how wide they are.
    fn seen(&self, runs: &[Run], row: &Row, zoom: f32, rtl: bool) -> Vec<(usize, String, f32, Option<(f32, f32)>)> {
        let shaped = |p: &Piece, text: &str, back: bool| {
            let run = runs.get(p.run);
            let (font, size) = (self.font_of(run), self.size_of(run, zoom));
            let text = visual::line(text, back, |c| self.faces.get(font).or_else(|| self.faces.first()).is_some_and(|f| f.has(c)));
            let width = self.wide(font, &text, size);
            (p.run, text, width, None)
        };
        let last = row.pieces.iter().rposition(|p| p.picture.is_some() || !p.text.trim_end().is_empty()).map_or(0, |k| k + 1);
        let pieces = row.pieces.iter().take(last);
        let said = |k: usize, p: &Piece| if k + 1 == last { p.text.trim_end().to_string() } else { p.text.clone() };
        if !rtl && !row.pieces.iter().any(|p| visual::has_rtl(&p.text)) {
            return pieces
                .enumerate()
                .map(|(k, p)| match p.picture {
                    Some(size) => (p.run, String::new(), p.width, Some(size)),
                    None => shaped(p, &said(k, p), false),
                })
                .collect();
        }
        // The whole line put in order, then each stretch of it cut where its look changes.
        let mut whole = String::new();
        let mut ranges = Vec::new();
        for (k, p) in pieces.enumerate() {
            let from = whole.len();
            if p.picture.is_some() {
                whole.push('\u{FFFC}')
            } else {
                whole.push_str(&said(k, p))
            }
            ranges.push((from..whole.len(), p));
        }
        let mut out = Vec::new();
        for (stretch, back) in visual::stretches(&whole, rtl) {
            if !self.spend(ranges.len()) {
                break;
            }
            let mut inside: Vec<_> = ranges
                .iter()
                .filter_map(|(r, p)| {
                    let part = r.start.max(stretch.start)..r.end.min(stretch.end);
                    (part.start < part.end).then_some((part, *p))
                })
                .collect();
            if back {
                inside.reverse();
            }
            for (part, p) in inside {
                out.push(match p.picture {
                    Some(size) => (p.run, String::new(), p.width, Some(size)),
                    None => shaped(p, whole.get(part).unwrap_or_default(), back),
                });
            }
        }
        out
    }

    /// A line drawn, its top where the sheet is.
    fn draw(&mut self, runs: &[Run], row: &Row, (x, width): (f32, f32), zoom: f32, side: Side, rtl: bool) {
        let seen = self.seen(runs, row, zoom, rtl);
        let wide: f32 = seen.iter().map(|(_, _, w, _)| w).sum();
        let mut at = x + match side {
            Side::Center => (width - wide) / 2.0,
            Side::Right => width - wide,
            Side::Start if rtl => width - wide,
            Side::Start => 0.0,
        }
        .max(0.0);
        let (top, base) = (self.y, self.y + row.up);
        for (k, text, w, picture) in seen {
            let Some(run) = runs.get(k) else { continue };
            if let (Some((pw, ph)), Some(d)) = (picture, &run.picture) {
                let [above, _, _, left] = d.room.map(|v| length(v) * zoom);
                let y = match d.place {
                    Place::Bottom => base - ph,
                    Place::Middle => base - 0.3 * TEXT * zoom - ph / 2.0,
                    Place::Top => top + above,
                };
                self.items.push(Item::Picture(Area { x: at + left, y, w: pw, h: ph }, d.image.clone()));
                at += w;
                continue;
            }
            let (font, size) = (self.font_of(Some(run)), self.size_of(Some(run), zoom));
            if let Some(color) = run.background {
                self.items.push(Item::Fill(Area { x: at, y: base - size, w, h: size * 1.27 }, color));
            }
            let line = |y: f32| Item::Rule {
                at: Area { x: at, y, w, h: 0.0 },
                line: Line { width: (size / 16.0).max(0.4), color: run.color.unwrap_or([0; 3]) },
                above: true,
            };
            if run.underline && w > 0.0 {
                self.items.push(line(base + size * 0.12));
            }
            if run.strike && w > 0.0 {
                self.items.push(line(base - size * 0.3));
            }
            if !text.is_empty() {
                self.items.push(Item::Text { font, size, x: at, y: base, text, color: run.color, italic: run.italic });
            }
            at += w;
        }
    }
}
