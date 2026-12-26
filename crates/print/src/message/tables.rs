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
    /// A table in the room `(x, width)`. `given`: its columns' widths and the least height it's to
    /// have, for one standing for rows beside a cell.
    pub(super) fn grid(&mut self, g: &Grid, (x, width): (f32, f32), zoom: f32, around: Side, depth: usize, given: Option<(&[f32], f32)>) {
        if depth > DEEPEST || self.over() || g.rows.is_empty() {
            return;
        }
        let beside = sides_of(g.beside) * zoom;
        // (At most half the room, the table keeping the other half.)
        let shrink = if beside > width / 2.0 { width / 2.0 / beside } else { 1.0 };
        let [right, left] = g.beside.map(|v| length(v) * zoom * shrink);
        let room = (width - left - right).max(1.0);
        let mut zoom = zoom;
        let measured;
        let (widths, stretch) = match given {
            Some(g) => g,
            None => {
                let columns = self.columns(g, zoom, depth);
                if columns.is_empty() {
                    return;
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
                (measured.as_slice(), 0.0)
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
        let (colour, behind) = (self.keep(), self.keep());
        self.y += gap;
        let columns = Columns { x: at + gap, widths, gap, zoom };
        let heads = g.rows.iter().take_while(|r| !r.is_empty() && r.iter().all(|c| c.heading)).count();
        let (heads, n) = (if heads < g.rows.len() { heads } else { 0 }, g.rows.len());
        let mut head = None;
        let alone = n == 1 && g.rows.iter().all(|r| r.len() == 1);
        for (i, row) in g.rows.iter().enumerate() {
            if self.over() {
                break;
            }
            let start = self.y;
            // The last of them takes what the cell beside has over them.
            let least = if i + 1 == n { top + stretch - start - gap } else { 0.0 };
            if g.wrap {
                self.wrapping(row, (at + gap, whole - 2.0 * gap), gap, zoom, around, depth);
            } else {
                self.row(row, &columns, around, depth, least, alone);
            }
            self.y += gap;
            if i + 1 == heads {
                head = Some((self.y, self.items.len()));
            }
            if i == heads && heads > 0 {
                // Its headings aren't left without a row under them.
                self.wholes.push(Whole { top, bottom: self.y, row: true });
            }
        }
        let area = Area { x: at, y: top, w: whole, h: self.y - top };
        self.boxed(area, (g.background, g.behind.as_ref()), &g.borders, g.radius * zoom, (colour, behind));
        if let Some((head, items)) = head {
            self.headed.push(Headed { top, head, bottom: self.y, items: from..items });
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

    /// A row, `least` high at least. `alone`: the only cell of a box, which a title goes through.
    fn row(&mut self, row: &[GridCell], columns: &Columns<'_>, around: Side, depth: usize, least: f32, alone: bool) {
        let top = self.y;
        let title = self.title;
        let from = self.mark();
        let (mut height, short) = self.cells(row, columns, around, depth, (least, 0.0), alone);
        // Rows standing beside a taller cell: again, as tall as it is.
        if short && !self.full {
            self.take_off(from);
            // (The lines laid out twice count twice: such rows nested in each other end.)
            (self.y, self.title) = (top, title);
            height = self.cells(row, columns, around, depth, (height, height), alone).0;
        }
        self.y = top + height;
        self.wholes.push(Whole { top, bottom: self.y, row: true });
        // Every row counts, one that holds nothing too.
        self.lines_left = self.lines_left.saturating_sub(1);
    }

    /// The cells of a row from where the sheet is, `least` high at least; how high it is, and
    /// whether rows standing beside a cell are shorter than it (they're given `stretch`).
    fn cells(
        &mut self,
        row: &[GridCell],
        columns: &Columns<'_>,
        around: Side,
        depth: usize,
        (least, stretch): (f32, f32),
        alone: bool,
    ) -> (f32, bool) {
        let (top, zoom) = (self.y, columns.zoom);
        let mut col = 0usize;
        let mut drawn = Vec::with_capacity(row.len());
        let mut height = least.max(0.0);
        let mut joined = f32::INFINITY;
        for (i, c) in row.iter().enumerate() {
            let span = c.span.max(1);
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
                self.grid(g, (x, w), zoom, around, depth + 1, Some((under, stretch)));
                joined = joined.min(self.y - top);
                height = height.max(self.y - top);
                drawn.push((c, Area { x, y: top, w, h: self.y - top }, kept, start, self.mark()));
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
            let natural = self.y - top + below + edge[2];
            height = height.max(natural);
            drawn.push((c, Area { x, y: top, w, h: natural }, kept, start, self.mark()));
            if !alone {
                self.title = None;
            }
            col = col.saturating_add(span);
        }
        for (c, area, kept, start, end) in drawn {
            if rows_beside(c).is_none() {
                let spare = height - area.h;
                self.shift(
                    start,
                    end,
                    match c.place {
                        Place::Top => 0.0,
                        Place::Middle => spare / 2.0,
                        Place::Bottom => spare,
                    },
                );
            }
            let area = Area { h: height, ..area };
            self.boxed(area, (c.background, c.behind.as_ref()), &c.borders, c.radius * zoom, kept);
            for o in &c.over {
                self.over_it(o, area, zoom, depth);
            }
        }
        (height, stretch <= 0.0 && joined + 0.5 < height)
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
        let asked: Vec<f32> = row
            .iter()
            .map(|c| {
                let one = Grid { rows: vec![vec![GridCell { span: 1, ..c.clone() }]], ..Default::default() };
                let own = self.columns(&one, zoom, depth).first().map_or(0.0, |k| k.share.map_or(k.most, |s| width * s / 100.0).max(k.least));
                own.clamp(1.0, width.max(1.0))
            })
            .collect();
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
            let cells: Vec<GridCell> = cells.iter().map(|c| GridCell { span: 1, ..c.clone() }).collect();
            self.row(&cells, &Columns { x: at, widths, gap, zoom }, around, depth, 0.0, false);
            if to < row.len() {
                self.y += gap;
            }
            from = to;
        }
    }
}
