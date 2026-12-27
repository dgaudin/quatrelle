// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The ribbon by its letters, as Office's key tips: Alt pressed and let go alone, or F10, shows a
//! letter on each tab; a tab's shows one on each of its buttons; a button's presses it, as a click
//! would. Escape goes back a level, then out; a click, or a key with Ctrl or Alt, goes out.
//!
//! The windows that have a ribbon (the main one, a message's, one being written) say what they
//! draw while the letters are shown, and only then: a row ([`row`]), its tabs ([`tab`]) and its
//! buttons ([`name`], which the drawn widgets call themselves). The keys are read before egui
//! hands them to anyone ([`KeyTips::input_hook`], `input.rs`): with the letters shown, nothing
//! typed reaches the text that has the keyboard, and it keeps it.

use std::collections::VecDeque;

use egui::{Align2, Context, Id, LayerId, Order, Rect, Response, Ui, vec2};

use crate::theme::{self, Tokens};

mod input;
pub(crate) mod letters;

/// A row of a ribbon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Level {
    /// Its tabs, and what's beside them.
    Tabs,
    /// The tab's buttons.
    Buttons,
}

/// What a letter's button is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Button,
    Tab,
    /// A group folded into a button: its letter shows those of what it holds.
    Fold(Id),
    /// A box to type in: its letter puts the keyboard there.
    Field,
}

/// A button drawn in a ribbon's row.
#[derive(Clone, Debug)]
struct Item {
    id: Id,
    name: String,
    rect: Rect,
    /// In sight: drawn, and not scrolled or cut away.
    seen: bool,
    /// Drawn out of sight, to be measured (a folded group's).
    measured: bool,
    enabled: bool,
    ribbon: Id,
    level: Level,
    /// The folded group it's in.
    fold: Option<Id>,
    kind: Kind,
}

/// Which letters are shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum At {
    /// Every ribbon's tabs.
    Tabs,
    Buttons(Id),
    Fold(Id, Id),
}

impl At {
    fn holds(self, i: &Item) -> bool {
        match self {
            At::Tabs => i.level == Level::Tabs,
            At::Buttons(r) => i.level == Level::Buttons && i.ribbon == r && i.fold.is_none(),
            At::Fold(r, f) => i.level == Level::Buttons && i.ribbon == r && i.fold == Some(f),
        }
    }

    /// The buttons whose letters are given out together.
    fn shares(self, i: &Item) -> bool {
        match self {
            At::Tabs => i.level == Level::Tabs,
            At::Buttons(r) | At::Fold(r, _) => i.level == Level::Buttons && i.ribbon == r,
        }
    }
}

/// The letters shown in a window.
#[derive(Clone, Debug)]
struct Shown {
    at: At,
    /// The letters typed of a code of several.
    typed: String,
    /// The passes drawn at this level with nothing to put a letter on.
    empty: u8,
    /// The level has been drawn, and the same twice: the letters typed mean its buttons.
    ready: bool,
    /// The buttons of its last pass: a tab just opened, or a window made narrower, still settles
    /// which groups are drawn small or folded, and a button pressed then would be gone.
    last: Vec<Id>,
    /// The passes it hasn't settled in.
    unsettled: u8,
}

impl Shown {
    fn at(at: At) -> Shown {
        Shown { at, typed: String::new(), empty: 0, ready: false, last: Vec::new(), unsettled: 0 }
    }
}

/// Alt, from its press on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Alt {
    #[default]
    Up,
    /// Down, and nothing else since.
    Alone,
    /// Something else was done with it: let go, it shows nothing.
    Used,
}

/// A row being drawn, on its layer.
#[derive(Clone, Copy, Debug)]
struct Row {
    ribbon: Id,
    level: Level,
    fold: Option<Id>,
    layer: LayerId,
}

/// A button was pressed by its letter: the menu it opens takes the keyboard.
#[derive(Clone, Debug)]
struct Pressed {
    /// The passes left to wait for the menu.
    left: u8,
    /// The layers there were before.
    before: Vec<LayerId>,
}

