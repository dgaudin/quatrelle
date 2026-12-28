// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The Nextcloud window while files are picked, from top to bottom: the search, which has the
//! keyboard as the window opens; on the left the recent files, the favorites and the folders,
//! and the account when there are several; Back and the path; the list (`list.rs`); the files
//! picked, whatever the list shows; and Attach, which says how many.
//!
//! What is typed filters the list at once, and is looked for in every folder once the typing has
//! stopped for [`PAUSE`] (Enter: at once). The window is as big as the user makes it, within the
//! one it is over; in a small one, the three ways in are over the list.

use egui::{Key, Modifiers, Rect, pos2};
use quatrelle_engine::model::cloud::{NO_FAVORITES, TERM_MAX, search_term};

use super::list::Asked;
use super::*;

/// How long the typing stops before the search goes, in seconds.
const PAUSE: f64 = 0.4;
/// How long the recent files and the favorites rest before they are read again because files
/// changed, in seconds.
const READ_REST: i64 = 30;
/// The parts of a path measured at most, from its end: past them, they are in the menu.
const PARTS_MAX: usize = 16;
/// The window's size the first time, its smallest, and the width under which the ways in are over
/// the list.
const SIZE: egui::Vec2 = vec2(900.0, 600.0);
const LEAST: egui::Vec2 = vec2(420.0, 360.0);
const NARROW: f32 = 640.0;
/// The ways in, on the left.
const SIDE_W: f32 = 168.0;
const SIDE_ROW: f32 = 34.0;
/// A file picked, as its piece under the list.
const PIECE_H: f32 = 28.0;
const PIECE_W: f32 = 250.0;
/// What a piece has besides the name: its icon, its cross.
const PIECE_REST: f32 = 58.0;

fn search_id() -> egui::Id {
    egui::Id::unique("cloud-search")
}

/// The size of the window, as the user made it, while Quatrelle runs.
fn size_id() -> egui::Id {
    egui::Id::unique("cloud-window-size")
}

impl CloudForm {
    /// Something was typed: the list starts again from its top, the search waits for the typing to
    /// stop.
    pub(super) fn typed(&mut self, ui: &Ui) {
        self.typed_at = ui.input(|i| i.time);
        self.here.on = None;
        (self.here.scroll, self.restore) = (0.0, RESTORE);
    }

    fn clear_search(&mut self) {
        self.here.query.clear();
        self.asked = None;
        (self.here.scroll, self.restore, self.to_search) = (0.0, RESTORE, true);
    }

    /// Once drawn: what must be asked of the server is.
    fn settle(&mut self, ui: &Ui, s: &Session, acts: &mut Vec<Action>) {
        // A server without a search tells no recent files either: the folders in their place.
        if self.here.of == Place::Recent && !s.cloud_searches(&self.account) {
            let to = CloudScreen {
                of: Place::Folder(s.cloud_folder(&self.account)),
                query: std::mem::take(&mut self.here.query),
                ..CloudScreen::default()
            };
            self.show(s, to, acts);
            return;
        }
        // Its server said files changed: the place is read again, once what is on its way is here;
        // the list stays meanwhile, and what is picked too.
        let mut same = s.cloud.listings.iter().rev().filter(|(_, l)| l.account == self.account && l.of == self.here.of);
        let last = same.next().map(|(ask, l)| (*ask, l));
        let waiting = last.is_some_and(|(_, l)| l.is_waiting());
        if last.is_some_and(|(ask, _)| s.cloud_lost(ask)) {
            // Its answer never came: asked for again.
            self.read(s, acts);
        } else if last.is_some_and(|(_, l)| l.error.as_deref() == Some(NO_FAVORITES)) {
            // This server has no such list, whatever changes.
        } else if s.cloud_changes(&self.account) != self.changes && !waiting {
            // What looks through every folder rests in between: files may change all day long.
            let rest = if matches!(self.here.of, Place::Folder(_)) { 0 } else { READ_REST };
            if s.clock.now.saturating_sub(self.read_at) >= rest {
                self.read(s, acts);
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_secs(5));
            }
        }
        let Some(term) = search_term(&self.here.query) else {
            self.asked = None;
            return;
        };
        if !self.search_again && !s.cloud_searches(&self.account) {
            return;
        }
        let named = Place::Named(term.clone());
        let lost = |(ask, l): (&u64, &quatrelle_engine::Listed)| l.account == self.account && l.of == named && s.cloud_lost(*ask);
        if self.asked.as_ref() == Some(&term) && !s.cloud.listings.iter().any(lost) {
            return;
        }
        let left = self.typed_at + PAUSE - ui.input(|i| i.time);
        if left > 0.0 {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(left.clamp(0.01, PAUSE)));
            return;
        }
        let (id, mut p) = self.asking(&named);
        if std::mem::take(&mut self.search_again) {
            p["again"] = json!(true);
        }
        acts.push(Action::Run(id, p));
        self.asked = Some(term);
    }
}

