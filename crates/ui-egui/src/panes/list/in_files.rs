// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The bar above the results of a search that asks what the files attached say (`infile:`), while
//! they aren't searched, with what turning it on does; or not all read yet.

use quatrelle_engine::FilesUnsearched;

use crate::*;

pub(super) fn show(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let Some(unsearched) = s.files_unsearched().filter(|_| s.search_names_files()) else { return };
    let on = unsearched != FilesUnsearched::Off;
    ui.add_space(4.0);
    egui::Frame::new()
        .fill(t.accent_soft)
        .corner_radius(4)
        .inner_margin(egui::Margin::symmetric(8, 6))
        .outer_margin(egui::Margin::symmetric(6, 0))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                let said =
                    if on { tl!("Attachments are read while you're away from the window. Those not read yet aren't found.") } else { not_searched() };
                ui.add(egui::Label::new(RichText::new(said).color(t.text).small()).wrap());
                if !on && ui.button(tl!("Search inside attachments")).clicked() {
                    acts.push(Action::Run("search.files", json!({"on": true})));
                }
            });
        });
    ui.add_space(2.0);
}

/// That the files aren't searched, and what turning it on does.
pub(crate) fn not_searched() -> &'static str {
    tl!("The text of attachments isn't searched. Turned on, it's read while you're away from the window and kept on this computer.")
}
