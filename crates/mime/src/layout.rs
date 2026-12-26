// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The layout of HTML mail built from tables: newsletters and receipts put their content in
//! columns with layout tables (a centred 600-pixel table, rows of two or three cells, coloured
//! bands). [`html_layout`] keeps that structure as [`Block`]s: tables with rows and cells (their
//! widths, colours and alignment) around formatted text, which is [`crate::html_to_rich`]'s.
//! Mail without tables of more than one column has no layout: it flows as text. Background
//! pictures (a banner behind a heading) and boxes positioned over others (`position: absolute`
//! inside `position: relative`, a label on a picture) are kept as well.
//!
//! What's hidden is what a browser hides, not what Outlook does: conditional comments
//! (`<!--[if mso]>…<![endif]-->`) are read as a browser reads them, comments never drawn, so
//! what Outlook alone hides (`mso-hide: all`) shows. A newsletter's button written twice, in VML
//! for Outlook inside such a comment and in HTML for the others, shows as the others' then; hiding
//! that one too, as Outlook does, left neither.
//!
//! The HTML is read with html5ever's tokenizer into a small tree of its own (a layout needs no
//! more than elements, attributes and text); like everything from mail it is hostile input, so
//! sizes, depth and counts are capped and nothing here panics.

use serde::{Deserialize, Serialize};

use crate::RichText;

mod blocks;
mod box_row;
mod clean;
mod collapse;
mod edges;
mod flat;
mod lengths;
mod row_spans;
mod styling;
mod tables;
mod tree;
mod write;
pub(crate) use blocks::{background_pictures, laid_out};
pub use clean::{clean_html, quote_html};
pub(crate) use edges::length_px;
use edges::*;
pub use edges::{Border, Edges, MAX_BESIDE, MAX_BORDER, MAX_PADDING, MAX_RADIUS, Padding, VAlign};
pub(crate) use flat::each_span;
pub use flat::{BlockAt, all_blocks, cell_text, flatten, text_blocks};
pub use styling::inline_css;
pub(crate) use styling::{font_attr_px, font_px};
pub use tables::{Pasted, PastedTable, TABLE_CLASS, TABLE_CODE_MAX, pasted_tables};
#[cfg(test)]
pub(crate) use tree::TOKENIZED;
pub(crate) use tree::first_attr_value;
use tree::parse;
pub use write::{to_html, to_html_without};

/// Tables nested deeper than this are flattened into text.
const MAX_DEPTH: usize = 12;
/// More cells than this in a message or pasted into one: no layout (it flows as text). This is
/// the cap that stops a pasted table too ([`pasted_tables`]): past it, the paste is its text.
const MAX_CELLS: usize = 1_500;
/// Elements kept open at once while reading.
const MAX_OPEN: usize = 256;
/// Elements read at most.
const MAX_NODES: usize = 200_000;
/// Boxes placed over one container, at most.
const MAX_OVERLAYS: usize = 16;
/// How far a placed box may be moved, in pixels.
const MAX_OFFSET: i32 = 4_000;

/// A part of a laid-out message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Block {
    /// Formatted lines.
    Text(RichText),
    Table(Table),
}

/// How wide something wants to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Width {
    Px(u32),
    Percent(u8),
}

