// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A table's columns sized as a browser sizes them (CSS's automatic table layout): each column's
//! least width (its longest word, its line when it isn't to wrap) and the most it asks (its widest
//! line, or the width its cells set, the widest of them, CSS's `width` being the content's, its
//! padding added), cells across several columns spread over them; then the table's width shared
//! out from the least toward the most, the columns that set a width first, the room left over to
//! those that set none. The work is bounded: the first [`SIZED_BY`] rows, [`MAX_COLUMNS`] columns.

use super::*;

/// Most columns a table is read with.
pub(super) const MAX_COLUMNS: usize = 64;
/// The rows a table of figures is sized by (a report of thousands, by its first ones).
const SIZED_BY: usize = 60;
/// A few pixels to spare beyond a text's measured width: a word short of one is cut in two.
const SPARE: f32 = 6.0;

/// A column as a browser measures it, padding added: the least it can be, the most it asks, and
/// whether a cell sets its width (CSS's constrained column, given its width before the others
/// grow).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Column {
    pub(super) least: f32,
    pub(super) most: f32,
    pub(super) set: bool,
}

/// What a column of a table asks for: a width, as written, and past it the room the cell that
/// sets it keeps beside it (upstream #445), which the column's cells in the other rows leave too.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ColumnAsks {
    pub(super) width: mime::layout::Width,
    pub(super) beside: f32,
}

impl ColumnAsks {
    /// `px` pixels in all.
    pub(super) fn px(px: u32) -> Self {
        Self { width: mime::layout::Width::Px(px), beside: 0.0 }
    }
}

/// The width each column of a table asks for: the first cell of one column that sets one, in any
/// row (HTML sizes a whole column so; only the first row set it in a report whose other rows then
/// lined up elsewhere).
pub(super) fn column_widths(rows: &[Vec<mime::layout::Cell>]) -> Vec<Option<ColumnAsks>> {
    let mut out: Vec<Option<ColumnAsks>> = Vec::new();
    for row in rows {
        let mut col = 0usize;
        for c in row {
            let span = usize::from(c.span.max(1));
            if span == 1 && col < MAX_COLUMNS {
                if out.len() <= col {
                    out.resize(col + 1, None);
                }
                if let (Some(slot), Some(w)) = (out.get_mut(col), c.width)
                    && slot.is_none()
                {
                    *slot = Some(ColumnAsks { width: w, beside: both_beside(c.beside, 1.0) });
                }
            }
            col = col.saturating_add(span);
        }
    }
    out
}

/// What a table is measured as ([`measured_columns`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// A table of figures: four columns or more, text in every cell that holds something (centred
    /// or not), no width set as a share.
    Figures,
    /// A line of boxes laid out with CSS, however many: a box that sets its width is as wide,
    /// whatever it holds, and one of a picture of a known width as wide as that.
    Boxes,
    /// A few columns of values, text in every cell: a share of the table a cell sets is left out,
    /// there being too little to share.
    Values,
}

