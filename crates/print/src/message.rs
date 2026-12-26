// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message's body on paper as it reads: paragraphs in their letters and colours, lists, quotes
//! with a line down their side, tables with their columns, colours and lines, pictures.
//!
//! It's laid out whole on a sheet as long as it takes (`lines.rs`, `tables.rs`), then cut into
//! pages where nothing is cut in two (`paging.rs`): between two lines, between two rows of a table
//! when they aren't taller than a page, never after a title. A table that goes on to another page
//! has its headings said again there; one too wide for the paper is made smaller.
//!
//! What's hostile here: all of it. Tables inside tables, their columns, the lines laid out and the
//! sheet's length are bounded; past a bound, the document ends there and says so. So is the work:
//! each table is measured once, its cells laid out once, and the letters measured are counted; a
//! message that takes more than its share is printed as its text alone (`alone.rs`), which says so.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::face::Face;
use crate::layout::Pages;
use crate::{Image, Line, Run, Width};

mod alone;
mod columns;
mod lines;
mod paging;
mod tables;
#[cfg(test)]
mod tests;

pub use alone::text_alone;
pub(crate) use alone::typefaces;

/// A part of a message's body.
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Lines(Vec<Para>),
    Table(Grid),
}

/// A line of the message, wrapped to the width there is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Para {
    pub runs: Vec<Run>,
    /// How many quotes it's in: as many lines down its side.
    pub quotes: u8,
    /// How many characters its mark takes (a list's `• `, with what sets it in): the lines its
    /// words go on to start after them.
    pub mark: usize,
    /// A title: never left alone at the foot of a page.
    pub title: bool,
    /// A line across, and nothing else.
    pub rule: bool,
}

/// Against which side something goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Side {
    /// The one it's read from.
    #[default]
    Start,
    Center,
    Right,
}

/// Where what a cell holds sits in its row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Place {
    #[default]
    Top,
    Middle,
    Bottom,
}

/// A picture among the words. Lengths are in points.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawing {
    pub image: Image,
    /// Its own size.
    pub own: (f32, f32),
    /// The size the message gives it: one side alone, the other keeps its shape.
    pub width: Option<Width>,
    pub height: Option<f32>,
    /// No wider than this.
    pub most: Option<f32>,
    /// The room around it: top, right, bottom, left.
    pub room: [f32; 4],
    /// Where the words beside it go: at its foot (`Bottom`), its middle or its top.
    pub place: Place,
}

/// A table, or a box around something (a table of one cell). Lengths are in points.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Grid {
    pub rows: Vec<Vec<GridCell>>,
    pub width: Option<Width>,
    /// Where it sits across the room there is: as what's around it when it doesn't say.
    pub side: Option<Side>,
    pub background: Option<[u8; 3]>,
    /// A picture behind it, covering it.
    pub behind: Option<Image>,
    /// Lines along its sides: top, right, bottom, left.
    pub borders: [Option<Line>; 4],
    /// How round its corners are.
    pub radius: f32,
    /// The room between its cells and around them; none for a box, which takes all the width.
    pub spacing: Option<f32>,
    /// Its cells go on to more lines when they don't fit on one.
    pub wrap: bool,
    /// The room it keeps outside itself, at its right and its left.
    pub beside: [f32; 2],
    /// As wide as what it holds.
    pub fit: bool,
    /// It stands for the rows beside a cell that spans them: its columns are those of the table
    /// it's in.
    pub joined: bool,
}

/// A cell of a [`Grid`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GridCell {
    pub parts: Vec<Part>,
    pub width: Option<Width>,
    pub background: Option<[u8; 3]>,
    pub behind: Option<Image>,
    pub side: Option<Side>,
    pub place: Place,
    /// How many columns it spans (1 when 0).
    pub span: usize,
    pub borders: [Option<Line>; 4],
    pub radius: f32,
    /// The room inside it: top, right, bottom, left.
    pub padding: [f32; 4],
    /// The room it keeps outside itself in its column, at its right and its left.
    pub beside: [f32; 2],
    /// Its words stay on one line.
    pub nowrap: bool,
    /// Boxes over what it holds.
    pub over: Vec<Over>,
    /// Of a row of headings: the first rows that are, are said again on each page.
    pub heading: bool,
}

