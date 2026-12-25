// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The page setup a document is laid out with: its paper, upright or on its side, its margins,
//! and what's said over and under each page (at its left, in its middle, at its right).

use crate::Paper;

/// The margins of a document that says none, in points (about 20 mm).
pub(crate) const MARGIN: f32 = 56.0;
/// The size of what's said over and under a page.
pub(crate) const MARK_SIZE: f32 = 8.0;
/// The nearest to the paper's edge those lines go, and the room kept between them and the text.
const EDGE: f32 = 14.0;
const APART: f32 = 12.0;
/// The least there is between two margins, whatever they say.
const LEAST: f32 = 72.0;

/// Something said over or under each page.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Mark {
    #[default]
    None,
    Text(String),
    /// The page's number.
    Page,
    /// The page's number and how many there are.
    PageOf,
}

impl Mark {
    /// What it says on page `n` of `total`.
    pub(crate) fn said(&self, n: usize, total: usize) -> String {
        match self {
            Mark::None => String::new(),
            Mark::Text(t) => t.clone(),
            Mark::Page => n.to_string(),
            Mark::PageOf => format!("{n} / {total}"),
        }
    }

    fn is_none(&self) -> bool {
        match self {
            Mark::None => true,
            Mark::Text(t) => t.trim().is_empty(),
            _ => false,
        }
    }
}

/// How a document's pages are set up.
#[derive(Clone, Debug, PartialEq)]
pub struct Setup {
    /// The paper, as it stands upright.
    pub paper: Paper,
    /// On its side: wider than tall.
    pub landscape: bool,
    /// Top, right, bottom and left, in points.
    pub margins: [f32; 4],
    /// Over each page: at its left, in its middle, at its right.
    pub header: [Mark; 3],
    /// Under it, the same.
    pub footer: [Mark; 3],
}

impl Default for Setup {
    fn default() -> Self {
        Setup::on(Paper::A4)
    }
}

/// Where things go on a page, in points from its bottom left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Room {
    pub(crate) w: f32,
    pub(crate) h: f32,
    pub(crate) left: f32,
    pub(crate) right: f32,
    pub(crate) top: f32,
    pub(crate) bottom: f32,
    /// The baselines of what's said over and under the page.
    pub(crate) header: f32,
    pub(crate) footer: f32,
}

impl Setup {
    /// This paper upright, its margins and its page numbers as documents have them unless they
    /// say otherwise.
    pub fn on(paper: Paper) -> Setup {
        Setup { paper, landscape: false, margins: [MARGIN; 4], header: Default::default(), footer: [Mark::None, Mark::PageOf, Mark::None] }
    }

    /// A page's width and height, in points.
    pub fn size(&self) -> (f32, f32) {
        let p = self.paper.checked();
        let (short, long) = (p.width.min(p.height), p.width.max(p.height));
        if self.landscape { (long, short) } else { (short, long) }
    }

    /// Where the text goes: within the margins, clear of what's said over and under it. Margins
    /// that leave no room (or aren't numbers) are a document's usual ones.
    pub(crate) fn room(&self) -> Room {
        let (w, h) = self.size();
        let pair = |a: f32, b: f32, whole: f32| {
            let ok = |v: f32| v.is_finite() && v >= 0.0;
            if ok(a) && ok(b) && whole - a - b >= LEAST {
                (a, b)
            } else {
                let m = MARGIN.min((whole - LEAST) / 2.0).max(0.0);
                (m, m)
            }
        };
        let [top, right, bottom, left] = self.margins;
        let (top, bottom) = pair(top, bottom, h);
        let (left, right) = pair(left, right, w);
        let (header, footer) = (h - (top / 2.0).max(EDGE), (bottom / 2.0).max(EDGE));
        let said = |marks: &[Mark; 3]| marks.iter().any(|m| !m.is_none());
        let top = if said(&self.header) { (h - top).min(header - APART) } else { h - top };
        let bottom = if said(&self.footer) { bottom.max(footer + APART) } else { bottom };
        Room { w, h, left, right: w - right, top, bottom, header, footer }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_paper_turns_and_the_margins_keep_room() {
        let mut s = Setup::on(Paper::A4);
        assert_eq!(s.size(), (Paper::A4.width, Paper::A4.height));
        let r = s.room();
        assert_eq!((r.left, r.right, r.top, r.bottom), (56.0, Paper::A4.width - 56.0, Paper::A4.height - 56.0, 56.0));
        s.landscape = true;
        assert_eq!(s.size(), (Paper::A4.height, Paper::A4.width));
        // Narrow margins: what's under the page keeps its place, the text over it.
        s.margins = [10.0; 4];
        let r = s.room();
        assert_eq!((r.left, r.top), (10.0, Paper::A4.width - 10.0), "nothing over the page");
        assert!(r.footer >= 14.0 && r.bottom >= r.footer + 12.0, "{r:?}");
        s.header[2] = Mark::Text("Zoe".into());
        let r = s.room();
        assert!(r.top <= r.header - 12.0, "{r:?}");
        // Margins past the paper, or not numbers: the usual ones.
        for hostile in [[1e9, 0.0, 0.0, 0.0], [f32::NAN; 4], [-5.0; 4], [0.0, 500.0, 0.0, 500.0]] {
            s.margins = hostile;
            let r = s.room();
            assert!(r.right - r.left >= LEAST && r.top - r.bottom >= LEAST - 40.0, "{hostile:?}: {r:?}");
            assert!(r.left >= 0.0 && r.right <= r.w && r.bottom >= 0.0 && r.top <= r.h, "{hostile:?}: {r:?}");
        }
        // The smallest paper there can be.
        let r = Setup { margins: [80.0; 4], ..Setup::on(Paper { width: 144.0, height: 144.0 }) }.room();
        assert!(r.right > r.left && r.top > r.bottom, "{r:?}");
    }

    #[test]
    fn marks_say_the_page() {
        assert_eq!(Mark::Page.said(2, 9), "2");
        assert_eq!(Mark::PageOf.said(2, 9), "2 / 9");
        assert_eq!(Mark::Text("{page}".into()).said(2, 9), "{page}", "a text is said as it is");
        assert_eq!(Mark::None.said(2, 9), "");
    }
}