/// One window's letters.
#[derive(Default)]
struct Window {
    /// It drew a ribbon in its last pass: Alt means something there.
    ribbon: bool,
    alt: Alt,
    shown: Option<Shown>,
    /// Letters typed that wait for their level to be drawn.
    waiting: VecDeque<char>,
    /// Left or Right (`true`) pressed: the buttons scrolled away on that side are to be shown.
    scroll: Option<bool>,
    /// The text of a letter typed is still to come: it's no one's.
    eats_text: bool,
    rows: Vec<Row>,
    items: Vec<Item>,
    /// The items' codes, as last drawn.
    codes: Vec<String>,
    pressed: Option<Pressed>,
    /// The folded group whose menu closes.
    closes: Option<Id>,
}

/// Items kept track of in a pass, at most.
const MAX_ITEMS: usize = 600;
/// How many passes a level may take to be drawn (a menu opens out of sight first).
const PATIENCE: u8 = 6;

pub(crate) struct KeyTips {
    windows: egui::ViewportIdMap<Window>,
    /// Alt alone shows them: not on a Mac, where Option types characters, nor in the browser,
    /// whose own menu it opens.
    alt_alone: bool,
    /// F10 is the user's own (`keymap.json`): it isn't the ribbon's.
    f10_taken: bool,
    tokens: Option<Tokens>,
}

impl Default for KeyTips {
    fn default() -> KeyTips {
        KeyTips { windows: Default::default(), alt_alone: !cfg!(any(target_os = "macos", target_arch = "wasm32")), f10_taken: false, tokens: None }
    }
}

/// A row being drawn: what's named until it's dropped is its.
pub(crate) struct Drawing(Option<Context>);

impl Drop for Drawing {
    fn drop(&mut self) {
        if let Some(ctx) = &self.0 {
            with(ctx, |w| w.rows.pop());
        }
    }
}

/// The window drawn now, while its letters are shown.
fn with<R>(ctx: &Context, f: impl FnOnce(&mut Window) -> R) -> Option<R> {
    let viewport = ctx.viewport_id();
    ctx.with_plugin(|p: &mut KeyTips| p.windows.get_mut(&viewport).filter(|w| w.shown.is_some()).map(f)).flatten()
}

/// A row of the ribbon `ribbon` begins in `ui`: its buttons are what's named until the value
/// given back is dropped, less what's on another layer (a menu's items).
#[must_use]
pub(crate) fn row(ui: &Ui, ribbon: Id, level: Level) -> Drawing {
    let row = Row { ribbon, level, fold: None, layer: ui.layer_id() };
    let viewport = ui.ctx().viewport_id();
    ui.ctx().with_plugin(|p: &mut KeyTips| p.windows.entry(viewport).or_default().ribbon = true);
    Drawing(with(ui.ctx(), |w| w.rows.push(row)).map(|()| ui.ctx().clone()))
}

/// The buttons of the folded group `fold` begin in `ui`: the menu it opened, or out of sight.
#[must_use]
pub(crate) fn fold(ui: &Ui, fold: Id) -> Drawing {
    let layer = ui.layer_id();
    let begun = with(ui.ctx(), |w| {
        let row = w.rows.last().copied()?;
        w.rows.push(Row { fold: Some(fold), layer, ..row });
        Some(())
    });
    Drawing(begun.flatten().map(|()| ui.ctx().clone()))
}

fn add(ui: &Ui, r: &Response, name: &str, enabled: bool, kind: Kind) {
    let seen = ui.is_visible() && ui.clip_rect().contains(r.rect.center());
    with(ui.ctx(), |w| {
        let Some(row) = w.rows.last().filter(|row| row.layer == r.layer_id) else { return };
        if w.items.len() >= MAX_ITEMS || w.items.iter().any(|i| i.id == r.id && i.fold == row.fold) {
            return;
        }
        w.items.push(Item {
            id: r.id,
            name: letters::bare(name).chars().take(80).collect(),
            rect: r.rect,
            seen,
            measured: !ui.is_visible(),
            enabled,
            ribbon: row.ribbon,
            level: row.level,
            fold: row.fold,
            kind,
        });
    });
}

/// `r` is called `name` by a screen reader too, unless it says its own (a list to choose in says
/// only what's chosen).
fn called(ui: &Ui, r: &Response, name: &str) {
    ui.ctx().accesskit_node_builder(r.id, |n| {
        if n.label().is_none_or(|l| l.trim().is_empty()) && n.labelled_by().is_empty() {
            n.set_label(name);
        }
    });
}