/// Where content sits across its space.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Table {
    pub rows: Vec<Vec<Cell>>,
    pub width: Option<Width>,
    /// Where the table sits (`align`, or `margin: 0 auto`).
    pub align: Align,
    pub background: Option<[u8; 3]>,
    /// A picture behind it (`background`, `background-image: url(…)`), covering it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_image: Option<String>,
    /// The lines along its edges (`border`, `border-left`: a signature's rule between the logo
    /// and the name; a table's `border="1"`).
    #[serde(default, skip_serializing_if = "Edges::is_none")]
    pub borders: Edges,
    /// How round its corners are, in pixels (`border-radius`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub radius: u8,
    /// The room between its cells and around them, in pixels, for a table of HTML (`cellspacing`
    /// or `border-spacing`; HTML's 2 when not said, none with `border-collapse: collapse`);
    /// `None` for a box laid out with CSS, which has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spacing: Option<u8>,
    /// Its one row of boxes wraps (a flexbox row with `flex-wrap: wrap`): each
    /// box as wide as it sets or as its content, as many on a line as fit and the rest on the
    /// next lines, as a browser lays them out (they went one under the other).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wrap: bool,
    /// The room it keeps beside it, outside its line and its colour, `[right, left]` in pixels
    /// (a box's `margin-right` and `margin-left`, upstream #445): what's next to it stands that
    /// far off, as in a browser. Kept on the table rather than in another around it, which would
    /// make each box two tables deep.
    #[serde(default, skip_serializing_if = "none_beside")]
    pub beside: [u16; 2],
    /// A line of boxes as wide as what it holds, as a browser draws boxes that ask for no share of
    /// their room (two buttons, a flex row's words); else it's as wide as its room.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fit: bool,
    /// It stands for the rows beside a cell that spans them ([`row_spans`]): its columns are the
    /// table's own that it's in.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub joined: bool,
}

fn none_beside(beside: &[u16; 2]) -> bool {
    *beside == [0, 0]
}

fn is_zero(v: &u8) -> bool {
    *v == 0
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cell {
    pub blocks: Vec<Block>,
    pub width: Option<Width>,
    pub background: Option<[u8; 3]>,
    /// How its content lines up.
    pub align: Align,
    /// Columns it spans.
    pub span: u16,
    /// A floated box that sets no width is as wide as its content (CSS's shrink-to-fit): this,
    /// in pixels, when that's a picture of a known width (a signature's logo), its padding not
    /// counted; a table cell of one such picture too (a business card's photo, as a browser fits
    /// its column). The others beside it share the rest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fit: Option<u32>,
    /// A picture behind its content, covering the cell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_image: Option<String>,
    /// Boxes placed over the content (`position: absolute` in a `position: relative` box).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overlays: Vec<Overlay>,
    /// The lines along its edges (`border` on the cell, or 1 pixel each from the table's
    /// `border="1"`).
    #[serde(default, skip_serializing_if = "Edges::is_none")]
    pub borders: Edges,
    /// How round its corners are, in pixels (`border-radius`: a newsletter's button).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub radius: u8,
    /// Its padding (top, right, bottom, left, in pixels) when the message sets one (`padding`,
    /// the table's `cellpadding`); `None`: the reader's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub padding: Option<Padding>,
    /// Where its content sits in its row (`valign`, `vertical-align`): the middle for a table's
    /// cell unless it says otherwise, the top for boxes laid out as columns with CSS.
    #[serde(default, skip_serializing_if = "is_top")]
    pub valign: VAlign,
    /// Its text isn't to wrap (`nowrap`, `white-space: nowrap`, as Outlook writes a report's
    /// cells): a table of figures gives its column the width of its line.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub nowrap: bool,
    /// The room it keeps beside it in its column, outside its line and its colour, `[right, left]`
    /// in pixels (the side margins of a box in a line of boxes): its column is that much wider
    /// than it.
    #[serde(default, skip_serializing_if = "none_beside")]
    pub beside: [u16; 2],
    /// Of a row of headings (in a `<thead>`, or a row of `<th>` alone): said again at the top of
    /// each page its table goes on to.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub heading: bool,
}

fn is_top(v: &VAlign) -> bool {
    *v == VAlign::Top
}

/// A box placed over its container: `x` pixels from its left edge (from the right when
/// `from_right`), `y` from its top (from the bottom when `from_bottom`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Overlay {
    pub x: i32,
    pub y: i32,
    pub from_right: bool,
    pub from_bottom: bool,
    pub width: Option<Width>,
    pub background: Option<[u8; 3]>,
    pub blocks: Vec<Block>,
}

