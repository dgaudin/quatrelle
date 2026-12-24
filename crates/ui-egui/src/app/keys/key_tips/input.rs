// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The keys the ribbon's letters take, read before egui does: Alt alone or F10 shows them; shown,
//! what's typed is theirs, and a key with Ctrl or Alt, a function key, Tab or the mouse puts them
//! away and goes on its way.

use egui::accesskit::{Action, ActionRequest, TreeId};
use egui::{Event, Key, Modifiers, RawInput};

use super::*;

/// Letters typed that wait for their level to be drawn, at most.
const MAX_WAITING: usize = 16;

/// The letter of a key: egui names the key where it is on a keyboard of other letters, so a
/// Russian or a Greek one types them too.
fn letter(key: Key) -> Option<char> {
    let mut name = key.name().chars();
    match (name.next(), name.next()) {
        (Some(c), None) if c.is_ascii_uppercase() => Some(c),
        _ => None,
    }
}

fn function(key: Key) -> bool {
    key.name().strip_prefix('F').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn request(id: Id, action: Action) -> Event {
    Event::AccessKitActionRequest(ActionRequest { action, target_tree: TreeId::ROOT, target_node: id.accesskit_id(), data: None })
}

/// Alt, F10: what a window does with an event while no letter is shown.
enum Idle {
    Pass,
    Show,
    /// F10: the key is the ribbon's.
    ShowAndTake,
}

impl KeyTips {
    pub(super) fn keys(&mut self, ctx: &Context, raw: &mut RawInput) {
        // Nothing to keep of a window that's never seen Alt, F10 or a letter.
        let of_interest = |e: &Event| matches!(e, Event::Key { key: Key::AltLeft | Key::AltRight | Key::F10, .. });
        if !self.windows.contains_key(&raw.viewport_id) && !raw.events.iter().any(of_interest) {
            return;
        }
        let (alt_alone, f10) = (self.alt_alone, !self.f10_taken);
        let w = self.windows.entry(raw.viewport_id).or_default();
        let held = ctx.input_for(raw.viewport_id, |i| i.pointer.any_down());
        // Another window has the keyboard: Alt+Tab, the system's own menu.
        if !raw.focused {
            w.alt = Alt::Up;
            if w.shown.is_some() {
                w.close();
            }
        }
        let mut out = Vec::with_capacity(raw.events.len());
        for e in std::mem::take(&mut raw.events) {
            if w.shown.is_some() {
                if w.shown_event(&e) {
                    out.push(e);
                }
                continue;
            }
            // The text of the letter that closed them, come after it.
            if w.eats_text {
                w.eats_text = !matches!(e, Event::Text(_) | Event::Key { pressed: true, .. });
                if matches!(e, Event::Text(_)) {
                    continue;
                }
            }
            let idle = w.idle_event(&e, alt_alone, f10, held);
            if !matches!(idle, Idle::Pass) && raw.focused && w.ribbon && !busy(ctx) {
                w.show();
                if matches!(idle, Idle::ShowAndTake) {
                    continue;
                }
            }
            out.push(e);
        }
        w.type_waiting(ctx, raw.viewport_id, &mut out);
        raw.events = out;
    }
}

impl Window {
    fn idle_event(&mut self, e: &Event, alt_alone: bool, f10: bool, held: bool) -> Idle {
        match e {
            Event::Key { key: Key::AltLeft, pressed: true, modifiers, .. } => {
                // Held down, it repeats: still alone, or still not.
                let others = modifiers.ctrl || modifiers.shift || modifiers.command || modifiers.mac_cmd;
                if self.alt == Alt::Up {
                    self.alt = if alt_alone && !others && !held { Alt::Alone } else { Alt::Used };
                } else if others {
                    self.alt = Alt::Used;
                }
                Idle::Pass
            }
            Event::Key { key: Key::AltLeft, pressed: false, .. } => {
                if std::mem::take(&mut self.alt) == Alt::Alone {
                    Idle::Show
                } else {
                    Idle::Pass
                }
            }
            Event::Key { key: Key::F10, pressed: true, repeat: false, modifiers, .. } if f10 && *modifiers == Modifiers::NONE => {
                self.alt = Alt::Up;
                Idle::ShowAndTake
            }
            // A key let go after Alt was pressed was down before it: no use of Alt.
            Event::Key { pressed: false, .. } => Idle::Pass,
            Event::WindowFocused(_) => {
                self.alt = Alt::Up;
                Idle::Pass
            }
            Event::ModifiersChanged(m) => {
                if self.alt == Alt::Alone && (m.ctrl || m.shift || m.command || m.mac_cmd) {
                    self.alt = Alt::Used;
                }
                Idle::Pass
            }
            Event::PointerMoved(_) | Event::PointerGone | Event::MouseMoved(_) | Event::AccessKitActionRequest(_) => Idle::Pass,
            // AltGr, a key with Alt, a click, the wheel, a character by its code.
            _ => {
                if self.alt == Alt::Alone {
                    self.alt = Alt::Used;
                }
                Idle::Pass
            }
        }
    }

    /// An event while the letters are shown: whether it goes on to the window.
    fn shown_event(&mut self, e: &Event) -> bool {
        match e {
            Event::Key { key: Key::AltLeft, pressed, .. } => {
                // Alt again puts them away, and shows them no more as it's let go.
                if *pressed {
                    self.close();
                    self.alt = Alt::Used;
                } else {
                    self.alt = Alt::Up;
                }
                true
            }
            Event::Key { pressed: false, .. } => true,
            Event::Key { modifiers, .. } if modifiers.ctrl || modifiers.command || modifiers.mac_cmd || modifiers.alt => {
                self.close();
                true
            }
            Event::Key { key: Key::F10, repeat, .. } => {
                if !*repeat {
                    self.close();
                }
                false
            }
            Event::Key { key: Key::AltRight, .. } => {
                self.close();
                true
            }
            Event::Key { key, .. } if *key == Key::Tab || function(*key) => {
                self.close();
                true
            }
            Event::Key { repeat: true, .. } => false,
            Event::Key { key: Key::Escape, .. } => {
                self.back();
                false
            }
            Event::Key { key: Key::Backspace, .. } => {
                self.waiting.pop_back();
                if let Some(s) = &mut self.shown {
                    s.typed.pop();
                }
                false
            }
            Event::Key { key, .. } => {
                if let Some(c) = letter(*key)
                    && self.waiting.len() < MAX_WAITING
                {
                    self.waiting.push_back(c);
                    self.eats_text = true;
                } else if matches!(key, Key::ArrowLeft | Key::ArrowRight) {
                    self.waiting.clear();
                    self.scroll = Some(*key == Key::ArrowRight);
                }
                false
            }
            Event::Text(_) | Event::Ime(_) => {
                self.eats_text = false;
                false
            }
            Event::PointerButton { pressed: true, .. } | Event::Touch { .. } | Event::WindowFocused(false) => {
                self.close();
                self.alt = Alt::Up;
                true
            }
            Event::Copy | Event::Cut | Event::Paste(_) => {
                self.close();
                true
            }
            _ => true,
        }
    }

    /// Escape: the letters typed of a code first, then a level up, then out.
    fn back(&mut self) {
        self.waiting.clear();
        let Some(s) = &mut self.shown else { return };
        if !s.typed.is_empty() {
            s.typed.clear();
            return;
        }
        match s.at {
            At::Tabs => self.close(),
            At::Buttons(_) => *s = Shown::at(At::Tabs),
            At::Fold(ribbon, f) => {
                *s = Shown::at(At::Buttons(ribbon));
                self.closes = Some(f);
            }
        }
    }

    /// The letters typed, as far as the level they're for is drawn: a button's code whole presses
    /// it, by what a screen reader's press is to egui (the button's own click, if it's on).
    fn type_waiting(&mut self, ctx: &Context, viewport: egui::ViewportId, out: &mut Vec<Event>) {
        if let Some(right) = self.scroll.take() {
            self.scroll_to_hidden(right, out);
        }
        while let Some(shown) = self.shown.as_ref().filter(|s| s.ready) {
            let Some(c) = self.waiting.pop_front() else { return };
            let typed = format!("{}{c}", shown.typed);
            let begun = self.on_screen().any(|(_, code)| code.starts_with(&typed));
            let done = self.on_screen().find(|(_, code)| *code == typed).map(|(i, _)| (i.id, i.kind, i.enabled, i.ribbon));
            let Some(s) = &mut self.shown else { return };
            match done {
                Some((_, _, false, _)) => s.typed.clear(),
                Some((id, kind, true, ribbon)) => {
                    out.push(request(id, if kind == Kind::Field { Action::Focus } else { Action::Click }));
                    match kind {
                        Kind::Tab => *s = Shown::at(At::Buttons(ribbon)),
                        Kind::Fold(f) => *s = Shown::at(At::Fold(ribbon, f)),
                        Kind::Button | Kind::Field => {
                            // Closing a folded group's menu too.
                            self.close();
                            let before = ctx.viewport_for(viewport, |v| v.prev_pass.widgets.layers().map(|(l, _)| *l).collect());
                            self.pressed = (kind == Kind::Button).then_some(Pressed { left: PATIENCE, before });
                        }
                    }
                }
                // Of a longer code; or no button's: as if it hadn't been typed.
                None if begun => s.typed = typed,
                None => {}
            }
        }
    }

    /// Left and Right: the ribbon of a narrow window scrolls to the first button out of sight on
    /// that side.
    fn scroll_to_hidden(&self, right: bool, out: &mut Vec<Event>) {
        let Some(at) = self.shown.as_ref().map(|s| s.at) else { return };
        let level = || self.items.iter().filter(move |i| at.holds(i) && !i.measured);
        let seen = level().filter(|i| i.seen).map(|i| i.rect.center().x);
        let hidden = level().filter(|i| !i.seen).map(|i| (i.rect.center().x, i.id));
        let next = if right {
            let edge = seen.fold(f32::NEG_INFINITY, f32::max);
            hidden.filter(|(x, _)| *x > edge).min_by(|a, b| a.0.total_cmp(&b.0))
        } else {
            let edge = seen.fold(f32::INFINITY, f32::min);
            hidden.filter(|(x, _)| *x < edge).max_by(|a, b| a.0.total_cmp(&b.0))
        };
        if let Some((_, id)) = next {
            out.push(request(id, Action::ScrollIntoView));
        }
    }
}
