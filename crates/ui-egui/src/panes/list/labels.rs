// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A message's categories by name in the list (#356): a small label of its colour each, as
//! many as fit and "+N" for the rest; and a tagged message's row on a wash of its colour.

use std::sync::Arc;

use super::*;

/// A label's height, its text's room on each side and between two labels.
pub(super) const LABEL_H: f32 = 17.0;
const LABEL_PAD: f32 = 5.0;
const LABEL_GAP: f32 = 4.0;
/// The most a name takes before it's cut short with "…".
const NAME_MOST: f32 = 96.0;

/// `m`'s categories as labels in `(x0, x1)`, their tops at `y`: from `x1` back when `from_end`
/// (the end of the subject's line in a card), else from `x0` on (the table's column). How wide
/// they are together; nothing drawn when not even one fits.
pub(super) fn category_labels(s: &Session, t: &theme::Tokens, p: &egui::Painter, m: &Summary, (x0, x1): (f32, f32), y: f32, from_end: bool) -> f32 {
    let font = theme::regular(11.0);
    let named: Vec<(Arc<egui::Galley>, Color32)> = s
        .categories_of(m)
        .into_iter()
        .map(|c| (cut(p, crate::i18n::category(&c.name), font.clone(), t.text), theme::category_color(c.color, t.dark)))
        .collect();
    let width = |g: &egui::Galley| g.size().x + 2.0 * LABEL_PAD;
    // As many as fit, the first first; the rest counted in a "+N" that fits with them.
    let room = (x1 - x0).max(0.0);
    let mut shown = named.len();
    let more = loop {
        let left_out = named.len() - shown;
        let more = (left_out > 0).then(|| cut(p, &format!("+{left_out}"), font.clone(), t.dim));
        let w = named.iter().take(shown).map(|(g, _)| width(g) + LABEL_GAP).sum::<f32>() + more.as_ref().map_or(0.0, |g| width(g) + LABEL_GAP);
        if w - LABEL_GAP <= room || shown == 0 {
            break more.filter(|g| width(g) <= room);
        }
        shown -= 1;
    };
    let mut labels: Vec<(Arc<egui::Galley>, Option<Color32>)> = named.into_iter().take(shown).map(|(g, c)| (g, Some(c))).collect();
    labels.extend(more.map(|g| (g, None)));
    if labels.is_empty() {
        return 0.0;
    }
    let total = labels.iter().map(|(g, _)| width(g) + LABEL_GAP).sum::<f32>() - LABEL_GAP;
    let mut x = if from_end { x1 - total } else { x0 };
    for (g, color) in labels {
        let w = width(&g);
        let r = Rect::from_min_size(pos2(x, y), vec2(w, LABEL_H));
        // A category's: its name on a pale ground of its colour, in a line of it; the "+N", quiet.
        let (fill, line, text) = match color {
            Some(c) => (theme::category_label_fill(t, c), c, t.text),
            None => (Color32::TRANSPARENT, t.border, t.dim),
        };
        p.rect_filled(r, 4.0, fill);
        p.rect_stroke(r, 4.0, egui::Stroke::new(1.0, line), egui::StrokeKind::Inside);
        p.galley(pos2(x + LABEL_PAD, r.center().y - g.size().y / 2.0), g, text);
        x += w + LABEL_GAP;
    }
    total
}

/// A tagged message's ground when the list tints them: a pale wash of its first category's
/// colour, lighter than the selection.
pub(super) fn category_tint(s: &Session, t: &theme::Tokens, m: &Summary) -> Option<Color32> {
    if !s.prefs.category_tint {
        return None;
    }
    let c = s.categories_of(m).into_iter().next()?;
    Some(theme::category_wash(t, theme::category_color(c.color, t.dark)))
}

/// `text` on one line, cut short with "…" past [`NAME_MOST`] points.
fn cut(p: &egui::Painter, text: &str, font: egui::FontId, color: Color32) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping { max_width: NAME_MOST, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    p.layout_job(job)
}
