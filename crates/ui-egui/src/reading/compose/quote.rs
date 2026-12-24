// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The original under a reply or forward, under the text being written, as the reading pane
//! shows it (its columns, colours, pictures, the boxes over them) and changed where it stands, as
//! Outlook lets it be: each block of its text a text box of its own, with the editor's keys,
//! ribbon and pictures. It goes out as it came until something in it is changed.

use std::collections::HashMap;

use quatrelle_engine::{Compose, Quote};

use super::*;

/// The editors of the blocks of text of the quotes being written: per message, per block.
pub(crate) type QuoteEditors = HashMap<(u64, usize), rich_edit::Editor>;

/// Where a quote's table cells are numbered from ([`CellHeights`]): apart from those
/// of the same message read in the reading pane, whose heights aren't a text box's.
const CELLS_FROM: usize = 10_000;

/// How far in an original set off is drawn, and one with a line down its side (and that line).
const SET_IN: f32 = 40.0;
const LINE_IN: f32 = 12.0;
const LINE: f32 = 2.0;

/// The id a block of text of message `compose`'s quote is edited under (the editor's ids come
/// from it): never a message's own, nor the signature editor's.
pub(crate) fn cell_id(compose: u64, n: usize) -> u64 {
    (compose.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ ((u64::try_from(n).unwrap_or(0) + 1) << 1)) | (1 << 62)
}

/// The text box of block `n` of message `compose`'s quote.
pub(crate) fn cell_box(compose: u64, n: usize) -> egui::Id {
    rich_edit::body_id(&Compose { id: cell_id(compose, n), ..Default::default() })
}

pub(super) fn cell_editor(compose: u64, n: usize) -> rich_edit::Editor {
    let mut ed = rich_edit::Editor::new(cell_id(compose, n));
    ed.in_quote = true;
    ed
}

/// Do `f` with block of text `n` of `c`'s quote standing in for its text, and its own editor:
/// the ribbon, when that block has the cursor. What `f` changed is kept in the quote.
pub(super) fn with_cell<R>(
    c: &mut Compose,
    eds: &mut QuoteEditors,
    n: usize,
    f: impl FnOnce(&mut Compose, &mut rich_edit::Editor) -> R,
) -> Option<R> {
    let id = c.id;
    let mut ed = eds.remove(&(id, n)).unwrap_or_else(|| cell_editor(id, n));
    let r = c.in_quote_cell(n, |c| {
        let own = std::mem::replace(&mut c.id, cell_id(id, n));
        let r = f(c, &mut ed);
        c.id = own;
        r
    });
    eds.insert((id, n), ed);
    r
}

/// The blocks of text drawn as text boxes, as the reading pane's drawing comes to them.
struct Cells<'a> {
    c: &'a mut Compose,
    q: &'a Quote,
    /// Each block of text by where its lines are (the drawing walks the same blocks).
    index: HashMap<usize, usize>,
    eds: &'a mut QuoteEditors,
    tokens: Tokens,
    /// What was typed in each, and the one with the cursor.
    changed: Vec<(usize, String, mime::rich::Styles)>,
    focus: Option<usize>,
    /// The blocks taken out, by where they are: not drawn.
    removed: Vec<usize>,
    /// Each block of text as drawn, for a selection that goes across them ([`across`]).
    drawn: Vec<(usize, rich_edit::Drawn)>,
}