pub(super) fn draw(ui: &mut Ui, f: &mut CloudForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    let popup = egui::Popup::is_any_open(ui.ctx());
    if !popup {
        shortcuts(ui, f, s, acts);
    }
    // The dialog's margins and borders, and its row of buttons under what is drawn here.
    let screen = ui.ctx().content_rect();
    let wanted = ui.data(|d| d.get_temp::<egui::Vec2>(size_id())).unwrap_or(SIZE);
    let room = screen.size() - vec2(24.0, 52.0);
    let outer = wanted.max(LEAST).min(room.max(vec2(280.0, 260.0)));
    let (width, height) = (outer.x - 46.0, outer.y - 86.0);
    ui.set_width(width);
    let top = ui.cursor().top();
    title(ui, t, "Attach from Nextcloud");
    search(ui, f, t, popup);
    ui.add_space(8.0);
    let height = (height - (ui.cursor().top() - top)).max(120.0);
    let (_, body) = ui.allocate_space(vec2(width, height));
    let (side, mut main) = if outer.x < NARROW {
        let side = Rect::from_min_size(body.min, vec2(width, SIDE_ROW));
        (side, Rect::from_min_max(pos2(body.left(), side.bottom() + 4.0), body.max))
    } else {
        let side = Rect::from_min_size(body.min, vec2(SIDE_W, body.height()));
        (side, Rect::from_min_max(pos2(side.right() + 14.0, body.top()), body.max))
    };
    ways_in(ui, side, outer.x < NARROW, f, s, t, acts);
    // The files picked have their row before any is, so that a first click moves nothing under the
    // pointer; a second one when they need it and the window has the room.
    let rows = if outer.y >= 540.0 && pieces_width(ui, f, t) > main.width() - 16.0 { 2.0 } else { 1.0 };
    let tray = Rect::from_min_max(pos2(main.left(), main.bottom() - rows * (PIECE_H + 4.0) - 6.0), main.max);
    main.max.y = tray.top() - 6.0;
    let path = Rect::from_min_size(main.min, vec2(main.width(), 28.0));
    let head = Rect::from_min_size(path.left_bottom() + vec2(0.0, 2.0), vec2(main.width(), 24.0));
    let files = Rect::from_min_max(pos2(main.left(), head.bottom() + 1.0), main.max);
    let mut to = trail(ui, path, f, t);
    list::header(ui, head, f, t);
    if let Some(asked) = list::draw(ui, files, f, s, t, acts) {
        to = Some(asked);
    }
    picked(ui, tray, f, s, t, acts);
    let mut open = true;
    foot(ui, f, s, t, acts, &mut open);
    corner(ui, outer);
    match to {
        Some(Asked::Go(to, on)) => f.go(s, to, on, acts),
        Some(Asked::Back) => f.back(s, acts),
        Some(Asked::Up) => f.up(s, acts),
        Some(Asked::Attach) => {
            ui.memory_mut(|m| m.surrender_focus(list::list_id()));
            f.attach(s, acts);
        }
        Some(Asked::ReadAgain) => f.read(s, acts),
        Some(Asked::SearchAgain) => {
            (f.asked, f.search_again) = (None, true);
            f.typed_at = f64::NEG_INFINITY;
        }
        None => {}
    }
    f.settle(ui, s, acts);
    open
}

