// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! HTML laid out as blocks: paragraphs, tables and their columns, colours, background pictures.

use super::*;

mod buttons;
mod room;
use buttons::{button_box, button_cell};
use room::Room;

pub(super) struct Ctx {
    /// The message's `<style>` blocks, given to each piece of text (for colours and hidden parts).
    pub(super) css: String,
    pub(super) cells: usize,
    /// The text colour the boxes around inherit to the text inside (a cell's `color`).
    pub(super) color: Option<String>,
    /// The font they inherit to it: each of [`FONT`] a box around sets, as written.
    pub(super) font: [Option<String>; 4],
    /// How words here line up, as the boxes around set it (`text-align`).
    pub(super) lines_up: Align,
}

/// Boxes with a line down their side deeper than this are read as what they hold: a thread's
/// quotes, each in the one before, leave room for the tables in them.
const MAX_SIDED: usize = MAX_DEPTH - 4;

/// What of a box's font its text inherits (a mailing's template sets 13.5pt on each cell).
const FONT: [&str; 4] = ["font-size", "font-family", "font-weight", "font-style"];

impl Ctx {
    /// What the boxes around set that the text inside inherits, as a style
    /// (`color:#fff;font-size:13.5pt`); empty when they set nothing.
    pub(super) fn inherited(&self) -> String {
        let color = self.color.as_ref().map(|c| ("color", c));
        let font = FONT.iter().zip(&self.font).filter_map(|(p, v)| v.as_ref().map(|v| (*p, v)));
        color.into_iter().chain(font).map(|(p, v)| format!("{p}:{v}")).collect::<Vec<_>>().join(";")
    }
}

/// `f` with the text colour, the font and the place across its line `n` sets, as CSS inherits them.
pub(super) fn inheriting<R>(ctx: &mut Ctx, n: &Node, f: impl FnOnce(&mut Ctx) -> R) -> R {
    let lines_up = n.lines_up(ctx.lines_up);
    let around = std::mem::replace(&mut ctx.lines_up, lines_up);
    let r = in_its_font(ctx, n, f);
    ctx.lines_up = around;
    r
}

/// `f` with what a table's cell inherits: its section's and its row's (a heading's row white on
/// blue), then its own; a `<th>` is bold unless it says its weight, as in a browser.
fn in_its_row<R>(ctx: &mut Ctx, (section, tr, c): (Option<&Node>, &Node, &Node), f: impl FnOnce(&mut Ctx) -> R) -> R {
    let own = |ctx: &mut Ctx| {
        let around = ctx.font.clone();
        if c.tag == "th"
            && let Some(weight) = ctx.font.get_mut(2)
        {
            *weight = Some("bold".into());
        }
        let r = inheriting(ctx, c, f);
        ctx.font = around;
        r
    };
    let row = |ctx: &mut Ctx| inheriting(ctx, tr, own);
    match section {
        Some(s) => inheriting(ctx, s, row),
        None => row(ctx),
    }
}

/// `f` with the text colour and the font `n` sets.
fn in_its_font<R>(ctx: &mut Ctx, n: &Node, f: impl FnOnce(&mut Ctx) -> R) -> R {
    // Only what a colour or a font is written with: it goes back into markup.
    let safe = |v: &String, more: &str| v.len() < 80 && v.chars().all(|ch| ch.is_ascii_alphanumeric() || more.contains(ch));
    let own = n
        .style_as_written("color")
        .or_else(|| (n.tag == "font").then(|| n.attr("color").map(str::to_string)).flatten())
        .filter(|c| safe(c, "#(),. %"));
    let font: Vec<Option<String>> = FONT.iter().map(|p| n.style_as_written(p).filter(|v| !v.is_empty() && safe(v, "#(),. %'-_"))).collect();
    if own.is_none() && font.iter().all(Option::is_none) {
        return f(ctx);
    }
    let saved = (ctx.color.clone(), ctx.font.clone());
    if own.is_some() {
        ctx.color = own;
    }
    for (slot, v) in ctx.font.iter_mut().zip(font) {
        if v.is_some() {
            *slot = v;
        }
    }
    let r = f(ctx);
    (ctx.color, ctx.font) = saved;
    r
}

