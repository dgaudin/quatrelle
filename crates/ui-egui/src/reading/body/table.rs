// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Tables in a message: their width and place, their columns' widths, and their rows' cells side
//! by side (or one under the other when a layout's few columns can't fit), every cell of a row as
//! tall as the row, as a browser draws one. A table of figures is laid out as a browser lays it
//! out ([`columns`]), each column between its longest word and the width it sets or its line,
//! narrowed to the pane, and scrolls sideways when even its words can't fit.

use super::*;

mod columns;
use columns::*;

/// A layout's few columns squeezed narrower than this go one under the other.
pub(super) const MIN_COLUMN: f32 = 140.0;

impl Body<'_> {
    /// A table: as wide as it asks (or as its content, for a box of text alone), placed as it
    /// says, its rows one under the other in its frame.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn table(
        &mut self,
        st: &mut UiState,
        ui: &mut Ui,
        table: &mime::layout::Table,
        width: f32,
        page: [u8; 3],
        align: mime::layout::Align,
        depth: usize,
    ) {
        use mime::layout::{Align as A, Width};
        let mut columns = column_widths(&table.rows);
        // The room it keeps beside it, outside its line (a box's side margins, upstream #445),
        // comes out of the room it's drawn in; a share it asks for is of the whole, as in a
        // browser.
        let (left, right) = room_beside(table.beside, self.zoom, width);
        let whole = width;
        let width = (width - left - right).max(1.0);
        let asked = |w: Option<Width>| match w {
            Some(Width::Px(px)) => Some(px as f32 * self.zoom),
            Some(Width::Percent(pc)) => Some((whole * f32::from(pc) / 100.0).min(width)),
            None => None,
        };
        // A table of figures, sized as a browser sizes one ([`columns`]): each column between
        // its longest word and the most it asks (its line, or the width its cells set), the
        // table as wide as it sets or as the pane holds; when even its words can't fit, it
        // scrolls sideways.
        // A line of boxes as wide as what it holds, when it all fits on one line; else its boxes
        // share the room, or go on to more lines, as any others.
        let boxes = table.fit.then(|| measured_columns(ui, table, self.zoom, Kind::Boxes)).flatten().filter(|c| most(c) <= width);
        let wrap = table.wrap && boxes.is_none();
        let figures = boxes
            .or_else(|| measured_columns(ui, table, self.zoom, Kind::Figures))
            // A few columns of values in a pane too narrow for a layout's: their words wrap, side
            // by side, rather than going one cell under another (upstream #389).
            .or_else(|| squeezed_values(ui, table, self.zoom, asked(table.width).unwrap_or(width).min(width)));
        let tw = match &figures {
            Some(f) => {
                let widths = share(f, table_width(f, asked(table.width), width).max(1.0));
                // Rounded down, so they never add up to more than the table: rows would then be
                // narrowed in proportion, and one with fewer cells not, its lines off the others'.
                // (`Width::Px` is as written: `row` applies the zoom.)
                let zoom = self.zoom.max(0.01);
                columns = widths.iter().map(|w| Some(ColumnAsks::px((w / zoom).floor() as u32))).collect();
                widths.iter().sum()
            }
            None => match table.width {
                Some(Width::Px(px)) => (px as f32 * self.zoom).min(width),
                Some(Width::Percent(pc)) => (whole * f32::from(pc) / 100.0).min(width),
                None => shrunk(ui, table, self.zoom).map_or(width, |w| w.min(width)),
            },
        }
        .max(1.0);
        if tw > width + 0.5 {
            egui::ScrollArea::horizontal().id_salt(("message-table", self.key.to_id(), self.cells)).auto_shrink([false, true]).show(ui, |ui| {
                self.table_box(st, ui, table, &columns, figures.is_some(), wrap, tw, left, page, depth);
            });
            return;
        }
        // Where it sits: as it says, else as the box around it lines up its content
        // (a button's table in a centred cell, which browsers centre).
        let indent = left
            + match if table.align == A::Left { align } else { table.align } {
                A::Center => (width - tw) / 2.0,
                A::Right => width - tw,
                A::Left => 0.0,
            }
            .max(0.0);
        self.table_box(st, ui, table, &columns, figures.is_some(), wrap, tw, indent, page, depth);
    }

    /// A table `tw` wide, `indent` from the left, in its frame: its rows one under the other.
    #[allow(clippy::too_many_arguments)]
    fn table_box(
        &mut self,
        st: &mut UiState,
        ui: &mut Ui,
        table: &mime::layout::Table,
        columns: &[Option<ColumnAsks>],
        figures: bool,
        wrap: bool,
        tw: f32,
        indent: f32,
        page: [u8; 3],
        depth: usize,
    ) {
        let tbg = theme::box_color(table.background, page, &st.tokens);
        let page = tbg.unwrap_or(page);
        // Rows meet when its cells draw borders (a receipt's grid: one line between two cells);
        // otherwise they're as far apart as the message sets (`cellspacing`, HTML's 2 when not
        // said: none for a newsletter's blocks of `cellspacing="0"`, which touch as in Outlook,
        // upstream issue #41), and so are its cells side by side and its edges from them. A
        // table of figures keeps its columns' widths to the pixel (as before: none).
        let bordered = table.rows.iter().flatten().any(|c| !c.borders.is_none());
        let spacing = if bordered || figures { 0.0 } else { (f32::from(table.spacing.unwrap_or(0)) * self.zoom).round() };
        // The air between lines of text in its cells, as before: a little, none in a grid.
        let room = Room { spacing, lines: if bordered { 0.0 } else { 4.0 } };
        ui.horizontal_top(|ui| {
            ui.add_space(indent);
            ui.allocate_ui_with_layout(vec2(tw, 0.0), egui::Layout::top_down(Align::Min), |ui| {
                ui.set_width(tw);
                let fill = tbg.map_or(Color32::TRANSPARENT, |c| Color32::from_rgb(c[0], c[1], c[2]));
                let (frame, round) = framed_box(fill, &table.borders, table.radius, page, &st.tokens);
                let edge = i8::try_from(spacing as i32).unwrap_or(i8::MAX);
                let framed = frame.inner_margin(Margin::same(edge)).show(ui, |ui| {
                    // Its place in the drawing: above the fill, under the content.
                    let slot = ui.painter().add(egui::Shape::Noop);
                    ui.spacing_mut().item_spacing = vec2(spacing, spacing);
                    let inner = (tw - 2.0 * f32::from(edge)).max(1.0);
                    for row in &table.rows {
                        if wrap {
                            self.wrapped(st, ui, row, inner, page, room, depth);
                        } else {
                            self.row(st, ui, row, columns, figures, inner, page, room, depth);
                        }
                    }
                    slot
                });
                // The picture behind it, made for its size.
                if let Some(src) = &table.background_image
                    && let Some(shape) = self.background(st, ui, src, framed.response.rect)
                {
                    ui.painter().set(framed.inner, shape);
                }
                // Its borders (a signature's rule down its left edge, a grid's outer line).
                if !round {
                    edges(ui, framed.response.rect, &table.borders, page, &st.tokens);
                }
            });
        });
    }

    /// A table row: its cells side by side, or one under the other when a layout's two or three
    /// are squeezed narrower than [`MIN_COLUMN`] (a table of figures stays a table).
    /// `columns`: the widths the table's columns ask for (a width set in one row is the whole
    /// column's, as HTML sizes columns). Each cell's content sits at the top, the middle or the
    /// bottom of the row as the cell asks ([`mime::layout::VAlign`]): the row is as tall as its
    /// tallest cell as measured the frame before ([`CellHeights`]), and the others are moved
    /// down in it. Every cell's background and borders go down to the row's bottom, in the same
    /// frame ([`Drawn`]): those of a row of cells at their top stopped at each one's own text, in
    /// steps. `figures`: `columns` are a table of figures' own, and a width one cell sets doesn't
    /// move its row off them.
    #[allow(clippy::too_many_arguments)]
    fn row(
        &mut self,
        st: &mut UiState,
        ui: &mut Ui,
        row: &[mime::layout::Cell],
        columns: &[Option<ColumnAsks>],
        figures: bool,
        width: f32,
        page: [u8; 3],
        room: Room,
        depth: usize,
    ) {
        use mime::layout::{VAlign, Width};
        // The room between its cells side by side comes out of the row's width (none for one
        // under the other).
        let between = room.spacing * row.len().saturating_sub(1) as f32;
        let full = width;
        let width = (width - between).max(1.0);
        let px = |w: Width| match w {
            Width::Px(px) => px as f32 * self.zoom,
            Width::Percent(pc) => width * f32::from(pc) / 100.0,
        };
        let pads: Vec<Margin> = row.iter().map(padding_of).collect();
        // Widths: what cells (or their columns) ask for, the rest shared by the others.
        let mut col = 0usize;
        let asked: Vec<Option<f32>> = row
            .iter()
            .zip(&pads)
            .map(|(c, pad)| {
                let span = usize::from(c.span.max(1));
                let from_columns = || {
                    let parts = columns.get(col..col + span)?;
                    (parts.len() == span && parts.iter().all(Option::is_some))
                        .then(|| parts.iter().flatten().map(|a| px(a.width) + a.beside * self.zoom).sum::<f32>())
                };
                // A floated picture's box (a signature's logo): as wide as the picture, padding added.
                // A width it sets is its own, without the room it keeps beside it.
                let beside = both_beside(c.beside, self.zoom);
                let own = c.width.map(|w| px(w) + beside);
                let set = if figures { from_columns().or(own) } else { own.or_else(from_columns) };
                let w = set.or_else(|| c.fit.map(|f| f as f32 * self.zoom + pad.sum().x + beside));
                col += span;
                w
            })
            .collect();
        let fixed: f32 = asked.iter().flatten().sum();
        let free = asked.iter().filter(|a| a.is_none()).count();
        // What a cell that asks for nothing needs: a column's least when it holds something; none
        // when it holds nothing (a frame's last cell of a spacer 0 wide was given 140, and the
        // frame's content shrank by a fifth, its words broken).
        let least: Vec<f32> = asked.iter().zip(row).map(|(a, c)| if a.is_none() && !c.blocks.is_empty() { MIN_COLUMN } else { 0.0 }).collect();
        let needed: f32 = least.iter().sum();
        // A column the message asks narrow (a signature's logo) isn't squeezed: only one given
        // less than it needs is.
        let squeezed = fixed > width || (needed > 0.0 && width - fixed < needed);
        let mut widths: Vec<f32> = if squeezed {
            // Asked for more than there is: shared out in proportion.
            let total: f32 = asked.iter().zip(&least).map(|(a, l)| a.unwrap_or(*l)).sum::<f32>().max(1.0);
            asked.iter().zip(&least).map(|(a, l)| a.unwrap_or(*l) / total * width).collect()
        } else {
            let each = if free > 0 { (width - fixed) / free as f32 } else { 0.0 };
            asked.iter().map(|a| a.unwrap_or(each)).collect()
        };
        // Cells that ask for nothing extra (spacers) next to wider ones.
        let used: f32 = widths.iter().sum();
        if used < width
            && let Some(last) = widths.last_mut()
        {
            *last += width - used;
        }
        let stack = (2..=3).contains(&row.len()) && squeezed && widths.iter().zip(row).any(|(w, c)| *w < MIN_COLUMN && !c.blocks.is_empty());
        // The cells' numbers (theirs before any table inside them), and their heights as last
        // drawn; the row's height when every one is known and some cell sits below the top.
        let first = self.cells;
        self.cells = self.cells.saturating_add(row.len());
        let heights: Vec<Option<f32>> = (0..row.len()).map(|i| st.cell_heights.get(self.key, first.saturating_add(i))).collect();
        let aligned = !stack && row.len() > 1 && row.iter().any(|c| c.valign != VAlign::Top && !c.blocks.is_empty());
        let row_h = (aligned && heights.iter().all(Option::is_some)).then(|| heights.iter().flatten().fold(0.0f32, |a, h| a.max(*h)));
        if aligned && row_h.is_none() && !ui.is_sizing_pass() {
            // Measured this frame: drawn aligned on the next, right away.
            ui.ctx().request_repaint();
        }
        let cell = |this: &mut Self, st: &mut UiState, ui: &mut Ui, c: &mime::layout::Cell, w: f32, pad: Margin, n: usize, h: Option<f32>| -> Drawn {
            let bg = theme::box_color(c.background, page, &st.tokens);
            let fill = bg.map_or(Color32::TRANSPARENT, |b| Color32::from_rgb(b[0], b[1], b[2]));
            // How far down the row its content goes.
            let offset = match (c.valign, h, row_h) {
                (VAlign::Middle, Some(h), Some(rh)) => ((rh - h) / 2.0).max(0.0),
                (VAlign::Bottom, Some(h), Some(rh)) => (rh - h).max(0.0),
                _ => 0.0,
            };
            let drawn = ui.allocate_ui_with_layout(vec2(w, 0.0), egui::Layout::top_down(Align::Min), |ui| {
                ui.set_width(w);
                let (frame, round) = framed_box(fill, &c.borders, c.radius, page, &st.tokens);
                // A square box's fill goes under its content, painted once its row's height is
                // known ([`Drawn`]); a round one's frame paints its own.
                let fill_slot = (!round && fill != Color32::TRANSPARENT).then(|| ui.painter().add(egui::Shape::Noop));
                let frame = if round { frame } else { frame.fill(Color32::TRANSPARENT) };
                let framed = frame.inner_margin(pad).show(ui, |ui| {
                    let slot = ui.painter().add(egui::Shape::Noop);
                    ui.spacing_mut().item_spacing = vec2(0.0, room.lines);
                    let inner = (w - pad.sum().x).max(1.0);
                    ui.set_width(inner);
                    // The cell starts here even when its content is pushed down, and is at
                    // least as tall as its row.
                    let start = ui.cursor().top();
                    ui.expand_to_include_y(start);
                    if let Some(rh) = row_h {
                        ui.set_min_height((rh - pad.sum().y).max(0.0));
                    }
                    if offset > 0.0 {
                        ui.add_space(offset);
                    }
                    let before = ui.cursor().top();
                    this.blocks(st, ui, &c.blocks, inner, bg.unwrap_or(page), c.align, depth + 1);
                    // Its content's height (the cursor rests a spacing below the last piece).
                    let moved = ui.cursor().top() - before;
                    let content = if moved > 0.0 { (moved - ui.spacing().item_spacing.y).max(0.0) } else { 0.0 };
                    (slot, content + pad.sum().y)
                });
                let (slot, natural) = framed.inner;
                if !ui.is_sizing_pass() {
                    st.cell_heights.set(this.key, n, natural);
                }
                let rect = framed.response.rect;
                // In a round frame, the picture behind as the frame is; a square box's, with its
                // fill and borders, down to its row's bottom.
                let behind = match &c.background_image {
                    Some(src) if round => {
                        if let Some(shape) = this.background(st, ui, src, rect) {
                            ui.painter().set(slot, shape);
                        }
                        None
                    }
                    src => src.clone().map(|src| (slot, src)),
                };
                // A button (a box of one link's words): all of it opens the link, as a browser
                // makes the link's box one, its room around the words too.
                if let Some(link) = button_link(c)
                    && !ui.is_sizing_pass()
                {
                    let r = ui.interact(rect, egui::Id::unique(("message-button", this.key.to_id(), n)), Sense::click());
                    let shown = if this.s.prefs.clean_links { mime::link_destination(link) } else { link.to_string() };
                    if r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(shown).clicked() {
                        this.acts.push(Action::OpenUrl(link.to_string()));
                    }
                }
                // Boxes placed over it; the cell grows to hold any that reach past its end.
                let mut bottom = rect.bottom();
                for o in &c.overlays {
                    bottom = bottom.max(this.overlay(st, ui, o, rect, bg.unwrap_or(page), depth));
                }
                if bottom > rect.bottom() {
                    ui.add_space(bottom - rect.bottom());
                }
                Drawn { rect, fill: fill_slot.map(|s| (s, fill)), behind, borders: (!round).then_some(c.borders) }
            });
            // As tall as all it holds, the boxes placed over it too.
            let mut d = drawn.inner;
            d.rect.max.y = d.rect.max.y.max(drawn.response.rect.bottom());
            d
        };
        let t = st.tokens;
        // Copied a row to a line and a cell to a tab, side by side or stacked (#393).
        let started = text_selection::row(st);
        if stack {
            for (i, c) in row.iter().enumerate() {
                if i > 0 {
                    text_selection::cell(st);
                }
                if c.blocks.is_empty() {
                    continue;
                }
                let (left, right) = room_beside(c.beside, self.zoom, full);
                let d = ui
                    .horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        ui.add_space(left);
                        cell(self, st, ui, c, full - left - right, pads.get(i).copied().unwrap_or_default(), first.saturating_add(i), None)
                    })
                    .inner;
                d.finish(self, st, ui, d.rect.bottom(), page, &t);
            }
        } else {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = room.spacing;
                let drawn: Vec<Drawn> = row
                    .iter()
                    .zip(&widths)
                    .enumerate()
                    .map(|(i, (c, w))| {
                        if i > 0 {
                            text_selection::cell(st);
                        }
                        let h = heights.get(i).copied().flatten();
                        // Drawn inside the room it keeps beside it, its line and its colour too.
                        let (left, right) = room_beside(c.beside, self.zoom, *w);
                        ui.add_space(left);
                        let d = cell(self, st, ui, c, *w - left - right, pads.get(i).copied().unwrap_or_default(), first.saturating_add(i), h);
                        ui.add_space(right);
                        d
                    })
                    .collect();
                // Every cell as tall as the row's tallest, as a browser draws a row: its colour
                // and its lines go down to the row's bottom, the lines down the table unbroken.
                let bottom = drawn.iter().fold(f32::MIN, |b, d| b.max(d.rect.bottom()));
                for d in &drawn {
                    d.finish(self, st, ui, bottom, page, &t);
                }
            });
        }
        text_selection::row_end(st, started);
    }
}