/// The window's own keys, before a field has them: Ctrl+F the search, Alt+Left (or the mouse's
/// button) back, Escape empties the search before it closes the window.
fn shortcuts(ui: &Ui, f: &mut CloudForm, s: &Session, acts: &mut Vec<Action>) {
    if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
        f.to_search = true;
    }
    if ui.input_mut(|i| i.consume_key(Modifiers::ALT, Key::ArrowLeft)) || ui.input(|i| i.pointer.button_pressed(egui::PointerButton::Extra1)) {
        f.back(s, acts);
    }
    if ui.input(|i| i.key_pressed(Key::Escape)) {
        let kept = f.leaving.take().is_some()
            || !f.here.query.is_empty() && {
                f.clear_search();
                true
            };
        if kept {
            ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        }
    }
    // In the search: down to the list; Enter doesn't wait for the pause, then goes to what was
    // found; with nothing typed, Backspace goes up (pressed again, not held to empty the search).
    if ui.memory(|m| m.has_focus(search_id())) {
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown)) {
            f.to_list = true;
        }
        // (One kept down is dropped before the dialog is drawn: `dialogs/keys.rs`.)
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
            f.typed_at = f64::NEG_INFINITY;
            f.to_list = f.lines.as_ref().is_some_and(|l| l.files().next().is_some());
        }
        let pressed = |e: &egui::Event| matches!(e, egui::Event::Key { key: Key::Backspace, pressed: true, repeat: false, .. });
        if f.here.query.is_empty() && ui.input(|i| i.events.iter().any(pressed)) {
            f.up(s, acts);
        }
    }
}

/// The search: a magnifier, what is typed, and a cross to empty it.
fn search(ui: &mut Ui, f: &mut CloudForm, t: &Tokens, popup: bool) {
    let focused = ui.memory(|m| m.has_focus(search_id()));
    let edge = egui::Stroke::new(1.5, if focused { t.accent } else { t.border });
    let frame = egui::Frame::new().fill(if t.dark { t.bg } else { t.surface }).stroke(edge).corner_radius(6).inner_margin(Margin::symmetric(10, 4));
    let mut clear = false;
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(18.0, 24.0), Sense::hover());
            crate::icons::paint(ui.painter(), crate::icons::centered(r, 16.0), Icon::Search, t.dim);
            let field = egui::TextEdit::singleline(&mut f.here.query)
                .id(search_id())
                .hint_text(tl!("Search for a file by its name, in every folder"))
                .char_limit(TERM_MAX)
                .font(theme::regular(14.0))
                .frame(egui::Frame::NONE)
                .align(egui::Align2::LEFT_CENTER)
                .min_size(vec2(0.0, 24.0))
                .desired_width(ui.available_width() - widgets::TINY_ICON_BUTTON - 8.0)
                .text_color(t.text);
            let resp = ui.add(field);
            resp.ctx.accesskit_node_builder(resp.id, |n| {
                n.set_role(egui::accesskit::Role::SearchInput);
                n.set_label(tl!("Search for a file by its name, in every folder"));
            });
            if resp.changed() {
                f.typed(ui);
            }
            // It has the keyboard as the window opens, and whenever nothing else has.
            let free = !popup && !f.to_list && ui.memory(|m| m.focused().is_none());
            if std::mem::take(&mut f.to_search) || free {
                // With its arrows at once: one pressed right after a letter typed on the list goes back
                // down to it, not to a button.
                ui.memory_mut(|m| m.request_focus_with_filter(resp.id, list::KEYS));
                let end = egui::text::CCursor::new(f.here.query.chars().count());
                let mut state = egui::TextEdit::load_state(ui.ctx(), resp.id).unwrap_or_default();
                state.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
                state.store(ui.ctx(), resp.id);
            }
            if !f.here.query.is_empty() {
                clear = widgets::tiny_icon_button(ui, Icon::Close, "Clear search", t).clicked();
            }
        });
    });
    if clear {
        f.clear_search();
    }
}