/// The button `r`, named `name` (translated), in the row being drawn, if one is.
pub(crate) fn name(ui: &Ui, r: &Response, name: &str) {
    called(ui, r, name);
    add(ui, r, name, r.enabled() && r.sense.senses_click(), Kind::Button);
}

/// The same for a drawn button, whose response doesn't say it's off.
pub(crate) fn drawn(ui: &Ui, r: &Response, name: &str, enabled: bool) {
    add(ui, r, name, enabled && r.sense.senses_click(), Kind::Button);
}

/// A tab: its letter shows its buttons'.
pub(crate) fn tab(ui: &Ui, r: &Response, name: &str) {
    add(ui, r, name, r.enabled(), Kind::Tab);
}

/// A box to type in.
pub(crate) fn field(ui: &Ui, r: &Response, name: &str) {
    called(ui, r, name);
    add(ui, r, name, r.enabled(), Kind::Field);
}

/// The button of the folded group `fold`.
pub(crate) fn folded(ui: &Ui, r: &Response, name: &str, fold: Id) {
    add(ui, r, name, r.enabled(), Kind::Fold(fold));
}

/// Whether the menu of the folded group `fold` is done with: one of its buttons was pressed by its
/// letter, or Escape went back from it.
pub(crate) fn fold_done(ctx: &Context, fold: Id) -> bool {
    let viewport = ctx.viewport_id();
    ctx.with_plugin(|p: &mut KeyTips| {
        let w = p.windows.get_mut(&viewport)?;
        (w.closes == Some(fold)).then(|| w.closes = None)
    })
    .flatten()
    .is_some()
}

/// Show the letters of the ribbon drawn next (`view.keyTips` by a key of the user's own).
pub(super) fn ask(ctx: &Context) {
    if busy(ctx) {
        return;
    }
    let viewport = ctx.viewport_id();
    ctx.with_plugin(|p: &mut KeyTips| p.windows.entry(viewport).or_default().show());
    ctx.request_repaint();
}

/// Alt was used in `viewport`: a character typed by its code (`alt_code.rs`), whose digits aren't
/// seen as keys here.
pub(crate) fn alt_used(ctx: &Context, viewport: egui::ViewportId) {
    ctx.with_plugin(|p: &mut KeyTips| p.windows.entry(viewport).or_default().alt = Alt::Used);
}

/// Before the window's keys are read: whether F10 is the user's own, and the window's colours.
pub(crate) fn prepare(ctx: &Context, f10_taken: bool, t: Tokens) {
    ctx.with_plugin(|p: &mut KeyTips| {
        p.f10_taken = f10_taken;
        p.tokens = Some(t);
    });
}

/// Whether a menu opened over the window has the keyboard: the arrows, Enter and Escape are its.
pub(crate) fn in_menu(ctx: &Context) -> bool {
    egui::Popup::is_any_open(ctx)
        && !ctx.text_edit_focused()
        && ctx
            .memory(|m| m.focused())
            .and_then(|id| ctx.viewport(|v| v.prev_pass.widgets.get(id).map(|w| w.layer_id.order)))
            .is_some_and(|o| o != Order::Background)
}

/// A dialog holds the window, or a menu is open: the letters aren't shown under it.
fn busy(ctx: &Context) -> bool {
    ctx.memory(|m| m.top_modal_layer()).is_some() || egui::Popup::is_any_open(ctx)
}

/// Whether a dialog is drawn in this pass of the window (egui says which held the last one, and
/// of the window drawn last): its layer takes the clicks of the whole window.
fn dialog_drawn(ctx: &Context) -> bool {
    let whole = ctx.content_rect().shrink(1.0);
    ctx.viewport(|v| {
        let over = |l: &LayerId, rects: &[egui::WidgetRect]| {
            l.order == Order::Foreground && rects.iter().any(|r| r.sense.senses_click() && r.rect.contains_rect(whole))
        };
        v.this_pass.widgets.layers().any(|(l, rects)| over(l, rects))
    })
}

impl Window {
    fn show(&mut self) {
        self.close();
        self.shown = Some(Shown::at(At::Tabs));
    }

    fn close(&mut self) {
        if let Some(Shown { at: At::Fold(_, f), .. }) = self.shown.take() {
            self.closes = Some(f);
        }
        self.waiting.clear();
        self.items.clear();
        self.codes.clear();
        self.rows.clear();
    }

