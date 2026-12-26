// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The blocks after the text: lines of styled runs, and tables of cells (a list's rows, a day's
//! box), laid out on the pages; a row that doesn't fit goes on the next page, a list's headings
//! said again at its top.

use crate::face::Face;
use crate::layout::{Op, Pages, clusters};
use crate::picture;
use crate::visual;
use crate::{Block, Cell, Run, Table, Width};

mod columns;
mod hours;

pub use columns::Columns;
pub use hours::{HourEvent, Hours, HoursDay, OtherHours};

/// The size of a run that says none.
pub(crate) const TEXT_SIZE: f32 = 9.5;
/// Most lines one cell or text is laid out in (what's past them is left out): the work a long
/// text from a server can cause is bounded.
const MAX_LINES: usize = 20_000;
/// Most columns a table has (cells past them are left out).
const MAX_COLUMNS: usize = 64;
/// The grey of a cell's "more" line.
const DIM: [u8; 3] = [0x5F, 0x5F, 0x5F];

/// A line's height for text of this size.
pub(crate) fn line_height(size: f32) -> f32 {
    size * 1.3
}

/// Part of a laid line in one style, `x` from the line's start.
#[derive(Clone, Debug)]
pub(crate) struct Piece {
    pub(crate) font: usize,
    pub(crate) size: f32,
    pub(crate) color: Option<[u8; 3]>,
    pub(crate) strike: bool,
    pub(crate) text: String,
    pub(crate) x: f32,
    pub(crate) width: f32,
}

impl Piece {
    /// Black text, not bold, at the line's start.
    fn plain(text: &str, size: f32) -> Piece {
        Piece { font: 0, size, color: None, strike: false, text: text.to_string(), x: 0.0, width: 0.0 }
    }
}

/// A line laid out: its pieces, and the size of its largest text.
#[derive(Clone, Debug, Default)]
pub(crate) struct Laid {
    pub(crate) pieces: Vec<Piece>,
    pub(crate) size: f32,
    /// The first of a line's laid lines (an event in a day's box: what a box counts).
    pub(crate) first: bool,
}

impl Laid {
    pub(crate) fn height(&self) -> f32 {
        line_height(self.size)
    }

    /// How wide what's drawn of it is.
    fn wide(&self, faces: &[Face<'_>]) -> f32 {
        let last = self.pieces.iter().rfind(|p| !p.text.trim_end().is_empty());
        last.map_or(0.0, |p| p.x + faces.get(p.font).map_or(p.width, |f| f.text_width(p.text.trim_end(), p.size)))
    }
}

/// The lines being filled.
struct Filling<'f, 'a> {
    faces: &'f [Face<'a>],
    width: f32,
    out: Vec<Laid>,
    line: Laid,
    x: f32,
}

impl Filling<'_, '_> {
    fn face(&self, font: usize) -> Option<&Face<'_>> {
        self.faces.get(font).or_else(|| self.faces.first())
    }

    fn add(&mut self, run: &Run, font: usize, size: f32, text: &str, width: f32) {
        self.line.size = self.line.size.max(size);
        match self.line.pieces.last_mut() {
            Some(p) if p.font == font && p.size == size && p.color == run.color && p.strike == run.strike => {
                p.text.push_str(text);
                p.width += width;
            }
            _ => self.line.pieces.push(Piece { font, size, color: run.color, strike: run.strike, text: text.to_string(), x: self.x, width }),
        }
        self.x += width;
    }

    /// The line ends; false when there are as many as can be.
    fn end_line(&mut self, size: f32) -> bool {
        let mut line = std::mem::take(&mut self.line);
        if line.size <= 0.0 {
            line.size = size;
        }
        self.out.push(line);
        self.x = 0.0;
        self.out.len() < MAX_LINES
    }
}