/// The recent files, the favorites, the folders; the account under them, when there are several.
fn ways_in(ui: &mut Ui, r: Rect, narrow: bool, f: &mut CloudForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) {
    let several = f.accounts.len() > 1;
    let ways =
        [(View::Recent, Icon::Clock, tl!("Recent")), (View::Favorites, Icon::Star, tl!("Favorites")), (View::Files, Icon::Folder, tl!("All files"))];
    let accounts_w = if several { (r.width() * 0.3).clamp(90.0, 200.0) } else { 0.0 };
    let each = (r.width() - if narrow { accounts_w } else { 0.0 }) / 3.0;
    for (n, (view, icon, label)) in (0u8..).zip(ways) {
        let n = f32::from(n);
        let cell = if narrow {
            Rect::from_min_size(r.min + vec2(n * each, 0.0), vec2(each - 4.0, SIDE_ROW))
        } else {
            Rect::from_min_size(r.min + vec2(0.0, n * (SIDE_ROW + 2.0)), vec2(r.width(), SIDE_ROW))
        };
        let there = view != View::Recent || s.cloud_searches(&f.account);
        let on = view_of(&f.here.of) == view;
        let resp = widgets::pressable(ui, cell, egui::Id::unique(("cloud-way", view.code())), there);
        widgets::named(ui, &resp, label, there, Some(on));
        if on {
            ui.painter().rect_filled(cell, 6.0, t.accent_soft);
        } else if there && resp.hovered() {
            ui.painter().rect_filled(cell, 6.0, t.hover);
        }
        let color = if there { t.text } else { t.quiet_text() };
        let icon_at = Rect::from_center_size(pos2(cell.left() + 18.0, cell.center().y), vec2(16.0, 16.0));
        crate::icons::paint(ui.painter(), icon_at, icon, if on { t.accent } else { t.dim });
        let font = if on { theme::bold(13.5) } else { theme::regular(13.5) };
        let g = widgets::one_line(ui, label, font, color, cell.width() - 38.0);
        ui.painter().galley(pos2(cell.left() + 34.0, cell.center().y - g.size().y / 2.0), g, color);
        if resp.clicked() {
            acts.push(Action::Run("cloud.view", json!({"view": view.code()})));
            // The folders from the one last seen; from there, their root.
            let to = match view {
                View::Recent => Place::Recent,
                View::Favorites => Place::Favorites,
                View::Files if on => Place::Folder("/".into()),
                View::Files => Place::Folder(s.cloud_folder(&f.account)),
            };
            f.go(s, to, None, acts);
        }
        if !there {
            resp.on_disabled_hover_text(tl!("This Nextcloud server doesn't offer its recent files."));
        }
    }
    if several {
        accounts(ui, r, narrow, accounts_w, f, s, t, acts);
    }
}

/// The account whose Nextcloud is shown.
#[allow(clippy::too_many_arguments)]
fn accounts(ui: &mut Ui, r: Rect, narrow: bool, narrow_w: f32, f: &mut CloudForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) {
    let at = if narrow {
        Rect::from_min_max(pos2(r.right() - narrow_w + 4.0, r.top() + 4.0), r.max)
    } else {
        Rect::from_min_max(pos2(r.left(), r.bottom() - 48.0), r.max)
    };
    let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("cloud-accounts").max_rect(at));
    if !narrow {
        ui.label(RichText::new(tl!("Account")).color(t.dim).small());
    }
    let email = |id: &str| s.account(id).map_or_else(|| id.to_string(), |a| a.config.email.clone());
    let mut to = None;
    let shown =
        egui::ComboBox::from_id_salt("cloud-account").width(at.width() - 4.0).truncate().selected_text(email(&f.account)).show_ui(&mut ui, |ui| {
            for id in &f.accounts {
                if ui.selectable_label(f.account == *id, email(id)).clicked() && f.account != *id {
                    to = Some(id.clone());
                }
            }
        });
    shown.response.ctx.accesskit_node_builder(shown.response.id, |n| n.set_label(tl!("Account")));
    match to {
        // The files picked are of this one: they go with it, said first.
        Some(id) if !f.picked.is_empty() => f.leaving = Some(id),
        Some(id) => f.change_account(s, id, acts),
        None => {}
    }
}

