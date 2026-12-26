// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message's body as it prints: the blocks the reading pane shows (cleaned already, their
//! number and their depth bounded), in the paper's points and on its white. What a screen has and
//! paper doesn't is left out: the page's own background, the room of pictures that aren't there.
//!
//! Its pictures are its own, and those from the web that are already here and shown: none is
//! asked for. They're a sender's files: so many of them, so many bytes, each read by the app's
//! decoder within its limits, away from the window's thread.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use quatrelle_print::{Drawing, Grid, GridCell, Image, Line, Over, Para, Part, Place, Run, Side, Width};

use super::super::PrintPicture;
use crate::mime::layout::{Align, Block, Cell, Edges, Padding, Table, VAlign};
use crate::mime::{self, LineAlign, Parsed, Span};
use crate::session::Readable;

mod colors;
mod lines;
mod links;

/// How bodies are printed ([`crate::PageSetup`]).
#[derive(Clone)]
pub(crate) struct How {
    /// The text alone.
    pub(super) text: bool,
    /// The addresses of links beside their words.
    pub(super) links: bool,
    /// Addresses are said as they end up, out of what follows clicks.
    pub(super) clean: bool,
    /// Reads pictures.
    pub(super) read: Option<PrintPicture>,
}

/// The pictures from the web already here, by address.
pub(super) type Web = HashMap<String, Arc<Vec<u8>>>;