/// A box over a cell, so far from its left and its top (from its right, from its bottom).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Over {
    pub x: f32,
    pub y: f32,
    pub from_right: bool,
    pub from_bottom: bool,
    pub width: Option<Width>,
    pub background: Option<[u8; 3]>,
    pub parts: Vec<Part>,
}

/// Tables deeper than this in others are left out (a message's own are read less deep).
const DEEPEST: usize = 40;
/// Most lines laid out in a document's body, in all its columns.
const MAX_LINES: usize = 200_000;
/// Most letters measured and laid out for a message (one of a few hundred pages takes a tenth of
/// it), and for all those of a document.
const WORK: usize = 20_000_000;
pub(crate) const ALL_WORK: usize = 5 * WORK;
/// The smallest a table too wide is made, of its own size: past it, its words are cut.
const SMALLEST: f32 = 0.4;
/// A set width is made this much smaller to fit, before its columns are narrowed instead.
const NARROWED: f32 = 0.7;

/// The room between words and the table under or over them.
const APART: f32 = 5.0;

/// Whether `b` is to stand off from `a`: words against a table (a picture against it stays).
fn apart(a: &Part, b: &Part) -> bool {
    let said = |p: Option<&Para>| p.is_some_and(|p| p.runs.iter().any(|r| r.picture.is_none() && !r.text.trim().is_empty()));
    match (a, b) {
        (Part::Lines(l), Part::Table(_)) => said(l.last()),
        (Part::Table(_), Part::Lines(l)) => said(l.first()),
        _ => false,
    }
}

/// A place on the sheet: its left, its top, its width and its height, the top counted down.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Area {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

/// Something drawn on the sheet, down from its top.
#[derive(Clone, Debug)]
enum Item {
    /// A place kept for something only known later (a row's colour).
    Kept,
    Text {
        font: usize,
        size: f32,
        x: f32,
        /// Its baseline.
        y: f32,
        text: String,
        color: Option<[u8; 3]>,
        italic: bool,
    },
    Fill(Area, [u8; 3]),
    /// A box with round corners: its fill, the line around it.
    Round(Area, f32, Option<[u8; 3]>, Option<Line>),
    /// A line across at the area's top, or down its left when it has a height. `above`: what it
    /// ends is over it.
    Rule {
        at: Area,
        line: Line,
        above: bool,
    },
    Picture(Area, Image),
    /// A picture covering the area, what's past it left out.
    Cover(Area, Image),
}

/// What isn't to be cut in two, from its top to its bottom.
#[derive(Clone, Copy, Debug)]
struct Whole {
    top: f32,
    bottom: f32,
    /// A row of a table: cut between its lines when it's taller than half a page.
    row: bool,
}

/// A table, for its headings to be said again.
#[derive(Clone, Debug)]
struct Headed {
    top: f32,
    /// Where its headings end, and it.
    head: f32,
    bottom: f32,
    items: std::ops::Range<usize>,
}

/// How far the sheet has come, to move what comes after.
#[derive(Clone, Copy, Debug)]
struct Mark {
    items: usize,
    wholes: usize,
    headed: usize,
    blanks: usize,
}

/// The sheet being laid out.
struct Sheet<'f, 'a> {
    faces: &'f [Face<'a>],
    families: &'f [String],
    items: Vec<Item>,
    wholes: Vec<Whole>,
    headed: Vec<Headed>,
    /// Empty lines, left out at the top of a page.
    blanks: Vec<(f32, f32)>,
    /// How far down it is.
    y: f32,
    /// The room on a page.
    width: f32,
    height: f32,
    /// How long it can be, and how many lines are left.
    longest: f32,
    lines_left: usize,
    /// How many letters can still be measured, and whether they ran out.
    work: Cell<usize>,
    spent: Cell<bool>,
    /// The columns of the tables measured already, by where each table is in the message (it
    /// doesn't move while it's laid out) and how large it was.
    measured: RefCell<HashMap<(usize, u32), Rc<Vec<columns::Column>>>>,
    /// The top of a title that nothing follows yet.
    title: Option<f32>,
    /// It ran out: what's left isn't laid out.
    full: bool,
    stop: Option<Arc<AtomicBool>>,
}

