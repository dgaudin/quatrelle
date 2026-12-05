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

mod blocks;
mod face;
mod layout;
mod paper;
#[cfg(test)]
mod tests;
mod whole_words;
mod writer;

pub use blocks::{HourEvent, Hours, HoursDay};
pub use paper::Paper;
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
    /// The paper it's laid out on (A4 unless the system or the region says otherwise).
    pub paper: Paper,
}

/// Something laid out after the text.
#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    /// Lines, each its runs, each wrapped to the width.
    Text(Vec<Vec<Run>>),
    Table(Table),
    /// Days with their hours, as a calendar's day and week views show them.
    Hours(Hours),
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

/// Font files to embed (TrueType or OpenType with TrueType outlines).
#[derive(Clone, Copy, Debug, Default)]
pub struct Fonts<'a> {
    pub regular: &'a [u8],
    pub bold: Option<&'a [u8]>,
    /// Fonts for what the regular and bold ones don't have (symbols, emoji, other scripts), the
    /// first that has a character drawing it, as on screen (upstream issue #291: they printed as
    /// empty boxes). Each is embedded only when a character of the document needs it.
    pub fallbacks: &'a [&'a [u8]],
}

const MARGIN: f32 = 56.0;
/// Most pages written (a very long message is cut, with a note).
const MAX_PAGES: usize = 500;

/// The title printed: the document's, `(no subject)` when it has none.
fn title_of(doc: &Doc) -> String {
    if doc.title.trim().is_empty() { "(no subject)".to_string() } else { doc.title.clone() }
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
    let (mut faces, mut extra) = writer::faces(fonts);
    let paper = doc.paper.checked();
    let pages = layout::lay_out(doc, &faces, paper.width, paper.height);
    Ok(writer::write(&title_of(doc), &pages, &mut faces, &mut extra, paper.width, paper.height))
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
