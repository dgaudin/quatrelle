// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The sheet cut into pages: where nothing would be cut in two, a table's headings said again at
//! the top of each page it goes on to.

use super::*;
use crate::layout::Op;

/// The line closing a document that ends early takes this much.
const END: f32 = 18.0;

/// A page's part of the sheet: from where to where, the headings said again over it.
struct Slice {
    page: usize,
    from: f32,
    to: f32,
    /// What's at `from` is at this height on the page.
    top: f32,
}

impl Sheet<'_, '_> {
    /// All of it put on the pages, from where they are.
    pub(super) fn cut(mut self, pages: &mut Pages) {
        self.wholes.sort_by(|a, b| a.top.total_cmp(&b.top));
        let end = self.y;
        let mut slices: Vec<Slice> = Vec::new();
        let mut from = 0.0f32;
        loop {
            let again = self.again(from, pages.top() - pages.bottom());
            let over: f32 = again.iter().map(|h| h.head - h.top).sum();
            let room = pages.room() - over;
            let fresh = pages.y >= pages.top() - 0.01;
            let last = end - from <= room + 0.01;
            let to = if last { end } else { self.place(from, room, fresh) };
            // Nothing fits in what's left of this page.
            if !last && to <= from {
                if !pages.next_page() {
                    return self.draw_all(pages, &slices, end);
                }
                continue;
            }
            for h in &again {
                let y = pages.y;
                self.repeat(pages, h, y);
                pages.y -= h.head - h.top;
            }
            slices.push(Slice { page: pages.list.len() - 1, from, to, top: pages.y });
            pages.y -= to - from;
            if last {
                break;
            }
            // Empty lines aren't what a page starts with.
            from = to;
            while let Some((_, under)) = self.blanks.iter().find(|(top, under)| (*top - from).abs() < 0.01 && *under > from) {
                from = *under;
            }
            if from >= end - 0.01 {
                break;
            }
            if !pages.next_page() {
                break;
            }
        }
        self.draw_all(pages, &slices, end);
        // It ended before the message did.
        if self.full && !pages.full {
            pages.make_room(END);
            pages.full = true;
        }
    }

    /// The headings to say again at the top of a page that starts at `from`: those of the tables
    /// that go on there, unless they'd take more than a quarter of it.
    fn again(&self, from: f32, page: f32) -> Vec<Headed> {
        let mut left = page / 4.0;
        self.headed
            .iter()
            .filter(|h| h.head <= from + 0.01 && from < h.bottom - 0.5)
            .filter(|h| {
                let tall = h.head - h.top;
                let fits = tall <= left;
                if fits {
                    left -= tall;
                }
                fits
            })
            .take(4)
            .cloned()
            .collect()
    }

    /// Where the page that starts at `from`, with this `room`, ends: as low as it can be without
    /// cutting a line, a picture, a row or a title from what it's over. `from` when nothing fits;
    /// on a page all its own (`fresh`), as much of it as there's room for.
    fn place(&self, from: f32, room: f32, fresh: bool) -> f32 {
        for rows in [true, false] {
            let mut to = from + room;
            loop {
                // Those over it that start less than a page above.
                let first = self.wholes.partition_point(|w| w.top < to - self.height - 1.0);
                let under = self.wholes.get(first..).unwrap_or_default().iter().take_while(|w| w.top < to - 0.01);
                let cut = under
                    .filter(|w| w.bottom > to + 0.01)
                    .filter(|w| if w.row { rows && w.bottom - w.top <= self.height / 2.0 } else { w.bottom - w.top <= self.height })
                    .map(|w| w.top)
                    .fold(f32::INFINITY, f32::min);
                if !cut.is_finite() || cut >= to {
                    break;
                }
                to = cut;
                if to <= from {
                    break;
                }
            }
            if to > from + 0.5 {
                return to;
            }
            if !fresh {
                return from;
            }
        }
        from + room.max(1.0)
    }