#[derive(Default)]
struct Node {
    tag: String,
    attrs: Vec<(String, String)>,
    kids: Vec<Kid>,
}

enum Kid {
    El(Node),
    Text(String),
}

/// Elements that never have content.
fn void(tag: &str) -> bool {
    matches!(tag, "area" | "base" | "br" | "col" | "embed" | "hr" | "img" | "input" | "link" | "meta" | "source" | "track" | "wbr")
}

impl Node {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    /// A property of the inline `style` (lower case, spaces removed from the value's ends).
    fn style(&self, prop: &str) -> Option<String> {
        self.style_as_written(prop).map(|v| v.to_ascii_lowercase())
    }

    /// A property of the inline `style` as written (addresses keep their case).
    fn style_as_written(&self, prop: &str) -> Option<String> {
        self.styles_as_written(prop).into_iter().next()
    }

    /// Every value the inline `style` gives a property, the one that counts first: as in CSS,
    /// the last marked `!important`, else the last (`display:none;display:block` shows it).
    /// The rest follow, for a value a reader can't read (`width:600px;width:calc(…)`): a
    /// browser takes the last it can.
    fn styles_as_written(&self, prop: &str) -> Vec<String> {
        let Some(style) = self.attr("style") else { return Vec::new() };
        let (mut marked, mut plain) = (Vec::new(), Vec::new());
        for d in style.split(';').rev() {
            let Some((k, v)) = d.split_once(':') else { continue };
            if !k.trim().eq_ignore_ascii_case(prop) {
                continue;
            }
            let v = v.trim();
            match v.to_ascii_lowercase().find("!important") {
                Some(at) => marked.push(v.get(..at).unwrap_or(v).trim().to_string()),
                None => plain.push(v.to_string()),
            }
        }
        marked.extend(plain);
        marked
    }

    /// The picture behind it: the `background` attribute, or `url(…)` in `background-image` or
    /// `background`. Web, `cid:` and `data:` addresses only (nothing that runs).
    fn background_image(&self) -> Option<String> {
        let from_css = || {
            let v = self.style_as_written("background-image").or_else(|| self.style_as_written("background"))?;
            let at = v.to_ascii_lowercase().find("url(")?;
            let rest = v.get(at + 4..)?;
            let inner = rest.get(..rest.find(')')?)?.trim().trim_matches(|c| c == '"' || c == '\'').trim();
            Some(inner.to_string())
        };
        let src = self.attr("background").map(|b| b.trim().to_string()).filter(|b| !b.is_empty()).or_else(from_css)?;
        let lower = src.to_ascii_lowercase();
        (src.len() < 4096 && (lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("cid:"))).then_some(src)
    }

    /// `position: absolute` (or `fixed`, which a message can't fix to anything but its box).
    fn placed(&self) -> bool {
        self.style("position").is_some_and(|p| p == "absolute" || p == "fixed")
    }

    /// A length in pixels (`12px`, `12`); `None` for anything else (`auto`, `50%`).
    fn px(&self, prop: &str) -> Option<i32> {
        let v = self.style(prop)?;
        let n = v.trim().trim_end_matches("px").trim().parse::<f32>().ok()?;
        Some((n as i32).clamp(-MAX_OFFSET, MAX_OFFSET))
    }

    /// Where a placed box goes over its container.
    fn overlay_at(&self) -> (i32, i32, bool, bool) {
        let (left, right, top, bottom) = (self.px("left"), self.px("right"), self.px("top"), self.px("bottom"));
        let (x, from_right) = match (left, right) {
            (None, Some(r)) => (r, true),
            (l, _) => (l.unwrap_or(0), false),
        };
        let (y, from_bottom) = match (top, bottom) {
            (None, Some(b)) => (b, true),
            (t, _) => (t.unwrap_or(0), false),
        };
        (x.max(0), y.max(0), from_right, from_bottom)
    }