/// `parts` laid on the pages.
pub(crate) fn lay(pages: &mut Pages, faces: &[Face<'_>], parts: &[Part]) {
    if pages.full {
        return;
    }
    let left = pages.most.saturating_sub(pages.list.len()) + 1;
    let height = (pages.top() - pages.bottom()).max(1.0);
    let families = std::mem::take(&mut pages.families);
    let work = WORK.min(pages.work);
    let mut sheet = Sheet {
        faces,
        families: &families,
        items: Vec::new(),
        wholes: Vec::new(),
        headed: Vec::new(),
        blanks: Vec::new(),
        y: 0.0,
        width: pages.width(),
        height,
        longest: height * left as f32,
        lines_left: MAX_LINES,
        work: Cell::new(work),
        spent: Cell::new(false),
        measured: RefCell::default(),
        title: None,
        full: false,
        stop: pages.stop.clone(),
    };
    sheet.parts(parts, (pages.left(), pages.width()), 1.0, Side::Start, 0);
    pages.work = pages.work.saturating_sub(work.saturating_sub(sheet.work.get()));
    if sheet.spent.get() && !sheet.stopped() {
        // Its text alone, each letter gone through once.
        drop(sheet);
        pages.alone = true;
        alone::lay(pages, faces, parts);
    } else {
        sheet.cut(pages);
    }
    pages.families = families;
}

impl Sheet<'_, '_> {
    /// `parts` one under the other in the room `(x, width)`, `zoom` times their size.
    fn parts(&mut self, parts: &[Part], (x, width): (f32, f32), zoom: f32, side: Side, depth: usize) {
        for (i, part) in parts.iter().enumerate() {
            if self.over() {
                return;
            }
            if i.checked_sub(1).and_then(|b| parts.get(b)).is_some_and(|before| apart(before, part)) {
                self.y += APART * zoom;
            }
            match part {
                Part::Lines(paras) => {
                    for p in paras {
                        if self.over() {
                            return;
                        }
                        self.para(p, (x, width), zoom, side, depth);
                    }
                }
                Part::Table(g) => self.grid(g, (x, width), zoom, side, depth),
            }
        }
    }

    /// Whether nothing more is to be laid out: the pages or the lines ran out, or it was stopped.
    fn over(&mut self) -> bool {
        self.full |= self.y > self.longest || self.lines_left == 0 || self.spent.get() || self.stopped();
        self.full
    }

    fn stopped(&self) -> bool {
        self.stop.as_ref().is_some_and(|s| s.load(Ordering::Relaxed))
    }

    /// Whether `letters` more can be measured; no more are once they ran out.
    fn spend(&self, letters: usize) -> bool {
        let left = self.work.get().checked_sub(letters);
        self.work.set(left.unwrap_or(0));
        self.spent.set(self.spent.get() || left.is_none());
        !self.spent.get()
    }

    fn mark(&self) -> Mark {
        Mark { items: self.items.len(), wholes: self.wholes.len(), headed: self.headed.len(), blanks: self.blanks.len() }
    }

    /// What was put on the sheet from `from` up to `to`, moved `dy` down.
    fn shift(&mut self, from: Mark, to: Mark, dy: f32) {
        if dy == 0.0 {
            return;
        }
        for item in self.items.get_mut(from.items..to.items).unwrap_or_default() {
            match item {
                Item::Kept => {}
                Item::Text { y, .. } => *y += dy,
                Item::Fill(a, _) | Item::Round(a, ..) | Item::Rule { at: a, .. } | Item::Picture(a, _) | Item::Cover(a, _) => a.y += dy,
            }
        }
        for w in self.wholes.get_mut(from.wholes..to.wholes).unwrap_or_default() {
            w.top += dy;
            w.bottom += dy;
        }
        for h in self.headed.get_mut(from.headed..to.headed).unwrap_or_default() {
            h.top += dy;
            h.head += dy;
            h.bottom += dy;
        }
        for b in self.blanks.get_mut(from.blanks..to.blanks).unwrap_or_default() {
            b.0 += dy;
            b.1 += dy;
        }
    }

    /// A place kept in the drawing for what's only known later.
    fn keep(&mut self) -> usize {
        self.items.push(Item::Kept);
        self.items.len() - 1
    }

    fn put(&mut self, at: usize, item: Item) {
        if let Some(slot) = self.items.get_mut(at) {
            *slot = item;
        }
    }
}

/// A length as it can be: a number, none below zero, none past what a page could hold.
fn length(v: f32) -> f32 {
    if v.is_finite() { v.clamp(0.0, 10_000.0) } else { 0.0 }
}