impl Body<'_> {
    /// A row of boxes that wraps (a flexbox row with `flex-wrap: wrap`): each box as wide as it
    /// sets, or as its words unwrapped with its padding (the row's width for one holding more than
    /// words), at most the row's; as many on a line as fit, the rest on the next lines, as a
    /// browser lays them out. Each line is a row of its own, its boxes at their widths.
    #[allow(clippy::too_many_arguments)]
    fn wrapped(&mut self, st: &mut UiState, ui: &mut Ui, row: &[mime::layout::Cell], width: f32, page: [u8; 3], room: Room, depth: usize) {
        use mime::layout::Width;
        if row.is_empty() {
            return;
        }
        let width = width.max(1.0);
        let wanted: Vec<f32> = row
            .iter()
            .map(|c| {
                let beside = both_beside(c.beside, self.zoom);
                let pad = padding_of(c).sum().x + beside;
                let w = match c.width {
                    Some(Width::Px(px)) => px as f32 * self.zoom + beside,
                    Some(Width::Percent(pc)) => width * f32::from(pc) / 100.0 + beside,
                    None => c
                        .fit
                        .map(|f| f as f32 * self.zoom + pad)
                        .or_else(|| natural_width(ui, &c.blocks, self.zoom).map(|n| n + pad + 1.0))
                        .unwrap_or(width),
                };
                w.clamp(1.0, width)
            })
            .collect();
        // The lines: as many boxes as fit on each, one at least.
        let mut lines: Vec<std::ops::Range<usize>> = Vec::new();
        let (mut start, mut used) = (0usize, 0.0f32);
        for (i, w) in wanted.iter().enumerate() {
            let more = if i > start { used + room.spacing + w } else { *w };
            if i > start && more > width + 0.5 {
                lines.push(start..i);
                start = i;
                used = *w;
            } else {
                used = more;
            }
        }
        lines.push(start..row.len());
        let zoom = self.zoom.max(0.01);
        for line in lines {
            let (Some(cells), Some(widths)) = (row.get(line.clone()), wanted.get(line)) else { continue };
            // Each box at its width, as a table of figures' columns are (a width one sets moves no other).
            let columns: Vec<Option<ColumnAsks>> = widths.iter().map(|w| Some(ColumnAsks::px((w / zoom).floor() as u32))).collect();
            let across = widths.iter().sum::<f32>() + room.spacing * cells.len().saturating_sub(1) as f32;
            self.row(st, ui, cells, &columns, true, across.min(width), page, room, depth);
        }
    }
}

