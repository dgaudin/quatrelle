// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A look at the calendar, the favorite people or the tasks from the modules' bar, without leaving
//! the module shown, as Outlook's peeks: the pointer resting on Calendar, People or Tasks shows
//! that part of the To-Do bar beside it.
//!
//! * **Never in the pointer's way:** it opens once the pointer has stopped on the button, not as it
//!   goes by nor with a button held, beside the bar (no other module is under it), and goes soon
//!   after the pointer leaves both, at once on a click elsewhere or Esc.
//! * **By the keyboard:** Alt+Down on the button opens it and goes in it; Esc goes back.

use quatrelle_engine::Module;

use crate::calendar::Part;
use crate::*;

/// How long the pointer stays on the button before, and how long of that without moving (seconds).
const PAUSE: f64 = 0.6;
const STILL: f32 = 0.25;
/// How long the pointer may be out of the button and the peek before it goes: time to cross from
/// one to the other.
const GRACE: f64 = 0.35;
/// How many frames something in the peek is looked for to give the keyboard to: it may have nothing
/// that takes it (no favorite, no task).
const FOCUS_FRAMES: u8 = 8;
const WIDTH: f32 = 270.0;
const HEIGHT: f32 = 460.0;

#[derive(Clone, Debug, Default)]
pub struct Peek {
    /// The button the pointer is on, and since when.
    over: Option<(Module, f64)>,
    /// The peek shown.
    open: Option<Open>,
    /// Clicked, or closed by Esc: this button's doesn't open again before the pointer leaves it.
    shut: Option<Module>,
    /// The button with the keyboard, drawn last, and whether Alt+Down was pressed on it.
    keyed: Option<Module>,
    asked: bool,
    /// Esc was pressed with the peek open: it closes it.
    escaped: bool,
}

#[derive(Clone, Debug)]
struct Open {
    of: Module,
    button: egui::Rect,
    id: egui::Id,
    /// The pointer was last on the button or on it then.
    near: f64,
    /// Opened by the keyboard: it stays until Esc or until the keyboard leaves it, and its first
    /// element takes the focus, looked for in as many frames as are left.
    keys: bool,
    focus: u8,
    /// The keyboard was in it.
    entered: bool,
}

/// The part of the To-Do bar a module's peek is.
fn part(m: Module) -> Option<Part> {
    match m {
        Module::Calendar => Some(Part::Calendar),
        Module::People => Some(Part::People),
        Module::Tasks => Some(Part::Tasks),
        _ => None,
    }
}

impl Peek {
    /// The module whose peek is open.
    #[cfg(test)]
    pub(crate) fn shown(&self) -> Option<Module> {
        self.open.as_ref().map(|o| o.of)
    }

    /// The peek's keys, taken before the window's shortcuts: Esc while one is open (`free`: with no
    /// dialog nor File page over it; an open menu has it first), which does nothing else then; and
    /// Alt+Down (Teams has it) while a button with a peek has the keyboard.
    pub(crate) fn keys(&mut self, ctx: &egui::Context, free: bool) {
        self.escaped =
            free && self.open.is_some() && !egui::Popup::is_any_open(ctx) && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
        self.asked = self.keyed.take().is_some() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::ALT, Key::ArrowDown));
    }

    /// The button of module `m`, drawn: whether it has a peek (its name is over the peek then,
    /// not in a tip that would hide it). None for the module the window shows already.
    pub(super) fn button(&mut self, ui: &Ui, s: &Session, m: Module, resp: &egui::Response) -> bool {
        if part(m).is_none() || s.module == m {
            return false;
        }
        let now = ui.input(|i| i.time);
        if resp.has_focus() {
            self.keyed = Some(m);
        }
        if resp.has_focus() && std::mem::take(&mut self.asked) {
            self.open = Some(Open { of: m, button: resp.rect, id: resp.id, near: now, keys: true, focus: FOCUS_FRAMES, entered: false });
            return true;
        }
        if !resp.hovered() || resp.clicked() {
            self.over = self.over.filter(|(o, _)| *o != m);
            if resp.clicked() {
                self.open = None;
                self.shut = Some(m);
            } else {
                self.shut = self.shut.filter(|o| *o != m);
            }
            return true;
        }
        let since = match self.over {
            Some((o, since)) if o == m => since,
            _ => now,
        };
        self.over = Some((m, since));
        if let Some(o) = self.open.as_mut().filter(|o| o.of == m) {
            o.near = now;
            o.button = resp.rect;
            return true;
        }
        let (still, held) = ui.input(|i| (i.pointer.time_since_last_movement(), i.pointer.any_down()));
        if held || self.shut == Some(m) || self.open.as_ref().is_some_and(|o| o.keys) {
            return true;
        }
        let left = (PAUSE - (now - since)).max(f64::from(STILL - still));
        if left <= 0.0 {
            self.open = Some(Open { of: m, button: resp.rect, id: resp.id, near: now, keys: false, focus: 0, entered: false });
        } else {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(left));
        }
        true
    }
}