pub(super) fn blocks(kids: &[Kid], ctx: &mut Ctx, depth: usize) -> Vec<Block> {
    // Runs of boxes side by side among other content, as boxes of columns (only when there are
    // others: a parent of nothing but such boxes lays them out itself), or buttons straight in a
    // cell, whose words ran together in a line.
    let buttons = kids.iter().filter(|k| matches!(k, Kid::El(n) if !n.hidden() && n.button())).count();
    let mixed = kids.iter().any(|k| matches!(k, Kid::El(n) if !n.beside() && !n.hidden()) || matches!(k, Kid::Text(t) if !t.trim().is_empty()));
    if (mixed || buttons > 1)
        && let Some(grouped) = group_beside(kids)
    {
        return blocks_of(&grouped, ctx, depth);
    }
    blocks_of(kids, ctx, depth)
}

/// Whether a colour is seen as a box on a white page.
fn seen_as_a_box(c: [u8; 3]) -> bool {
    c.iter().any(|v| *v < 0xf8)
}

/// Whether any table puts content side by side (or beside an empty cell that sets it in, as a web
/// form's answers under their questions, upstream #419), or a picture behind it, or boxes over it,
/// or draws a border, or a box of colour holds words (a notice's bar), or is a set number of
/// pixels wide (a centred 600-pixel column): a layout worth keeping (otherwise the text flows,
/// the width of the window).
pub(super) fn has_columns(b: &[Block]) -> bool {
    b.iter().any(|b| match b {
        Block::Text(_) => false,
        Block::Table(t) => {
            matches!(t.width, Some(Width::Px(_)))
                || t.background_image.is_some()
                || !t.borders.is_none()
                || t.rows.iter().any(|r| r.len() > 1 && r.iter().any(|c| !c.blocks.is_empty()))
                || t.rows.iter().flatten().any(|c| c.background.or(t.background).is_some_and(seen_as_a_box) && !c.blocks.is_empty())
                || t.rows
                    .iter()
                    .flatten()
                    .any(|c| c.background_image.is_some() || !c.overlays.is_empty() || !c.borders.is_none() || has_columns(&c.blocks))
        }
    })
}

/// The pictures behind boxes in a layout (to be shown, or held back, like the message's others).
pub fn background_pictures(b: &[Block]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |src: &Option<String>, out: &mut Vec<String>| {
        if let Some(s) = src
            && !out.contains(s)
            && out.len() < 200
        {
            out.push(s.clone());
        }
    };
    pub(super) fn walk(b: &[Block], out: &mut Vec<String>, add: &mut dyn FnMut(&Option<String>, &mut Vec<String>), depth: usize) {
        if depth > MAX_DEPTH * 2 {
            return;
        }
        for x in b {
            if let Block::Table(t) = x {
                add(&t.background_image, out);
                for c in t.rows.iter().flatten() {
                    add(&c.background_image, out);
                    walk(&c.blocks, out, add, depth + 1);
                    for o in &c.overlays {
                        walk(&o.blocks, out, add, depth + 1);
                    }
                }
            }
        }
    }
    walk(b, &mut out, &mut add, 0);
    out
}

/// Which of the pictures behind a layout's boxes (`behind`) report back, by the elements of the
/// message (`root`) they're behind, all of them looked at: on a counting service, or behind a box
/// 2 pixels or less across or down, or hidden ([`crate::trackers::tracking_picture`]). They
/// were never asked: a counter's picture loaded with the others as a box's background.
fn tracking_backgrounds(root: &Node, behind: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    // Every element, without recursion (the tree is at most `MAX_NODES` elements).
    let mut todo = vec![root];
    while let Some(n) = todo.pop() {
        if let Some(src) = n.background_image()
            && behind.contains(&src)
            && !out.contains(&src)
            && crate::trackers::tracking_picture(&src, n.attr("width"), n.attr("height"), n.attr("style"))
        {
            out.push(src);
        }
        todo.extend(n.kids.iter().filter_map(|k| if let Kid::El(e) = k { Some(e) } else { None }));
    }
    out
}

