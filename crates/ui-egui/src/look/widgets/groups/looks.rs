// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The message being written's ribbon in the room it has (the reading pane's, often): each group
//! large, compact or folded into one button, so that none is cut nor out of sight. The groups give
//! way from the right, small buttons first, then a menu each, and the one that matters most while
//! writing (the text's own: typeface, bold, lists) last.
//!
//! Some of its groups hold more than large buttons (boxes to choose in, letters, circles): what
//! they take is measured as they're drawn, and kept from one frame to the next ([`Shape`]).

use super::*;

/// How a group is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Look {
    #[default]
    Large,
    Compact,
    Folded,
}

/// A ribbon's groups as they fit, from the frame before.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Looks {
    pub groups: Vec<Look>,
    columns: Vec<Vec<f32>>,
    /// How far past the ribbon's edge the last group reaches (at most zero when it fits).
    pub overflow: f32,
}

/// What a group that isn't all large buttons takes, large and compact, once drawn so.
#[derive(Clone, Copy, Debug, Default)]
struct Shape {
    large: Option<f32>,
    compact: Option<f32>,
}

impl GroupFit {
    /// The fit a ribbon is drawn with, each group as `looks` says.
    pub fn as_looks(looks: &Looks) -> GroupFit {
        GroupFit { active: true, columns: looks.columns.clone(), looks: Some(looks.groups.clone()), ..Default::default() }
    }

    pub(super) fn compact_at(&self, group: usize) -> bool {
        match &self.looks {
            Some(l) => l.get(group) == Some(&Look::Compact),
            None => group >= self.compact_from.max(1),
        }
    }

    pub(super) fn folded_at(&self, group: usize) -> bool {
        match &self.looks {
            Some(l) => l.get(group) == Some(&Look::Folded),
            None => group >= self.folded_from.max(1),
        }
    }

    /// How the groups measured this frame fit `room_right` in the next, the group `last` folded
    /// after all the others.
    pub fn looks(&self, room_right: f32, last: usize) -> Looks {
        let room = room_right - self.origin - 4.0;
        let n = self.groups.len();
        let mut width: f32 = self.groups.iter().map(|g| g.large).sum::<f32>() + GROUP_SEP * n.saturating_sub(1) as f32;
        let mut looks = vec![Look::Large; n];
        let mut set = |i: usize, look: Look, saved: f32| {
            if width > room && saved > 0.5 {
                width -= saved;
                if let Some(l) = looks.get_mut(i) {
                    *l = look;
                }
            }
        };
        let from_right = || self.groups.iter().enumerate().rev();
        for (i, g) in from_right() {
            set(i, Look::Compact, g.large - g.compact);
        }
        for (i, g) in from_right().filter(|(i, _)| *i != last).chain(from_right().filter(|(i, _)| *i == last)) {
            // From what it takes now: one that couldn't be made smaller is still large.
            let closer = if i + 1 < n { FOLDED_CLOSER } else { 0.0 };
            let saved = g.compact.min(g.large) - g.folded;
            set(i, Look::Folded, if saved > 0.5 { saved + closer } else { 0.0 });
        }
        Looks { groups: looks, columns: self.groups.iter().map(|g| g.columns.clone()).collect(), overflow: self.right - room_right }
    }
}

impl Groups {
    /// The group begun last when it holds more than large buttons: drawn by `add`, large or (its
    /// second argument) compact, or folded into one button as [`Groups::fold`]'s. `compact` is
    /// what it's thought to take compact until it has been drawn so.
    pub fn fold_shaped(&mut self, ui: &mut Ui, t: &Tokens, name: &str, icon: Icon, compact: Option<f32>, mut add: impl FnMut(&mut Ui, bool)) {
        let key = egui::Id::unique(("group-shape", tl!(name)));
        let gid = group_fit_id();
        let (active, look) = ui.ctx().data_mut(|d| {
            let f = d.get_temp_mut_or_default::<GroupFit>(gid);
            let look = match () {
                _ if f.active && f.folded_at(f.group) => Look::Folded,
                _ if f.active && f.compact_at(f.group) => Look::Compact,
                _ => Look::Large,
            };
            f.pending = None;
            (f.active, look)
        });
        // Its buttons aren't the fit's to stack: they're where `add` puts them.
        let count = |ui: &Ui, on: bool| ui.ctx().data_mut(|d| d.get_temp_mut_or_default::<GroupFit>(gid).active = on && active);
        let mut shape = ui.ctx().data(|d| d.get_temp::<Shape>(key)).unwrap_or_default();
        if look == Look::Folded {
            self.fold(ui, t, name, icon, |ui| {
                count(ui, false);
                add(ui, false);
                count(ui, true);
            });
        } else {
            let from = ui.cursor().min.x;
            count(ui, false);
            add(ui, look == Look::Compact);
            count(ui, true);
            let took = Some(ui.cursor().min.x - from);
            if look == Look::Compact {
                shape.compact = took;
            } else {
                shape.large = took;
            }
            ui.ctx().data_mut(|d| d.insert_temp(key, shape));
        }
        let large = shape.large.unwrap_or_default();
        let compact = shape.compact.or(compact).unwrap_or(large).min(large);
        let (_, button) = folded_name(ui, t, name);
        ui.ctx().data_mut(|d| {
            let f = d.get_temp_mut_or_default::<GroupFit>(gid);
            f.shape = Some((large, compact));
            f.fold = Some((button, look == Look::Folded));
        });
    }
}

/// The name of the group `name` on its button once folded, and how wide the button is. A name in
/// Chinese, Japanese or Korean breaks anywhere: on two short lines; elsewhere a word is never broken.
pub(super) fn folded_name(ui: &Ui, t: &Tokens, name: &str) -> (std::sync::Arc<egui::Galley>, f32) {
    let (name, font) = (tl!(name), theme::regular(12.5));
    let word = |w: &str| ui.painter().layout_no_wrap(w.to_string(), font.clone(), t.text).size().x;
    let line = if crate::i18n::current().cjk() { 52.0 } else { name.split([' ', '-']).map(word).fold(76.0, f32::max).ceil() + 1.0 };
    let galley = ui.painter().layout(name.to_string(), font, t.text, line);
    let width = (galley.size().x + 8.0).max(46.0);
    (galley, width)
}