/// A cell drawn, and what's left to paint once its row's bottom is known: its fill and the picture
/// behind it, under its content (their places in the drawing kept), and its borders.
struct Drawn {
    rect: Rect,
    fill: Option<(egui::layers::ShapeIdx, Color32)>,
    behind: Option<(egui::layers::ShapeIdx, String)>,
    /// `None` when its round frame drew them.
    borders: Option<mime::layout::Edges>,
}

impl Drawn {
    /// Its fill, picture and borders, from its top down to `bottom` (never above its own).
    fn finish(&self, body: &mut Body<'_>, st: &mut UiState, ui: &Ui, bottom: f32, page: [u8; 3], t: &Tokens) {
        let rect = Rect::from_min_max(self.rect.min, egui::pos2(self.rect.right(), bottom.max(self.rect.bottom())));
        if let Some((slot, fill)) = self.fill {
            ui.painter().set(slot, egui::Shape::rect_filled(rect, 0.0, fill));
        }
        if let Some((slot, src)) = &self.behind
            && let Some(shape) = body.background(st, ui, src, rect)
        {
            ui.painter().set(*slot, shape);
        }
        if let Some(b) = &self.borders {
            edges(ui, rect, b, page, t);
        }
    }
}

/// The link a box of one link's words opens all of (a newsletter's button: a box of a colour with
/// round corners, or room around its words); `None` for any other box.
fn button_link(c: &mime::layout::Cell) -> Option<&str> {
    if c.radius == 0 && (c.background.is_none() || c.padding.is_none()) {
        return None;
    }
    let [mime::layout::Block::Text(lines)] = c.blocks.as_slice() else { return None };
    let mut link = None;
    for sp in lines.iter().flatten().filter(|s| s.image.is_some() || !s.text.trim().is_empty()) {
        match (sp.link.as_deref(), link) {
            (Some(l), None) => link = Some(l),
            (Some(l), Some(k)) if l == k => {}
            _ => return None,
        }
    }
    link
}