/// Back, then the path, each part a way to it: too long, it is cut in its middle, the start and
/// the end in sight, what is left out in a menu.
fn trail(ui: &mut Ui, r: Rect, f: &mut CloudForm, t: &Tokens) -> Option<Asked> {
    let mut to = None;
    let back = Rect::from_min_size(r.min, vec2(28.0, r.height()));
    let can = !f.before.is_empty();
    let resp = widgets::pressable(ui, back, egui::Id::unique("cloud-back"), can);
    widgets::named(ui, &resp, tl!("Back"), can, None);
    if can && resp.hovered() {
        ui.painter().rect_filled(back, 4.0, t.hover);
    }
    crate::icons::paint(ui.painter(), crate::icons::centered(back, 16.0), Icon::Back, if can { t.text } else { t.faint });
    if resp.on_hover_text(tl!("Back")).clicked() {
        to = Some(Asked::Back);
    }
    let mut row = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("cloud-trail")
            .max_rect(Rect::from_min_max(pos2(back.right() + 6.0, r.top()), r.max))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    row.spacing_mut().item_spacing.x = 4.0;
    let path = match &f.here.of {
        Place::Recent => {
            row.label(RichText::new(tl!("Recent files")).font(theme::bold(14.0)).color(t.text));
            return to;
        }
        Place::Favorites => {
            row.label(RichText::new(tl!("Favorites")).font(theme::bold(14.0)).color(t.text));
            return to;
        }
        Place::Folder(path) => path.clone(),
        Place::Named(_) => return to,
    };
    let parts: Vec<&str> = path.split('/').filter(|x| !x.is_empty()).collect();
    let names: Vec<String> = std::iter::once(tl!("All files").to_string()).chain(parts.iter().map(|p| shown(p))).collect();
    let folder = |n: usize| Place::Folder(format!("/{}", parts.get(..n).unwrap_or_default().join("/")));
    let last = names.len().saturating_sub(1);
    let font = |n: usize| if n == last { theme::bold(14.0) } else { theme::regular(14.0) };
    // A name is cut past a third of the line; the start, then as many of the last ones as fit.
    let most = (row.available_width() / 3.0).max(90.0);
    let measured = names.len().saturating_sub(PARTS_MAX);
    let laid = |(n, name): (usize, &String)| {
        let color = if n == last { t.text } else { t.accent };
        (n == 0 || n >= measured).then(|| widgets::one_line(&row, name, font(n), color, most))
    };
    let galleys: Vec<Option<Arc<egui::Galley>>> = names.iter().enumerate().map(laid).collect();
    let gap = 20.0;
    // One that isn't measured never fits.
    let wide = |n: usize| galleys.get(n).and_then(Option::as_ref).map_or(f32::INFINITY, |g| g.size().x) + gap;
    let mut room = row.available_width() - wide(0) - wide(last);
    let all: f32 = (1..last).map(wide).sum();
    let mut from = 1;
    if all > room {
        room -= 24.0 + gap;
        from = last;
        while from > 1 && wide(from - 1) <= room {
            from -= 1;
            room -= wide(from);
        }
    }
    let sep = |ui: &mut Ui| {
        let (r, _) = ui.allocate_exact_size(vec2(8.0, 16.0), Sense::hover());
        crate::icons::paint(ui.painter(), crate::icons::centered(r, 9.0), Icon::ChevronRight, t.dim);
    };
    // One part of the path: whether it was clicked. The last is where we are.
    let part = |ui: &mut Ui, n: usize| {
        let Some(g) = galleys.get(n).and_then(Option::as_ref) else { return false };
        let here = n == last;
        let (r, resp) = ui.allocate_exact_size(g.size(), if here { Sense::hover() } else { Sense::click() });
        let name = names.get(n).map(String::as_str).unwrap_or_default();
        if here {
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, name));
        } else {
            widgets::named(ui, &resp, name, true, None);
        }
        if resp.hovered() && !here {
            ui.painter().hline(r.x_range(), r.bottom(), egui::Stroke::new(1.0, t.accent));
        }
        ui.painter().galley(r.min, Arc::clone(g), t.text);
        resp.on_hover_text(name).clicked() && !here
    };
    let mut chosen = part(&mut row, 0).then_some(0);
    if from > 1 {
        sep(&mut row);
        let more = row.menu_button("…", |ui| {
            widgets::tall_menu(ui, |ui| {
                for (n, name) in names.iter().enumerate().take(from).skip(1) {
                    if ui.button((widgets::menu_icon(Some(Icon::Folder)), widgets::shorten(name, 60))).clicked() {
                        chosen = Some(n);
                        ui.close();
                    }
                }
            });
        });
        let label = tl!("Folders in between");
        more.response.ctx.accesskit_node_builder(more.response.id, |n| n.set_label(label));
        more.response.on_hover_text(label);
    }
    for n in from..=last {
        sep(&mut row);
        if part(&mut row, n) {
            chosen = Some(n);
        }
    }
    chosen.map(|n| Asked::Go(folder(n), None)).or(to)
}