    /// A `position: relative` box with boxes placed over it.
    fn has_overlays(&self) -> bool {
        self.style("position").is_some_and(|p| p == "relative") && self.kids.iter().any(|k| matches!(k, Kid::El(n) if n.placed() && !n.hidden()))
    }

    /// Whether a browser hides it (not `mso-hide: all`, which only Outlook reads: see the module).
    fn hidden(&self) -> bool {
        self.attr("hidden").is_some()
            || self.style("display").is_some_and(|d| d == "none")
            || matches!(self.tag.as_str(), "head" | "script" | "style" | "title" | "template" | "noscript")
    }

    /// Its colour, the first that reads: `background-color`, a colour in `background`, the
    /// `bgcolor` attribute (what Outlook shows under a gradient it doesn't draw, upstream issue
    /// #41), and last a gradient's first colour.
    fn background(&self) -> Option<[u8; 3]> {
        // Whole first: `rgb(34, 34, 34)`, as programs that write styles out put it, has spaces.
        // (The one that counts, of those that read: `#0a0` under a `var(--b)` after it.)
        let own = self
            .styles_as_written("background-color")
            .iter()
            .map(|v| v.to_ascii_lowercase())
            .find_map(|v| color(&v).or_else(|| color(edges::words(&v).first()?)));
        let shorthand = || {
            let v = self.style("background")?;
            if v.contains("gradient(") {
                return None;
            }
            edges::words(&v).iter().find_map(|w| color(w))
        };
        let attr = || self.attr("bgcolor").map(str::to_ascii_lowercase).and_then(|v| color(&v));
        let gradient = || {
            let v = self.style("background").or_else(|| self.style("background-image"))?;
            let inner = v.get(v.find("gradient(")? + "gradient(".len()..)?;
            inner.split(',').find_map(|stop| color(stop.split_whitespace().next()?))
        };
        own.or_else(shorthand).or_else(attr).or_else(gradient)
    }

    fn align(&self) -> Align {
        let v = self.attr("align").map(str::to_ascii_lowercase).or_else(|| self.style("text-align")).unwrap_or_default();
        match v.trim() {
            "center" | "middle" => Align::Center,
            "right" | "end" => Align::Right,
            _ => Align::Left,
        }
    }

    /// How the words in it line up, as CSS inherits it, given how those around it do. (A table's
    /// own place across its room is not its words'.)
    fn lines_up(&self, around: Align) -> Align {
        let said = match self.tag.as_str() {
            "table" => return Align::Left,
            "center" => return Align::Center,
            _ => self.attr("align").map(str::to_ascii_lowercase).or_else(|| self.style("text-align")).unwrap_or_default(),
        };
        match said.trim() {
            "center" | "middle" => Align::Center,
            "right" | "end" => Align::Right,
            "left" | "start" | "justify" => Align::Left,
            _ => around,
        }
    }

    /// Where a table sits: `align`, or auto side margins.
    fn table_align(&self) -> Align {
        let margin = self.style("margin").unwrap_or_default();
        if margin.contains("auto") || self.style("margin-left").is_some_and(|m| m == "auto") {
            return Align::Center;
        }
        self.align()
    }

    /// Whether nothing of it shows: no text but white space (non-breaking too), no picture, no
    /// table, its hidden parts left out (Word's empty `<p><o:p>&nbsp;</o:p></p>`).
    fn shows_nothing(&self, depth: usize) -> bool {
        depth < MAX_DEPTH * 4
            && !matches!(self.tag.as_str(), "img" | "table" | "hr" | "input" | "video" | "iframe")
            && self.kids.iter().all(|k| match k {
                // (The tokenizer has made `&nbsp;` the character it stands for.)
                Kid::Text(t) => t.chars().all(|c| c.is_whitespace() || c == '\u{a0}'),
                Kid::El(n) => n.hidden() || n.shows_nothing(depth + 1),
            })
    }