/// The columns of a table of this `kind`, measured as a browser measures them ([`Column`]);
/// `None` for any other table (a layout's), whose columns share its width as before.
pub(super) fn measured_columns(ui: &Ui, table: &mime::layout::Table, zoom: f32, kind: Kind) -> Option<Vec<Column>> {
    use mime::layout::Width;
    let columns = table.rows.iter().map(|r| r.iter().map(|c| usize::from(c.span.max(1))).sum::<usize>()).max()?;
    let counts = match kind {
        Kind::Figures => 4..=MAX_COLUMNS,
        Kind::Boxes => 1..=MAX_COLUMNS,
        Kind::Values => 2..=3,
    };
    if !counts.contains(&columns) {
        return None;
    }
    // Per column: the least, the widest line, the widest width set.
    let mut measured = vec![(0.0f32, 0.0f32, None::<f32>); columns];
    // Cells across several columns: their first column, how many, their least and most.
    let mut across: Vec<(usize, usize, f32, f32)> = Vec::new();
    for row in table.rows.iter().take(SIZED_BY) {
        let mut col = 0usize;
        for c in row {
            if c.background_image.is_some() || !c.overlays.is_empty() {
                return None;
            }
            let span = usize::from(c.span.max(1));
            // (With the room it keeps beside it, which its column is wider by.)
            let pad = padding_of(c).sum().x + both_beside(c.beside, zoom);
            // The width it sets is its content's, as CSS's `width` is: its padding is added.
            let set = match c.width {
                Some(Width::Px(px)) => Some(px as f32 * zoom + pad),
                Some(Width::Percent(_)) if kind != Kind::Values => return None,
                Some(Width::Percent(_)) | None => None,
            };
            // Its text's least and widest (a cell not to wrap can't be narrower than its line).
            let text = if c.blocks.is_empty() {
                Some((0.0, 0.0))
            } else {
                text_widths(ui, &c.blocks, zoom, 0).map(|(word, line)| (if c.nowrap { line } else { word } + pad + SPARE, line + pad + SPARE))
            };
            let text = text.or_else(|| {
                let sized = set.or_else(|| c.fit.map(|f| f as f32 * zoom + pad)).filter(|_| kind == Kind::Boxes);
                sized.map(|w| (w, w))
            });
            if span == 1 {
                // A picture or a table of its own in a cell: not a table of figures.
                let (lo, hi) = text?;
                if let Some((least, line, width)) = measured.get_mut(col) {
                    (*least, *line) = (least.max(lo), line.max(hi));
                    *width = match (*width, set) {
                        (Some(a), Some(b)) => Some(a.max(b)),
                        (a, b) => a.or(b),
                    };
                }
            } else if let Some((lo, hi)) = text
                && col < columns
            {
                // The most it asks: the width it sets, else its line.
                across.push((col, span.min(columns - col), lo, set.map_or(hi, |s| s.max(lo))));
            }
            col = col.saturating_add(span);
        }
    }
    let floor = f32::from(PAD) * 2.0;
    let mut out: Vec<Column> = measured
        .into_iter()
        .map(|(least, line, width)| match width {
            // A column whose cells set a width asks for the widest, widened to what its text can't
            // do without (its longest word, its line when it doesn't wrap), as a browser widens one.
            Some(w) => Column { least, most: w.max(least), set: true },
            None => Column { least: least.max(floor), most: line.max(least).max(floor), set: false },
        })
        .collect();
    // Cells across several columns, the narrowest spans first: what the columns they cross lack
    // of their least or their most, spread over them as those ask.
    across.sort_by_key(|(_, span, ..)| *span);
    for (first, span, lo, hi) in across {
        let Some(cols) = out.get_mut(first..first + span) else { continue };
        spread(cols, lo, |c| &mut c.least);
        spread(cols, hi, |c| &mut c.most);
        for c in cols.iter_mut() {
            c.most = c.most.max(c.least);
        }
    }
    Some(out)
}

/// What `cols` lack of `want` together, by `part` of each (their least or their most), added to
/// them in proportion to the most each asks (alike when they ask nothing).
fn spread(cols: &mut [Column], want: f32, part: impl Fn(&mut Column) -> &mut f32) {
    let have: f32 = cols.iter_mut().map(|c| *part(c)).sum();
    if want <= have || cols.is_empty() {
        return;
    }
    let asked: f32 = cols.iter().map(|c| c.most).sum();
    let n = cols.len() as f32;
    for c in cols.iter_mut() {
        let share = if asked > 0.0 { c.most / asked } else { 1.0 / n };
        *part(c) += (want - have) * share;
    }
}