/// The layout of an HTML message ([`html_layout`]: empty when it has no columns, the text flowing
/// instead), and the pictures behind its boxes that report back ([`tracking_backgrounds`]).
pub(crate) fn laid_out(html: &str) -> (Vec<Block>, Vec<String>) {
    let lower = html.to_ascii_lowercase();
    if !(lower.contains("<table")
        || lower.contains("flex")
        || lower.contains("grid")
        || lower.contains("inline-block")
        || lower.contains("float")
        || lower.contains("background")
        || lower.contains("absolute")
        || lower.contains("width"))
    {
        return (Vec::new(), Vec::new());
    }
    let html = match html.char_indices().nth(crate::HTML_MAX) {
        Some((i, _)) => html.get(..i).unwrap_or(html),
        None => html,
    };
    // Nested deeper than any mail is: no layout, its words read flat (the layout's time grows
    // with each table nested, as the text converter's does).
    if crate::html::too_deep(html) {
        return (Vec::new(), Vec::new());
    }
    // A table's footer at its end, as in the message's text (`html::footers_last`).
    let html = &*crate::html::footers_last(html);
    let built = std::panic::catch_unwind(|| {
        let root = parse(html);
        let mut css = String::new();
        collect_css(&root, &mut css, 0);
        let mut ctx = Ctx { css, cells: 0, color: None, font: Default::default(), lines_up: Align::Left };
        let body = find(&root, "body", 0).unwrap_or(&root);
        let out = if body.tag == "body" && strays(&root, body, 0) {
            // Words outside the body as well (#389): everything, in the order it comes.
            blocks(&opened(&root.kids, 0), &mut ctx, 0)
        } else if body.tag == "body" && matches!(body.width(), Some(Width::Px(_))) {
            // A body of a set width is a column of that width, as a box would be.
            blocks(&[Kid::El(column(body))], &mut ctx, 0)
        } else {
            blocks(&body.kids, &mut ctx, 0)
        };
        if ctx.cells > MAX_CELLS {
            return (Vec::new(), Vec::new(), false);
        }
        let pixels = tracking_backgrounds(&root, &background_pictures(&out));
        (out, pixels, cells_side_by_side(&root, 0))
    });
    match built {
        Ok((b, pixels, _)) if has_columns(&b) => (b, pixels),
        // A row of several cells, empty ones among them (a web form's answers set in by an empty
        // cell, upstream #419), where the text would draw that table in lines: laid out instead.
        Ok((b, pixels, true)) if !b.is_empty() && drawn_in_lines(html) => (b, pixels),
        _ => (Vec::new(), Vec::new()),
    }
}

/// Whether some table under `n` has a row of several cells, empty or not.
fn cells_side_by_side(n: &Node, depth: usize) -> bool {
    let kids = || n.kids.iter().filter_map(|k| if let Kid::El(e) = k { Some(e) } else { None });
    depth <= MAX_OPEN
        && ((n.tag == "tr" && kids().filter(|k| matches!(k.tag.as_str(), "td" | "th")).count() > 1)
            || kids().any(|k| cells_side_by_side(k, depth + 1)))
}

/// Whether the message's text, flowing, has a table drawn in lines: one with no columns of words,
/// but a row of several cells among its rows.
fn drawn_in_lines(html: &str) -> bool {
    crate::html::html_to_rich_at(html, 2000, true).iter().flatten().any(|s| s.text.contains(['┬', '┴', '┼', '│']))
}

/// Boxes side by side among others (two floated tables in a signature, with a heading above):
/// each run of two or more is put in a box of its own, which lays them out as columns. As in a
/// browser, a table after floated boxes sits beside them too (it ends the run), and nothing
/// shown between them keeps them apart: Outlook's signatures, rewritten by Word on sending,
/// float only the logo's table, and put an empty paragraph before the name's table.
fn group_beside(kids: &[Kid]) -> Option<Vec<Kid>> {
    let is_beside = |k: &Kid| matches!(k, Kid::El(n) if n.beside() && !n.hidden());
    let blank = |k: &Kid| match k {
        Kid::Text(t) => t.trim().is_empty(),
        Kid::El(n) => n.hidden() || n.shows_nothing(0),
    };
    let mut out = Vec::new();
    let mut grouped = false;
    let mut i = 0;
    while let Some(k) = kids.get(i) {
        if is_beside(k) {
            // The run: boxes beside each other, with only white space between them.
            let mut run = vec![copy(k)];
            // A space between two of them, which parts boxes in a line of text.
            let mut space = false;
            let mut line = true;
            let mut j = i + 1;
            let mut end = i + 1;
            while let Some(next) = kids.get(j) {
                if is_beside(next) {
                    if std::mem::take(&mut space) {
                        run.push(Kid::Text(" ".into()));
                    }
                    run.push(copy(next));
                    end = j + 1;
                } else if matches!(next, Kid::El(n) if n.tag == "table" && !n.hidden()) {
                    // A table beside the floats before it, taking the rest of the width.
                    run.push(copy(next));
                    end = j + 1;
                    line = false;
                    break;
                } else if !blank(next) {
                    break;
                } else {
                    space |= matches!(next, Kid::Text(_));
                }
                j += 1;
            }
            if run.iter().filter(|k| matches!(k, Kid::El(_))).count() >= 2 {
                // A row of its own: boxes in a line, as they are; with a table after them, a
                // flexbox, read as columns whatever its boxes are. Never grouped again (its
                // columns are read, not its children).
                let row = if line { Vec::new() } else { vec![("style".to_string(), "display:flex".to_string())] };
                out.push(Kid::El(Node { tag: "div".into(), attrs: row, kids: run }));
                grouped = true;
                i = end;
                continue;
            }
        }
        out.push(copy(k));
        i += 1;
    }
    grouped.then_some(out)
}

