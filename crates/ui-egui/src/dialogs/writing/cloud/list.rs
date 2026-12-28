// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The list of the Nextcloud window: its columns (a click sorts), its lines (`lines.rs`), of
//! which only those in sight are drawn, and what a click and the keyboard do in it.
//!
//! A click opens a folder and picks a file (another lets it go), so that nobody needs to know of
//! Ctrl or Shift, which work as elsewhere; a double-click attaches. The keyboard is on the list
//! as a whole, one line of it marked: the arrows move the mark, Enter opens or attaches, Space
//! picks, Backspace goes up, and letters go to the search.

use egui::{EventFilter, Key, Modifiers, PointerButton, Rect, pos2};
use quatrelle_engine::model::cloud::{NO_FAVORITES, NO_SEARCH, TERM_MAX, name_marks};

use super::lines::{Column, Line, Lines, Said, Section, Sort};
use super::*;

const SIZE_W: f32 = 84.0;
const DATE_W: f32 = 108.0;
/// The button that shows a file's folder.
const SHOW_W: f32 = 30.0;
/// Where a line's icon and its name start.
const ICON_X: f32 = 34.0;
const NAME_X: f32 = 60.0;

/// The keyboard's place in the window when it is on the list.
pub(super) fn list_id() -> egui::Id {
    egui::Id::unique("cloud-list")
}

/// The keys the list keeps for itself while it has the keyboard.
pub(super) const KEYS: EventFilter = EventFilter { tab: false, horizontal_arrows: true, vertical_arrows: true, escape: false };

/// What the list was asked to do.
pub(super) enum Asked {
    /// Go to a place, on a file of it.
    Go(Place, Option<String>),
    Back,
    Up,
    Attach,
    /// Ask again for the place, or for the search.
    ReadAgain,
    SearchAgain,
}

/// Where the columns are: a narrow list has no sizes, a narrower one no dates.
#[derive(Clone, Copy)]
struct Columns {
    /// Where the names end, the dates start and the sizes end.
    name: f32,
    date: Option<f32>,
    size: Option<f32>,
}

impl Columns {
    fn of(r: Rect) -> Columns {
        // Clear of the scroll bar.
        let right = r.right() - 20.0;
        let size = (r.width() >= 460.0).then_some(right);
        let after = if size.is_some() { right - SIZE_W } else { right };
        let date = (r.width() >= 340.0).then_some(after - DATE_W);
        Columns { name: date.unwrap_or(after) - 8.0, date, size }
    }
}

/// The columns' names, each with the way it sorts: a click sorts by it, another the other way.
pub(super) fn header(ui: &mut Ui, r: Rect, f: &mut CloudForm, t: &Tokens) {
    let cols = Columns::of(r);
    let sort = f.sort.unwrap_or(Sort::of(&f.here.of));
    let mut column = |ui: &mut Ui, by: Column, label: &str, from: f32, to: f32, right: bool| {
        let cell = Rect::from_min_max(pos2(from, r.top()), pos2(to, r.bottom()));
        let resp = ui.interact(cell, list_id().with(("column", label)), Sense::click());
        let on = sort.by == by;
        let g = widgets::one_line(ui, label, theme::regular(12.5), if on || resp.hovered() { t.text } else { t.dim }, cell.width() - 20.0);
        let x = if right { cell.right() - g.size().x } else { cell.left() };
        let arrow = pos2(if right { x - 10.0 } else { x + g.size().x + 10.0 }, cell.center().y);
        ui.painter().galley(pos2(x, cell.center().y - g.size().y / 2.0), g, t.dim);
        if on {
            let icon = if sort.down { Icon::ChevronDown } else { Icon::ChevronUp };
            crate::icons::paint(ui.painter(), Rect::from_center_size(arrow, vec2(10.0, 10.0)), icon, t.dim);
        }
        let way = match (on, sort.down) {
            (false, _) => String::new(),
            (true, true) => tl!("Descending").to_string(),
            (true, false) => tl!("Ascending").to_string(),
        };
        let said = if way.is_empty() { label.to_string() } else { format!("{label}, {way}") };
        widgets::named(ui, &resp, &said, true, Some(on));
        if resp.clicked() {
            f.sort = Some(if on { Sort { by, down: !sort.down } } else { Sort::first(by) });
            (f.here.scroll, f.restore) = (0.0, RESTORE);
        }
    };
    column(ui, Column::Name, tl!("Name"), r.left() + NAME_X, cols.name, false);
    if let Some(x) = cols.date {
        column(ui, Column::Modified, tl!("Modified"), x, x + DATE_W, false);
    }
    if let Some(x) = cols.size {
        column(ui, Column::Size, tl!("Size"), x - SIZE_W + 8.0, x, true);
    }
    ui.painter().hline(r.x_range(), r.bottom(), egui::Stroke::new(1.0, t.border));
}

