// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What egui says of a widget that isn't what it is: a row chosen in a list read as a ticked
//! box, the ground of a window read as a button without a name.

use egui::accesskit::{Action, Node, NodeId, Role, Toggled};

/// The bar egui lays over a window's title, to drag the window by it: a control by its looks to
/// egui, with no name.
pub(super) fn title_bar(layer: egui::LayerId) -> egui::Id {
    layer.id.with("__title_click")
}

/// Whether `role` is one choice of several (a row, a folder, a day), which is selected or not:
/// never ticked.
fn is_choice(role: Role) -> bool {
    matches!(role, Role::ListItem | Role::TreeItem | Role::GridCell | Role::ListBoxOption | Role::MenuListOption | Role::Tab)
}

/// Puts the roles and states of `nodes` right; `bars`: the windows' title bars ([`title_bar`]).
pub(super) fn roles(nodes: &mut [(NodeId, Node)], bars: &[NodeId]) {
    for (id, n) in nodes {
        // Nothing to press there for who doesn't see it: the window has its name of its own.
        if bars.contains(id) {
            n.clear_actions();
            n.set_role(Role::GenericContainer);
            continue;
        }
        // egui names the edges to resize by in English.
        if n.role() == Role::Splitter
            && let Some(name) = n.label()
            && name.starts_with("Resize ")
        {
            n.set_label(if name.starts_with("Resize window") { tl!("Resize the window") } else { tl!("Resize the pane") });
        }
        // Taken hold of by the mouse alone, and nameless (an edge, a grip): nothing to tell.
        if n.role() == Role::Unknown && !n.supports_action(Action::Click) && n.label().is_none() {
            n.set_role(Role::GenericContainer);
            continue;
        }
        // A line left blank, to hold its room: nothing to read, nor to stop at.
        if n.role() == Role::Label && n.label().is_none() && n.value().is_none_or(|v| v.trim().is_empty()) {
            n.set_hidden();
            continue;
        }
        if is_choice(n.role())
            && let Some(on) = n.toggled()
        {
            n.clear_toggled();
            if n.is_selected().is_none() {
                n.set_selected(on == Toggled::True);
            }
        }
        // An icon to click, known by its tooltip alone (which egui makes its name).
        if n.role() == Role::Unknown && n.supports_action(Action::Click) && n.label().is_some_and(|l| !l.trim().is_empty()) {
            n.set_role(Role::Button);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(role: Role, with: impl FnOnce(&mut Node)) -> Node {
        let mut nodes = vec![(egui::Id::unique("one").accesskit_id(), Node::new(role))];
        with(&mut nodes[0].1);
        roles(&mut nodes, &[]);
        nodes.remove(0).1
    }

    /// A row chosen in a list is selected; it used to be read as a ticked box, and its pressing as
    /// a toggle. A box stays ticked, a button pressed in stays so.
    #[test]
    fn a_chosen_row_is_selected_not_ticked() {
        for role in [Role::ListItem, Role::TreeItem, Role::GridCell, Role::Tab] {
            for (toggled, selected) in [(Toggled::True, true), (Toggled::False, false)] {
                let n = one(role, |n| n.set_toggled(toggled));
                assert_eq!((n.toggled(), n.is_selected()), (None, Some(selected)), "{role:?}");
            }
        }
        for role in [Role::CheckBox, Role::Button] {
            let n = one(role, |n| n.set_toggled(Toggled::True));
            assert_eq!((n.toggled(), n.is_selected()), (Some(Toggled::True), None), "{role:?}");
        }
    }

    /// An icon that only has a tooltip is a button by its name.
    #[test]
    fn an_icon_with_a_tooltip_is_a_button() {
        let icon = one(Role::Unknown, |n| {
            n.add_action(Action::Click);
            n.add_action(Action::Focus);
            n.set_label("Refresh");
        });
        assert_eq!(icon.role(), Role::Button);
    }

    /// The bar over a window's title is no button without a name; a control that has none keeps
    /// its press, for the test that finds it (`tests/access/audit.rs`).
    #[test]
    fn a_windows_title_bar_is_no_button() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut nodes = Vec::new();
        for _ in 0..2 {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                egui::Window::new("Notes").show(ui.ctx(), |ui| ui.allocate_response(egui::vec2(20.0, 20.0), egui::Sense::click()));
            });
            out.textures_delta.clear();
            nodes = out.platform_output.accesskit_update.expect("AccessKit is on").nodes;
        }
        let nameless = |nodes: &[(NodeId, Node)]| nodes.iter().filter(|(_, n)| n.role() == Role::Unknown && n.supports_action(Action::Click)).count();
        assert_eq!(nameless(&nodes), 2, "egui says a button of it");
        let bars: Vec<NodeId> = ctx.memory(|m| m.layer_ids().map(|l| title_bar(l).accesskit_id()).collect());
        roles(&mut nodes, &bars);
        assert_eq!(nameless(&nodes), 1);
    }
}
