// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tables and boxes drawn: their columns side by side, each cell's colour and lines down to its
//! row's foot, what it holds at the top, the middle or the bottom of it.

use super::columns::{between, lines_of, rows_beside, shared, sides_of, spacing};
use super::*;

/// Where a row's cells go: the table's left, its columns' widths, the room between them.
struct Columns<'w> {
    x: f32,
    widths: &'w [f32],
    gap: f32,
    zoom: f32,
    /// Each cell is in a column of its own, whatever it says it spans.
    single: bool,
}

/// A row laid out, but for what's known once it's known how high it is: where its cells' words sit
/// in it, what's behind them and the lines around them.
struct Laid<'g> {
    cells: Vec<Drawn<'g>>,
    top: f32,
    /// How high what it holds makes it.
    height: f32,
    zoom: f32,
    depth: usize,
}

/// One of its cells: how high by itself, the places kept for what's behind it, what it put on the
/// sheet, and the table standing for the rows beside a cell when it's one.
struct Drawn<'g> {
    cell: &'g GridCell,
    area: Area,
    kept: (usize, usize),
    put: (Mark, Mark),
    beside: Option<Open<'g>>,
}

/// A table laid out, but for its last row's height: one beside a taller cell goes down to its foot.
struct Open<'g> {
    grid: &'g Grid,
    last: Option<Laid<'g>>,
    area: Area,
    gap: f32,
    zoom: f32,
    kept: (usize, usize),
    from: usize,
    /// Where its headings end, on the sheet and in what's put on it.
    head: Option<(f32, usize)>,
    /// Only one row comes under them.
    one_under: bool,
}

impl Columns<'_> {
    /// Where `span` columns from `first` are; to the table's end when `last`.
    fn at(&self, first: usize, span: usize, last: bool) -> (f32, f32) {
        let before: f32 = self.widths.iter().take(first).sum::<f32>() + self.gap * first as f32;
        let end = if last { self.widths.len() } else { first.saturating_add(span).min(self.widths.len()) };
        let under = self.widths.get(first..end).unwrap_or_default();
        (self.x + before, (under.iter().sum::<f32>() + self.gap * under.len().saturating_sub(1) as f32).max(1.0))
    }
}

impl Sheet<'_, '_> {
    /// A table in the room `(x, width)`.
    pub(super) fn grid(&mut self, g: &Grid, room: (f32, f32), zoom: f32, around: Side, depth: usize) {
        if let Some(open) = self.open(g, room, zoom, around, depth, None) {
            self.close(open, 0.0);
        }
    }