/// The list; what was asked of it.
pub(super) fn draw(ui: &mut Ui, r: Rect, f: &mut CloudForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> Option<Asked> {
    let lines = Lines::of(f, s);
    f.lines = Some(Arc::clone(&lines));
    let focus = ui.interact(r, list_id(), Sense::focusable_noninteractive());
    ui.ctx().accesskit_node_builder(focus.id, |n| {
        n.set_role(egui::accesskit::Role::Group);
        n.set_label(tl!("Files on Nextcloud"));
    });
    if std::mem::take(&mut f.to_list) {
        ui.memory_mut(|m| m.request_focus_with_filter(focus.id, KEYS));
        // On the file it was asked to be on, once it is here; else on the first.
        if f.here.on.as_deref().is_none_or(|on| !lines.is_waiting() && lines.line_of(s, on).is_none()) {
            f.here.on = lines.files().next().and_then(|at| lines.entry(s, at)).map(|e| e.path.clone());
        }
        f.reveal = true;
    }
    let focused = ui.memory(|m| m.has_focus(focus.id));
    let mut asked = if focused { keys(ui, r, f, &lines, s, acts) } else { None };
    let cols = Columns::of(r);
    let mut area = egui::ScrollArea::vertical().id_salt("cloud-rows").auto_shrink([false, false]).max_height(r.height());
    // Scrolled while what was found is still on its way, it stays where it was put.
    let turned = |i: &egui::InputState| i.smooth_scroll_delta.y != 0.0 && i.pointer.hover_pos().is_some_and(|p| r.contains(p));
    if f.restore > 0 && !lines.is_waiting() && lines.is_searching() && (f.reveal || ui.input(turned)) {
        f.restore = 0;
    }
    // Back where it was, once what was there is.
    if f.restore > 0 && !lines.is_waiting() && (f.here.scroll <= 0.0 || !lines.is_searching()) {
        area = area.vertical_scroll_offset(f.here.scroll);
        f.restore -= 1;
        ui.ctx().request_repaint();
    }
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt("cloud-files").max_rect(r));
    child.set_clip_rect(r.intersect(ui.clip_rect()));
    let out = area.show_viewport(&mut child, |ui, seen| {
        ui.set_height(lines.height);
        let origin = ui.min_rect().min;
        let width = ui.available_width();
        let count = lines.files().count();
        crate::a11y::list(ui, tl!("Files on Nextcloud"), u32::try_from(count).unwrap_or(u32::MAX));
        let place = |at: usize| {
            let (top, height) = (lines.tops.get(at).copied().unwrap_or(0.0), lines.lines.get(at).map_or(0.0, Line::height));
            Rect::from_min_size(origin + vec2(0.0, top), vec2(width, height))
        };
        if f.reveal
            && f.restore == 0
            && let Some(at) = f.here.on.as_deref().and_then(|on| lines.line_of(s, on))
        {
            f.reveal = false;
            ui.scroll_to_rect(place(at), None);
        }
        let first = lines.tops.partition_point(|top| *top < seen.min.y).saturating_sub(1);
        let mut nth = lines.files().take_while(|at| *at < first).count();
        for (at, line) in lines.lines.iter().enumerate().skip(first) {
            let r = place(at);
            if r.top() - origin.y > seen.max.y {
                break;
            }
            match line {
                Line::Heading(from) => heading(ui, r, *from, f, t),
                Line::Said(said) => {
                    if let Some(again) = words(ui, r, said, f, t) {
                        asked = Some(if again { Asked::ReadAgain } else { Asked::SearchAgain });
                    }
                }
                Line::File { placed, .. } => {
                    let Some(e) = lines.entry(s, at) else { continue };
                    let on = focused && f.here.on.as_deref() == Some(&e.path);
                    let (resp, show) = row(ui, r, e, *placed, on, f, &cols, s, t);
                    crate::a11y::in_list(ui.ctx(), resp.id, u32::try_from(nth).unwrap_or(u32::MAX));
                    if on {
                        ui.ctx().set_accesskit_focus(resp.id);
                    }
                    nth = nth.saturating_add(1);
                    if show {
                        f.to_list = true;
                        asked = Some(Asked::Go(Place::Folder(parent(&e.path)), Some(e.path.clone())));
                    } else if resp.clicked() {
                        ui.memory_mut(|m| m.request_focus_with_filter(focus.id, KEYS));
                        asked = clicked(ui, f, &lines, s, at, e, acts).or(asked.take());
                    }
                }
            }
        }
    });
    if f.restore == 0 {
        f.here.scroll = out.state.clamped_offset().y;
    }
    asked
}