    /// Whether a table, side-by-side boxes or a box of a set width are somewhere inside.
    fn has_table(&self, depth: usize) -> bool {
        depth < MAX_DEPTH * 4
            && !self.hidden()
            && self.kids.iter().any(|k| match k {
                Kid::El(n) => n.tag == "table" || n.columns().is_some() || n.fixed_width() || n.has_table(depth + 1),
                Kid::Text(_) => false,
            })
    }

    /// A box that sits beside its neighbours: `inline-block`, a table cell, or floated (with
    /// CSS, or a table's `align="left"`, which floats it: Outlook's signatures put the logo and
    /// the name side by side so).
    fn beside(&self) -> bool {
        self.style("display").is_some_and(|d| matches!(d.as_str(), "inline-block" | "table-cell" | "inline-flex" | "inline-table"))
            || self.style("float").is_some_and(|f| f == "left" || f == "right")
            || (matches!(self.tag.as_str(), "table" | "img")
                && self.attr("align").is_some_and(|a| a.eq_ignore_ascii_case("left") || a.eq_ignore_ascii_case("right")))
    }

    /// Boxes laid out side by side with CSS alone (flexbox in a row, a grid, or `inline-block` /
    /// floated / table-cell children), as rows of boxes; `None` when they stack.
    fn columns(&self) -> Option<Vec<Vec<&Node>>> {
        let kids: Vec<&Node> = self.kids.iter().filter_map(|k| if let Kid::El(n) = k { Some(n) } else { None }).filter(|n| !n.hidden()).collect();
        if kids.len() < 2 || matches!(self.tag.as_str(), "table" | "tr" | "tbody" | "thead" | "tfoot" | "ul" | "ol" | "p") {
            return None;
        }
        // Loose text between the boxes means they are inline in a paragraph.
        if self.kids.iter().any(|k| matches!(k, Kid::Text(t) if !t.trim().is_empty())) {
            return None;
        }
        let display = self.style("display").unwrap_or_default();
        if display == "flex" || display == "inline-flex" {
            let dir = self.style("flex-direction").unwrap_or_default();
            // A row that wraps is a row of boxes when one of them is a box (a card, a paragraph);
            // of pictures, words and links alone, it's a line of text, which wraps as such.
            let boxes = !self.wraps() || kids.iter().any(|k| block_tag(&k.tag) || k.beside());
            return (!dir.starts_with("column") && boxes).then(|| vec![kids]);
        }
        if display == "grid" || display == "inline-grid" {
            let template = self.style("grid-template-columns").unwrap_or_default();
            let tracks = if let Some(rest) = template.strip_prefix("repeat(") {
                rest.split(',').next().and_then(|n| n.trim().parse::<usize>().ok()).unwrap_or(1)
            } else {
                template.split_whitespace().count()
            }
            .clamp(1, 12);
            return (tracks > 1).then(|| kids.chunks(tracks).map(<[&Node]>::to_vec).collect());
        }
        kids.iter().all(|k| k.beside()).then(|| vec![kids])
    }

    /// A flexbox row whose boxes go on to more lines when they don't fit (`flex-wrap: wrap`).
    fn wraps(&self) -> bool {
        matches!(self.style("display").as_deref(), Some("flex" | "inline-flex"))
            && self.style("flex-wrap").is_some_and(|w| w.starts_with("wrap"))
            && !self.style("flex-direction").unwrap_or_default().starts_with("column")
    }

    /// Rows (through table sections), each its section, its row element and its cells.
    fn rows(&self) -> Vec<(Option<&Node>, &Node, Vec<&Node>)> {
        let mut out = Vec::new();
        for k in &self.kids {
            let Kid::El(n) = k else { continue };
            match n.tag.as_str() {
                "tr" if !n.hidden() => out.push((
                    None,
                    n,
                    n.kids
                        .iter()
                        .filter_map(|k| if let Kid::El(c) = k { Some(c) } else { None })
                        .filter(|c| matches!(c.tag.as_str(), "td" | "th") && !c.hidden())
                        .collect(),
                )),
                "tbody" | "thead" | "tfoot" => out.extend(n.rows().into_iter().map(|(inner, tr, cells)| (inner.or(Some(n)), tr, cells))),
                _ => {}
            }
        }
        out
    }

