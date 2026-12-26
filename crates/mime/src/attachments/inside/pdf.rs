// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The text of a PDF for search: hayro, which draws the attached PDFs, goes through each page's
//! instructions and hands its letters here instead of to a picture, with where each one goes.
//! What is only in a picture (a scan) isn't read; the text a scanner's software put behind one is.
//! No picture is decoded, and nothing is drawn.
//!
//! hayro bounds how deep a PDF is nested, not how much it unpacks to: [`safe`] looks at that
//! first. It runs behind a panic guard, and stops when enough is written or whoever waits says
//! so, by unwinding from the drawing it asks for.

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use hayro_interpret::font::{Glyph, GlyphRun};
use hayro_interpret::hayro_cmap::{BfString, WritingMode};
use hayro_interpret::hayro_syntax::Pdf;
use hayro_interpret::kurbo::{Affine, BezPath, Point, Rect, Vec2};
use hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps, InterpreterCache, InterpreterSettings, SoftMask, interpret_page,
};

use super::Written;

mod safe;
use safe::safe;

/// The biggest PDF read (as the one drawn for its thumbnail).
const MAX_PDF: usize = 40 << 20;
/// Most pages read.
const MAX_PAGES: usize = 2_000;
/// Units to an em, as hayro places a letter.
const EM: f64 = 1000.0;

/// What a reading stopped on purpose unwinds with.
struct Enough;

/// A PDF's text added to `out`: whether the PDF was sound (one that isn't keeps the pages before).
pub(super) fn text(data: &[u8], out: &mut Written<'_>) -> bool {
    if data.len() > MAX_PDF || !safe(data, &mut || !out.full()) {
        return false;
    }
    let read = catch_unwind(AssertUnwindSafe(|| {
        // One that asks for a password isn't opened (nor is any enciphered one: see `safe`).
        let Ok(pdf) = Pdf::new(data.to_vec()) else { return };
        let settings = InterpreterSettings::default();
        let cache = InterpreterCache::new();
        for page in pdf.pages().iter().take(MAX_PAGES) {
            if out.full() {
                return;
            }
            let mut letters = Letters { out: &mut *out, at: None, run: None };
            let mut context = Context::new(Affine::IDENTITY, Rect::new(0.0, 0.0, 1.0, 1.0), &cache, pdf.xref(), settings.clone());
            interpret_page(page, &mut context, &mut letters);
            letters.out.line();
        }
    }));
    match read {
        Ok(()) => true,
        Err(why) => why.is::<Enough>(),
    }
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