/// A click on the file `e`, on the line `at`.
fn clicked(ui: &Ui, f: &mut CloudForm, lines: &Lines, s: &Session, at: usize, e: &CloudEntry, acts: &mut Vec<Action>) -> Option<Asked> {
    let (again, mods) = ui
        .input(|i| (i.pointer.button_double_clicked(PointerButton::Primary) || i.pointer.button_triple_clicked(PointerButton::Primary), i.modifiers));
    // Who double-clicks a folder has opened it by the first click: the second isn't for what
    // shows in its place.
    if again && f.moved {
        return None;
    }
    let same = again && f.clicked.as_ref() == Some(&e.path);
    (f.clicked, f.moved) = (Some(e.path.clone()), false);
    f.here.on = Some(e.path.clone());
    if e.folder {
        return Some(Asked::Go(Place::Folder(e.path.clone()), None));
    }
    if same {
        // Its first click may have let it go. One too many isn't left out without a word.
        f.add(e);
        f.keep_picked(acts);
        return f.is_picked(&e.path).then_some(Asked::Attach);
    }
    let from = f.anchor.as_deref().filter(|_| mods.shift).and_then(|a| lines.line_of(s, a));
    match from {
        Some(from) => {
            for line in from.min(at)..=from.max(at) {
                if let Some(e) = lines.entry(s, line) {
                    f.add(e);
                }
            }
        }
        None => f.toggle(e),
    }
    f.keep_picked(acts);
    None
}

