// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The text of a PDF for search: hayro, which draws the attached PDFs, goes through each page's
//! instructions and hands its letters here instead of to a picture, with where each one goes.
//! What is only in a picture (a scan) isn't read; the text a scanner's software put behind one is.
//! No picture is decoded, and nothing is drawn.
//!
//! hayro bounds how deep a PDF is nested, not how much it unpacks to: [`open_pdf`] looks at that
//! first. It runs behind a panic guard, and stops when enough is written or whoever waits says
//! so, by unwinding from the drawing it asks for.
//!
//! hayro's own fonts and its tables for Asian text aren't in Quatrelle: a letter in a font the PDF
//! doesn't carry is read by its name, its font being a blank one; one of a PDF that counts on
//! those tables without saying what its letters mean isn't read.

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::Arc;

use hayro_interpret::font::{Glyph, GlyphRun};
use hayro_interpret::hayro_cmap::{BfString, WritingMode};
use hayro_interpret::kurbo::{Affine, BezPath, Point, Rect, Vec2};
use hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps, InterpreterCache, InterpreterSettings, SoftMask, interpret_page,
};

use super::Written;
use crate::pdf::{MAX_PDF, PdfUse, open_pdf};

/// Most pages read.
const MAX_PAGES: usize = 2_000;
/// Units to an em, as hayro places a letter.
const EM: f64 = 1000.0;

/// What a reading stopped on purpose unwinds with.
struct Enough;

/// A PDF's text added to `out`: whether the PDF was sound (one that isn't keeps the pages before).
pub(super) fn text(data: &[u8], out: &mut Written<'_>) -> bool {
    if data.len() > MAX_PDF {
        return false;
    }
    let read = catch_unwind(AssertUnwindSafe(|| {
        let Some(pdf) = open_pdf(&Arc::new(data.to_vec()), PdfUse::Text, &mut || !out.full()) else { return false };
        let blank: Arc<Vec<u8>> = Arc::new(blank_font());
        let settings = InterpreterSettings { font_resolver: Arc::new(move |_| Some((blank.clone(), 0))), ..Default::default() };
        let cache = InterpreterCache::new();
        for n in 0..pdf.page_count().min(MAX_PAGES) {
            if out.full() {
                return true;
            }
            let Some((page, xref)) = pdf.page(n) else { return false };
            let mut letters = Letters { out: &mut *out, at: None, run: None };
            let mut context = Context::new(Affine::IDENTITY, Rect::new(0.0, 0.0, 1.0, 1.0), &cache, xref, settings.clone());
            interpret_page(page, &mut context, &mut letters);
            letters.out.line();
        }
        true
    }));
    match read {
        Ok(sound) => sound,
        Err(why) => why.is::<Enough>(),
    }
}

/// A font that draws nothing, of the two tables one can't be without: hayro says nothing of a
/// letter it has no font for.
fn blank_font() -> Vec<u8> {
    let mut head = [0u8; 54];
    // Its version, the number every font has there, and 1000 units to an em.
    for (at, bytes) in [(0, &[0u8, 1][..]), (12, &[0x5f, 0x0f, 0x3c, 0xf5]), (18, &[0x03, 0xe8])] {
        head.iter_mut().skip(at).zip(bytes).for_each(|(h, b)| *h = *b);
    }
    // Version 0.5, one glyph.
    let maxp = [0, 0, 0x50, 0, 0, 1];
    let mut out = vec![0, 1, 0, 0, 0, 2, 0, 32, 0, 1, 0, 0];
    out.extend(b"head\0\0\0\0\0\0\0\x2c\0\0\0\x36");
    out.extend(b"maxp\0\0\0\0\0\0\0\x64\0\0\0\x06");
    out.extend(head);
    out.extend([0, 0]);
    out.extend(maxp);
    out
}

/// Where the last letter ended, which way its line goes and how tall it is.
#[derive(Clone, Copy)]
struct Ended {
    start: Point,
    end: Point,
    along: Vec2,
    size: f64,
}

/// The letters of a page, put together into words and lines by where they are: a PDF says where
/// each one goes, not where a word ends.
struct Letters<'o, 'w> {
    out: &'o mut Written<'w>,
    at: Option<Ended>,
    /// Where the last run began.
    run: Option<Point>,
}

impl Letters<'_, '_> {
    /// Asked for anything: the reading stops here when it's told to.
    fn step(&mut self) {
        if self.out.full() {
            resume_unwind(Box::new(Enough));
        }
    }

    fn letter(&mut self, glyph: &Glyph<'_>, place: Affine, upright: bool) {
        let start = place * Point::ZERO;
        let up = (place * Point::new(0.0, EM)) - start;
        let size = up.hypot();
        let advance = match glyph {
            Glyph::Outline(g) => g.advance_width(),
            Glyph::Type3(g) => g.advance_width(),
        };
        let end = place * Point::new(f64::from(advance.unwrap_or(500.0)), 0.0);
        let across = (place * Point::new(EM, 0.0)) - start;
        let along = if across.hypot() > 0.0 { across / across.hypot() } else { Vec2::new(1.0, 0.0) };
        if !(size.is_finite() && start.is_finite() && end.is_finite() && along.is_finite()) {
            return;
        }
        if let Some(last) = self.at {
            let from = start - last.end;
            let tall = size.max(last.size);
            let off = from.cross(last.along).abs();
            if !upright {
                // Written downwards: another column is another line.
                if (start - last.start).dot(last.along).abs() > tall * 0.5 {
                    self.out.line();
                }
            } else if off > tall * 0.6 {
                self.out.line();
            } else {
                let gap = from.dot(last.along);
                if gap > tall * 0.18 || gap < -tall {
                    self.out.space();
                }
            }
        }
        match glyph.as_unicode() {
            Some(BfString::Char(c)) => self.out.push(c.encode_utf8(&mut [0; 4])),
            Some(BfString::String(s)) => self.out.push(&s),
            // A letter with no meaning of its own (a font without its table): never a guess.
            None => self.out.space(),
        }
        self.at = Some(Ended { start, end, along, size });
    }
}

impl<'a> Device<'a> for Letters<'_, '_> {
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        let upright = !matches!(run.writing_mode(), WritingMode::Vertical);
        // Filled then outlined, a run comes twice, at the same place.
        let first = run.glyphs().first().map(|g| props.transform * g.transform() * Point::ZERO);
        let again = first.zip(self.run).is_some_and(|(a, b)| (a - b).hypot() < 1e-6);
        self.run = first;
        if again {
            return self.step();
        }
        for g in run.glyphs() {
            self.step();
            self.letter(g, props.transform * g.transform(), upright);
        }
    }

    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {
        self.step();
    }

    fn push_clip_path(&mut self, _: &ClipPath) {
        self.step();
    }

    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode, _: bool, _: bool) {
        self.step();
    }

    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {
        self.step();
    }

    fn pop_clip(&mut self) {
        self.step();
    }

    fn pop_transparency_group(&mut self) {
        self.step();
    }
}
