// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! F6 and Shift+F6: the keyboard goes round the main window's panes (the ribbon, the folder
//! pane, the message list, the reading pane, the To-Do bar; the module's own in the others), as in
//! classic Outlook. The pane it goes to is outlined until the mouse is used, and a screen reader
//! says its name. The message list's keys (the arrows, Enter, Delete, J, K…) are the window's own:
//! they act on it while no other pane was gone to.

use egui::{EventFilter, Id, Key, Rect};

use crate::*;

/// A pane of the main window, in the order F6 goes round them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Pane {
    Ribbon,
    /// The folders, or what the module has in their place.
    Folders,
    /// The messages.
    List,
    /// The message read or written, or the other modules' main part.
    Main,
    Todo,
}

impl Pane {
    /// Its name, as shown and said, in the module `m`.
    fn name(self, m: Module) -> &'static str {
        match (self, m) {
            (Pane::Ribbon, _) => tl!("Ribbon"),
            (Pane::Folders, Module::Mail) => tl!("Folder pane"),
            (Pane::Folders, _) => tl!("Side pane"),
            (Pane::List, _) => tl!("Message list"),
            (Pane::Main, Module::Mail) => tl!("Reading pane"),
            (Pane::Main, Module::Calendar) => tl!("Calendar"),
            (Pane::Main, Module::People) => tl!("People"),
            (Pane::Main, Module::Tasks) => tl!("Tasks"),
            (Pane::Main, Module::Notes) => tl!("Notes"),
            (Pane::Main, Module::Conversations | Module::Talk | Module::Webex) => tl!("Conversation"),
            (Pane::Todo, _) => tl!("To-Do bar"),
        }
    }
}

/// The panes drawn in a pass, and where F6 left the keyboard.
#[derive(Clone, Default)]
struct Panes {
    pass: u64,
    drawn: Vec<(Pane, Rect)>,
    /// The pane F6 went to, until the mouse is used.
    at: Option<Pane>,
    /// Its name is to be said, in this pass.
    said: u64,
    /// The widget each pane had the keyboard in last.
    kept: Vec<(Pane, Id)>,
    /// The one a pane would rather give it to first (the folder open).
    first: Vec<(Pane, Id)>,
}

fn state_id() -> Id {
    Id::unique("window-panes")
}

fn with<R>(ctx: &egui::Context, f: impl FnOnce(&mut Panes) -> R) -> R {
    ctx.data_mut(|d| f(d.get_temp_mut_or_default::<Panes>(state_id())))
}

/// `pane` is drawn in `rect`, this pass.
pub(crate) fn drawn(ctx: &egui::Context, pane: Pane, rect: Rect) {
    let pass = ctx.cumulative_pass_nr();
    with(ctx, |p| {
        if p.pass != pass {
            p.pass = pass;
            p.drawn.clear();
            p.first.clear();
        }
        if !p.drawn.iter().any(|(q, _)| *q == pane) {
            p.drawn.push((pane, rect));
        }
    });
}

/// The widget `r` of `pane` takes the keyboard first when F6 goes there: the folder open.
pub(crate) fn first(ctx: &egui::Context, pane: Pane, r: &egui::Response) {
    let id = r.id;
    with(ctx, |p| {
        if !p.first.iter().any(|(q, _)| *q == pane) {
            p.first.push((pane, id));
        }
    });
}

/// Whether `r` is an edge to resize by: thin, and long (a small arrow is a control as another).
fn is_edge(r: Rect) -> bool {
    let (thin, long) = (r.width().min(r.height()), r.width().max(r.height()));
    thin <= 12.0 && long > 60.0
}

/// The widgets of the window's own layer that can take the keyboard, in the order drawn. Not the
/// edges the panes are resized by, which are among them: F6 stopped there, on nothing to be seen.
fn takers(ctx: &egui::Context, within: Rect) -> Vec<Id> {
    ctx.viewport(|v| {
        v.prev_pass
            .widgets
            .get_layer(egui::LayerId::background())
            .filter(|w| w.enabled && w.visible && w.sense.is_focusable() && within.contains(w.rect.center()) && w.interact_rect.is_positive())
            .filter(|w| !is_edge(w.rect))
            .map(|w| w.id)
            .collect()
    })
}

/// The pane the keyboard is in: the one its widget is drawn in, else the one F6 went to.
fn current(ctx: &egui::Context, p: &Panes) -> Option<Pane> {
    let at = ctx.memory(|m| m.focused()).and_then(|id| ctx.read_response(id)).map(|r| r.rect.center());
    at.and_then(|c| p.drawn.iter().find(|(_, r)| r.contains(c)).map(|(q, _)| *q)).or(p.at)
}

/// Whether F6 put the keyboard in another pane than the messages': the plain keys (the arrows,
/// Enter, Delete…) are what has it there's, not the message list's.
pub(super) fn elsewhere(ctx: &egui::Context) -> Option<Pane> {
    let p = with(ctx, |p| p.clone());
    p.at?;
    current(ctx, &p).filter(|q| *q != Pane::List)
}

