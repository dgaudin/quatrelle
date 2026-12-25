// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Blocks side by side (the Tri-fold calendar's three): each column in its share of the width,
//! from the same height down, on one page. What a column has no room for is left out, with "…" at
//! its foot.

use super::*;

/// Columns side by side.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Columns {
    /// Each one's share of the width, and what it holds.
    pub columns: Vec<(f32, Vec<Block>)>,
    /// The room between two of them, in points.
    pub gap: f32,
}

/// Most columns side by side.
const MOST: usize = 6;
/// The room a column's "…" takes.
const MORE: f32 = 12.0;

/// `c` laid on the pages: a new page when less than a third of this one is left.
pub(super) fn lay(pages: &mut Pages, faces: &[Face<'_>], c: &Columns) {
    let columns: Vec<(f32, &Vec<Block>)> =
        c.columns.iter().take(MOST).map(|(share, b)| (if share.is_finite() { share.clamp(0.05, 100.0) } else { 1.0 }, b)).collect();
    let n = columns.len();
    if n == 0 || pages.full {
        return;
    }
    if pages.room() < (pages.top() - pages.bottom()) / 3.0 && pages.y < pages.top() && !pages.next_page() {
        return;
    }
    let gap = if c.gap.is_finite() { c.gap.clamp(0.0, 72.0) } else { 0.0 };
    let whole = (pages.width() - gap * (n - 1) as f32).max(n as f32);
    let shares: f32 = columns.iter().map(|(s, _)| s).sum();
    let mut lowest = pages.y;
    let mut x = pages.left();
    let widths: Vec<f32> = columns.iter().map(|(s, _)| whole * s / shares).collect();
    // From the right in a language written from there.
    let order: Vec<usize> = if pages.rtl { (0..n).rev().collect() } else { (0..n).collect() };
    for k in order {
        let (Some((_, blocks)), Some(width)) = (columns.get(k), widths.get(k).copied()) else { continue };
        let at = crate::setup::Room { left: x, right: x + width, top: pages.y, bottom: pages.bottom() + MORE, ..pages.at };
        x += width + gap;
        let mut column = Pages { rtl: pages.rtl, most: 1, ..Pages::new(at) };
        for block in *blocks {
            super::lay(&mut column, faces, block);
            if column.full {
                break;
            }
        }
        if let Some(ops) = column.list.first_mut() {
            if column.full {
                let more = Laid { pieces: vec![Piece::plain("…", TEXT_SIZE)], size: TEXT_SIZE, first: true };
                draw_line(faces, ops, &more, (at.left, width), pages.bottom() + MORE, pages.rtl);
            }
            std::mem::take(ops).into_iter().for_each(|op| pages.push(op));
        }
        lowest = lowest.min(if column.full { pages.bottom() } else { column.y });
    }
    pages.y = lowest;
}