/// `lines`, each its runs, wrapped to `width` at spaces (a word longer than a line in pieces,
/// never inside a character's cluster); `nowrap`, each kept on one line, its last run cut at
/// whole words with "…" where it's full ([`crate::whole_words`], as a month's day's box shows
/// an event: "Team…", not "Team stan").
pub(crate) fn wrap_runs(faces: &[Face<'_>], lines: &[Vec<Run>], width: f32, nowrap: bool) -> Vec<Laid> {
    let fitted: Vec<Vec<Run>>;
    let lines = if nowrap {
        fitted = lines.iter().map(|l| one_line(faces, l, width.max(1.0))).collect();
        &fitted[..]
    } else {
        lines
    };
    let mut f = Filling { faces, width: width.max(1.0), out: Vec::new(), line: Laid::default(), x: 0.0 };
    'lines: for line in lines {
        let mut size = TEXT_SIZE;
        let mut full = false;
        // Lines its words wrap onto continue it (`Laid::first` false).
        f.line.first = true;
        for run in line {
            let font = usize::from(run.bold);
            size = run.size.filter(|s| s.is_finite() && *s > 0.0).map_or(TEXT_SIZE, |s| s.min(72.0));
            for (i, para) in run.text.split('\n').enumerate() {
                if i > 0 {
                    if nowrap {
                        full = true;
                    }
                    if full {
                        break;
                    }
                    if !f.end_line(size) {
                        break 'lines;
                    }
                }
                for word in para.split_inclusive(' ') {
                    if full {
                        break;
                    }
                    let Some(face) = f.face(font) else { break 'lines };
                    let ww = face.text_width(word, size);
                    if f.x + ww <= f.width {
                        f.add(run, font, size, word, ww);
                        continue;
                    }
                    if !nowrap && f.x > 0.0 {
                        if !f.end_line(size) {
                            break 'lines;
                        }
                        if ww <= f.width {
                            f.add(run, font, size, word, ww);
                            continue;
                        }
                    }
                    // What fits of it, cluster by cluster; the rest on lines of its own.
                    for cluster in clusters(word) {
                        let Some(face) = f.face(font) else { break 'lines };
                        let cw = face.text_width(cluster, size);
                        if f.x + cw > f.width && f.x > 0.0 {
                            if nowrap {
                                full = true;
                                break;
                            }
                            if !f.end_line(size) {
                                break 'lines;
                            }
                        }
                        f.add(run, font, size, cluster, cw);
                    }
                }
            }
        }
        if !f.end_line(size) {
            break;
        }
    }
    f.out
}

/// A line of runs kept to `width`: unchanged when it fits (or holds a line break, cut there),
/// else its last run cut at whole words with "…" after the runs before it, as much of its
/// first word as fits when no whole one does.
fn one_line(faces: &[Face<'_>], line: &[Run], width: f32) -> Vec<Run> {
    let size = |r: &Run| r.size.filter(|s| s.is_finite() && *s > 0.0).map_or(TEXT_SIZE, |s| s.min(72.0));
    let wide = |r: &Run, text: &str| faces.get(usize::from(r.bold)).or_else(|| faces.first()).map_or(0.0, |f| f.text_width(text, size(r)));
    let Some((last, before)) = line.split_last() else { return Vec::new() };
    let used: f32 = before.iter().map(|r| wide(r, &r.text)).sum();
    if last.text.contains('\n') || used + wide(last, &last.text) <= width {
        return line.to_vec();
    }
    let cut = crate::whole_words(&last.text, 1, true, |s| used + wide(last, s) <= width);
    let mut out = before.to_vec();
    out.push(Run { text: cut.into_iter().next().unwrap_or_default(), ..last.clone() });
    out
}

/// The operators drawing a laid line in the room `width` wide at `x`, its top at `top`: from the
/// left, or from the right when it's read from there (one with no letters, as the document is);
/// in a document written from the right (`rtl`), against the right whatever it's written in.
pub(crate) fn draw_line(faces: &[Face<'_>], ops: &mut Vec<Op>, line: &Laid, (x, width): (f32, f32), top: f32, rtl: bool) {
    let baseline = top - line.size;
    let at_right = rtl;
    let rtl = line.pieces.iter().find_map(|p| visual::is_rtl(&p.text)).unwrap_or(rtl);
    // Read from the left, against the right: as far in as it's wide (the spaces after it aside).
    let inset = if at_right && !rtl { (width - line.wide(faces)).max(0.0) } else { 0.0 };
    for p in &line.pieces {
        let trimmed = p.text.trim_end();
        if trimmed.is_empty() {
            continue;
        }
        let Some(face) = faces.get(p.font).or_else(|| faces.first()) else { continue };
        let text = visual::line(trimmed, rtl, |c| face.has(c));
        // Through its letters, not the spaces after them.
        let wide = face.text_width(&text, p.size);
        let px = if rtl { x + width - p.x - wide } else { x + inset + p.x };
        if p.strike {
            let y = baseline + p.size * 0.3;
            ops.push(Op::Line { x1: px, y1: y, x2: px + wide, y2: y, width: (p.size / 16.0).max(0.4), color: p.color.unwrap_or([0, 0, 0]) });
        }
        ops.push(Op::Text { font: p.font, size: p.size, x: px, y: baseline, text, color: p.color, italic: false });
    }
}

/// A block laid on the pages.
pub(crate) fn lay(pages: &mut Pages, faces: &[Face<'_>], block: &Block) {
    match block {
        Block::Text(lines) => {
            for line in wrap_runs(faces, lines, pages.width(), false) {
                if !pages.make_room(line.height()) {
                    return;
                }
                let mut ops = Vec::new();
                // Each line against the side it's read from, as a message's text.
                draw_line(faces, &mut ops, &line, (pages.left(), pages.width()), pages.y, false);
                ops.into_iter().for_each(|op| pages.push(op));
                pages.y -= line.height();
            }
        }
        Block::Table(t) => table(pages, faces, t),
        Block::Hours(h) => hours::lay(pages, faces, h),
        Block::Columns(c) => columns::lay(pages, faces, c),
        Block::Picture { image, points } => picture::lay(pages, image, *points),
        Block::Sheet { image, points } => picture::sheet(pages, image, *points),
        Block::Message(parts) => crate::message::lay(pages, faces, parts),
        Block::PageBreak => {
            if pages.y < pages.top() {
                pages.next_page();
            }
        }
    }
}

/// A width in points, of `whole`.
fn points(w: Width, whole: f32) -> f32 {
    match w {
        Width::Pt(p) => p,
        Width::Percent(p) => whole * p / 100.0,
    }
    .clamp(0.0, whole)
}

/// The columns' widths: as the first cell alone in its column says, what's left shared by the
/// others (all of them made narrower when they'd be too wide together).
fn columns(t: &Table, whole: f32) -> Vec<f32> {
    let n = t.rows.iter().map(|r| r.iter().map(|c| c.span.max(1)).fold(0usize, usize::saturating_add)).max().unwrap_or(0).min(MAX_COLUMNS);
    let mut said: Vec<Option<f32>> = vec![None; n];
    for row in &t.rows {
        let mut col = 0usize;
        for c in row {
            if c.span.max(1) == 1
                && let (Some(w), Some(slot)) = (c.width, said.get_mut(col))
                && slot.is_none()
            {
                *slot = Some(points(w, whole));
            }
            col = col.saturating_add(c.span.max(1));
        }
    }
    let fixed: f32 = said.iter().flatten().sum();
    let free = said.iter().filter(|w| w.is_none()).count();
    let scale = if fixed > whole && fixed > 0.0 { whole / fixed } else { 1.0 };
    let share = if free > 0 { ((whole - fixed * scale) / free as f32).max(0.0) } else { 0.0 };
    said.into_iter().map(|w| w.map_or(share, |w| w * scale)).collect()
}

/// A row laid out with its top at 0 (going down, negative): its operators and height. `rtl`: its
/// first cell is at the right.
fn row(faces: &[Face<'_>], cells: &[Cell], widths: &[f32], left: f32, rtl: bool) -> (Vec<Op>, f32) {
    struct Placed<'c> {
        cell: &'c Cell,
        x: f32,
        w: f32,
        pad: [f32; 4],
        lines: Vec<Laid>,
    }
    let mut placed = Vec::new();
    let mut col = 0usize;
    for cell in cells {
        let span = cell.span.max(1);
        let Some(spanned) = widths.get(col..col.saturating_add(span).min(widths.len())) else { break };
        if spanned.is_empty() {
            break;
        }
        let w: f32 = spanned.iter().sum();
        let before = widths.iter().take(col).sum::<f32>();
        let x = if rtl { left + widths.iter().sum::<f32>() - before - w } else { left + before };
        col = col.saturating_add(span);
        let pad = cell.padding.unwrap_or([3.0; 4]).map(|p| if p.is_finite() { p.clamp(0.0, 100.0) } else { 0.0 });
        let inner = (w - pad[1] - pad[3]).max(1.0);
        let mut lines = Vec::new();
        for b in &cell.blocks {
            if let Block::Text(l) = b {
                lines.extend(wrap_runs(faces, l, inner, cell.nowrap));
            }
        }
        placed.push(Placed { cell, x, w, pad, lines });
    }
    let natural = |p: &Placed<'_>| p.pad[0] + p.lines.iter().map(Laid::height).sum::<f32>() + p.pad[2];
    let height = placed
        .iter()
        .map(|p| p.cell.height.filter(|h| h.is_finite() && *h > 0.0).map_or_else(|| natural(p), |h| h.min(10_000.0)))
        .fold(0.0f32, f32::max)
        .max(1.0);
    let mut ops = Vec::new();
    for p in &placed {
        if let Some(color) = p.cell.background {
            ops.push(Op::Fill { x: p.x, y: -height, w: p.w, h: height, color });
        }
        // The lines that fit; when some don't, the last of those says how many.
        let room = height - p.pad[0] - p.pad[2];
        let mut used = 0.0;
        let fit = p.lines.iter().take_while(|l| {
            used += l.height();
            used <= room + 0.01
        });
        let fit = fit.count();
        let left_out = p.lines.len() - fit + p.cell.hidden;
        let mut top = -p.pad[0];
        for (i, line) in p.lines.iter().take(fit).enumerate() {
            if left_out > 0 && i + 1 == fit && !p.cell.more.is_empty() {
                // What this line and those after hold, a line its words wrapped onto counted
                // with the one it continues (one event, its title on two lines, is one).
                let rest = p.lines.get(i..).unwrap_or_default();
                let items = rest.iter().filter(|l| l.first).count() + usize::from(!line.first) + p.cell.hidden;
                let said = p.cell.more.replace("{n}", &items.to_string());
                let inner = (p.w - p.pad[1] - p.pad[3]).max(1.0);
                let more = wrap_runs(faces, &[vec![Run { text: said, size: Some(line.size), color: Some(DIM), ..Default::default() }]], inner, true);
                if let Some(m) = more.first() {
                    draw_line(faces, &mut ops, m, (p.x + p.pad[3], inner), top, rtl);
                }
                break;
            }
            draw_line(faces, &mut ops, line, (p.x + p.pad[3], (p.w - p.pad[1] - p.pad[3]).max(1.0)), top, rtl);
            top -= line.height();
        }
        let [above, right, below, left] = p.cell.borders;
        let (x1, x2) = (p.x, p.x + p.w);
        let sides = [
            (above, (x1, 0.0), (x2, 0.0)),
            (right, (x2, 0.0), (x2, -height)),
            (below, (x1, -height), (x2, -height)),
            (left, (x1, 0.0), (x1, -height)),
        ];
        for (border, from, to) in sides {
            if let Some(b) = border.filter(|b| b.width.is_finite() && b.width > 0.0) {
                ops.push(Op::Line { x1: from.0, y1: from.1, x2: to.0, y2: to.1, width: b.width.min(10.0), color: b.color });
            }
        }
    }
    (ops, height)
}

/// What of a row's operators is within `room` of its top (a row taller than a page).
fn clip(ops: Vec<Op>, room: f32) -> Vec<Op> {
    ops.into_iter()
        .filter_map(|op| match op {
            Op::Text { y, size, .. } if y - size * 0.3 < -room => None,
            Op::Fill { x, y, w, h, color } => {
                let bottom = y.max(-room);
                (y + h > bottom).then_some(Op::Fill { x, y: bottom, w, h: y + h - bottom, color })
            }
            Op::Line { x1, y1, x2, y2, width, color } => {
                (y1.max(y2) >= -room).then_some(Op::Line { x1, y1: y1.max(-room), x2, y2: y2.max(-room), width, color })
            }
            op => Some(op),
        })
        .collect()
}

/// A table laid on the pages, a row at a time.
fn table(pages: &mut Pages, faces: &[Face<'_>], t: &Table) {
    let whole = t.width.map_or(pages.width(), |w| points(w, pages.width())).max(1.0);
    let widths = columns(t, whole);
    if widths.is_empty() {
        return;
    }
    let heading = if t.repeat_heading { t.rows.first().map(|r| row(faces, r, &widths, pages.left(), pages.rtl)) } else { None };
    for (i, cells) in t.rows.iter().enumerate() {
        let (mut ops, mut h) = row(faces, cells, &widths, pages.left(), pages.rtl);
        if pages.room() < h && pages.y < pages.top() {
            if !pages.next_page() {
                return;
            }
            // A list's headings again at the top of the page it goes on to.
            if let Some((heading, hh)) = heading.as_ref().filter(|_| i > 0) {
                let top = pages.y;
                heading.iter().cloned().for_each(|op| pages.push(op.shifted(top)));
                pages.y -= hh;
            }
        }
        if pages.full {
            return;
        }
        if pages.room() < h {
            // Taller than a page: what fits of it.
            let room = pages.room().max(0.0);
            if room <= 1.0 {
                return;
            }
            ops = clip(ops, room);
            h = room;
        }
        let top = pages.y;
        ops.into_iter().for_each(|op| pages.push(op.shifted(top)));
        pages.y -= h;
    }
}