    /// The codes of the items of `at`'s level, each in its item's place; empty for the others. A
    /// button measured out of sight and drawn as well is one, its letters the same both times; a
    /// folded group's own button comes after the rest, so folding one changes no other's letters.
    fn give_codes(&mut self, at: At) {
        let mut keys: Vec<(&str, usize)> = Vec::new();
        let mut of: Vec<Option<usize>> = Vec::with_capacity(self.items.len());
        let mut times_drawn: std::collections::HashMap<(&str, bool), usize> = std::collections::HashMap::new();
        for folds in [false, true] {
            if folds {
                times_drawn.clear();
            }
            let begun = keys.len();
            for (n, i) in self.items.iter().enumerate() {
                if !folds {
                    of.push(None);
                }
                if !at.shares(i) || matches!(i.kind, Kind::Fold(_)) != folds {
                    continue;
                }
                let times = times_drawn.entry((&i.name, i.measured)).or_default();
                let key = (i.name.as_str(), *times);
                *times += 1;
                let k = keys.iter().skip(begun).position(|x| *x == key).map(|k| k + begun).unwrap_or_else(|| {
                    keys.push(key);
                    keys.len() - 1
                });
                if let Some(slot) = of.get_mut(n) {
                    *slot = Some(k);
                }
            }
        }
        let codes = letters::assign(keys.iter().map(|(name, _)| *name));
        self.codes = of.into_iter().map(|k| k.and_then(|k| codes.get(k)).cloned().unwrap_or_default()).collect();
    }

    /// The buttons whose letters are on screen, with their codes.
    fn on_screen(&self) -> impl Iterator<Item = (&Item, &str)> {
        let at = self.shown.as_ref().map(|s| s.at);
        self.items
            .iter()
            .zip(&self.codes)
            .filter(move |(i, code)| i.seen && !code.is_empty() && at.is_some_and(|at| at.holds(i)))
            .map(|(i, code)| (i, code.as_str()))
    }
}

/// How large a letter's badge is drawn.
pub(crate) const SIZE: f32 = 11.5;
/// Where a small button's name begins, past its picture.
const PICTURE: f32 = 22.0;

