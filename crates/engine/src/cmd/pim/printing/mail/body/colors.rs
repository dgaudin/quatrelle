// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Colours on paper: the page's own background left out (a sheet of ink), and words that wouldn't
//! be seen on what they're then on made darker, or lighter.

use super::*;

pub(super) const WHITE: [u8; 3] = [255; 3];
const BLACK: [u8; 3] = [0; 3];

/// Below this contrast, words aren't read (the reading pane's own measure).
const READ: f32 = 3.0;

/// Above this one, they're seen without being read.
const FAINTLY: f32 = 1.6;

/// What of a message is its page.
pub(super) struct Page {
    /// How many boxes in each other, from the outermost, only hold the page.
    pub(super) boxes: usize,
    /// The colour behind all its words.
    pub(super) color: Option<[u8; 3]>,
}

/// The boxes that are the message's page rather than something in it: the only thing there is, as
/// wide as there's room, around something laid out (a table or more).
pub(super) fn page(blocks: &[Block]) -> Page {
    let mut boxes = 0;
    let mut inside = blocks;
    while boxes < DEEPEST {
        let mut tables = inside.iter().filter_map(|b| if let Block::Table(t) = b { Some(t) } else { None });
        let (Some(t), None) = (tables.next(), tables.next()) else { break };
        if !inside.iter().all(|b| if let Block::Text(l) = b { blank(l) } else { true }) {
            break;
        }
        let whole = matches!(t.width, None | Some(mime::layout::Width::Percent(100..))) && t.borders.is_none() && t.radius == 0 && !t.fit;
        let [row] = t.rows.as_slice() else { break };
        let [cell] = row.as_slice() else { break };
        let laid_out = cell.blocks.iter().any(|b| matches!(b, Block::Table(_)));
        if !whole || !laid_out || !cell.borders.is_none() || cell.radius > 0 {
            break;
        }
        boxes += 1;
        inside = &cell.blocks;
    }
    let mut colors = None;
    let mut one = true;
    behind(blocks, &mut |c| match colors {
        None => colors = Some(c),
        Some(k) => one &= k == c,
    });
    Page { boxes, color: colors.flatten().filter(|_| one) }
}

fn blank(lines: &mime::RichText) -> bool {
    lines.iter().flatten().all(|s| s.text.trim().is_empty() && s.image.is_none() && !s.rule)
}

/// The colour behind each run of words.
fn behind(blocks: &[Block], each: &mut dyn FnMut(Option<[u8; 3]>)) {
    for b in blocks {
        match b {
            Block::Text(lines) => lines.iter().flatten().filter(|s| !s.text.trim().is_empty()).for_each(|s| each(s.background)),
            Block::Table(t) => t.rows.iter().flatten().for_each(|c| behind(&c.blocks, each)),
        }
    }
}

/// Words of `color` on `ground` as they're read there: `None` for the paper's own black.
pub(super) fn ink(color: Option<[u8; 3]>, ground: [u8; 3]) -> Option<[u8; 3]> {
    let best = if contrast(BLACK, ground) >= contrast(WHITE, ground) { BLACK } else { WHITE };
    let Some(c) = color else {
        // Black unless what's under it is dark.
        return (contrast(BLACK, ground) < READ).then_some(best);
    };
    if contrast(c, ground) >= READ {
        return Some(c);
    }
    // The grey and white of a dark page are its black; a colour stays that colour.
    let (low, high) = (c.iter().min().copied().unwrap_or(0), c.iter().max().copied().unwrap_or(0));
    // (Pale grey stays a grey; what can't be told from the ground at all doesn't.)
    if high - low > 40 || contrast(c, ground) >= FAINTLY {
        for part in [0.45f32, 0.3, 0.15] {
            let mixed = [0, 1, 2].map(|i| {
                let (from, to) = (c.get(i).copied().unwrap_or(0), best.get(i).copied().unwrap_or(0));
                (f32::from(from) * part + f32::from(to) * (1.0 - part)) as u8
            });
            if contrast(mixed, ground) >= READ {
                return Some(mixed);
            }
        }
    }
    Some(best)
}

fn luminance(c: [u8; 3]) -> f32 {
    let [r, g, b] = c.map(|v| {
        let v = f32::from(v) / 255.0;
        if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn contrast(a: [u8; 3], b: [u8; 3]) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}