/// The columns of a table of values whose two or three would go one under the other in `width`,
/// as a page's columns do: rows of two cells or more, one under another, with words alone in
/// them. Side by side they mean something, one under the other nothing. `None` for any other
/// table, and when there's room for them.
pub(super) fn squeezed_values(ui: &Ui, table: &mime::layout::Table, zoom: f32, width: f32) -> Option<Vec<Column>> {
    use mime::layout::Width;
    if table.rows.len() < 2 || table.rows.iter().any(|r| r.len() < 2) {
        return None;
    }
    let tight = |row: &Vec<mime::layout::Cell>| {
        let set: f32 = row.iter().filter_map(|c| if let Some(Width::Px(px)) = c.width { Some(px as f32 * zoom) } else { None }).sum();
        row.len() as f32 * MIN_COLUMN > width || set > width
    };
    if !table.rows.iter().any(tight) {
        return None;
    }
    measured_columns(ui, table, zoom, Kind::Values)
}

/// The most a table of `cols` asks.
pub(super) fn most(cols: &[Column]) -> f32 {
    cols.iter().map(|c| c.most).sum()
}

/// The width a table of `cols` is: the width it sets (`room`), else the pane's (`width`) held
/// between its columns' least and most; never less than its columns' least.
pub(super) fn table_width(cols: &[Column], room: Option<f32>, width: f32) -> f32 {
    let (least, most) = cols.iter().fold((0.0f32, 0.0f32), |(a, b), c| (a + c.least, b + c.most));
    match room {
        Some(r) => r.max(least),
        None => width.min(most).max(least),
    }
}

/// The widths a browser gives `cols` in a table `target` wide: from each column's least (where the
/// table can be no narrower), first the columns that set a width grow to it, then all to the most
/// they ask, each pair of steps in proportion; past the most, the room left goes to the columns
/// that set no width, in proportion to what they ask (to all when every one sets its width).
pub(super) fn share(cols: &[Column], target: f32) -> Vec<f32> {
    let least: Vec<f32> = cols.iter().map(|c| c.least).collect();
    let set: Vec<f32> = cols.iter().map(|c| if c.set { c.most } else { c.least }).collect();
    let most: Vec<f32> = cols.iter().map(|c| c.most).collect();
    let sum = |v: &[f32]| v.iter().sum::<f32>();
    let between = |from: &[f32], to: &[f32]| -> Vec<f32> {
        let (a, b) = (sum(from), sum(to));
        let k = if b > a { ((target - a) / (b - a)).clamp(0.0, 1.0) } else { 1.0 };
        from.iter().zip(to).map(|(x, y)| x + (y - x) * k).collect()
    };
    if target <= sum(&least) {
        return least;
    }
    if target <= sum(&set) {
        return between(&least, &set);
    }
    if target <= sum(&most) {
        return between(&set, &most);
    }
    let extra = target - sum(&most);
    let free: f32 = cols.iter().filter(|c| !c.set).map(|c| c.most).sum();
    let all = sum(&most);
    let n = cols.len().max(1) as f32;
    cols.iter()
        .map(|c| {
            let share = if free > 0.0 {
                if c.set { 0.0 } else { c.most / free }
            } else if all > 0.0 {
                c.most / all
            } else {
                1.0 / n
            };
            c.most + extra * share
        })
        .collect()
}

/// A cell's text: the width of its longest word and of its widest line, looking through the
/// one-cell boxes a centred paragraph is laid out as (their padding added); `None` for anything
/// else (a picture, a table of its own).
fn text_widths(ui: &Ui, blocks: &[mime::layout::Block], zoom: f32, depth: u8) -> Option<(f32, f32)> {
    let mut out = (0.0f32, 0.0f32);
    for b in blocks {
        let (lo, hi) = match b {
            mime::layout::Block::Text(_) => {
                let one = std::slice::from_ref(b);
                (longest_word(ui, one, zoom)?, natural_width(ui, one, zoom)?)
            }
            mime::layout::Block::Table(t) => {
                let [row] = t.rows.as_slice() else { return None };
                let [c] = row.as_slice() else { return None };
                if depth >= 3
                    || !matches!(t.width, None | Some(mime::layout::Width::Percent(100)))
                    || c.width.is_some()
                    || t.background_image.is_some()
                    || c.background_image.is_some()
                    || !c.overlays.is_empty()
                {
                    return None;
                }
                let (lo, hi) = text_widths(ui, &c.blocks, zoom, depth + 1)?;
                let pad = padding_of(c).sum().x + both_beside(t.beside, zoom) + both_beside(c.beside, zoom);
                (lo + pad, hi + pad)
            }
        };
        out = (out.0.max(lo), out.1.max(hi));
    }
    Some(out)
}

