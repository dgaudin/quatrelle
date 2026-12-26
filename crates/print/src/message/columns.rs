// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A table's columns, as CSS lays a table out: each between the narrowest it can be (its longest
//! word) and what it asks (its longest line, the width it's given), the table's width shared out
//! between them.

use super::*;

/// Most columns a table is read with: more than any message laid out has cells.
const MOST: usize = 2_000;

/// A column: the narrowest it can be, what it asks, whether a width was set for it, and its share
/// of the table when it's one.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Column {
    pub(super) least: f32,
    pub(super) most: f32,
    pub(super) set: bool,
    pub(super) share: Option<f32>,
}

/// A cell across several columns: the first, how many, the narrowest and what it asks.
type Across = (usize, usize, f32, f32);

impl Sheet<'_, '_> {
    /// The columns of `g`, the room between them aside.
    pub(super) fn columns(&self, g: &Grid, zoom: f32, depth: usize) -> Rc<Vec<Column>> {
        let key = (std::ptr::from_ref(g).addr(), zoom.to_bits());
        if let Some(known) = self.measured.borrow().get(&key) {
            return known.clone();
        }
        let mut columns = Vec::new();
        let mut across: Vec<Across> = Vec::new();
        self.gather(g, 0, zoom, depth, &mut columns, &mut across);
        for c in &mut columns {
            c.most = c.most.max(c.least);
        }
        // The narrowest first: what each lacks, given to its columns as they ask.
        across.sort_by_key(|(_, span, ..)| *span);
        for (first, span, least, most) in across {
            let Some(under) = columns.get_mut(first..first.saturating_add(span)) else { continue };
            let asked: f32 = under.iter().map(|c| c.most).sum();
            let (lacks, wants) = (least - under.iter().map(|c| c.least).sum::<f32>(), most - asked);
            let even = 1.0 / under.len().max(1) as f32;
            for c in under {
                let part = if asked > 0.0 { c.most / asked } else { even };
                c.least += lacks.max(0.0) * part;
                c.most = (c.most + wants.max(0.0) * part).max(c.least);
            }
        }
        let columns = Rc::new(columns);
        self.measured.borrow_mut().insert(key, columns.clone());
        columns
    }

    /// The width a cell of a row that wraps asks, of a line `width` wide.
    pub(super) fn asked(&self, c: &GridCell, width: f32, zoom: f32, depth: usize) -> f32 {
        let (least, most, set) = self.cell(c, zoom, depth);
        match c.width {
            Some(Width::Percent(p)) => width * length(p).min(100.0) / 100.0,
            _ => set.unwrap_or(most),
        }
        .max(least)
        .clamp(1.0, width.max(1.0))
    }

    /// How narrow a cell can be, how wide it is with nothing wrapped, and the width it's given.
    fn cell(&self, c: &GridCell, zoom: f32, depth: usize) -> (f32, f32, Option<f32>) {
        let around = (sides(c.padding) + sides_of(c.beside)) * zoom + lines_of(&c.borders);
        let (mut least, mut most) = self.widths(&c.parts, zoom, depth + 1);
        least += around;
        most += around;
        if c.nowrap {
            least = most.min(self.width).max(least);
        }
        let set = match c.width {
            Some(Width::Pt(p)) => Some(length(p) * zoom + around),
            _ => None,
        };
        (least, most, set)
    }

    /// The cells of `g`, its first column the table's `from`: a table that stands for the rows
    /// beside a cell has its own read as the table's.
    fn gather(&self, g: &Grid, from: usize, zoom: f32, depth: usize, columns: &mut Vec<Column>, across: &mut Vec<Across>) {
        if depth > DEEPEST || self.spent.get() || self.stopped() {
            return;
        }
        for row in &g.rows {
            let mut at = from;
            for c in row {
                let span = c.span.max(1).min(MOST.saturating_sub(at));
                if span == 0 {
                    break;
                }
                if columns.len() < at + span {
                    columns.resize(at + span, Column::default());
                }
                if let Some(joined) = rows_beside(c) {
                    self.gather(joined, at, zoom, depth + 1, columns, across);
                    at += span;
                    continue;
                }
                let (least, most, set) = self.cell(c, zoom, depth);
                match columns.get_mut(at) {
                    Some(col) if span == 1 => {
                        col.least = col.least.max(least);
                        match set {
                            Some(w) => {
                                col.most = if col.set { col.most.max(w) } else { w };
                                col.set = true;
                            }
                            None if !col.set => col.most = col.most.max(most),
                            None => {}
                        }
                        if let Some(Width::Percent(p)) = c.width {
                            col.share = Some(col.share.unwrap_or(0.0).max(length(p).min(100.0)));
                        }
                    }
                    _ => across.push((at, span, least, set.unwrap_or(most).max(least))),
                }
                at += span;
            }
        }
    }