    /// How many of its first rows are in its `<thead>`.
    fn head_rows(&self) -> usize {
        let parts = self.kids.iter().filter_map(|k| if let Kid::El(n) = k { Some(n) } else { None });
        parts.filter(|n| matches!(n.tag.as_str(), "thead" | "tbody" | "tfoot" | "tr")).take_while(|n| n.tag == "thead").map(|n| n.rows().len()).sum()
    }

    /// The widths a table's columns are given by its `<col>`s (`<col width="100">`, or in their
    /// style; a `<colgroup>`'s own for its columns when it holds none), one for each column they
    /// span, `None` where none is said: Google Sheets sizes a table so, as Gmail sends it (#393).
    fn column_widths(&self) -> Vec<Option<Width>> {
        /// Columns read at most (a hostile `span`, or thousands of `<col>`s).
        const MOST: usize = 1000;
        let span = |n: &Node| n.attr("span").and_then(|s| s.trim().parse::<usize>().ok()).unwrap_or(1).clamp(1, MOST);
        let mut out = Vec::new();
        let mut add = |n: &Node, width: Option<Width>| {
            let room = MOST.saturating_sub(out.len());
            out.extend(std::iter::repeat_n(width, span(n).min(room)));
        };
        for k in &self.kids {
            let Kid::El(n) = k else { continue };
            match n.tag.as_str() {
                "col" => add(n, n.width()),
                "colgroup" => {
                    let cols: Vec<&Node> =
                        n.kids.iter().filter_map(|k| if let Kid::El(c) = k { Some(c) } else { None }).filter(|c| c.tag == "col").collect();
                    if cols.is_empty() {
                        add(n, n.width());
                    }
                    for c in cols {
                        add(c, c.width().or_else(|| n.width()));
                    }
                }
                _ => {}
            }
        }
        out
    }
}

/// `#rgb`, `#rrggbb`, `rgb(r, g, b)`, or a colour's name: HTML's sixteen (Excel writes a fill of
/// one of them by its name) and a few more, in any case.
fn color(v: &str) -> Option<[u8; 3]> {
    let v = v.trim().trim_end_matches(';');
    if let Some(hex) = v.strip_prefix('#') {
        let n = |s: &str| u8::from_str_radix(s, 16).ok();
        return match hex.len() {
            3 => {
                let c: Vec<u8> = hex.chars().filter_map(|c| c.to_digit(16)).map(|d| u8::try_from(d * 17).unwrap_or(0)).collect();
                Some([*c.first()?, *c.get(1)?, *c.get(2)?])
            }
            6 => Some([n(hex.get(0..2)?)?, n(hex.get(2..4)?)?, n(hex.get(4..6)?)?]),
            _ => None,
        };
    }
    if let Some(args) = v.strip_prefix("rgb(").or_else(|| v.strip_prefix("rgba(")) {
        let parts: Vec<u8> =
            args.trim_end_matches(')').split(',').take(3).filter_map(|p| p.trim().parse::<f32>().ok()).map(|f| f.clamp(0.0, 255.0) as u8).collect();
        return Some([*parts.first()?, *parts.get(1)?, *parts.get(2)?]);
    }
    named_color(&v.to_ascii_lowercase())
}

/// Elements whose content is text taken as it is, not markup.
fn raw_text(tag: &str) -> bool {
    matches!(tag, "style" | "script" | "title" | "textarea" | "xmp" | "noembed" | "noframes" | "iframe")
}