/// What the keyboard does on the list.
fn keys(ui: &mut Ui, r: Rect, f: &mut CloudForm, lines: &Lines, s: &Session, acts: &mut Vec<Action>) -> Option<Asked> {
    let files: Vec<usize> = lines.files().collect();
    let on = f.here.on.as_deref().and_then(|on| lines.line_of(s, on)).and_then(|at| files.iter().position(|x| *x == at));
    // As many as are in sight, less one kept.
    let each = lines.files().next().and_then(|at| lines.lines.get(at)).map_or(lines::ROW, Line::height);
    let page = i64::from(((r.height() / each).floor() as i32).saturating_sub(1).max(1));
    let last = i64::try_from(files.len()).unwrap_or(i64::MAX).saturating_sub(1);
    let key = |ui: &mut Ui, k: Key| ui.input_mut(|i| i.count_and_consume_key(Modifiers::NONE, k) > 0);
    // What picks, opens or attaches takes a press of its own: kept down, a key says nothing more.
    let pressed = |ui: &mut Ui, k: Key| {
        let anew = |e: &egui::Event| matches!(e, egui::Event::Key { key, pressed: true, repeat: false, .. } if *key == k);
        ui.input(|i| i.events.iter().any(anew)) && key(ui, k)
    };
    let now = on.and_then(|n| i64::try_from(n).ok());
    let mut to = None;
    if key(ui, Key::ArrowDown) {
        to = Some(now.map_or(0, |n| n.saturating_add(1)));
    }
    if key(ui, Key::ArrowUp) {
        // Past the first is the search.
        if now.is_none_or(|n| n == 0) {
            f.to_search = true;
        } else {
            to = now.map(|n| n.saturating_sub(1));
        }
    }
    for (k, target) in [
        (Key::PageDown, now.unwrap_or(0).saturating_add(page)),
        (Key::PageUp, now.unwrap_or(0).saturating_sub(page)),
        (Key::Home, 0),
        (Key::End, last),
    ] {
        if key(ui, k) {
            to = Some(target);
        }
    }
    if let Some(to) = to.filter(|_| last >= 0) {
        let line = usize::try_from(to.clamp(0, last)).ok().and_then(|n| files.get(n));
        f.here.on = line.and_then(|at| lines.entry(s, *at)).map(|e| e.path.clone());
        f.reveal = true;
        return None;
    }
    let e = on.and_then(|n| files.get(n)).and_then(|at| lines.entry(s, *at)).cloned();
    if pressed(ui, Key::Space)
        && let Some(e) = e.as_ref().filter(|e| !e.folder)
    {
        f.toggle(e);
        f.keep_picked(acts);
    }
    if pressed(ui, Key::Enter) {
        let e = e?;
        if e.folder {
            f.to_list = true;
            return Some(Asked::Go(Place::Folder(e.path), None));
        }
        // The ones picked; without any, the one the keyboard is on.
        if f.picked.is_empty() {
            f.toggle(&e);
            f.keep_picked(acts);
        }
        return Some(Asked::Attach);
    }
    if pressed(ui, Key::Backspace) {
        if f.here.query.is_empty() {
            return Some(Asked::Up);
        }
        // What is typed is corrected, from its end, where the next ones go.
        f.here.query.pop();
        f.typed(ui);
        f.to_search = true;
        return None;
    }
    // Letters are for the search.
    let typed: String = ui.input(|i| i.events.iter().filter_map(|e| if let egui::Event::Text(t) = e { Some(t.as_str()) } else { None }).collect());
    if !typed.trim().is_empty() {
        let room = TERM_MAX.saturating_sub(f.here.query.chars().count());
        f.here.query.extend(typed.chars().take(room));
        f.typed(ui);
        f.to_search = true;
    }
    None
}

fn heading(ui: &mut Ui, r: Rect, from: Section, f: &CloudForm, t: &Tokens) {
    let text = match (from, &f.here.of) {
        (Section::Elsewhere, _) => tl!("Elsewhere on Nextcloud"),
        (Section::Here, Place::Recent) => tl!("Among the recent files"),
        (Section::Here, Place::Favorites) => tl!("Among the favorites"),
        (Section::Here, _) => tl!("In this folder"),
    };
    let at = Rect::from_min_max(pos2(r.left() + 8.0, r.bottom() - 22.0), pos2(r.right() - 8.0, r.bottom() - 2.0));
    let g = widgets::one_line(ui, text, theme::bold(12.5), t.dim, at.width());
    let resp = ui.interact(at, list_id().with(("heading", from == Section::Here)), Sense::hover());
    ui.ctx().accesskit_node_builder(resp.id, |n| {
        n.set_role(egui::accesskit::Role::Heading);
        n.set_label(text);
    });
    ui.painter().galley(at.left_top(), g, t.dim);
}