    /// A table's headings again, their top at `y`.
    fn repeat(&self, pages: &mut Pages, h: &Headed, y: f32) {
        let slice = Slice { page: 0, from: h.top, to: h.head, top: y };
        let items = self.items.get(h.items.clone()).unwrap_or_default();
        for item in items.iter().filter(|i| !line(i)).chain(items.iter().filter(|i| line(i))) {
            if let Some(op) = drawn(item, &slice) {
                pages.push(op);
            }
        }
    }

    /// Everything on the page it's on, in the order it was drawn, the lines last: one between two
    /// rows is half in the next one's colour.
    fn draw_all(&self, pages: &mut Pages, slices: &[Slice], end: f32) {
        for item in self.items.iter().filter(|i| !line(i)).chain(self.items.iter().filter(|i| line(i))) {
            let (top, bottom) = match item {
                Item::Kept => continue,
                Item::Text { y, size, .. } => (y - size * 0.3, y - size * 0.3),
                // One across is with what it's a side of.
                Item::Rule { at, above, .. } if at.h <= 0.0 => {
                    let y = if *above { at.y - 0.02 } else { at.y + 0.02 };
                    let y = y.clamp(0.0, (end - 0.02).max(0.0));
                    (y, y)
                }
                Item::Picture(a, _) => (a.y + a.h / 2.0, a.y + a.h / 2.0),
                Item::Fill(a, _) | Item::Round(a, ..) | Item::Cover(a, _) | Item::Rule { at: a, .. } => (a.y, a.y + a.h),
            };
            let first = slices.partition_point(|s| s.to <= top);
            for s in slices.get(first..).unwrap_or_default().iter().take_while(|s| s.from <= bottom) {
                if let (Some(op), Some(page)) = (drawn(item, s), pages.list.get_mut(s.page)) {
                    page.push(op);
                }
            }
        }
    }
}

fn line(item: &Item) -> bool {
    matches!(item, Item::Rule { .. })
}

/// An item as it's drawn on a page: what of it is in the page's part of the sheet.
fn drawn(item: &Item, s: &Slice) -> Option<Op> {
    let y = |v: f32| s.top - (v - s.from);
    let within = |a: &Area| {
        let (top, bottom) = (a.y.max(s.from), (a.y + a.h).min(s.to));
        (bottom - top > 0.05).then_some((top, bottom))
    };
    Some(match item {
        Item::Kept => return None,
        Item::Text { font, size, x, y: base, text, color, italic } => {
            Op::Text { font: *font, size: *size, x: *x, y: y(*base), text: text.clone(), color: *color, italic: *italic }
        }
        Item::Fill(a, color) => {
            let (top, bottom) = within(a)?;
            Op::Fill { x: a.x, y: y(bottom), w: a.w, h: bottom - top, color: *color }
        }
        Item::Round(a, radius, fill, line) => {
            let (top, bottom) = within(a)?;
            // Cut between two pages, its corners are square.
            let whole = bottom - top >= a.h - 0.05;
            Op::Round { x: a.x, y: y(bottom), w: a.w, h: bottom - top, radius: if whole { *radius } else { 0.0 }, fill: *fill, line: *line }
        }
        Item::Rule { at, line, .. } if at.h <= 0.0 => {
            Op::Line { x1: at.x, y1: y(at.y), x2: at.x + at.w, y2: y(at.y), width: line.width, color: line.color }
        }
        Item::Rule { at, line, .. } => {
            let (top, bottom) = within(at)?;
            Op::Line { x1: at.x, y1: y(top), x2: at.x, y2: y(bottom), width: line.width, color: line.color }
        }
        Item::Picture(a, image) => Op::Picture { image: image.clone(), x: a.x, y: y(a.y + a.h), w: a.w, h: a.h, turned: false },
        Item::Cover(a, image) => {
            let (top, bottom) = within(a)?;
            Op::Cover { image: image.clone(), x: a.x, y: y(a.y + a.h), w: a.w, h: a.h, from: y(bottom), to: y(top) }
        }
    })
}