impl CellEdit for Cells<'_> {
    fn edit(&mut self, ui: &mut Ui, lines: &[Vec<mime::Span>], page: [u8; 3], acts: &mut Vec<Action>) -> bool {
        let Some(&n) = self.index.get(&(lines.as_ptr() as usize)) else { return false };
        let Some((text, styles)) = self.q.cell(n) else { return false };
        let id = self.c.id;
        let mut ed = self.eds.remove(&(id, n)).unwrap_or_else(|| cell_editor(id, n));
        // The block's text stands in for the message's while its box is drawn.
        let body = std::mem::replace(&mut self.c.body, text);
        let own = std::mem::replace(&mut self.c.styles, styles);
        let quote = self.c.quote.take();
        self.c.id = cell_id(id, n);
        // Its colours read against its cell, as the reading pane draws them.
        let tokens = Tokens { surface: Color32::from_rgb(page[0], page[1], page[2]), ..self.tokens };
        rich_edit::body(ui, &tokens, &mut ed, self.c, None, acts, None);
        if ui.memory(|m| m.has_focus(rich_edit::body_id(self.c))) {
            self.focus = Some(n);
        }
        self.c.id = id;
        self.c.quote = quote;
        let text = std::mem::replace(&mut self.c.body, body);
        let styles = std::mem::replace(&mut self.c.styles, own);
        self.changed.push((n, text, styles));
        if let Some(d) = ed.drawn.clone() {
            self.drawn.push((n.saturating_add(1), d));
        }
        self.eds.insert((id, n), ed);
        true
    }

    fn gone(&self, block: &mime::layout::Block) -> bool {
        self.removed.contains(&(std::ptr::from_ref(block) as usize))
    }
}

/// `c`'s quote, under its text: drawn as the reading pane draws it, each block of its text a
/// text box. Its pictures behind boxes come from the message quoted, those on the web only once
/// that message's are allowed (nothing is loaded otherwise); those in its text are the reply's.
/// Gives each block of text as drawn ([`across`]'s numbers).
pub(super) fn show(
    s: &Session,
    st: &mut UiState,
    ui: &mut Ui,
    c: &mut Compose,
    eds: &mut QuoteEditors,
    acts: &mut Vec<Action>,
) -> Vec<(usize, rich_edit::Drawn)> {
    let Some(q) = c.quote.clone() else { return Vec::new() };
    let t = st.tokens;
    ui.add_space(4.0);
    // Sent as plain text, it goes as its text: shown so.
    if c.plain {
        ui.add(egui::Label::new(RichText::new(q.text()).font(theme::regular(14.5)).color(t.text)).wrap());
        ui.add_space(8.0);
        return Vec::new();
    }
    let index: HashMap<usize, usize> =
        mime::layout::text_blocks(&q.blocks).into_iter().enumerate().map(|(n, (lines, _))| (lines.as_ptr() as usize, n)).collect();
    let removed = q.removed_blocks().into_iter().map(|b| std::ptr::from_ref(b) as usize).collect();
    let mut cells = Cells { c, q: &q, index, eds, tokens: t, changed: Vec::new(), focus: None, removed, drawn: Vec::new() };
    let mut shown: Vec<String> = Vec::new();
    let faces = crate::look::typefaces::loaded(ui.ctx());
    // Set off (File › Options › Mail), as it goes out: further in, or a line down its side.
    let left = match q.set_off {
        mime::SetOff::No => 0.0,
        mime::SetOff::Indent => SET_IN,
        mime::SetOff::Line => LINE_IN,
    };
    let top = ui.cursor().min;
    let mut room = ui.available_rect_before_wrap();
    room.min.x += left;
    let width = room.width();
    ui.scope_builder(egui::UiBuilder::new().max_rect(room), |ui| {
        let mut body = Body {
            s,
            key: &q.key,
            p: &q.parsed,
            allowed: s.pictures_allowed_for(&q.key),
            shown: &mut shown,
            acts,
            faces,
            zoom: 1.0,
            inline: &[],
            cells: CELLS_FROM,
            find: None,
            hit: None,
            edit: Some(&mut cells),
        };
        body.blocks(st, ui, &q.blocks, width, theme::surface_rgb(&t), mime::layout::Align::Left, 0);
    });
    if q.set_off == mime::SetOff::Line {
        let line = Rect::from_min_max(top, egui::pos2(top.x + LINE, ui.min_rect().max.y));
        ui.painter().rect_filled(line, 0.0, t.accent);
    }
    let (changed, focus, drawn) = (std::mem::take(&mut cells.changed), cells.focus, std::mem::take(&mut cells.drawn));
    drop(cells);
    // Kept once the drawing let go of the quote (it isn't copied for each letter typed).
    drop(q);
    for (n, text, styles) in changed {
        c.set_quote_cell(n, text, styles);
    }
    if let Some(n) = focus {
        st.quote_focus = Some((c.id, n));
    }
    ui.add_space(8.0);
    drawn
}
