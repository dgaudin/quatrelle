// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The sizes the user gave the panes, kept while the window has no room for them.
//!
//! egui keeps a panel's size as it was last drawn: a window made small for a moment (restored,
//! then maximized again) left the message list at what it was squeezed to, for good (upstream
//! #488). Here each pane is given its own size again before it's drawn, and what it's squeezed to
//! is never taken for a choice.

use std::ops::RangeInclusive;

use egui::containers::panel::PanelState;

use super::*;

/// The panes' sizes as the user has them, by the panel's name: a width, or a height for the list
/// above the reading pane.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct PaneSizes(std::collections::BTreeMap<&'static str, f32>);

/// A pane about to be drawn ([`PaneSizes::give`]).
pub(super) struct Given {
    name: &'static str,
    /// Its axis in a size: 0 across, 1 down.
    axis: usize,
    /// The size the user has it at, and what there's room for of it now.
    chosen: f32,
    fits: f32,
}

/// The id egui keeps panel `name`'s size under, shown in `ui`.
fn panel_id(ui: &Ui, name: &str) -> egui::Id {
    ui.scope_id().with_salt(egui::IdSalt::new(name))
}

impl PaneSizes {
    /// Before panel `name` is drawn in `ui`: it's given the size the user has it at (`default` at
    /// first). egui draws it as large of that as `range` and the room left allow.
    pub(super) fn give(&self, ui: &Ui, name: &'static str, axis: usize, default: f32, range: RangeInclusive<f32>) -> Given {
        let id = panel_id(ui, name);
        let was = PanelState::load(ui, id);
        let chosen = self.0.get(name).copied().or_else(|| was.map(|p| p.size()[axis])).filter(|s| s.is_finite()).unwrap_or(default);
        let place = was.map_or(egui::Pos2::ZERO, |p| p.outer_rect.min);
        let outer_rect = egui::Rect::from_min_size(place, egui::Vec2::splat(chosen));
        ui.data_mut(|d| d.insert_persisted(id, PanelState { outer_rect }));
        let fits = chosen.min(*range.end()).max(*range.start()).min(ui.available_size()[axis]);
        Given { name, axis, chosen, fits }
    }

    /// Once it's drawn in `ui`: another size than what there was room for is the user's (its edge
    /// dragged; egui keeps the size as it's let go), else the one it had stays.
    pub(super) fn drawn(&mut self, ui: &Ui, pane: Given) {
        let shown = PanelState::load(ui, panel_id(ui, pane.name)).map(|p| p.size()[pane.axis]);
        let moved = shown.filter(|s| s.is_finite() && (s - pane.fits).abs() > 1.0);
        self.0.insert(pane.name, moved.unwrap_or(pane.chosen));
    }
}