/// Where a message's own pictures are.
pub(super) enum Source<'a> {
    Here(&'a [u8]),
    Kept(&'a Readable),
}

/// What's left for the pictures of all the messages of a document: how many, their files' bytes,
/// and their dots' once packed.
pub(super) struct Room {
    pictures: usize,
    bytes: usize,
    packed: usize,
}

impl Default for Room {
    fn default() -> Self {
        Room { pictures: 400, bytes: 96 << 20, packed: 128 << 20 }
    }
}

/// The longest side of a picture printed, in dots: 250 to the inch across a page.
const MAX_DOTS: u32 = 1_800;
/// Tables in tables are read this deep.
const DEEPEST: usize = 40;
/// A pixel of the screen on paper, in points (96 to the inch, as browsers print).
const PX: f32 = 0.75;
/// The room in a cell that sets none: HTML's pixel, and a little more in one with a line or a
/// colour.
const PAD: f32 = 0.75;
const PAD_BOXED: f32 = 3.0;

/// A picture read, and its own size in points.
type Seen = (Image, (f32, f32));

/// The parts of `m`'s body; none for mail in plain text.
pub(super) fn parts(m: &Parsed, how: &How, web: &Web, source: &Source<'_>, room: &mut Room, stop: &AtomicBool) -> Vec<Part> {
    let flowing;
    let blocks = if m.layout.is_empty() {
        if m.rich.iter().flatten().all(|s| s.text.trim().is_empty() && s.image.is_none()) {
            return Vec::new();
        }
        flowing = [Block::Text(m.rich.clone())];
        &flowing[..]
    } else {
        m.layout.as_slice()
    };
    let pictures = pictures(m, blocks, how, web, source, room, stop);
    let page = colors::page(blocks);
    let mut b = Body { how, pictures: &pictures, trackers: &m.trackers.pictures, page: page.color, titles: 0 };
    b.blocks(blocks, colors::WHITE, page.boxes, 0)
}

/// The message's pictures, read: each once.
fn pictures(
    m: &Parsed,
    blocks: &[Block],
    how: &How,
    web: &Web,
    source: &Source<'_>,
    room: &mut Room,
    stop: &AtomicBool,
) -> HashMap<String, Option<Seen>> {
    let mut out: HashMap<String, Option<Seen>> = HashMap::new();
    let Some(read) = how.read.filter(|_| !how.text) else { return out };
    let mut wanted: Vec<&str> = Vec::new();
    addresses(blocks, &mut wanted, room.pictures, 0);
    // Its own, taken out of it in one reading.
    let own: Vec<(usize, &str)> = wanted.iter().filter_map(|src| Some((mime::picture_attachment(m, src)?, *src))).collect();
    let mut bytes: HashMap<usize, Vec<u8>> = HashMap::new();
    if !own.is_empty() {
        let indexes: Vec<usize> = own.iter().map(|(i, _)| *i).collect();
        let kept;
        let raw = match source {
            Source::Here(raw) => Some(*raw),
            Source::Kept(r) => {
                kept = r.raw();
                kept.as_deref()
            }
        };
        bytes.extend(raw.map(|raw| mime::attachments_data(raw, &indexes, room.bytes, room.bytes)).unwrap_or_default());
    }
    let own: HashMap<&str, usize> = own.into_iter().map(|(i, src)| (src, i)).collect();
    for src in wanted {
        if stop.load(Ordering::Relaxed) || room.pictures == 0 {
            break;
        }
        let written;
        let data: Option<&[u8]> = match own.get(src) {
            Some(i) => bytes.get(i).map(Vec::as_slice),
            None if src.get(..5).is_some_and(|s| s.eq_ignore_ascii_case("data:")) => {
                written = mime::data_url(src);
                written.as_ref().map(|(_, d)| d.as_slice())
            }
            None => web.get(src).map(|d| d.as_slice()),
        };
        let Some(data) = data.filter(|d| d.len() <= room.bytes) else { continue };
        room.pictures -= 1;
        room.bytes = room.bytes.saturating_sub(data.len());
        let seen = read(data, MAX_DOTS).filter(|(i, _)| i.bytes() <= room.packed);
        room.packed = room.packed.saturating_sub(seen.as_ref().map_or(0, |(i, _)| i.bytes()));
        out.insert(src.to_string(), seen.map(|(i, (w, h))| (i, (w * PX, h * PX))));
    }
    out
}

/// The addresses of the pictures in `blocks`, in order, each once.
fn addresses<'a>(blocks: &'a [Block], out: &mut Vec<&'a str>, most: usize, depth: usize) {
    if depth > DEEPEST {
        return;
    }
    let mut add = |src: &'a Option<String>| {
        if let Some(src) = src.as_deref()
            && out.len() < most
            && !out.contains(&src)
        {
            out.push(src);
        }
    };
    for b in blocks {
        match b {
            Block::Text(lines) => lines.iter().flatten().for_each(|s| add(&s.image)),
            Block::Table(t) => add(&t.background_image),
        }
    }
    for t in blocks.iter().filter_map(|b| if let Block::Table(t) = b { Some(t) } else { None }) {
        for c in t.rows.iter().flatten() {
            if let Some(src) = c.background_image.as_deref()
                && out.len() < most
                && !out.contains(&src)
            {
                out.push(src);
            }
            addresses(&c.blocks, out, most, depth + 1);
            c.overlays.iter().for_each(|o| addresses(&o.blocks, out, most, depth + 1));
        }
    }
}

/// A body being put on paper.
struct Body<'a> {
    how: &'a How,
    pictures: &'a HashMap<String, Option<Seen>>,
    trackers: &'a [String],
    /// The page's colour, which paper leaves out.
    page: Option<[u8; 3]>,
    /// How many titles came one after the other.
    titles: usize,
}