    /// A table's rows laid out. `given`: its columns' widths, for one standing for rows beside a
    /// cell.
    fn open<'g>(&mut self, g: &'g Grid, (x, width): (f32, f32), zoom: f32, around: Side, depth: usize, given: Option<&[f32]>) -> Option<Open<'g>> {
        if depth > DEEPEST || self.over() || g.rows.is_empty() {
            return None;
        }
        let beside = sides_of(g.beside) * zoom;
        // (At most half the room, the table keeping the other half.)
        let shrink = if beside > width / 2.0 { width / 2.0 / beside } else { 1.0 };
        let [right, left] = g.beside.map(|v| length(v) * zoom * shrink);
        let room = (width - left - right).max(1.0);
        let mut zoom = zoom;
        let measured;
        let widths = match given {
            Some(g) => g,
            None => {
                let columns = self.columns(g, zoom, depth);
                if columns.is_empty() {
                    return None;
                }
                let gaps = between(g, columns.len(), zoom);
                let least = columns.iter().map(|c| c.least).sum::<f32>() + gaps;
                let most = columns.iter().map(|c| c.most).sum::<f32>() + gaps;
                let boxed = g.spacing.is_none() && !g.fit;
                let asked = match g.width {
                    Some(Width::Pt(p)) => Some((length(p) * zoom).min(room / NARROWED)),
                    Some(Width::Percent(p)) => Some((width * length(p).min(100.0) / 100.0).min(room)),
                    None if boxed || columns.iter().any(|c| c.share.is_some()) => Some(room),
                    None => None,
                };
                let least = if g.wrap { 0.0 } else { least };
                let whole = asked.unwrap_or_else(|| most.min(room)).max(least);
                if whole > room + 0.01 {
                    // Too wide for the paper: all of it smaller, down to what can still be read.
                    let smaller = (zoom * room / whole).max(SMALLEST.min(zoom));
                    let k = smaller / zoom;
                    zoom = smaller;
                    let columns: Vec<_> = columns.iter().map(|c| super::columns::Column { least: c.least * k, most: c.most * k, ..*c }).collect();
                    measured = shared(&columns, room - gaps * k);
                } else {
                    measured = shared(&columns, whole - gaps);
                }
                measured.as_slice()
            }
        };
        let gap = spacing(g, zoom);
        let whole = (widths.iter().sum::<f32>() + gap * (widths.len() + 1) as f32).max(1.0);
        let at = x
            + left
            + match g.side.unwrap_or(around) {
                Side::Center => (room - whole) / 2.0,
                Side::Right => room - whole,
                Side::Start => 0.0,
            }
            .max(0.0);
        let (top, from) = (self.y, self.items.len());
        let kept = (self.keep(), self.keep());
        self.y += gap;
        let columns = Columns { x: at + gap, widths, gap, zoom, single: false };
        let heads = g.rows.iter().take_while(|r| !r.is_empty() && r.iter().all(|c| c.heading)).count();
        let (heads, n) = (if heads < g.rows.len() { heads } else { 0 }, g.rows.len());
        let (mut head, mut last) = (None, None);
        let alone = n == 1 && g.rows.iter().all(|r| r.len() == 1);
        for (i, row) in g.rows.iter().enumerate() {
            if self.over() {
                break;
            }
            if g.wrap {
                self.wrapping(row, (at + gap, whole - 2.0 * gap), gap, zoom, around, depth);
            } else {
                let laid = self.cells(row, &columns, around, depth, alone);
                if i + 1 == n {
                    self.y = laid.top + laid.height;
                    last = Some(laid);
                } else {
                    self.end_row(laid, 0.0);
                }
            }
            self.y += gap;
            if i + 1 == heads {
                head = Some((self.y, self.items.len()));
            }
            if i == heads && heads > 0 && i + 1 < n {
                // Its headings aren't left without a row under them.
                self.wholes.push(Whole { top, bottom: self.y, row: true });
            }
        }
        let area = Area { x: at, y: top, w: whole, h: self.y - top };
        Some(Open { grid: g, last, area, gap, zoom, kept, from, head, one_under: heads > 0 && heads + 1 == n })
    }

    /// The table finished, `least` high at least: its last row takes what it lacks.
    fn close(&mut self, t: Open<'_>, least: f32) {
        let (g, top) = (t.grid, t.area.y);
        self.y = top + t.area.h;
        if let Some(last) = t.last {
            let height = top + least - last.top - t.gap;
            self.end_row(last, height);
            self.y += t.gap;
        }
        if t.one_under {
            self.wholes.push(Whole { top, bottom: self.y, row: true });
        }
        let area = Area { h: self.y - top, ..t.area };
        self.boxed(area, (g.background, g.behind.as_ref()), &g.borders, g.radius * t.zoom, t.kept);
        if let Some((head, items)) = t.head {
            self.headed.push(Headed { top, head, bottom: self.y, items: t.from..items });
        }
    }

    /// What's behind a box, in the places `kept` for it, and the lines around it.
    fn boxed(
        &mut self,
        area: Area,
        (color, behind): (Option<[u8; 3]>, Option<&Image>),
        borders: &[Option<Line>; 4],
        radius: f32,
        (fill, picture): (usize, usize),
    ) {
        let lines = borders.map(|b| b.filter(|b| b.width.is_finite() && b.width > 0.0).map(|b| Line { width: b.width.min(10.0), ..b }));
        let round = radius.is_finite() && radius > 0.5 && (lines.iter().all(Option::is_none) || lines.iter().all(|l| l.is_some() && *l == lines[0]));
        if let Some(image) = behind {
            self.put(picture, Item::Cover(area, image.clone()));
        }
        if round {
            let radius = radius.min(area.w / 2.0).min(area.h / 2.0);
            if color.is_some() || lines[0].is_some() {
                self.put(fill, Item::Round(area, radius, color, lines[0]));
            }
            return;
        }
        let [above, right, below, left] = lines;
        if let Some(c) = color {
            self.put(fill, Item::Fill(area, c));
        }
        let Area { x, y, w, h } = area;
        let sides = [
            (above, Area { x, y, w, h: 0.0 }, false),
            (right, Area { x: x + w, y, w: 0.0, h }, false),
            (below, Area { x, y: y + h, w, h: 0.0 }, true),
            (left, Area { x, y, w: 0.0, h }, false),
        ];
        for (line, at, above) in sides {
            if let Some(line) = line {
                self.items.push(Item::Rule { at, line, above });
            }
        }
    }

    /// The cells of a row laid out from where the sheet is. `alone`: the only cell of a box, which a
    /// title goes through.
    fn cells<'g>(&mut self, row: &'g [GridCell], columns: &Columns<'_>, around: Side, depth: usize, alone: bool) -> Laid<'g> {
        let (top, zoom) = (self.y, columns.zoom);
        let mut col = 0usize;
        let mut laid = Laid { cells: Vec::with_capacity(row.len()), top, height: 0.0, zoom, depth };
        for (i, c) in row.iter().enumerate() {
            let span = if columns.single { 1 } else { c.span.max(1) };
            if col >= columns.widths.len() {
                break;
            }
            let last = i + 1 == row.len() && c.borders.iter().all(Option::is_none);
            let (x, w) = columns.at(col, span, last);
            let kept = (self.keep(), self.keep());
            self.y = top;
            let start = self.mark();
            if let Some(g) = rows_beside(c) {
                let end = col.saturating_add(span).min(columns.widths.len());
                let under = columns.widths.get(col..end).unwrap_or_default();
                let beside = self.open(g, (x, w), zoom, around, depth + 1, Some(under));
                let h = beside.as_ref().map_or(0.0, |b| b.area.h);
                laid.height = laid.height.max(h);
                laid.cells.push(Drawn { cell: c, area: Area { x, y: top, w, h }, kept, put: (start, self.mark()), beside });
                self.title = None;
                col = col.saturating_add(span);
                continue;
            }
            let [right, left] = c.beside.map(|v| (length(v) * zoom).min(w / 4.0));
            let (x, w) = (x + left, (w - left - right).max(1.0));
            let [above, pad_right, below, pad_left] = c.padding.map(|v| length(v).min(300.0) * zoom);
            // (A cell narrower than its own padding keeps half of itself.)
            let shrink = if pad_left + pad_right > w / 2.0 { w / 2.0 / (pad_left + pad_right) } else { 1.0 };
            let edge = c.borders.map(|b| b.map_or(0.0, |b| length(b.width).min(10.0) / 2.0));
            let inner = (x + pad_left * shrink + edge[3], (w - (pad_left + pad_right) * shrink - lines_of(&c.borders)).max(1.0));
            self.y = top + above + edge[0];
            self.parts(&c.parts, inner, zoom, c.side.unwrap_or(around), depth + 1);
            let h = self.y - top + below + edge[2];
            laid.height = laid.height.max(h);
            laid.cells.push(Drawn { cell: c, area: Area { x, y: top, w, h }, kept, put: (start, self.mark()), beside: None });
            if !alone {
                self.title = None;
            }
            col = col.saturating_add(span);
        }
        laid
    }

    /// A row finished, `least` high at least; the sheet goes on under it.
    fn end_row(&mut self, row: Laid<'_>, least: f32) {
        let (top, zoom) = (row.top, row.zoom);
        let height = row.height.max(least);
        for d in row.cells {
            let c = d.cell;
            match d.beside {
                // Rows standing beside a taller cell go down to its foot.
                Some(t) => self.close(t, height),
                None => {
                    let spare = height - d.area.h;
                    let down = match c.place {
                        Place::Top => 0.0,
                        Place::Middle => spare / 2.0,
                        Place::Bottom => spare,
                    };
                    self.shift(d.put.0, d.put.1, down);
                }
            }
            let area = Area { h: height, ..d.area };
            self.boxed(area, (c.background, c.behind.as_ref()), &c.borders, c.radius * zoom, d.kept);
            for o in &c.over {
                self.over_it(o, area, zoom, row.depth);
            }
        }
        self.y = top + height;
        self.wholes.push(Whole { top, bottom: self.y, row: true });
        // Every row counts, one that holds nothing too.
        self.lines_left = self.lines_left.saturating_sub(1);
    }

    /// A box over a cell.
    fn over_it(&mut self, o: &Over, on: Area, zoom: f32, depth: usize) {
        if self.over() {
            return;
        }
        let pad = 3.0 * zoom;
        let w = match o.width {
            Some(Width::Pt(p)) => length(p) * zoom,
            Some(Width::Percent(p)) => on.w * length(p).min(100.0) / 100.0,
            None => self.widths(&o.parts, zoom, depth + 1).1 + 2.0 * pad,
        }
        .clamp(1.0, on.w.max(1.0));
        let across = length(o.x) * zoom;
        let x = if o.from_right { on.x + on.w - across - w } else { on.x + across }.min(on.x + on.w - w).max(on.x);
        let (y, start) = (self.y, self.mark());
        let kept = self.keep();
        let top = on.y + length(o.y) * zoom;
        self.y = top + pad;
        self.parts(&o.parts, (x + pad, (w - 2.0 * pad).max(1.0)), zoom, Side::Start, depth + 1);
        self.title = None;
        let h = self.y + pad - top;
        if let Some(c) = o.background {
            self.put(kept, Item::Fill(Area { x, y: top, w, h }, c));
        }
        if o.from_bottom {
            let up = (on.y + on.h - length(o.y) * zoom - h).max(on.y);
            let end = self.mark();
            self.shift(start, end, up - top);
        }
        self.y = y;
    }

    /// A row whose cells go on to more lines: each as wide as it asks, as many to a line as fit.
    fn wrapping(&mut self, row: &[GridCell], (x, width): (f32, f32), gap: f32, zoom: f32, around: Side, depth: usize) {
        let asked: Vec<f32> = row.iter().map(|c| self.asked(c, width, zoom, depth)).collect();
        let mut from = 0;
        while from < row.len() && !self.over() {
            let (mut to, mut used) = (from, 0.0);
            while let Some(w) = asked.get(to)
                && (to == from || used + gap + w <= width + 0.01)
            {
                used += w + if to > from { gap } else { 0.0 };
                to += 1;
            }
            let (Some(cells), Some(widths)) = (row.get(from..to), asked.get(from..to)) else { return };
            let spare = (width - used).max(0.0);
            let at = match around {
                Side::Center => x + spare / 2.0,
                Side::Right => x + spare,
                Side::Start => x,
            };
            // (One line of them, whatever columns they say they span.)
            let laid = self.cells(cells, &Columns { x: at, widths, gap, zoom, single: true }, around, depth, false);
            self.end_row(laid, 0.0);
            if to < row.len() {
                self.y += gap;
            }
            from = to;
        }
    }
}
