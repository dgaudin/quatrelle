// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! On paper: a message, or a document of Quatrelle's own (an event, a contact, a task, the
//! people or the tasks listed, the calendar's days), laid out on pages of the paper it says (A4,
//! Letter, Legal: [`Paper`]) and written as a PDF (ISO 32000).
//!
//! The installed system font is embedded when the app has one (a TrueType font, as a CID font
//! with identity encoding and a Unicode map, so the text can be searched and copied), with the
//! window's fallback fonts for what it lacks; without one the standard Helvetica is used and
//! characters outside Windows-1252 print as `?`. Pages carry the title, the header, the text,
//! blocks (lines of styled runs, tables of cells, days with their hours) and page numbers. Pure
//! Rust, no I/O: the caller writes the bytes.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

mod blocks;
pub mod cups;
mod face;
mod layout;
mod message;
mod paper;
mod picked;
mod picture;
mod setup;
#[cfg(test)]
mod tests;
mod visual;
mod whole_words;
mod writer;

pub use blocks::{Columns, HourEvent, Hours, HoursDay, OtherHours};
pub use message::{Drawing, Grid, GridCell, Over, Para, Part, Place, Side, text_alone};
pub use paper::Paper;
pub use picked::{MAX_COPIES, Picked, page_ranges};
pub use picture::{Image, MAX_SIDE};
pub use setup::{Mark, Setup};
pub use whole_words::whole_words;

/// What goes on the pages.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Doc {
    /// Printed large at the top (the subject).
    pub title: String,
    /// `From`, `To`, `Date`… lines under it.
    pub header: Vec<(String, String)>,
    /// The text.
    pub body: String,
    /// What follows the text: lists and boxes (a document of Quatrelle's own).
    pub blocks: Vec<Block>,
    /// Said at the end of a text too long for the pages, in the window's language (English when
    /// empty).
    pub cut: String,
    /// Said before the text of a message that couldn't be laid out as it reads (English when
    /// empty).
    pub alone: String,
    /// The paper it's laid out on, its margins, and what's said over and under each page.
    pub setup: Setup,
    /// In a language written from the right: its header and its lists start there.
    pub rtl: bool,
    /// Documents after it, each starting on a new page (several messages printed at once): their
    /// title, header, text and blocks, on this one's paper.
    pub next: Vec<Doc>,
}

/// Something laid out after the text.
#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    /// Lines, each its runs, each wrapped to the width.
    Text(Vec<Vec<Run>>),
    Table(Table),
    /// A message's body, as it reads.
    Message(Vec<Part>),
    /// Days with their hours, as a calendar's day and week views show them.
    Hours(Hours),
    /// Blocks side by side (a day, its tasks and its week).
    Columns(Columns),
    /// A picture, `points` its size on paper (96 dots to an inch when none), made to fit.
    Picture {
        image: Image,
        points: Option<(f32, f32)>,
    },
    /// A picture that is a page by itself (a page of a PDF attached).
    Sheet {
        image: Image,
        points: Option<(f32, f32)>,
    },
    /// What follows starts on a new page.
    PageBreak,
}

/// Text in one style.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    pub text: String,
    pub bold: bool,
    /// Its size in points (9.5 when none).
    pub size: Option<f32>,
    /// Black when none.
    pub color: Option<[u8; 3]>,
    /// Struck through (a task done).
    pub strike: bool,
    // What follows is a message's body's alone ([`Block::Message`]).
    pub italic: bool,
    pub underline: bool,
    /// The colour behind it.
    pub background: Option<[u8; 3]>,
    /// Its typeface, by the name one of [`Fonts::typefaces`] has.
    pub family: Option<Arc<str>>,
    /// A picture, in place of its text.
    pub picture: Option<Arc<Drawing>>,
}

/// A line along a cell's side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub width: f32,
    pub color: [u8; 3],
}

/// A width: in points, or a share of what there is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Width {
    Pt(f32),
    Percent(f32),
}

/// Rows of cells, a row at a time down the pages (a row isn't cut, unless it's taller than one).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    pub rows: Vec<Vec<Cell>>,
    /// Its width (between the margins when none).
    pub width: Option<Width>,
    /// Its first row said again at the top of each page it goes on to (a list's headings).
    pub repeat_heading: bool,
}

/// A table's cell.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cell {
    /// What it holds: text (a table or a page break in a cell is left out).
    pub blocks: Vec<Block>,
    /// Its column's width (columns that say none share what's left).
    pub width: Option<Width>,
    /// The room inside it: top, right, bottom, left (3 points all round when none).
    pub padding: Option<[f32; 4]>,
    /// Lines along its sides: top, right, bottom, left.
    pub borders: [Option<Line>; 4],
    pub background: Option<[u8; 3]>,
    /// How many columns it spans (1 when 0).
    pub span: usize,
    /// Its height, whatever it holds: what doesn't fit is left out (a day's box).
    pub height: Option<f32>,
    /// Each of its lines on one line, cut where it's full (an event in a day's box).
    pub nowrap: bool,
    /// Said in place of its last line when lines are left out, `{n}` how many (`+{n} more`).
    pub more: String,
    /// Lines left out before it was laid out (more than a box can hold), counted in `{n}`.
    pub hidden: usize,
}

