// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Where the user is: the row a list's keys act on, told to a screen reader; the control the
//! keyboard is on, outlined for who doesn't use the mouse; and what just happened, read out.

use egui::accesskit::{Live, Role};
use egui::{Context, Id, Key, Stroke};

/// `ui` is a list named `name` (translated), of `len` rows in all (only those in sight are drawn).
pub(crate) fn list(ui: &egui::Ui, name: &str, len: u32) {
    ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
        n.set_role(Role::ListBox);
        n.set_label(name);
        n.set_size_of_set(len as usize);
        n.set_multiselectable();
    });
}

/// The row `id` is the `nth` of its [`list`], from 0.
pub(crate) fn in_list(ctx: &Context, id: Id, nth: u32) {
    ctx.accesskit_node_builder(id, |n| n.set_position_in_set(nth as usize));
}

/// `ui` is a tree named `name` (translated): the folders.
pub(crate) fn tree(ui: &egui::Ui, name: &str) {
    ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
        n.set_role(Role::Tree);
        n.set_label(name);
    });
}

/// The row `id` is `depth` deep in its [`tree`], from 0; whether it's `open`, for one that holds
/// others.
pub(crate) fn in_tree(ctx: &Context, id: Id, depth: usize, open: Option<bool>) {
    ctx.accesskit_node_builder(id, |n| {
        n.set_level(depth);
        if let Some(open) = open {
            n.set_expanded(open);
        }
    });
}

/// The keys of the window act on `id`, which hasn't the keyboard itself: a screen reader is where it
/// is, unless something else has the keyboard, or a dialog is over it.
pub(crate) fn acted_on(ctx: &Context, id: Id) {
    if ctx.memory(|m| m.focused().is_none() && m.top_modal_layer().is_none()) {
        ctx.set_accesskit_focus(id);
    }
}

/// The notice `id`, drawn at `rect`, is read out as it shows, at once (`grave`) or when the reader
/// has finished. By an id of its own, not the label's, which goes by its place: the ones left when
/// a notice goes would be read again. The label is left out: it says the same.
pub(crate) fn announce(ui: &egui::Ui, id: Id, label: &egui::Response, text: &str, grave: bool) {
    ui.interact(label.rect, id, egui::Sense::hover());
    ui.ctx().accesskit_node_builder(label.id, |n| n.set_hidden());
    ui.ctx().accesskit_node_builder(id, |n| {
        n.set_role(if grave { Role::Alert } else { Role::Status });
        n.set_live(if grave { Live::Assertive } else { Live::Polite });
        n.set_label(text);
    });
}

/// Whether the keyboard is what the user moves with: from a key that moves it to a press of the
/// mouse.
#[derive(Default)]
pub(super) struct Keyboard {
    moving: bool,
}

impl Keyboard {
    /// An outline round the control the keyboard is on, while it's moved with. A text box has its
    /// own cursor. (egui's own look for it, a shade more, is lost on a drawn button.)
    pub(super) fn ring(&mut self, ctx: &Context) {
        const MOVES: [Key; 6] = [Key::Tab, Key::F6, Key::ArrowUp, Key::ArrowDown, Key::ArrowLeft, Key::ArrowRight];
        let (pressed, moved) = ctx.input(|i| (i.pointer.any_pressed(), MOVES.iter().any(|k| i.key_pressed(*k))));
        if pressed || moved {
            self.moving = moved && !pressed;
        }
        if !self.moving || ctx.text_edit_focused() {
            return;
        }
        let Some(on) = ctx.memory(|m| m.focused()).and_then(|id| ctx.read_response(id)) else { return };
        let seen = on.interact_rect;
        if !seen.is_positive() {
            return;
        }
        let v = ctx.global_style().visuals.clone();
        let painter = ctx.layer_painter(on.layer_id).with_clip_rect(seen.expand(2.0));
        painter.rect_stroke(on.rect, 4.0, Stroke::new(2.0, v.hyperlink_color), egui::StrokeKind::Inside);
    }
}

#[cfg(test)]
mod tests {
    use egui::{Event, Modifiers, RawInput, Shape};

    use super::*;

    fn key(key: Key) -> Event {
        Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
    }

    /// The ring shows once the keyboard moves to a control, and goes at the mouse's first press.
    #[test]
    fn the_control_the_keyboard_is_on_is_outlined() {
        let ctx = Context::default();
        let mut keyboard = Keyboard::default();
        let mut rings = |events: Vec<Event>| {
            let mut out = ctx.run_ui(RawInput { events, ..Default::default() }, |ui| {
                ui.allocate_response(egui::vec2(60.0, 20.0), egui::Sense::click());
                keyboard.ring(ui.ctx());
            });
            out.textures_delta.clear();
            out.shapes.iter().filter(|s| matches!(&s.shape, Shape::Rect(r) if r.stroke.width == 2.0)).count()
        };
        assert_eq!(rings(vec![]), 0);
        rings(vec![key(Key::Tab)]);
        assert_eq!(rings(vec![]), 1);
        let at = egui::pos2(300.0, 300.0);
        let press = Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE };
        rings(vec![Event::PointerMoved(at)]);
        assert_eq!(rings(vec![press]), 0);
    }
}