    /// How narrow `parts` can be, and how wide they are with nothing wrapped.
    pub(super) fn widths(&self, parts: &[Part], zoom: f32, depth: usize) -> (f32, f32) {
        let mut out = (0.0f32, 0.0f32);
        if depth > DEEPEST {
            return out;
        }
        for part in parts {
            match part {
                Part::Lines(paras) => {
                    for p in paras {
                        let (least, most) = self.widths_of(p, zoom);
                        out = (out.0.max(least), out.1.max(most));
                    }
                }
                Part::Table(g) => {
                    let columns = self.columns(g, zoom, depth);
                    let around = sides_of(g.beside) * zoom + between(g, columns.len(), zoom);
                    let mut least = columns.iter().map(|c| c.least).sum::<f32>() + around;
                    let mut most = columns.iter().map(|c| c.most).sum::<f32>() + around;
                    if g.wrap {
                        least = columns.iter().map(|c| c.least).fold(0.0, f32::max) + around;
                    }
                    if let Some(Width::Pt(p)) = g.width {
                        let set = length(p) * zoom + sides_of(g.beside) * zoom;
                        least = least.max(set.min(self.width / NARROWED * zoom));
                        most = least.max(set);
                    }
                    out = (out.0.max(least), out.1.max(most));
                }
            }
        }
        out
    }
}

/// The widths of `columns` in a table `whole` wide (the room between them aside): from the
/// narrowest each can be, the columns whose width is set, and the narrow ones, grow to it first, then all to what they
/// ask; what's left goes to those with no width set. All smaller alike when even the narrowest
/// don't fit.
pub(super) fn shared(columns: &[Column], whole: f32) -> Vec<f32> {
    let whole = whole.max(0.0);
    let shares: f32 = columns.iter().filter_map(|c| c.share).sum::<f32>().max(100.0);
    let most: Vec<f32> = columns.iter().map(|c| c.share.map_or(c.most, |s| whole * s / shares).max(c.least)).collect();
    let set = |c: &Column| c.set || c.share.is_some();
    let least: Vec<f32> = columns.iter().map(|c| c.least).collect();
    // (One that asks for no more than an even share has it: an amount isn't broken for the sake of
    // a long description.)
    let even = whole / columns.len().max(1) as f32;
    let first: Vec<f32> = columns.iter().zip(&most).map(|(c, m)| if set(c) || *m <= even { *m } else { c.least }).collect();
    let sum = |v: &[f32]| v.iter().sum::<f32>();
    let between = |a: &[f32], b: &[f32]| -> Vec<f32> {
        let (from, to) = (sum(a), sum(b));
        let k = if to > from { ((whole - from) / (to - from)).clamp(0.0, 1.0) } else { 1.0 };
        a.iter().zip(b).map(|(x, y)| x + (y - x) * k).collect()
    };
    if whole <= sum(&least) {
        let k = whole / sum(&least).max(0.01);
        return least.iter().map(|w| w * k).collect();
    }
    if whole <= sum(&first) {
        return between(&least, &first);
    }
    if whole <= sum(&most) {
        return between(&first, &most);
    }
    // More than they all ask.
    let extra = whole - sum(&most);
    let free: f32 = columns.iter().zip(&most).filter(|(c, _)| !set(c)).map(|(_, m)| *m).sum();
    let all = sum(&most);
    let even = 1.0 / columns.len().max(1) as f32;
    columns
        .iter()
        .zip(&most)
        .map(|(c, m)| {
            m + extra
                * match (free > 0.0, all > 0.0) {
                    (true, _) if set(c) => 0.0,
                    (true, _) => m / free,
                    (false, true) => m / all,
                    (false, false) => even,
                }
        })
        .collect()
}

/// The table standing for the rows beside a cell that spans them, when that's all `c` holds.
pub(super) fn rows_beside(c: &GridCell) -> Option<&Grid> {
    match c.parts.as_slice() {
        [Part::Table(g)] if g.joined => Some(g),
        _ => None,
    }
}

/// Whether some cell of a table draws a line: its cells then touch, one line between two.
pub(super) fn lined(g: &Grid) -> bool {
    g.rows.iter().flatten().any(|c| c.borders.iter().any(Option::is_some) || rows_beside(c).is_some_and(lined))
}

/// The room between the cells of a table side by side and around them.
pub(super) fn spacing(g: &Grid, zoom: f32) -> f32 {
    if lined(g) { 0.0 } else { g.spacing.map_or(0.0, |s| length(s).min(60.0)) * zoom }
}

/// All of it, for so many columns.
pub(super) fn between(g: &Grid, columns: usize, zoom: f32) -> f32 {
    spacing(g, zoom) * (columns + 1) as f32
}

fn sides([_, right, _, left]: [f32; 4]) -> f32 {
    length(right) + length(left)
}

pub(super) fn sides_of([right, left]: [f32; 2]) -> f32 {
    length(right) + length(left)
}

/// The room a cell's lines at its sides take of it: half of each.
pub(super) fn lines_of(borders: &[Option<Line>; 4]) -> f32 {
    let [_, right, _, left] = borders.map(|b| b.map_or(0.0, |b| length(b.width).min(10.0) / 2.0));
    right + left
}
