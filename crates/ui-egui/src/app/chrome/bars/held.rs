// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The messages just sent and kept back a few seconds (`Session::held_sends`), over the notices in
//! the window's corner: each says when it goes, and its Undo opens it again. The last one sent
//! first; past [`SHOWN_AT_ONCE`] the others are a click away.

use super::toasts::SHOWN_AT_ONCE;
use crate::*;

/// How long a subject shows.
const SUBJECT: usize = 48;

/// Draws them (every one when `all`); the message whose Undo was clicked.
pub(super) fn banners(ui: &mut Ui, s: &Session, t: &Tokens, all: &mut bool) -> Option<u64> {
    let held = s.held_sends();
    let more = held.len().saturating_sub(SHOWN_AT_ONCE);
    *all &= more > 0;
    let mut undone = None;
    let shown = if *all { held.len() } else { SHOWN_AT_ONCE };
    for (i, c) in held.iter().rev().take(shown).enumerate() {
        // Ctrl+Z undoes the last one.
        let action = if i == 0 { tl!("Undo (Ctrl+Z)") } else { tl!("Undo") };
        egui::Frame::new()
            .fill(t.text)
            .corner_radius(8)
            .inner_margin(Margin::symmetric(14, 10))
            .shadow(egui::epaint::Shadow { offset: [0, 2], blur: 10, spread: 0, color: Color32::from_black_alpha(60) })
            .show(ui, |ui| {
                ui.set_max_width(420.0);
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    let said = ui.label(RichText::new(tf!("Sending in {n} s", n = s.held_for(c))).color(t.surface));
                    // Read out once, as it comes: the seconds counted down aren't.
                    let told = format!("{}. {action}", tf!("Sending in {n} s", n = s.prefs.undo_send));
                    crate::a11y::announce(ui, egui::Id::unique(("held", c.id)), &said, &told, false);
                    let subject = c.subject.trim();
                    let subject = if subject.is_empty() { tl!("Untitled").to_string() } else { widgets::shorten(subject, SUBJECT) };
                    let subject = if c.merge.is_some() { format!("{} · {subject}", tl!("Mail merge")) } else { subject };
                    ui.label(RichText::new(subject).color(t.surface).small());
                    if link(ui, action, t.surface) {
                        undone = Some(c.id);
                    }
                });
            });
        ui.add_space(6.0);
    }
    if more > 0 {
        let label = if *all { tl!("Show less").to_string() } else { tf!("and {n} more", n = widgets::count_text(more as u64)) };
        if link(ui, &label, t.dim) {
            *all = !*all;
        }
        ui.add_space(6.0);
    }
    undone
}

/// Words that act when clicked, as a notice's own.
pub(super) fn link(ui: &mut Ui, label: &str, ink: Color32) -> bool {
    let r = ui.add(egui::Label::new(RichText::new(label).color(ink).underline()).sense(Sense::click()));
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, label));
    r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}