/// A table without what's only there to space it: the rows of nothing, and the columns of nothing
/// (a layout's gutters). An empty cell in a column that shows something elsewhere holds its place,
/// or the cells after it slide under the wrong headings and its row stops lining up. A cell across
/// several columns says nothing about any one of them.
fn without_spacers(rows: Vec<Vec<Cell>>) -> Vec<Vec<Cell>> {
    let blank = |c: &Cell| c.blocks.is_empty() && c.background.is_none() && c.background_image.is_none() && c.borders.is_none();
    let span = |c: &Cell| usize::from(c.span.max(1));
    let mut shown = std::collections::BTreeSet::new();
    for row in &rows {
        let mut col = 0usize;
        for c in row {
            if span(c) == 1 && !blank(c) {
                shown.insert(col);
            }
            col = col.saturating_add(span(c));
        }
    }
    rows.into_iter()
        .filter(|row| !row.iter().all(blank))
        .map(|row| {
            let mut col = 0usize;
            row.into_iter()
                .filter(|c| {
                    let start = col;
                    col = col.saturating_add(span(c));
                    !blank(c) || shown.range(start..col).next().is_some()
                })
                .collect()
        })
        .collect()
}

/// Whether markup starts with a line break: a `<br>` with neither a word nor a picture before it.
fn starts_with_a_break(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    let Some(at) =
        lower.match_indices("<br").map(|(i, _)| i).find(|i| lower.get(i + 3..).is_some_and(|r| r.starts_with(['>', '/', ' ', '\t', '\r', '\n'])))
    else {
        return false;
    };
    let before = lower.get(..at).unwrap_or("");
    let mut in_tag = false;
    let words = before.chars().any(|c| match c {
        '<' => {
            in_tag = true;
            false
        }
        '>' => {
            in_tag = false;
            false
        }
        c => !in_tag && !c.is_whitespace(),
    });
    !words && !before.contains("<img")
}