impl Body<'_> {
    /// `blocks` on `ground`. `boxes`: so many boxes deep, the page's own.
    fn blocks(&mut self, blocks: &[Block], ground: [u8; 3], boxes: usize, depth: usize) -> Vec<Part> {
        if depth > DEEPEST {
            return Vec::new();
        }
        let one = |b: &Block| match b {
            Block::Text(text) => Part::Lines(text.iter().map(|l| self.line(l, ground)).collect()),
            Block::Table(t) => Part::Table(self.table(t, ground, boxes, depth)),
        };
        blocks.iter().map(one).collect()
    }

    fn table(&mut self, t: &Table, ground: [u8; 3], boxes: usize, depth: usize) -> Grid {
        let (behind, background, under) = self.ground(t.background, t.background_image.as_deref(), ground, boxes);
        Grid {
            rows: t.rows.iter().map(|r| r.iter().map(|c| self.cell(c, t, under, boxes, depth)).collect()).collect(),
            width: t.width.map(width),
            side: (t.align != Align::Left).then(|| side(t.align)),
            background,
            behind,
            borders: borders(&t.borders),
            radius: f32::from(t.radius) * PX,
            spacing: t.spacing.map(|s| f32::from(s) * PX),
            wrap: t.wrap,
            beside: t.beside.map(|v| f32::from(v) * PX),
            fit: t.fit,
            joined: t.joined,
        }
    }

    fn cell(&mut self, c: &Cell, t: &Table, ground: [u8; 3], boxes: usize, depth: usize) -> GridCell {
        let (behind, background, under) = self.ground(c.background, c.background_image.as_deref(), ground, boxes);
        let boxed = background.is_some() || !c.borders.is_none() || (t.rows.len() == 1 && (!t.borders.is_none() || t.background.is_some()));
        self.titles = 0;
        let over = c.overlays.iter().map(|o| {
            let own = o.background.filter(|b| *b != under);
            Over {
                x: o.x as f32 * PX,
                y: o.y as f32 * PX,
                from_right: o.from_right,
                from_bottom: o.from_bottom,
                width: o.width.map(width),
                background: own,
                parts: self.blocks(&o.blocks, own.unwrap_or(under), 0, depth + 1),
            }
        });
        let over = over.collect();
        GridCell {
            parts: self.blocks(&c.blocks, under, boxes.saturating_sub(1), depth + 1),
            width: c.width.map(width).or(c.fit.map(|px| Width::Pt(px as f32 * PX))),
            background,
            behind,
            side: (c.align != Align::Left).then(|| side(c.align)),
            place: match c.valign {
                VAlign::Top => Place::Top,
                VAlign::Middle => Place::Middle,
                VAlign::Bottom => Place::Bottom,
            },
            span: usize::from(c.span),
            borders: borders(&c.borders),
            radius: f32::from(c.radius) * PX,
            padding: padding(c.padding, t, boxed),
            beside: c.beside.map(|v| f32::from(v) * PX),
            nowrap: c.nowrap,
            over,
            heading: c.heading,
        }
    }

    /// What's behind a box: its picture and its colour as they're drawn, and what its words are
    /// then on. The page's own (`boxes` deep) are left out, and a colour that's there already.
    fn ground(&self, color: Option<[u8; 3]>, picture: Option<&str>, on: [u8; 3], boxes: usize) -> (Option<Image>, Option<[u8; 3]>, [u8; 3]) {
        if boxes > 0 {
            return (None, None, on);
        }
        let color = color.filter(|c| *c != on);
        let behind = picture.and_then(|src| self.pictures.get(src)).and_then(Option::as_ref).map(|(i, _)| i.clone());
        // (Words on a picture are told by the colour the message gives it: what shows without it.)
        (behind, color, color.unwrap_or(on))
    }
}

fn width(w: mime::layout::Width) -> Width {
    match w {
        mime::layout::Width::Px(px) => Width::Pt(px as f32 * PX),
        mime::layout::Width::Percent(p) => Width::Percent(f32::from(p)),
    }
}

fn side(a: Align) -> Side {
    match a {
        Align::Left => Side::Start,
        Align::Center => Side::Center,
        Align::Right => Side::Right,
    }
}

fn borders(e: &Edges) -> [Option<Line>; 4] {
    // A line drawn on white in white is a line on paper too: nothing.
    [e.top, e.right, e.bottom, e.left].map(|b| b.map(|b| Line { width: f32::from(b.width) * PX, color: b.color }))
}

fn padding(own: Option<Padding>, t: &Table, boxed: bool) -> [f32; 4] {
    match own {
        Some(p) => p.map(|v| f32::from(v) * PX),
        None if boxed => [PAD_BOXED; 4],
        None if t.spacing.is_some() => [PAD; 4],
        None => [0.0; 4],
    }
}