/// The reader's own padding in a table cell, when the message sets none.
const PAD: i8 = 6;

/// A table's room: between its rows, its cells side by side and its edges (`cellspacing`), and
/// between the lines of text in its cells.
#[derive(Clone, Copy, Debug)]
pub(super) struct Room {
    spacing: f32,
    lines: f32,
}

/// The room a box keeps beside it ([`mime::layout::Table::beside`]), both sides, at `zoom`.
fn both_beside(beside: [u16; 2], zoom: f32) -> f32 {
    (f32::from(beside[0]) + f32::from(beside[1])) * zoom
}

/// The room a box keeps beside it in `width`, left and right: at most half of it, the box keeping
/// the other half (margins of hundreds of pixels in a narrow pane left its words a letter a line).
fn room_beside(beside: [u16; 2], zoom: f32, width: f32) -> (f32, f32) {
    let both = both_beside(beside, zoom);
    if both <= 0.0 {
        return (0.0, 0.0);
    }
    let scale = zoom * (width.max(0.0) / 2.0 / both).min(1.0);
    (f32::from(beside[1]) * scale, f32::from(beside[0]) * scale)
}

/// A table without a width that is one box of text (a newsletter's button, a note in a frame,
/// a signature's name beside its rule): as wide as its text, padding added, as a browser
/// shrinks a table to fit its content; `None` for any other (it takes the whole width).
fn shrunk(ui: &Ui, table: &mime::layout::Table, zoom: f32) -> Option<f32> {
    let [row] = table.rows.as_slice() else { return None };
    let [cell] = row.as_slice() else { return None };
    let boxed = cell.background.is_some()
        || !cell.borders.is_none()
        || cell.radius > 0
        || table.background.is_some()
        || !table.borders.is_none()
        || table.radius > 0;
    if !boxed || cell.width.is_some() || cell.background_image.is_some() || table.background_image.is_some() || !cell.overlays.is_empty() {
        return None;
    }
    Some(natural_width(ui, &cell.blocks, zoom)? + padding_of(cell).sum().x + 2.0)
}