/// Elements that start a block of their own (a heading can't hold them).
fn block_tag(tag: &str) -> bool {
    matches!(
        tag,
        "table"
            | "tr"
            | "td"
            | "th"
            | "tbody"
            | "thead"
            | "tfoot"
            | "div"
            | "p"
            | "ul"
            | "ol"
            | "li"
            | "blockquote"
            | "pre"
            | "center"
            | "section"
            | "article"
            | "header"
            | "footer"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "hr"
            | "form"
            | "dl"
    )
}

impl Node {
    fn has_block_inside(&self, depth: usize) -> bool {
        depth > MAX_DEPTH * 4 || self.kids.iter().any(|k| matches!(k, Kid::El(n) if block_tag(&n.tag) || n.has_block_inside(depth + 1)))
    }

    fn has_picture(&self, depth: usize) -> bool {
        depth < MAX_DEPTH * 4 && self.kids.iter().any(|k| matches!(k, Kid::El(n) if !n.hidden() && (n.tag == "img" || n.has_picture(depth + 1))))
    }

    fn has_text(&self, depth: usize) -> bool {
        depth < MAX_DEPTH * 4
            && self.kids.iter().any(|k| match k {
                Kid::Text(t) => !t.trim().is_empty(),
                Kid::El(n) => n.has_text(depth + 1),
            })
    }

    /// Its size in pixels, when its style or `<font size>` sets one.
    fn font_size(&self) -> Option<f32> {
        self.style("font-size")
            .as_deref()
            .and_then(font_px)
            .or_else(|| (self.tag == "font").then(|| self.attr("size").and_then(font_attr_px)).flatten())
    }

    /// The element no longer floated (its column places it).
    fn unfloated(&self) -> Node {
        let attrs = self
            .attrs
            .iter()
            .filter(|(k, _)| k != "align")
            .map(|(k, v)| {
                if k == "style" {
                    let kept: Vec<&str> = v.split(';').filter(|d| !d.trim().to_ascii_lowercase().starts_with("float")).collect();
                    (k.clone(), kept.join(";"))
                } else {
                    (k.clone(), v.clone())
                }
            })
            .collect();
        Node { tag: self.tag.clone(), attrs, kids: self.kids.iter().map(copy).collect() }
    }
}

/// Markup for a part of the tree (to hand to the text converter).
fn write(k: &Kid, out: &mut String) {
    match k {
        Kid::Text(t) => {
            for c in t.chars() {
                match c {
                    '&' => out.push_str("&amp;"),
                    '<' => out.push_str("&lt;"),
                    '>' => out.push_str("&gt;"),
                    c => out.push(c),
                }
            }
        }
        Kid::El(n) => {
            if n.tag.starts_with('#') {
                for k in &n.kids {
                    write(k, out);
                }
                return;
            }
            out.push('<');
            out.push_str(&n.tag);
            for (k, v) in &n.attrs {
                if !k.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == ':') {
                    continue;
                }
                out.push(' ');
                out.push_str(k);
                out.push_str("=\"");
                out.push_str(&v.replace('&', "&amp;").replace('"', "&quot;"));
                out.push('"');
            }
            out.push('>');
            if !void(&n.tag) {
                for k in &n.kids {
                    match k {
                        // A style sheet or script goes back as it was (escaping would break it).
                        Kid::Text(t) if raw_text(&n.tag) => out.push_str(&t.replace("</", "")),
                        k => write(k, out),
                    }
                }
                out.push_str("</");
                out.push_str(&n.tag);
                out.push('>');
            }
        }
    }
}

/// A shallow copy of a part of the tree (its children too).
fn copy(k: &Kid) -> Kid {
    match k {
        Kid::Text(t) => Kid::Text(t.clone()),
        Kid::El(n) => Kid::El(Node { tag: n.tag.clone(), attrs: n.attrs.clone(), kids: n.kids.iter().map(copy).collect() }),
    }
}