/// Font files to embed (TrueType or OpenType, [`embeds`]).
#[derive(Clone, Copy, Debug, Default)]
pub struct Fonts<'a> {
    pub regular: &'a [u8],
    pub bold: Option<&'a [u8]>,
    /// Fonts for what the regular and bold ones don't have (symbols, emoji, other scripts), the
    /// first that has a character drawing it, as on screen (upstream issue #291: they printed as
    /// empty boxes). Each is embedded only when a character of the document needs it.
    pub fallbacks: &'a [&'a [u8]],
    /// The typefaces a message's words can be in ([`Run::family`]): those the document names are
    /// embedded, one that can't be is the regular font.
    pub typefaces: &'a [Typeface<'a>],
}

/// A typeface by its name; without a bold, its regular font drawn thicker.
#[derive(Clone, Copy, Debug)]
pub struct Typeface<'a> {
    pub name: &'a str,
    pub regular: &'a [u8],
    pub bold: Option<&'a [u8]>,
}

/// The typeface of code: Courier when no font of this name is given.
pub const MONOSPACE: &str = "monospace";

/// Most pages laid out (a very long message is cut, with a note).
pub const MAX_PAGES: usize = 500;

/// The title printed: the document's, `(no subject)` when it has none.
fn title_of(doc: &Doc) -> String {
    if doc.title.trim().is_empty() { "(no subject)".to_string() } else { doc.title.clone() }
}

/// Whether a font file can be embedded: TrueType outlines, or PostScript ones that don't vary and
/// go by the font's own glyph numbers. One that can't leaves the pages in Helvetica.
pub fn embeds(font: &[u8]) -> bool {
    face::Font::parse(font).is_some()
}

/// The first `max` characters of `text` or fewer, never a cluster cut apart (an accent typed
/// after its letter stays with it, or goes with it).
pub fn cut(text: &str, max: usize) -> &str {
    // A few characters past `max` are enough to see where its last cluster ends.
    let head = text.char_indices().nth(max.saturating_add(8)).map_or(text, |(i, _)| text.get(..i).unwrap_or(text));
    let (mut end, mut count) = (0usize, 0usize);
    for piece in layout::clusters(head) {
        let n = piece.chars().count();
        if count + n > max {
            break;
        }
        count += n;
        end += piece.len();
    }
    text.get(..end).unwrap_or_default()
}

/// The document as PDF bytes.
pub fn pdf(doc: &Doc, fonts: Option<Fonts<'_>>) -> Result<Vec<u8>, String> {
    pdf_of(doc, fonts, &Picked::default()).map(|m| m.pdf)
}

/// A PDF made, and how many pages its document has, whichever were written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Made {
    pub pdf: Vec<u8>,
    pub pages: usize,
    /// More than [`MAX_PAGES`] pages: the document ends before what it was made of (its last page
    /// says so).
    pub cut: bool,
    /// A message of it takes too much work to lay out: it's there as its text alone, which says so.
    pub alone: bool,
}

/// The pages `picked` of the document as PDF bytes; an error when it picks none there is, or more
/// than one document holds.
pub fn pdf_of(doc: &Doc, fonts: Option<Fonts<'_>>, picked: &Picked) -> Result<Made, String> {
    pdf_unless(doc, fonts, picked, None)
}

/// [`pdf_of`], given up once `stop` is set (another thread's: what's shown changed meanwhile).
pub fn pdf_unless(doc: &Doc, fonts: Option<Fonts<'_>>, picked: &Picked, stop: Option<Arc<AtomicBool>>) -> Result<Made, String> {
    let (mut faces, mut extra, families) = writer::faces(fonts, &message::typefaces(doc));
    let (pages, told) = layout::lay_out(doc, &faces, families, stop.clone());
    if stop.is_some_and(|s| s.load(Ordering::Relaxed)) {
        return Err("stopped".into());
    }
    let list = picked.list(pages.len()).ok_or(picked::TOO_MANY)?;
    if list.is_empty() {
        return Err("no such page".into());
    }
    let (w, h) = doc.setup.size();
    Ok(Made {
        pdf: writer::write(&title_of(doc), &pages, &list, &mut faces, &mut extra, (w, h)),
        pages: pages.len(),
        cut: told.cut,
        alone: told.alone,
    })
}

/// What a PDF's pages draw, as written: each compressed stream inflated (one too large left
/// out), one after the other. For tests, which print without fonts so the text reads as it is
/// (Helvetica's `(From:) Tj`).
pub fn text_of(pdf: &[u8]) -> String {
    let mut out = String::new();
    let mut rest = pdf;
    // A stream begins after its dictionary (`>>`, then a line end); `endstream` isn't one.
    while let Some(found) = rest.windows(10).position(|w| w == b">>\nstream\n") {
        let at = found + 3;
        let head = String::from_utf8_lossy(rest.get(at.saturating_sub(80)..at).unwrap_or_default()).into_owned();
        let len: usize = head.rsplit("/Length ").next().and_then(|l| l.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()).unwrap_or(0);
        let body = rest.get(at + 7..at.saturating_add(7).saturating_add(len)).unwrap_or_default();
        if let Ok(text) = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(body, 16 << 20) {
            out.push_str(&String::from_utf8_lossy(&text));
            out.push('\n');
        }
        rest = rest.get(at.saturating_add(7).saturating_add(len)..).unwrap_or_default();
    }
    out
}