/// What is done from a peek that leaves it open: a task ticked or added, a favorite taken off.
fn stays(a: &Action) -> bool {
    matches!(a, Action::Run(id, _) if matches!(*id, "task.create" | "task.complete" | "mail.flag" | "contact.favorite"))
}

/// The peek, over the window beside its button, while it's open.
pub(crate) fn show(ctx: &egui::Context, s: &Session, st: &mut UiState, acts: &mut Vec<Action>) {
    let escaped = std::mem::take(&mut st.peek.escaped);
    let Some(mut open) = st.peek.open.take() else { return };
    // Another module, a dialog, the File page, no account left: gone.
    let Some(part) = part(open.of).filter(|_| s.module != open.of && st.dialog.is_none() && st.backstage.is_none() && !s.accounts.is_empty()) else {
        return;
    };
    let rtl = i18n::current().rtl();
    let window = ctx.content_rect();
    let height = HEIGHT.min(window.height() - 16.0).max(80.0);
    let width = WIDTH.min(window.width() - open.button.width() - 24.0).max(120.0);
    let x = if rtl { open.button.left() - 6.0 - width - 18.0 } else { open.button.right() + 6.0 };
    let y = open.button.top().min(window.bottom() - 8.0 - height).max(window.top() + 8.0);
    let t = st.tokens;
    let id = egui::Id::unique("module-peek");
    let mut asked = Vec::new();
    let area = egui::Area::new(id).order(egui::Order::Foreground).fixed_pos(egui::pos2(x, y)).constrain_to(window).show(ctx, |ui| {
        egui::Frame::popup(ui.style()).fill(t.surface).inner_margin(Margin::same(9)).show(ui, |ui| {
            ui.set_width(width);
            egui::ScrollArea::vertical().id_salt(("module-peek", format!("{:?}", open.of))).max_height(height - 18.0).show(ui, |ui| {
                calendar::peek_part(s, st, ui, &mut asked, part);
            });
        });
    });
    let rect = area.response.rect;
    let layer = area.response.layer_id;
    let now = ctx.input(|i| i.time);
    let focused = ctx.memory(|m| m.focused()).filter(|f| ctx.read_response(*f).is_some_and(|r| r.layer_id == layer));
    let looking = open.focus > 0;
    if looking {
        // Its first element that takes the keyboard, once a pass has drawn it.
        let first = ctx.viewport(|v| {
            v.this_pass.widgets.get_layer(layer).find(|w| w.enabled && w.sense.is_focusable() && w.interact_rect.is_positive()).map(|w| w.id)
        });
        if let Some(f) = first {
            ctx.memory_mut(|m| m.request_focus(f));
            open.focus = 0;
        } else {
            open.focus = open.focus.saturating_sub(1);
        }
        ctx.request_repaint();
    }
    let (at, pressed) = ctx.input(|i| (i.pointer.latest_pos(), i.pointer.any_pressed()));
    let on = |r: egui::Rect| at.is_some_and(|p| r.contains(p));
    // From the button to the peek without a gap.
    let near = on(open.button.expand(2.0))
        || on(rect.union(open.button.intersect(open.button.with_max_y(rect.bottom()))).intersect(rect.expand2(vec2(8.0, 0.0))));
    // Its own right-click menus and lists are over it.
    let menu = egui::Popup::is_any_open(ctx);
    if near || menu || focused.is_some() {
        open.near = now;
    }
    // Tab took the keyboard out of it (or away from its button, with nothing in it to take it).
    let elsewhere = ctx.memory(|m| m.focused()).filter(|_| focused.is_none()).is_some_and(|f| open.entered || f != open.id);
    let tabbed_out = open.keys && !looking && !menu && elsewhere;
    open.entered |= focused.is_some();
    let left = asked.iter().any(|a| !stays(a)) || (pressed && !near && !menu);
    acts.append(&mut asked);
    if escaped {
        st.peek.shut = Some(open.of);
        if open.keys || focused.is_some() {
            ctx.memory_mut(|m| m.request_focus(open.id));
        }
        return;
    }
    let rest = GRACE - (now - open.near);
    if left || tabbed_out || (!open.keys && rest <= 0.0) {
        return;
    }
    if !open.keys && !near {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(rest.max(0.01)));
    }
    st.peek.open = Some(open);
}