impl Node {
    /// The element without its background, its lines and the room beside it (the cell around it
    /// carries them).
    fn without_background(&self) -> Node {
        let attrs = self
            .attrs
            .iter()
            .filter(|(k, _)| k != "background" && k != "bgcolor")
            .map(|(k, v)| {
                if k != "style" {
                    return (k.clone(), v.clone());
                }
                let kept: Vec<&str> = v
                    .split(';')
                    .filter(|d| {
                        d.split_once(':').is_none_or(|(p, _)| {
                            let p = p.trim().to_ascii_lowercase();
                            !["background", "border", "margin"].iter().any(|b| p.starts_with(b))
                        })
                    })
                    .collect();
                (k.clone(), kept.join(";"))
            })
            .collect();
        Node { tag: self.tag.clone(), attrs, kids: self.kids.iter().map(copy).collect() }
    }

    /// The element without its placement (to draw it inside the box placed over another).
    fn unplaced(&self) -> Node {
        let attrs = self.attrs.iter().filter(|(k, _)| k != "style").cloned().collect();
        Node { tag: self.tag.clone(), attrs, kids: self.kids.iter().map(copy).collect() }
    }
}

/// The layout of an HTML message: empty when it has no columns (the text flows instead).
pub fn html_layout(html: &str) -> Vec<Block> {
    laid_out(html).0
}

fn find<'a>(n: &'a Node, tag: &str, depth: usize) -> Option<&'a Node> {
    if n.tag == tag {
        return Some(n);
    }
    if depth > 8 {
        return None;
    }
    n.kids.iter().find_map(|k| if let Kid::El(e) = k { find(e, tag, depth + 1) } else { None })
}

/// Whether `n` (the tree's root, or its `<html>`) shows something outside `body`, the body that
/// was found: a help desk's lines before the `<html>` of the description it was sent (#389),
/// between its `<head>` and `<body>`, after its `</html>`, or a second body.
fn strays(n: &Node, body: &Node, depth: usize) -> bool {
    depth <= MAX_DEPTH
        && n.kids.iter().any(|k| match k {
            Kid::Text(t) => !t.trim().is_empty(),
            Kid::El(e) if std::ptr::eq(e, body) || e.hidden() => false,
            Kid::El(e) if e.tag == "html" => strays(e, body, depth + 1),
            Kid::El(e) => e.has_text(0) || e.has_picture(0),
        })
}

/// `kids` with the `<html>` and `<body>` elements among them opened: what they hold in their
/// place, everything in the order it comes, as a browser reads it into one body. A body of a set
/// width stays a column of that width.
fn opened(kids: &[Kid], depth: usize) -> Vec<Kid> {
    let mut out = Vec::new();
    for k in kids {
        match k {
            Kid::El(e) if e.tag == "html" && depth < MAX_DEPTH => out.extend(opened(&e.kids, depth + 1)),
            Kid::El(e) if e.tag == "body" && matches!(e.width(), Some(Width::Px(_))) => out.push(Kid::El(column(e))),
            Kid::El(e) if e.tag == "body" => out.extend(e.kids.iter().map(copy)),
            k => out.push(copy(k)),
        }
    }
    out
}

/// A body of a set width as a column of that width, as a box would be.
fn column(body: &Node) -> Node {
    Node { tag: "div".into(), attrs: body.attrs.clone(), kids: body.kids.iter().map(copy).collect() }
}

fn collect_css(n: &Node, out: &mut String, depth: usize) {
    if depth > MAX_DEPTH * 4 || out.len() > 256 * 1024 {
        return;
    }
    if n.tag == "style" {
        out.push_str("<style>");
        for k in &n.kids {
            if let Kid::Text(t) = k {
                out.push_str(&t.replace("</", ""));
            }
        }
        out.push_str("</style>");
        return;
    }
    for k in &n.kids {
        if let Kid::El(e) = k {
            collect_css(e, out, depth + 1);
        }
    }
}

#[cfg(test)]
mod tests;