impl KeyTips {
    /// The letters over the buttons drawn, and in what a screen reader reads of them.
    fn draw(&mut self, ui: &Ui) {
        let ctx = ui.ctx();
        let viewport = ctx.viewport_id();
        let t = self.tokens.unwrap_or_else(Tokens::light);
        let Some(w) = self.windows.get_mut(&viewport) else { return };
        let Some(at) = w.shown.as_ref().map(|s| s.at) else { return };
        // A dialog came up in this pass, by itself (a password asked again, a reminder): the next
        // key is for it.
        if dialog_drawn(ctx) {
            w.close();
            ctx.request_repaint();
            return;
        }
        w.rows.clear();
        w.give_codes(at);
        let ids: Vec<Id> = w.on_screen().map(|(i, _)| i.id).collect();
        let any = !ids.is_empty();
        let Some(shown) = w.shown.as_mut() else { return };
        let settled = shown.last == ids;
        shown.unsettled = if settled { 0 } else { shown.unsettled.saturating_add(1) };
        shown.ready = any && (settled || shown.unsettled > PATIENCE);
        shown.last = ids;
        if any && !shown.ready {
            ctx.request_repaint();
        }
        if !any {
            shown.empty = shown.empty.saturating_add(1);
            // Nothing to put a letter on (no ribbon here, a tab with nothing in it): out.
            if shown.empty > PATIENCE {
                w.close();
            }
            ctx.request_repaint();
            return;
        }
        shown.empty = 0;
        let typed = shown.typed.clone();
        if !w.waiting.is_empty() {
            ctx.request_repaint();
        }
        // The text that has the keyboard keeps it, its composing keyboard set aside: a letter
        // typed here is none of its.
        ctx.output_mut(|o| o.ime = None);
        let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::unique("key-tips")));
        for (i, code) in w.on_screen() {
            ctx.accesskit_node_builder(i.id, |n| n.set_access_key(code));
            let Some(left) = code.strip_prefix(typed.as_str()) else { continue };
            let color = if i.enabled { t.surface } else { t.surface.gamma_multiply(0.75) };
            let fill = if i.enabled { t.text } else { t.dim };
            let galley = painter.layout_no_wrap(left.to_string(), theme::bold(SIZE), color);
            // Under a tab's name, a large button's picture and name; over a small one's picture,
            // its name left to be read.
            let size = galley.size() + vec2(8.0, 1.0);
            let middle = if i.level == Level::Tabs {
                egui::pos2(i.rect.center().x, i.rect.bottom() + 5.0)
            } else if i.rect.height() > 44.0 {
                egui::pos2(i.rect.center().x, i.rect.bottom() + 1.0)
            } else if i.rect.width() > 40.0 {
                egui::pos2(i.rect.left() + PICTURE - size.x / 2.0, i.rect.center().y + 2.0)
            } else {
                egui::pos2(i.rect.center().x, i.rect.bottom() - 5.0)
            };
            let screen = ctx.content_rect();
            let badge = Align2::CENTER_CENTER.anchor_size(middle, size);
            // Whole in the window, even at its edge.
            let into = vec2((screen.left() - badge.left()).max(0.0) - (badge.right() - screen.right()).max(0.0), 0.0);
            let badge = badge.translate(into);
            painter.rect(badge, 3.0, fill, egui::Stroke::new(1.0, t.surface), egui::StrokeKind::Outside);
            painter.galley(badge.center() - galley.size() / 2.0, galley, color);
        }
    }

    /// The menu a button pressed by its letter opened takes the keyboard, on its first item.
    fn menu_takes_keyboard(&mut self, ctx: &Context) {
        let viewport = ctx.viewport_id();
        let Some(w) = self.windows.get_mut(&viewport) else { return };
        let Some(p) = &mut w.pressed else { return };
        let first = ctx.viewport(|v| {
            let widgets = &v.this_pass.widgets;
            let new = widgets.layers().find(|(l, rects)| {
                l.order == Order::Foreground && !p.before.contains(l) && rects.iter().any(|x| x.visible && x.enabled && x.sense.is_focusable())
            });
            new.and_then(|(_, rects)| rects.iter().find(|x| x.visible && x.enabled && x.sense.is_focusable()).map(|x| x.id))
        });
        if let Some(id) = first.filter(|_| egui::Popup::is_any_open(ctx)) {
            if !ctx.text_edit_focused() {
                ctx.memory_mut(|m| m.request_focus(id));
            }
            w.pressed = None;
        } else if p.left == 0 {
            w.pressed = None;
        } else {
            p.left -= 1;
            ctx.request_repaint();
        }
    }
}

/// The letters on screen in the main window: each button's name, its code, its place and whether
/// it's on; `None` while none are shown.
#[cfg(test)]
pub(crate) fn on_screen(ctx: &Context) -> Option<Vec<(String, String, Rect, bool)>> {
    ctx.with_plugin(|p: &mut KeyTips| {
        let w = p.windows.get(&egui::ViewportId::ROOT).filter(|w| w.shown.is_some())?;
        Some(w.on_screen().map(|(i, code)| (i.name.clone(), code.to_string(), i.rect, i.enabled)).collect())
    })
    .flatten()
}

/// Every letter given in the level shown, on screen or not, by name.
#[cfg(test)]
pub(crate) fn given(ctx: &Context) -> Vec<(String, String)> {
    let all = ctx.with_plugin(|p: &mut KeyTips| {
        let w = p.windows.get(&egui::ViewportId::ROOT)?;
        Some(w.items.iter().zip(&w.codes).filter(|(_, c)| !c.is_empty()).map(|(i, c)| (i.name.clone(), c.clone())).collect())
    });
    all.flatten().unwrap_or_default()
}

impl egui::plugin::Plugin for KeyTips {
    fn debug_name(&self) -> &'static str {
        "key-tips"
    }

    fn input_hook(&mut self, ctx: &Context, raw: &mut egui::RawInput) {
        self.keys(ctx, raw);
    }

    fn on_begin_pass(&mut self, ui: &mut Ui) {
        if let Some(w) = self.windows.get_mut(&ui.ctx().viewport_id()) {
            w.ribbon = false;
            w.items.clear();
            w.codes.clear();
            w.rows.clear();
        }
    }

    fn on_end_pass(&mut self, ui: &mut Ui) {
        self.menu_takes_keyboard(ui.ctx());
        self.draw(ui);
    }
}