/// How wide formatted text's longest word is (what it can't be narrower than, wrapped); `None`
/// for anything but text.
fn longest_word(ui: &Ui, blocks: &[mime::layout::Block], zoom: f32) -> Option<f32> {
    let faces = crate::look::typefaces::loaded(ui.ctx());
    let mut widest: f32 = 0.0;
    for b in blocks {
        let mime::layout::Block::Text(lines) = b else { return None };
        for sp in lines.iter().flatten() {
            // The longest few by letters, measured (`CPU` is wider than `(%)`).
            let mut words: Vec<&str> = sp.text.split_whitespace().collect();
            words.sort_by_key(|w| std::cmp::Reverse(w.chars().count()));
            for word in words.into_iter().take(3) {
                let w = ui.fonts_mut(|f| f.layout_no_wrap(word.to_string(), span_font_in(sp, &faces, zoom), Color32::WHITE).size().x);
                widest = widest.max(w);
            }
        }
    }
    Some(widest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn col(least: f32, most: f32, set: bool) -> Column {
        Column { least, most, set }
    }

    /// The steps a browser takes: the least, then the set columns to their width, then all to
    /// their most, then the room left to the columns that set none.
    #[test]
    fn a_tables_width_is_shared_as_a_browser_shares_it() {
        let cols = [col(50.0, 130.0, true), col(40.0, 300.0, false), col(60.0, 90.0, true)];
        let close = |a: &[f32], b: &[f32]| a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.01);
        assert!(close(&share(&cols, 100.0), &[50.0, 40.0, 60.0]), "no narrower than the least");
        // Half way from the least (150) to the set columns' widths (260).
        assert!(close(&share(&cols, 205.0), &[90.0, 40.0, 75.0]), "{:?}", share(&cols, 205.0));
        // Half way from there (260) to the most (520): the column that sets none grows.
        assert!(close(&share(&cols, 390.0), &[130.0, 170.0, 90.0]), "{:?}", share(&cols, 390.0));
        // Past the most: the room left to the column that sets none.
        assert!(close(&share(&cols, 600.0), &[130.0, 380.0, 90.0]), "{:?}", share(&cols, 600.0));
        // Every column sets its width: shared in proportion.
        let set = [col(10.0, 100.0, true), col(10.0, 300.0, true)];
        assert!(close(&share(&set, 800.0), &[200.0, 600.0]), "{:?}", share(&set, 800.0));
        // The table's own width: as set, else the pane's between the least and the most.
        assert_eq!(table_width(&cols, None, 2000.0), 520.0);
        assert_eq!(table_width(&cols, None, 300.0), 300.0);
        assert_eq!(table_width(&cols, None, 100.0), 150.0);
        assert_eq!(table_width(&cols, Some(700.0), 300.0), 700.0);
        assert_eq!(table_width(&cols, Some(100.0), 300.0), 150.0);
    }

    /// Nothing to share, or nonsense: no panic, widths that are numbers.
    #[test]
    fn odd_columns_are_survived() {
        assert!(share(&[], 500.0).is_empty());
        let zero = [col(0.0, 0.0, false), col(0.0, 0.0, true)];
        assert!(share(&zero, 100.0).iter().all(|w| w.is_finite()), "{:?}", share(&zero, 100.0));
        let mut across = [col(10.0, 10.0, false), col(0.0, 0.0, false)];
        spread(&mut across, 50.0, |c| &mut c.least);
        assert!((across.iter().map(|c| c.least).sum::<f32>() - 50.0).abs() < 0.01, "{across:?}");
        spread(&mut [], 50.0, |c| &mut c.least);
    }
}