/// What there is to say: whether the place (`true`) or the search is asked for again.
fn words(ui: &mut Ui, r: Rect, said: &Said, f: &CloudForm, t: &Tokens) -> Option<bool> {
    let (text, color) = match said {
        Said::Loading => (tl!("Loading…").to_string(), t.dim),
        Said::Searching => (tl!("Searching…").to_string(), t.dim),
        Said::NotAsked => (tl!("Quatrelle couldn't ask Nextcloud for these files.").to_string(), t.warn),
        Said::Refused(why) => (refusal(&f.here.of, why), t.warn),
        Said::Empty => {
            let text = match f.here.of {
                Place::Recent => tl!("No recent files."),
                Place::Favorites => tl!("No favorites yet: on Nextcloud, mark a file or a folder with the star to find it here."),
                _ => tl!("This folder is empty."),
            };
            (text.to_string(), t.dim)
        }
        Said::MoreHere(n) => (tf!("Only the first {n} items of this folder are shown.", n = n), t.dim),
        Said::SearchNotAsked => (tl!("Quatrelle couldn't ask Nextcloud for this search.").to_string(), t.warn),
        Said::SearchFailed(why) => (tf!("Nextcloud couldn't search: {why}", why = crate::i18n::error(why)), t.warn),
        Said::NoSearch => (tl!("This Nextcloud server doesn't offer a search: only the files shown here are filtered.").to_string(), t.dim),
        Said::OneMoreLetter => (tl!("Type one more letter to look in every folder.").to_string(), t.dim),
        Said::Nothing => (tl!("No file has this name on Nextcloud.").to_string(), t.dim),
        Said::NothingElse => (tl!("No other file has this name on Nextcloud.").to_string(), t.dim),
        Said::MoreFound(n) => (tf!("Only the first {n} files found are shown: type more of the name.", n = n), t.dim),
    };
    let mut again = None;
    let mut line = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(("said", std::mem::discriminant(said)))
            .max_rect(r.shrink2(vec2(8.0, 6.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    if matches!(said, Said::Loading | Said::Searching) {
        line.spinner();
    }
    let button = said.again().map_or(0.0, |_| widgets::plain_button_w(&line, "Try again") + 12.0);
    let room = (line.available_width() - button).max(80.0);
    let resp = line.allocate_ui_with_layout(vec2(room, r.height() - 12.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_max_width(room);
        ui.add(egui::Label::new(RichText::new(&text).color(color)).wrap())
    });
    // Heard as it comes: the keyboard is elsewhere.
    line.ctx().accesskit_node_builder(resp.inner.id, |n| n.set_live(egui::accesskit::Live::Polite));
    if let Some(place) = said.again()
        && line.button(tl!("Try again")).clicked()
    {
        again = Some(place);
    }
    again
}

/// Why a place couldn't be listed, in words.
fn refusal(of: &Place, e: &str) -> String {
    use quatrelle_engine::model::NextcloudError;
    if e == NextcloudError::SignIn.to_string() {
        tl!("Sign in to Nextcloud again, in the account's settings").to_string()
    } else if e == NO_FAVORITES {
        tl!("This Nextcloud server doesn't offer its list of favorites.").to_string()
    } else if e == NO_SEARCH {
        tl!("This Nextcloud server doesn't offer its recent files.").to_string()
    } else if e == (NextcloudError::Busy { retry_after: None }).to_string() {
        tl!("The Nextcloud server is busy; try again in a moment").to_string()
    } else if !matches!(of, Place::Folder(_)) {
        tf!("Nextcloud couldn't list these files: {why}", why = crate::i18n::error(e))
    } else if e == NextcloudError::Gone.to_string() || e.starts_with("Nextcloud answered 404") {
        tl!("This folder is no longer on Nextcloud").to_string()
    } else {
        tf!("Nextcloud couldn't list this folder: {why}", why = crate::i18n::error(e))
    }
}

/// A folder's path as it is read: "Clients › Contracts", the root by its name.
pub(super) fn placed_in(folder: &str) -> String {
    let parts: Vec<String> = folder.split('/').filter(|x| !x.is_empty()).map(shown).collect();
    if parts.is_empty() { tl!("All files").to_string() } else { parts.join(" › ") }
}

/// When a file was last changed, as in the list of messages, yesterday by its name.
fn when(at: i64, s: &Session) -> String {
    let days = s.clock.local_day(s.clock.now).saturating_sub(s.clock.local_day(at));
    if days == 1 { tl!("Yesterday").to_string() } else { crate::i18n::date(&dates::list_time(at, &s.clock)) }
}

/// The name, the letters looked for in bold, cut to `width`.
fn name_galley(ui: &Ui, name: &str, query: &str, picked: bool, t: &Tokens, width: f32) -> Arc<egui::Galley> {
    let marks = if query.trim().is_empty() { Vec::new() } else { name_marks(name, query).unwrap_or_default() };
    let format = |bold: bool| egui::TextFormat {
        font_id: if bold { theme::bold(13.5) } else { theme::regular(13.5) },
        color: t.text,
        background: if bold && !picked { t.accent_soft } else { egui::Color32::TRANSPARENT },
        ..Default::default()
    };
    let mut job = egui::text::LayoutJob::default();
    let mut from = 0;
    for mark in marks {
        for (part, bold) in [(name.get(from..mark.start), false), (name.get(mark.clone()), true)] {
            if let Some(part) = part.filter(|p| !p.is_empty()) {
                job.append(part, 0.0, format(bold));
            }
        }
        from = mark.end;
    }
    if let Some(rest) = name.get(from..).filter(|p| !p.is_empty()) {
        job.append(rest, 0.0, format(false));
    }
    job.wrap = egui::text::TextWrapping { max_width: width.max(1.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    ui.painter().layout_job(job)
}

/// A box ticked or not, at the start of a file's line.
fn tick(ui: &Ui, center: egui::Pos2, on: bool, t: &Tokens) {
    let r = Rect::from_center_size(center, vec2(15.0, 15.0));
    if on {
        ui.painter().rect_filled(r, 3.0, t.accent);
        let at = |x: f32, y: f32| pos2(r.left() + x, r.top() + y);
        ui.painter().add(egui::Shape::line(vec![at(3.5, 7.8), at(6.4, 10.6), at(11.6, 4.8)], egui::Stroke::new(1.8, t.on_accent)));
    } else {
        ui.painter().rect(r, 3.0, t.surface, egui::Stroke::new(1.0, t.dim), egui::StrokeKind::Inside);
    }
}

/// A file or folder: its box (a file's), icon, name, folder (`placed`), star, date and size; its
/// response, and whether its folder is asked for. `on`: the keyboard's.
#[allow(clippy::too_many_arguments)]
fn row(
    ui: &mut Ui,
    r: Rect,
    e: &CloudEntry,
    placed: bool,
    on: bool,
    f: &CloudForm,
    cols: &Columns,
    s: &Session,
    t: &Tokens,
) -> (egui::Response, bool) {
    let resp = ui.interact(r, list_id().with(&e.path), Sense::CLICK);
    let picked = f.is_picked(&e.path);
    let ground = r.shrink2(vec2(2.0, 1.0));
    if picked {
        ui.painter().rect_filled(ground, 4.0, t.accent_soft);
    } else if resp.hovered() {
        ui.painter().rect_filled(ground, 4.0, t.hover_row);
    }
    if on {
        ui.painter().rect_stroke(ground, 4.0, egui::Stroke::new(1.5, t.accent), egui::StrokeKind::Inside);
    }
    if !e.folder {
        tick(ui, pos2(r.left() + 18.0, r.center().y), picked, t);
    }
    let icon = if e.folder { Icon::Folder } else { crate::icons::of_file(e.mime.as_deref().unwrap_or_default(), &e.name) };
    let icon_at = Rect::from_center_size(pos2(r.left() + ICON_X + 9.0, r.center().y), vec2(18.0, 18.0));
    crate::icons::paint(ui.painter(), icon_at, icon, if e.folder { t.accent } else { t.dim });
    // At the end of the name's column: the star, "copy only", the way to its folder.
    let mut end = r.left() + (cols.name - r.left()).max(NAME_X + 40.0);
    let mut show = false;
    if placed {
        let button = Rect::from_center_size(pos2(end - SHOW_W / 2.0, r.center().y), vec2(26.0, 26.0));
        let b = ui.interact(button, list_id().with(("folder-of", &e.path)), Sense::click());
        widgets::named(ui, &b, tl!("Show its folder"), true, None);
        if b.hovered() {
            ui.painter().rect_filled(button, 4.0, t.hover);
        }
        crate::icons::paint(ui.painter(), crate::icons::centered(button, 16.0), Icon::FolderOpen, if b.hovered() { t.text } else { t.dim });
        show |= b.on_hover_text(tl!("Show its folder")).clicked();
        end -= SHOW_W + 4.0;
    }
    if e.favorite {
        crate::icons::paint(ui.painter(), Rect::from_center_size(pos2(end - 8.0, r.center().y), vec2(14.0, 14.0)), Icon::Star, t.warn);
        end -= 20.0;
    }
    let unshared = !e.folder && !e.shareable;
    if unshared {
        let g = widgets::one_line(ui, tl!("copy only"), theme::regular(11.5), t.dim, 90.0);
        let x = end - g.size().x - 2.0;
        ui.painter().galley(pos2(x, r.center().y - g.size().y / 2.0), g, t.dim);
        end = x - 6.0;
    }
    let name = shown(&e.name);
    let left = r.left() + NAME_X;
    let width = end - left - 6.0;
    let g = name_galley(ui, &name, &f.here.query, picked, t, width);
    let cut = g.elided;
    let folder = placed.then(|| placed_in(&parent(&e.path)));
    match &folder {
        Some(folder) => {
            ui.painter().galley(pos2(left, r.center().y - g.size().y - 0.5), g, t.text);
            let under = widgets::one_line(ui, folder, theme::regular(11.5), t.dim, width);
            ui.painter().galley(pos2(left, r.center().y + 1.5), under, t.dim);
        }
        None => {
            ui.painter().galley(pos2(left, r.center().y - g.size().y / 2.0), g, t.text);
        }
    }
    let at = e.modified.filter(|d| *d > 0);
    let date = at.map(|d| when(d, s)).unwrap_or_default();
    let small = theme::regular(12.5);
    if let Some(x) = cols.date {
        let g = widgets::one_line(ui, &date, small.clone(), t.dim, DATE_W - 8.0);
        ui.painter().galley(pos2(x, r.center().y - g.size().y / 2.0), g, t.dim);
    }
    let size = if e.folder { String::new() } else { e.size.map(widgets::size_text).unwrap_or_default() };
    if e.folder {
        // It opens.
        let x = cols.size.or(cols.date.map(|x| x + DATE_W)).unwrap_or(cols.name);
        crate::icons::paint(ui.painter(), Rect::from_center_size(pos2(x - 6.0, r.center().y), vec2(12.0, 12.0)), Icon::ChevronRight, t.dim);
    } else if let Some(x) = cols.size {
        ui.painter().text(pos2(x, r.center().y), egui::Align2::RIGHT_CENTER, &size, small, t.dim);
    }
    let kind = if e.folder { tl!("Folder") } else { "" };
    let star = if e.favorite { tl!("Favorite") } else { "" };
    let mark = if unshared { tl!("copy only") } else { "" };
    widgets::listed_as(&resp, picked, &[&name, kind, folder.as_deref().unwrap_or_default(), star, mark, &date, &size]);
    // The whole of it, for a name cut short and a date in few letters.
    let mut tip = name;
    if let Some(folder) = &folder {
        tip.push_str(&format!("\n{folder}"));
    }
    if let Some(d) = at {
        tip.push_str(&format!("\n{}", crate::i18n::date(&dates::full_time(d, &s.clock))));
    }
    if unshared {
        tip.push_str(&format!("\n{}", tl!("This file can't be shared by a link: it can only be attached as a copy")));
    }
    let mut resp = if cut || tip.contains('\n') { resp.on_hover_text(tip) } else { resp };
    if e.folder {
        resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    if placed {
        resp.context_menu(|ui| {
            if ui.button((widgets::menu_icon(Some(Icon::FolderOpen)), tl!("Show its folder"))).clicked() {
                show = true;
                ui.close();
            }
        });
    }
    (resp, show)
}