/// A pane's plain key while F6 put the keyboard in it: `Some(command)` for one the reading pane
/// scrolls by, `None` for one left to the widget that has it.
pub(super) fn plain_key(pane: Pane, module: Module, combo: &str) -> Option<(&'static str, Value)> {
    if pane != Pane::Main || module != Module::Mail {
        return None;
    }
    Some(match combo {
        "Down" => ("reading.scrollDown", json!({})),
        "Up" => ("reading.scrollUp", json!({})),
        "PageDown" => ("reading.scrollDown", json!({"page": true})),
        "PageUp" => ("reading.scrollUp", json!({"page": true})),
        _ => return None,
    })
}

impl MailApp {
    /// F6 (`back`: Shift+F6): the keyboard to the next pane drawn, round and round.
    pub(super) fn go_to_pane(&mut self, ctx: &egui::Context, back: bool) {
        let mut p = with(ctx, |p| p.clone());
        // Nothing to go round: the welcome page, no pane drawn in the last pass.
        if p.pass.saturating_add(2) <= ctx.cumulative_pass_nr() || p.drawn.is_empty() {
            return;
        }
        let mut panes: Vec<Pane> = p.drawn.iter().map(|(q, _)| *q).collect();
        panes.sort_unstable();
        let mail = self.session.module == Module::Mail;
        let from = current(ctx, &p).or(Some(if mail { Pane::List } else { Pane::Main })).filter(|q| panes.contains(q));
        // Where the pane left had the keyboard, for the next time.
        if let Some((from, id)) = from.zip(ctx.memory(|m| m.focused())) {
            p.kept.retain(|(q, _)| *q != from);
            p.kept.push((from, id));
        }
        let n = panes.len();
        let i = from.and_then(|q| panes.iter().position(|x| *x == q)).unwrap_or(0);
        let next = if back { i.checked_sub(1).unwrap_or(n.saturating_sub(1)) } else { (i + 1) % n.max(1) };
        let Some(&to) = panes.get(next) else { return };
        ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
        // The list's keys are the window's: it has the keyboard when nothing else does.
        if to != Pane::List
            && let Some((_, rect)) = p.drawn.iter().find(|(q, _)| *q == to)
        {
            let takers = takers(ctx, *rect);
            let known = |list: &[(Pane, Id)]| list.iter().find(|(q, id)| *q == to && takers.contains(id)).map(|(_, id)| *id);
            if let Some(id) = known(&p.kept).or_else(|| known(&p.first)).or_else(|| takers.first().copied()) {
                ctx.memory_mut(|m| m.request_focus(id));
            }
        }
        if to == Pane::List {
            self.ui.scroll_to_focus = true;
        }
        p.at = Some(to);
        p.said = ctx.cumulative_pass_nr();
        with(ctx, |kept| *kept = p);
        ctx.request_repaint();
    }

    /// The pane F6 went to: outlined, and its name said by a screen reader as it's gone to. Run
    /// once the panes are drawn.
    pub(crate) fn pane_reached(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if with(&ctx, |p| p.at.is_none()) {
            return;
        }
        // The mouse says where the user is from then on; a dialog or the File page is over it all.
        if ctx.input(|i| i.pointer.any_pressed()) || self.ui.dialog.is_some() || self.ui.backstage.is_some() {
            with(&ctx, |p| p.at = None);
            return;
        }
        let p = with(&ctx, |p| p.clone());
        let Some(pane) = current(&ctx, &p) else { return };
        let Some((_, rect)) = p.drawn.iter().find(|(q, _)| *q == pane).copied() else { return };
        let t = self.ui.tokens;
        ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, Id::unique("pane-outline"))).rect_stroke(
            rect.shrink(1.0),
            3.0,
            egui::Stroke::new(2.0, t.accent),
            egui::StrokeKind::Inside,
        );
        // Read out as it changes, whatever has the keyboard in it.
        let name = pane.name(self.session.module);
        let said = Id::unique("pane-said");
        ui.interact(Rect::from_min_size(rect.min, vec2(1.0, 1.0)), said, Sense::hover());
        ctx.accesskit_node_builder(said, |n| {
            n.set_role(egui::accesskit::Role::Status);
            n.set_live(egui::accesskit::Live::Polite);
            n.set_label(name);
            n.set_value(name);
        });
        // The reading pane's arrows scroll it: not egui's, which would go from button to button.
        if pane == Pane::Main
            && self.session.module == Module::Mail
            && !ctx.text_edit_focused()
            && let Some(id) = ctx.memory(|m| m.focused())
        {
            ctx.memory_mut(|m| m.set_focus_lock_filter(id, EventFilter { vertical_arrows: true, ..Default::default() }));
        }
    }
}

/// The function keys that work from a text box too: it has no use for them. (Shift+F10 is its
/// menu's.)
pub(super) fn beside_typing(key: Key, shift: bool) -> bool {
    matches!(key, Key::F6 | Key::F9 | Key::Escape) || matches!(key, Key::F10 | Key::F11) && !shift
}