/// The name of a file picked, on its piece.
fn piece_name(ui: &Ui, e: &CloudEntry, t: &Tokens) -> Arc<egui::Galley> {
    widgets::one_line(ui, &shown(&e.name), theme::regular(12.5), t.text, PIECE_W - PIECE_REST)
}

/// How wide the pieces of the files picked are, side by side.
fn pieces_width(ui: &Ui, f: &CloudForm, t: &Tokens) -> f32 {
    f.picked.iter().map(|e| piece_name(ui, e, t).size().x + PIECE_REST + 6.0).sum()
}

/// The files picked, each with its cross, whatever the list shows; how to pick, before any is.
/// Another account asked for while files are picked: they'd go, said first.
fn picked(ui: &mut Ui, r: Rect, f: &mut CloudForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) {
    ui.painter().rect(r, 6.0, t.chrome, egui::Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
    let inner = r.shrink2(vec2(8.0, 5.0));
    let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("cloud-picked").max_rect(inner));
    ui.set_clip_rect(r.intersect(ui.clip_rect()));
    if f.leaving.is_some() {
        leaving(&mut ui, inner, f, s, t, acts);
        return;
    }
    if f.picked.is_empty() {
        let hint = tl!("Click a file to choose it, a folder to open it.");
        let line = egui::UiBuilder::new().max_rect(r.shrink2(vec2(8.0, 2.0))).layout(egui::Layout::left_to_right(egui::Align::Center));
        ui.new_child(line).add(egui::Label::new(RichText::new(hint).color(t.dim).font(theme::regular(12.5))).wrap());
        return;
    }
    let mut gone = None;
    // The second click of a double-click on the list, which may have brought a second row under it.
    let second = ui.input(|i| i.pointer.button_double_clicked(egui::PointerButton::Primary));
    egui::ScrollArea::vertical().id_salt("cloud-picked-rows").auto_shrink([false, false]).max_height(inner.height()).show(&mut ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
        ui.horizontal_wrapped(|ui| {
            for (n, e) in f.picked.iter().enumerate() {
                let name = shown(&e.name);
                let g = piece_name(ui, e, t);
                let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + PIECE_REST, PIECE_H), Sense::hover());
                ui.painter().rect(r, 5.0, t.surface, egui::Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
                let icon = crate::icons::of_file(e.mime.as_deref().unwrap_or_default(), &e.name);
                crate::icons::paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 16.0, r.center().y), vec2(15.0, 15.0)), icon, t.dim);
                ui.painter().galley(pos2(r.left() + 29.0, r.center().y - g.size().y / 2.0), g, t.text);
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &name));
                resp.on_hover_text(format!("{name}\n{}", list::placed_in(&parent(&e.path))));
                let cross = Rect::from_center_size(pos2(r.right() - 14.0, r.center().y), vec2(20.0, 20.0));
                let x = ui.interact(cross, egui::Id::unique(("cloud-unpick", &e.path)), Sense::click());
                let label = tf!("Remove {name}", name = name);
                widgets::named(ui, &x, &label, true, None);
                if x.hovered() {
                    ui.painter().rect_filled(cross, 4.0, t.hover);
                }
                crate::icons::paint(ui.painter(), crate::icons::centered(cross, 11.0), Icon::Close, if x.hovered() { t.text } else { t.dim });
                if x.on_hover_text(label).clicked() && !second {
                    gone = Some(n);
                }
            }
        });
    });
    if let Some(n) = gone.filter(|n| *n < f.picked.len()) {
        f.picked.remove(n);
        f.error = None;
        f.keep_picked(acts);
    }
}