/// A cell's padding: the message's when it sets one (`padding`, `cellpadding`; the layout caps
/// it), else the reader's.
fn padding_of(c: &mime::layout::Cell) -> Margin {
    let side = |v: u8| i8::try_from(v).unwrap_or(i8::MAX);
    match c.padding {
        Some([top, right, bottom, left]) => Margin { left: side(left), right: side(right), top: side(top), bottom: side(bottom) },
        None => Margin::same(PAD),
    }
}

/// How wide formatted text is unwrapped (its widest line) at `zoom`; `None` for anything but
/// text.
pub(super) fn natural_width(ui: &Ui, blocks: &[mime::layout::Block], zoom: f32) -> Option<f32> {
    let mut widest: f32 = 0.0;
    let faces = crate::look::typefaces::loaded(ui.ctx());
    for b in blocks {
        let mime::layout::Block::Text(lines) = b else { return None };
        for line in lines {
            if line.iter().any(|sp| sp.image.is_some()) {
                return None;
            }
            let w: f32 = line
                .iter()
                .map(|sp| ui.fonts_mut(|f| f.layout_no_wrap(sp.text.clone(), span_font_in(sp, &faces, zoom), Color32::WHITE).size().x))
                .sum();
            widest = widest.max(w);
        }
    }
    Some(widest)
}
