// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Pictures on the pages: one in the text, made to fit the width there is, or one that is a page
//! by itself (a page of a PDF attached, drawn before it gets here: nothing of a file a sender
//! made goes in the document but its dots).

use std::sync::Arc;

use crate::layout::{Op, Pages};

/// The largest side of a picture, in dots.
pub const MAX_SIDE: u32 = 10_000;

/// A picture's dots, packed as the PDF has them.
#[derive(Clone, PartialEq)]
pub struct Image {
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// Shades of grey, a byte a dot; else red, green and blue.
    pub(crate) grey: bool,
    /// Shared: a picture on several pages (or in several copies) is written once.
    pub(crate) packed: Arc<Vec<u8>>,
}

impl std::fmt::Debug for Image {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Image({}×{}, {} bytes)", self.width, self.height, self.packed.len())
    }
}

impl Image {
    /// The picture `width` by `height` whose dots are `rgba`, four bytes each, over white paper.
    /// `None` for one with no dots, too many, or not as many as it says.
    pub fn over_white(width: u32, height: u32, rgba: &[u8]) -> Option<Image> {
        if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
            return None;
        }
        let dots = (width as usize).checked_mul(height as usize)?;
        if rgba.len() != dots.checked_mul(4)? {
            return None;
        }
        let on_white = |c: u8, a: u8| -> u8 {
            let (c, a) = (u32::from(c), u32::from(a));
            u8::try_from((c * a + 255 * (255 - a) + 127) / 255).unwrap_or(255)
        };
        let (all, _) = rgba.as_chunks::<4>();
        let grey = all.iter().all(|[r, g, b, a]| (r == g && g == b) || *a == 0);
        let mut raw = Vec::with_capacity(if grey { dots } else { dots.checked_mul(3)? });
        for [r, g, b, a] in all {
            raw.push(on_white(*r, *a));
            if !grey {
                raw.push(on_white(*g, *a));
                raw.push(on_white(*b, *a));
            }
        }
        Some(Image { width, height, grey, packed: Arc::new(crate::writer::compress(&raw)) })
    }

    /// How many bytes it takes in the document.
    pub fn bytes(&self) -> usize {
        self.packed.len()
    }

    /// Its size on paper when `points` doesn't say one: 96 dots to an inch.
    fn natural(&self, points: Option<(f32, f32)>) -> (f32, f32) {
        points
            .filter(|(w, h)| w.is_finite() && h.is_finite() && *w >= 1.0 && *h >= 1.0)
            .unwrap_or((self.width as f32 * 0.75, self.height as f32 * 0.75))
    }
}

/// A picture among the text: as large as it is, made smaller to fit the width there is and a page.
pub(crate) fn lay(pages: &mut Pages, image: &Image, points: Option<(f32, f32)>) {
    let (w, h) = image.natural(points);
    let scale = (pages.width() / w).min((pages.top() - pages.bottom()) / h).min(1.0);
    let (w, h) = (w * scale, h * scale);
    if !pages.make_room(h) && pages.full {
        return;
    }
    pages.y -= h;
    let x = if pages.rtl { pages.at.right - w } else { pages.left() };
    let y = pages.y;
    pages.push(Op::Picture { image: image.clone(), x, y, w, h, turned: false });
    pages.y -= 6.0;
}

/// A picture that is a page by itself, on the whole sheet: as large as the page it was drawn from
/// unless the paper is smaller, a quarter turned when it's the other way round.
pub(crate) fn sheet(pages: &mut Pages, image: &Image, points: Option<(f32, f32)>) {
    if pages.list.last().is_some_and(|p| !p.is_empty()) && !pages.next_page() {
        return;
    }
    let (w, h) = image.natural(points);
    let (pw, ph) = (pages.at.w, pages.at.h);
    let turned = (w > h) != (pw > ph) && w != h;
    let (seen_w, seen_h) = if turned { (h, w) } else { (w, h) };
    let scale = (pw / seen_w).min(ph / seen_h).min(1.0);
    let (w, h) = (seen_w * scale, seen_h * scale);
    pages.push(Op::Picture { image: image.clone(), x: (pw - w) / 2.0, y: (ph - h) / 2.0, w, h, turned });
    pages.bare.push(pages.list.len() - 1);
    // Nothing goes under it: what follows is on the next page.
    pages.y = pages.bottom();
}
