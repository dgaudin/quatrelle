// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The sections of a File page (Info, Options): a column of names on the left of the page's
//! content, and only the cards of the one chosen on the right, as the window of Outlook's
//! options. The page keeps the section last seen (`Backstage`), and falls back on the first when
//! it isn't there for what's shown.

use super::*;

/// One section: a stable identifier (English, lower case: what `--cmd ui.options={"section":…}`
/// says) and its title in the current language.
pub(super) struct Section {
    pub(super) id: &'static str,
    pub(super) title: &'static str,
    /// Its icon in the column, when it has one (AI agents has the Fluent sparkle).
    pub(super) icon: Option<Icon>,
}

/// The section shown: the wanted one when the page has it, else the first.
pub(super) fn resolve(list: &[Section], want: Option<&str>) -> Option<&'static str> {
    list.iter().find(|s| Some(s.id) == want).or_else(|| list.first()).map(|s| s.id)
}

/// The column: a row per section, the chosen one marked as the File page's rail marks its page.
/// Returns the section clicked, if any.
pub(super) fn column(ui: &mut Ui, t: &Tokens, list: &[Section], at: Option<&str>) -> Option<&'static str> {
    let mut clicked = None;
    ui.spacing_mut().item_spacing.y = 2.0;
    for s in list {
        let on = Some(s.id) == at;
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
        widgets::named(ui, &resp, s.title, true, Some(on));
        if on || resp.hovered() {
            ui.painter().rect_filled(r, 0.0, if on { t.accent_soft } else { t.hover_row });
        }
        if on {
            ui.painter().rect_filled(egui::Rect::from_min_size(r.min, vec2(3.0, r.height())), 0.0, t.accent);
        }
        let font = if on { theme::bold(14.0) } else { theme::regular(14.0) };
        let text_at = if let Some(icon) = s.icon {
            let ir = crate::look::icons::centered(egui::Rect::from_center_size(r.left_center() + vec2(10.0, 0.0), vec2(16.0, 16.0)), 16.0);
            crate::look::icons::paint(ui.painter(), ir, icon, t.text);
            30.0
        } else {
            20.0
        };
        ui.painter().text(r.left_center() + vec2(text_at, 0.0), egui::Align2::LEFT_CENTER, s.title, font, t.text);
        if resp.clicked() {
            clicked = Some(s.id);
        }
    }
    clicked
}
