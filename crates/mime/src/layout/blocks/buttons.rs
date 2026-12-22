// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A newsletter's buttons: a box of words with a colour or a line round it, laid out as one cell
//! as wide as its words, which stay a link.

use super::*;

/// A button's box ([`Node::button`]): one cell as wide as its words and their room.
pub(super) fn button_box(n: &Node, ctx: &mut Ctx, depth: usize) -> Block {
    let (cell, width) = button_cell(n, ctx, depth);
    let beside = cell.beside;
    Block::Table(Table { rows: vec![vec![Cell { beside: [0, 0], ..cell }]], width, beside, ..Default::default() })
}

/// A button's cell, with its colour, border and round corners, the room beside it, and the width
/// it sets. A box in a box (a link's own in a span's, as templates write a button) is one, their
/// room added up. Its words keep their link, its box taken off them.
pub(super) fn button_cell(n: &Node, ctx: &mut Ctx, depth: usize) -> (Cell, Option<Width>) {
    let mut boxes = vec![n];
    while boxes.len() < 4
        && let Some(inner) = boxes.last().and_then(|b| b.only_element()).filter(|b| b.button())
    {
        boxes.push(inner);
    }
    let padding = boxes.iter().filter_map(|b| b.padding(None)).reduce(|a, b| {
        let mut sum = [0u8; 4];
        for (s, (x, y)) in sum.iter_mut().zip(a.iter().zip(b)) {
            *s = x.saturating_add(y).min(MAX_PADDING);
        }
        sum
    });
    let cell = Cell {
        background: boxes.iter().rev().find_map(|b| b.background()),
        borders: boxes.iter().map(|b| b.borders(None)).find(|e| !e.is_none()).unwrap_or_default(),
        radius: boxes.iter().map(|b| b.radius()).max().unwrap_or(0),
        padding,
        align: Align::Center,
        span: 1,
        blocks: within(ctx, &boxes, depth),
        // The most any of them keeps.
        beside: boxes.iter().map(|b| b.side_margins()).fold([0; 2], |[r, l], [right, left]| [r.max(right), l.max(left)]),
        ..Default::default()
    };
    (cell, boxes.iter().find_map(|b| b.width()))
}

/// The words of the innermost of `boxes`, with what each box around them gives its text (its
/// colour, its font); a link stays one, its box taken off.
fn within(ctx: &mut Ctx, boxes: &[&Node], depth: usize) -> Vec<Block> {
    match boxes {
        [] => Vec::new(),
        [last] if last.tag == "a" => blocks(&[Kid::El(last.unboxed())], ctx, depth + 1),
        [last] => inheriting(ctx, last, |ctx| blocks(&last.kids, ctx, depth + 1)),
        [first, rest @ ..] => inheriting(ctx, first, |ctx| within(ctx, rest, depth)),
    }
}

impl Node {
    /// A box a browser draws around words alone (a newsletter's button): `inline-block`, with a
    /// colour or a border, room around its words or round corners, and nothing but words in it.
    pub(super) fn button(&self) -> bool {
        self.style("display").is_some_and(|d| d == "inline-block")
            && (self.background().is_some() || !self.borders(None).is_none())
            && (self.padding(None).is_some() || self.radius() > 0)
            && self.has_text(0)
            && !self.has_picture(0)
            && !self.has_block_inside(0)
    }

    /// Its one element, when it holds nothing else that shows.
    fn only_element(&self) -> Option<&Node> {
        let mut shown = self.kids.iter().filter(|k| shows(k));
        match (shown.next(), shown.next()) {
            (Some(Kid::El(n)), None) => Some(n),
            _ => None,
        }
    }

    /// The element without its box (the colour behind it, its room, border, corners, size and
    /// display): what its words are drawn with in the box it became.
    pub(super) fn unboxed(&self) -> Node {
        const BOX: [&str; 9] = ["background", "padding", "border", "margin", "display", "width", "height", "min-", "max-"];
        let attrs = self
            .attrs
            .iter()
            .filter(|(k, _)| !matches!(k.as_str(), "background" | "bgcolor" | "width" | "height"))
            .map(|(k, v)| {
                if k != "style" {
                    return (k.clone(), v.clone());
                }
                let kept: Vec<&str> = v
                    .split(';')
                    .filter(|d| {
                        d.split_once(':').is_none_or(|(p, _)| {
                            let p = p.trim().to_ascii_lowercase();
                            !p.starts_with("mso-") && !BOX.iter().any(|b| p.starts_with(b))
                        })
                    })
                    .collect();
                (k.clone(), kept.join(";"))
            })
            .collect();
        Node { tag: self.tag.clone(), attrs, kids: self.kids.iter().map(copy).collect() }
    }
}