/// Another account's files: the ones picked are let go, on this click only.
fn leaving(ui: &mut Ui, r: Rect, f: &mut CloudForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) {
    let mut go = None;
    ui.allocate_ui_with_layout(r.size(), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if ui.button(tl!("Keep them")).clicked() {
            go = Some(false);
        }
        if ui.button(tl!("Change account")).clicked() {
            go = Some(true);
        }
        let why = tl!("The files chosen are of this account: changing lets them go.");
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.add(egui::Label::new(RichText::new(why).color(t.text)).wrap());
        });
    });
    match (go, f.leaving.clone()) {
        (Some(true), Some(id)) => f.change_account(s, id, acts),
        (Some(false), _) => f.leaving = None,
        _ => {}
    }
}

/// How many files are picked and how big, or what went wrong; Attach and Cancel.
fn foot(ui: &mut Ui, f: &mut CloudForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>, open: &mut bool) {
    let n = f.picked.len();
    let size = f.picked.iter().filter_map(|e| e.size).fold(0u64, u64::saturating_add);
    let size = widgets::size_text(size);
    let (label, sum) = match n {
        0 => (tl!("Attach").to_string(), String::new()),
        1 => (tl!("Attach 1 file").to_string(), tf!("1 file, {size}", size = size)),
        _ => (tf!("Attach {n} files", n = n), tf!("{n} files, {size}", n = n, size = size)),
    };
    // Said while they are picked, not once all are.
    let copies = f.too_many_links(s);
    let sum = if copies { tf!("{sum}, as copies only: a message holds at most {n} links", sum = sum, n = MAX_LINKS) } else { sum };
    let mut attach = false;
    button_row(ui, |ui| {
        attach = widgets::primary_button_as(ui, &label, t, n > 0).clicked();
        if ui.button(tl!("Cancel")).clicked() {
            *open = false;
        }
        let (text, color) = match &f.error {
            Some(e) => (e.clone(), t.danger),
            None => (sum, if copies { t.warn } else { t.dim }),
        };
        if !text.is_empty() && ui.available_width() > 60.0 {
            // In what is left of the row, without widening it: the dialog is as wide as its buttons
            // need, and would never narrow with the window.
            let left = egui::UiBuilder::new()
                .id_salt("cloud-sum")
                .max_rect(ui.available_rect_before_wrap())
                .layout(egui::Layout::left_to_right(egui::Align::Center));
            ui.new_child(left).add(egui::Label::new(RichText::new(&text).color(color)).truncate()).on_hover_text(&text);
        }
    });
    if attach {
        f.attach(s, acts);
    }
}

/// The corner that makes the window bigger or smaller: it stays centred, so it grows both ways.
fn corner(ui: &mut Ui, outer: egui::Vec2) {
    let center = ui.ctx().content_rect().center();
    let end = center + outer / 2.0;
    let grip = Rect::from_min_max(end - vec2(18.0, 18.0), end - vec2(2.0, 2.0));
    let mut free = ui.new_child(egui::UiBuilder::new().id_salt("cloud-corner").max_rect(grip));
    free.set_clip_rect(grip.expand(2.0));
    let resp = free.interact(grip, egui::Id::unique("cloud-corner"), Sense::DRAG).on_hover_and_drag_cursor(egui::CursorIcon::ResizeNwSe);
    let color = free.visuals().widgets.noninteractive.fg_stroke.color.gamma_multiply(if resp.hovered() || resp.dragged() { 1.0 } else { 0.5 });
    for d in [4.0, 8.0, 12.0] {
        let (a, b) = (pos2(grip.right() - 2.0 - d, grip.bottom() - 2.0), pos2(grip.right() - 2.0, grip.bottom() - 2.0 - d));
        free.painter().line_segment([a, b], egui::Stroke::new(1.0, color));
    }
    if resp.dragged()
        && let Some(at) = resp.interact_pointer_pos()
    {
        let size = ((at - center) * 2.0).max(LEAST);
        ui.data_mut(|d| d.insert_temp(size_id(), size));
        ui.ctx().request_repaint();
    }
}