fn blocks_of(kids: &[Kid], ctx: &mut Ctx, depth: usize) -> Vec<Block> {
    let mut out = Vec::new();
    let mut pending = String::new();
    let mut room = Room::default();
    // `between`: a box comes next (line breaks alone before it are room between two boxes).
    let flush = |pending: &mut String, room: &mut Room, out: &mut Vec<Block>, ctx: &Ctx, between: bool| {
        if pending.chars().any(|c| !c.is_whitespace()) || pending.contains("<img") {
            let style = ctx.inherited();
            let rich = if style.is_empty() {
                crate::html_to_rich(&format!("{}{}", ctx.css, pending))
            } else {
                crate::html_to_rich(&format!("{}<div style=\"{style}\">{}</div>", ctx.css, pending))
            };
            if !rich.is_empty() {
                // A line break before its first words: the empty line a browser leaves there
                // (the converter drops a text's leading empty lines).
                let mut rich = rich;
                if starts_with_a_break(pending) {
                    rich.insert(0, Vec::new());
                }
                // Empty paragraphs before its words and after them, where a browser shows them:
                // after a box or at a cell's top, before a box or at a cell's bottom (`room`).
                room.around(&mut rich, depth > 0 || !out.is_empty(), depth > 0 || between);
                out.push(Block::Text(rich));
            } else if between && !out.is_empty() && (pending.contains("<br") || room.alone() > 0) {
                // Line breaks or empty paragraphs alone between two boxes: the empty lines a
                // browser leaves there (not those that end a cell, or make a spacer of one).
                let n = (pending.matches("<br").count() + room.alone()).clamp(1, 4);
                out.push(Block::Text(vec![Vec::new(); n]));
            }
        }
        pending.clear();
        *room = Room::default();
    };
    // Which parts are a line of their own: between nothing or blocks (a paragraph, a line
    // break), not among words.
    let shown: Vec<usize> = kids.iter().enumerate().filter(|(_, k)| shows(k)).map(|(i, _)| i).collect();
    let apart = |at: Option<&usize>| match at.and_then(|i| kids.get(*i)) {
        None => true,
        Some(Kid::El(n)) => block_tag(&n.tag) || n.tag == "br",
        Some(Kid::Text(_)) => false,
    };
    let mut own_line = vec![false; kids.len()];
    for (at, i) in shown.iter().enumerate() {
        if let Some(slot) = own_line.get_mut(*i) {
            *slot = apart(at.checked_sub(1).and_then(|a| shown.get(a))) && apart(shown.get(at + 1));
        }
    }
    for (i, k) in kids.iter().enumerate() {
        match k {
            Kid::El(n) if n.hidden() => {}
            Kid::El(n) if n.tag == "table" && depth < MAX_DEPTH => {
                flush(&mut pending, &mut room, &mut out, ctx, true);
                // Its `border="1"`: a border around it, and one around each cell; its
                // `cellpadding`: its cells' padding. Their own styles win over both.
                let (table_border, cell_border) = n.border_attr();
                let cellpadding = n.cellpadding();
                let head = n.head_rows();
                let mut rows: Vec<Vec<(Cell, usize)>> = inheriting(ctx, n, |ctx| {
                    n.rows()
                        .into_iter()
                        .enumerate()
                        .map(|(at, (section, tr, row))| {
                            let heading = at < head || row.iter().all(|c| c.tag == "th");
                            // A row's colour (`<tr bgcolor>`, a striped row's class) is its cells'.
                            let row_bg = tr.background().or_else(|| section.and_then(Node::background));
                            row.into_iter()
                                .map(|c| {
                                    ctx.cells += 1;
                                    let width = c.width();
                                    let cell = Cell {
                                        blocks: if ctx.cells > MAX_CELLS {
                                            Vec::new()
                                        } else {
                                            in_its_row(ctx, (section, tr, c), |ctx| blocks(&c.kids, ctx, depth + 1))
                                        },
                                        width,
                                        background: c.background().or(row_bg),
                                        align: c.align(),
                                        span: c.attr("colspan").and_then(|s| s.trim().parse::<u16>().ok()).unwrap_or(1).clamp(1, 50),
                                        background_image: c.background_image(),
                                        overlays: Vec::new(),
                                        // A cell of one picture of a set width (a business card's
                                        // photo, upstream issue #11): as wide as the picture, as a
                                        // browser fits the column to it, rather than half the table.
                                        fit: width.is_none().then(|| c.picture_width(depth)).flatten(),
                                        borders: c.borders(cell_border),
                                        radius: c.radius(),
                                        padding: c.padding(cellpadding),
                                        valign: c.valign(Some(tr)),
                                        nowrap: c.attr("nowrap").is_some()
                                            || c.style("white-space").is_some_and(|v| v.trim().eq_ignore_ascii_case("nowrap")),
                                        // A table's cell keeps no margins, as in a browser.
                                        beside: [0, 0],
                                        heading,
                                    };
                                    (cell, row_spans::rows_spanned(c.attr("rowspan")))
                                })
                                .collect::<Vec<(Cell, usize)>>()
                        })
                        .collect()
                });
                // The widths its `<col>`s give its columns: the first row's cells', where they set
                // none (a width in one row is its column's). Google Sheets' (sent from Gmail) sets
                // them there alone, its columns shrunk to their words (#393).
                let cols = n.column_widths();
                if let Some(first) = rows.first_mut() {
                    let mut at = 0usize;
                    for (c, _) in first.iter_mut() {
                        let span = usize::from(c.span.max(1));
                        if span == 1 && c.width.is_none() {
                            c.width = cols.get(at).copied().flatten();
                        }
                        at = at.saturating_add(span);
                    }
                }
                // A cell spanning rows beside them, as a browser lays it out.
                let rows = row_spans::fold(rows, Some(n.cell_spacing()));
                let mut rows = without_spacers(rows);
                // Borders collapsed: one line where two cells meet, as a browser draws them.
                if n.collapses() {
                    super::collapse::share_lines(&mut rows);
                }
                if rows.is_empty() {
                    continue;
                }
                out.push(Block::Table(Table {
                    rows,
                    width: n.width(),
                    align: n.table_align(),
                    background: n.background(),
                    background_image: n.background_image(),
                    borders: n.borders(table_border),
                    radius: n.radius(),
                    spacing: Some(n.cell_spacing()),
                    wrap: false,
                    beside: [0, 0],
                    fit: false,
                    joined: false,
                }));
            }
            // A box with others placed over it: its content, and theirs on top.
            Kid::El(n) if depth < MAX_DEPTH && n.has_overlays() => {
                flush(&mut pending, &mut room, &mut out, ctx, true);
                let (placed, base): (Vec<&Kid>, Vec<&Kid>) = n.kids.iter().partition(|k| matches!(k, Kid::El(c) if c.placed()));
                let base: Vec<Kid> = base.into_iter().map(copy).collect();
                let overlays: Vec<Overlay> = inheriting(ctx, n, |ctx| {
                    placed
                        .into_iter()
                        .filter_map(|k| if let Kid::El(c) = k { Some(c) } else { None })
                        .filter(|c| !c.hidden())
                        .take(MAX_OVERLAYS)
                        .map(|c| {
                            let (x, y, from_right, from_bottom) = c.overlay_at();
                            // Its content: its children, or the element itself (a picture).
                            let content = inheriting(ctx, c, |ctx| {
                                if c.kids.is_empty() { blocks(&[Kid::El(c.unplaced())], ctx, depth + 1) } else { blocks(&c.kids, ctx, depth + 1) }
                            });
                            Overlay { x, y, from_right, from_bottom, width: c.width(), background: c.background(), blocks: content }
                        })
                        .filter(|o| !o.blocks.is_empty() || o.background.is_some())
                        .collect()
                });
                ctx.cells += 1;
                let cell = Cell {
                    blocks: inheriting(ctx, n, |ctx| blocks(&base, ctx, depth + 1)),
                    background: n.background(),
                    background_image: n.background_image(),
                    align: n.align(),
                    span: 1,
                    overlays,
                    padding: n.padding(None),
                    borders: n.borders(None),
                    radius: n.radius(),
                    ..Default::default()
                };
                let beside = n.side_margins();
                out.push(Block::Table(Table { rows: vec![vec![cell]], width: n.width(), align: n.table_align(), beside, ..Default::default() }));
            }
            // A box with a picture behind it (a banner): one cell that carries it.
            Kid::El(n) if depth < MAX_DEPTH && !matches!(n.tag.as_str(), "img" | "td" | "th" | "tr") && n.background_image().is_some() => {
                flush(&mut pending, &mut room, &mut out, ctx, true);
                ctx.cells += 1;
                // Its content is the box itself without the picture, so columns in it stay columns.
                let cell = Cell {
                    blocks: inheriting(ctx, n, |ctx| blocks(&[Kid::El(n.without_background())], ctx, depth + 1)),
                    background: n.background(),
                    background_image: n.background_image(),
                    align: n.align(),
                    span: 1,
                    padding: n.padding(None),
                    borders: n.borders(None),
                    radius: n.radius(),
                    ..Default::default()
                };
                let beside = n.side_margins();
                out.push(Block::Table(Table { rows: vec![vec![cell]], width: n.width(), align: n.table_align(), beside, ..Default::default() }));
            }
            // Boxes side by side with CSS: a table of one row per line of boxes.
            Kid::El(n) if depth < MAX_DEPTH && n.columns().is_some() => {
                flush(&mut pending, &mut room, &mut out, ctx, true);
                // As wide as what it holds, unless its boxes ask for the room there is.
                let size = ctx.font.first().and_then(|f| f.as_deref()).and_then(font_px).unwrap_or(16.0);
                let fitted = n.fitted(ctx.lines_up, size);
                let beside = |i: usize, c: &Node| fitted.as_ref().map_or(c.side_margins(), |f| f.beside(i, c.side_margins()));
                let rows: Vec<Vec<Cell>> = inheriting(ctx, n, |ctx| {
                    n.columns()
                        .unwrap_or_default()
                        .into_iter()
                        .map(|row| {
                            row.into_iter()
                                .enumerate()
                                .map(|(i, c)| {
                                    ctx.cells += 1;
                                    // Buttons side by side: each its box, its words still a link.
                                    if c.button() && ctx.cells <= MAX_CELLS {
                                        let (cell, width) = button_cell(c, ctx, depth);
                                        return Cell { width, beside: beside(i, c), ..cell };
                                    }
                                    // A box's own content (its children when it has them, else itself; a
                                    // floated table is a table in its column).
                                    let content = if c.tag == "table" {
                                        blocks(&[copy(&Kid::El(c.unfloated()))], ctx, depth + 1)
                                    } else if c.kids.is_empty() {
                                        vec![]
                                    } else if c.tag == "a" {
                                        // A link's words stay one.
                                        blocks(&[Kid::El(c.unboxed())], ctx, depth + 1)
                                    } else {
                                        inheriting(ctx, c, |ctx| blocks(&c.kids, ctx, depth + 1))
                                    };
                                    let width = c.width();
                                    // (A table in a column draws its own edges and padding.)
                                    let own = c.tag != "table";
                                    Cell {
                                        blocks: if ctx.cells > MAX_CELLS { Vec::new() } else { content },
                                        width,
                                        background: c.background(),
                                        align: c.align(),
                                        span: 1,
                                        background_image: c.background_image(),
                                        overlays: Vec::new(),
                                        // A floated box as wide as its picture (a signature's logo).
                                        fit: width.is_none().then(|| c.picture_width(depth)).flatten().filter(|_| c.beside()),
                                        borders: if own { c.borders(None) } else { Edges::default() },
                                        radius: if own { c.radius() } else { 0 },
                                        padding: if own { c.padding(None) } else { None },
                                        valign: VAlign::Top,
                                        nowrap: false,
                                        beside: beside(i, c),
                                        heading: false,
                                    }
                                })
                                .filter(|c| !c.blocks.is_empty() || c.background.is_some() || c.background_image.is_some())
                                .collect::<Vec<Cell>>()
                        })
                        .filter(|r| !r.is_empty())
                        .collect()
                });
                if !rows.is_empty() {
                    out.push(Block::Table(Table {
                        rows,
                        width: n.width(),
                        align: fitted.as_ref().map_or_else(|| n.table_align(), |f| f.align),
                        background: n.background(),
                        background_image: n.background_image(),
                        borders: n.borders(None),
                        radius: n.radius(),
                        spacing: None,
                        wrap: n.wraps(),
                        beside: n.side_margins(),
                        fit: fitted.is_some(),
                        joined: false,
                    }));
                }
            }
            // A box of words on a line of its own (a newsletter's button): a box as wide as its
            // words, as a browser draws an `inline-block`; among words, it's one of them.
            Kid::El(n) if depth < MAX_DEPTH && own_line.get(i).copied().unwrap_or(false) && n.button() => {
                flush(&mut pending, &mut room, &mut out, ctx, true);
                ctx.cells += 1;
                out.push(button_box(n, ctx, depth));
            }
            // A box with a line down its side in a table's cell (a signature's phone numbers, the
            // rule between them and the logo, upstream #445): a box of its own, as wide as the
            // cell unless it says otherwise, the room beside it outside its line. Its line wasn't
            // drawn. In a cell only: outside one, Outlook and Gmail put such a box around each
            // message quoted, which flows as text.
            Kid::El(n) if depth > 0 && depth <= MAX_SIDED && n.lined_at_a_side() && (n.has_text(0) || n.has_picture(0)) => {
                flush(&mut pending, &mut room, &mut out, ctx, true);
                ctx.cells += 1;
                let align = n.lines_up(ctx.lines_up);
                let inner = inheriting(ctx, n, |ctx| blocks(&n.kids, ctx, depth + 1));
                if !inner.is_empty() {
                    let shrinks = n.style("display").is_some_and(|d| d == "inline-block");
                    let cell = Cell {
                        blocks: inner,
                        align,
                        background: n.background(),
                        span: 1,
                        borders: n.borders(None),
                        radius: n.radius(),
                        padding: n.padding(None),
                        ..Default::default()
                    };
                    out.push(Block::Table(Table {
                        rows: vec![vec![cell]],
                        width: n.width().or((!shrinks).then_some(Width::Percent(100))),
                        align: n.table_align(),
                        beside: n.side_margins(),
                        ..Default::default()
                    }));
                }
            }
            // Pictures, or text, centred in a block of their own (a report's charts, a title
            // `text-align: center` in a newsletter's column, upstream issue #41): a centred cell.
            // Laid-out mail only: text that flows has no alignment of its own.
            Kid::El(n)
                if depth < MAX_DEPTH
                    && matches!(n.tag.as_str(), "div" | "p" | "center")
                    && (n.tag == "center" || n.align() == Align::Center)
                    && (n.has_picture(0) || (depth > 0 && n.has_text(0)))
                    && (!n.has_block_inside(0) || n.holds_a_title()) =>
            {
                flush(&mut pending, &mut room, &mut out, ctx, true);
                ctx.cells += 1;
                let inner = inheriting(ctx, n, |ctx| blocks(&n.kids, ctx, depth + 1));
                if !inner.is_empty() {
                    out.push(Block::Table(Table {
                        rows: vec![vec![Cell { blocks: inner, align: Align::Center, background: n.background(), span: 1, ..Default::default() }]],
                        align: Align::Center,
                        beside: n.side_margins(),
                        ..Default::default()
                    }));
                }
            }
            // A column of a set width (`max-width: 600px; margin: 0 auto`): a one-cell table that
            // wide, so it isn't stretched across the window (upstream issue #10).
            Kid::El(n) if depth < MAX_DEPTH && n.fixed_width() && (n.has_text(0) || n.has_picture(0)) => {
                flush(&mut pending, &mut room, &mut out, ctx, true);
                ctx.cells += 1;
                let inner = inheriting(ctx, n, |ctx| blocks(&n.kids, ctx, depth + 1));
                if !inner.is_empty() {
                    let align = if n.tag == "center" { Align::Center } else { n.table_align() };
                    out.push(Block::Table(Table {
                        rows: vec![vec![Cell {
                            blocks: inner,
                            align: n.align(),
                            background: n.background(),
                            span: 1,
                            padding: n.padding(None),
                            borders: n.borders(None),
                            radius: n.radius(),
                            ..Default::default()
                        }]],
                        width: n.width(),
                        align,
                        beside: n.side_margins(),
                        ..Default::default()
                    }));
                }
            }
            // A wrapper around tables (`<div>`, `<center>`): its parts in turn.
            Kid::El(n) if depth < MAX_DEPTH && n.has_table(0) => {
                flush(&mut pending, &mut room, &mut out, ctx, true);
                let inner = inheriting(ctx, n, |ctx| blocks(&n.kids, ctx, depth));
                if n.tag == "center" || n.align() == Align::Center {
                    // Centred: as a one-cell table that sits in the middle.
                    out.push(Block::Table(Table {
                        rows: vec![vec![Cell { blocks: inner, align: Align::Center, span: 1, ..Default::default() }]],
                        width: n.width(),
                        align: Align::Center,
                        background: n.background(),
                        ..Default::default()
                    }));
                } else {
                    out.extend(inner);
                }
            }
            k => {
                room.saw(k);
                write(k, &mut pending);
            }
        }
    }
    flush(&mut pending, &mut room, &mut out, ctx, false);
    out
}

impl Node {
    /// A box (not a quote) with a line down its left or its right.
    fn lined_at_a_side(&self) -> bool {
        matches!(self.tag.as_str(), "div" | "center" | "section" | "article" | "main" | "header" | "footer") && {
            let lines = self.borders(None);
            lines.left.is_some() || lines.right.is_some()
        }
    }
}

/// Whether a part of a box shows something: words, an element not hidden nor empty, or a line
/// break (which parts the words around it).
fn shows(k: &Kid) -> bool {
    match k {
        Kid::Text(t) => !t.trim().is_empty(),
        Kid::El(n) => n.tag == "br" || (!n.hidden() && !n.shows_nothing(0)),
    }
}

#[cfg(test)]
mod tests;
