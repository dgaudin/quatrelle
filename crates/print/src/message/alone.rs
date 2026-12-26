// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message's text alone: its lines one under the other, its tables' rows too, with neither
//! letters, colours nor pictures. What's printed when that's what is asked, and in place of a
//! message that would take too much work to lay out. And the typefaces a document names.

use std::collections::HashSet;

use super::*;
use crate::{Block, Doc};

/// A row of a table is said on one line when it's no longer than this.
const ONE_LINE: usize = 160;
/// Between two of its cells.
const BETWEEN: &str = " | ";

/// The text of `parts`, a line for each of theirs.
pub fn text_alone(parts: &[Part]) -> String {
    let mut lines = Vec::new();
    gather(parts, &mut lines, 0);
    let mut out = String::new();
    let mut blank = true;
    for line in lines {
        let line = line.trim_end();
        if line.is_empty() && blank {
            continue;
        }
        blank = line.is_empty();
        out.push_str(line);
        out.push('\n');
    }
    out.truncate(out.trim_end().len());
    out
}

fn gather(parts: &[Part], out: &mut Vec<String>, depth: usize) {
    if depth > DEEPEST {
        return;
    }
    for (i, part) in parts.iter().enumerate() {
        if i.checked_sub(1).and_then(|b| parts.get(b)).is_some_and(|before| apart(before, part)) {
            out.push(String::new());
        }
        match part {
            Part::Lines(paras) => out.extend(paras.iter().map(said)),
            Part::Table(g) => {
                for row in &g.rows {
                    match on_one_line(row) {
                        Some(line) => out.push(line),
                        None => row.iter().for_each(|c| {
                            gather(&c.parts, out, depth + 1);
                            c.over.iter().for_each(|o| gather(&o.parts, out, depth + 1));
                        }),
                    }
                }
            }
        }
    }
}

fn said(p: &Para) -> String {
    let mut out = "> ".repeat(usize::from(p.quotes));
    if p.rule {
        out.push_str("--------");
    }
    p.runs.iter().for_each(|r| out.push_str(&r.text));
    out
}

/// A row of a few words in each cell, side by side; none for one that holds more.
fn on_one_line(row: &[GridCell]) -> Option<String> {
    let mut cells = Vec::new();
    let mut left = ONE_LINE;
    for c in row.iter().filter(|_| row.len() > 1) {
        let mut words = Vec::new();
        for p in &c.parts {
            let Part::Lines(paras) = p else { return None };
            for p in paras {
                left = left.checked_sub(p.runs.iter().map(|r| r.text.len()).sum::<usize>() + 1)?;
                words.push(said(p).trim().to_string());
            }
        }
        words.retain(|w| !w.is_empty());
        cells.push(words.join(" "));
    }
    cells.retain(|c| !c.is_empty());
    (row.len() > 1 && row.iter().all(|c| c.over.is_empty())).then(|| cells.join(BETWEEN))
}

/// The text of `parts` on the pages, what shows as nothing left out, after the words that say it's
/// all there is.
pub(super) fn lay(pages: &mut Pages, faces: &[Face<'_>], parts: &[Part]) {
    let Some(face) = faces.first() else { return };
    let why = std::mem::take(&mut pages.why_alone);
    crate::layout::text(pages, face, if why.trim().is_empty() { WHY } else { &why });
    crate::layout::text(pages, face, "");
    pages.why_alone = why;
    let words: String = text_alone(parts).chars().filter(|c| !crate::face::ignorable(*c)).collect();
    crate::layout::text(pages, face, &words);
}

/// Said when the document gives no words for it ([`Doc::alone`]).
const WHY: &str = "(This message is too complex to be printed as it reads: here is its text alone.)";

/// The typefaces the messages of a document name, in the order they come, each once.
pub(crate) fn typefaces(doc: &Doc) -> Vec<&str> {
    fn look<'a>(parts: &'a [Part], seen: &mut HashSet<&'a str>, out: &mut Vec<&'a str>, depth: usize) {
        for part in parts.iter().filter(|_| depth <= DEEPEST) {
            match part {
                Part::Lines(paras) => {
                    for name in paras.iter().flat_map(|p| &p.runs).filter_map(|r| r.family.as_deref()) {
                        if seen.insert(name) {
                            out.push(name);
                        }
                    }
                }
                Part::Table(g) => {
                    for c in g.rows.iter().flatten() {
                        look(&c.parts, seen, out, depth + 1);
                        c.over.iter().for_each(|o| look(&o.parts, seen, out, depth + 1));
                    }
                }
            }
        }
    }
    let (mut seen, mut out) = (HashSet::new(), Vec::new());
    for block in std::iter::once(doc).chain(&doc.next).flat_map(|d| &d.blocks) {
        if let Block::Message(parts) = block {
            look(parts, &mut seen, &mut out, 0);
        }
    }
    out
}
