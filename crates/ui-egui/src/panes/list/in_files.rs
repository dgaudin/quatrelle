// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a search can't be told of the files attached: a bar above the results of one that asks for
//! them by name (`infile:`), while they aren't searched, with what turning it on does, or while
//! they aren't all read; under the results of another, a line, as what is only on the server.

use quatrelle_engine::FilesUnsearched;

use crate::*;

/// The height of the line under the results, on two lines in a narrow list.
const LINE_H: f32 = 36.0;

pub(super) fn show(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    if !s.search_names_files() {
        return;
    }
    let Some(unsearched) = s.files_unsearched() else { return };
    ui.add_space(4.0);
    egui::Frame::new()
        .fill(t.accent_soft)
        .corner_radius(4)
        .inner_margin(egui::Margin::symmetric(8, 6))
        .outer_margin(egui::Margin::symmetric(6, 0))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                let off = unsearched == FilesUnsearched::Off;
                let said = match unsearched {
                    FilesUnsearched::Off => not_searched().to_string(),
                    FilesUnsearched::Unread(n) => {
                        keep_up(s, ui);
                        let why = tl!("Attachments are read while you're away from the window. Those not read yet aren't found.");
                        format!("{why} {}", unread_text(n))
                    }
                };
                ui.add(egui::Label::new(RichText::new(said).color(t.text).small()).wrap());
                if off && ui.button(tl!("Search inside attachments")).clicked() {
                    acts.push(Action::Run("search.files", json!({"on": true})));
                }
            });
        });
    ui.add_space(2.0);
}

/// What the line under the results of a search for words has to say: the files of so many messages
/// aren't read yet, so not found by what they say.
pub(super) fn unread(s: &Session) -> Option<usize> {
    match s.files_unsearched() {
        Some(FilesUnsearched::Unread(n)) if !s.search_names_files() => Some(n),
        _ => None,
    }
}

/// The room that line takes under the results.
pub(super) fn line_height(unread: Option<usize>) -> f32 {
    if unread.is_some() { LINE_H } else { 0.0 }
}

pub(super) fn line(s: &Session, t: &Tokens, ui: &mut Ui, unread: Option<usize>) {
    let Some(n) = unread else { return };
    keep_up(s, ui);
    ui.add(egui::Label::new(RichText::new(unread_text(n)).color(t.dim).small()).wrap());
}

fn unread_text(n: usize) -> String {
    tf!("Messages whose attachments aren't read yet: {n}", n = widgets::count_text(n as u64))
}

/// Drawn again as the reading goes, with nobody to move the pointer.
fn keep_up(s: &Session, ui: &Ui) {
    if s.files_being_read() {
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
    }
}

/// That the files aren't searched, and what turning it on does.
pub(crate) fn not_searched() -> &'static str {
    tl!("The text of attachments isn't searched. Turned on, it's read while you're away from the window and kept on this computer.")
}
