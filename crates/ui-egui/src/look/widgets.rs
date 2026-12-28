// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Small shared widgets: toolbar buttons, avatars, the welcome screen.

use egui::{Color32, CornerRadius, Response, RichText, Sense, Stroke, Ui, vec2};

use crate::icons::{self, Icon};
use crate::key_tips;
use crate::theme::{self, Tokens};
use crate::{Action, Dialog};

mod groups;
mod pills;
mod small;
pub use groups::*;
pub use pills::*;
pub use small::{checkbox_wrapped, small_button, small_more, small_stack, small_toggle};

/// A menu that can be taller than a low window: what doesn't fit scrolls, never off its foot.
pub fn tall_menu(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    // Over its edge, not beside its names: they keep their width.
    floating_scroll_bars(ui);
    let room = (ui.ctx().content_rect().height() - 24.0).max(120.0);
    egui::ScrollArea::vertical().max_height(room).min_scrolled_height(room).show(ui, add);
}

/// A ribbon button: icon over nothing, label to the right.
/// The ribbon's buttons as it's drawn: those from `icons_from` on are icons alone, their labels
/// tooltips (it didn't fit the window); how wide each label is, and how far right they reached.
#[derive(Clone, Debug, Default)]
pub struct RibbonFit {
    pub active: bool,
    pub icons_from: usize,
    pub count: usize,
    pub labels: Vec<f32>,
    pub right: f32,
}

impl RibbonFit {
    /// The first button to draw without its label so that the ribbon fits `room_right`: labels
    /// go from the end, as few as it takes.
    pub fn fit(&self, room_right: f32) -> usize {
        let hidden: f32 = self.labels.iter().skip(self.icons_from).sum();
        let need = self.right + hidden - room_right;
        let mut from = self.labels.len();
        let mut saved = 0.0;
        while need > 0.5 && saved < need && from > 0 {
            from -= 1;
            saved += self.labels.get(from).copied().unwrap_or(0.0);
        }
        from
    }
}

/// The scroll bars under `ui` take their own strip on the right instead of floating over the
/// rows (egui's default), as the folder pane's do: a count, a "read-only", a date or an A–Z index
/// drawn at the right of a row stays whole. The margin kept from the window's edge stays as it is.
pub fn solid_scroll_bars(ui: &mut Ui) {
    let margin = ui.spacing().scroll.bar_outer_margin;
    ui.spacing_mut().scroll = egui::style::ScrollStyle { bar_outer_margin: margin, ..egui::style::ScrollStyle::solid() };
}

/// The scroll bar under `ui` floats over what it scrolls, thin until hovered: a ribbon's, which
/// a strip of its own would push its buttons up for. It looks as the others do (as wide, in the
/// same grey), not as egui's floating one, drawn wider in the text's colour.
pub fn floating_scroll_bars(ui: &mut Ui) {
    let margin = ui.spacing().scroll.bar_outer_margin;
    let solid = egui::style::ScrollStyle::solid();
    ui.spacing_mut().scroll = egui::style::ScrollStyle {
        bar_outer_margin: margin,
        bar_width: solid.bar_width,
        foreground_color: false,
        ..egui::style::ScrollStyle::floating()
    };
}

pub fn ribbon_fit_id() -> egui::Id {
    egui::Id::unique("ribbon-fit")
}

/// While the ribbon is drawn: note a button (its label's width) and whether it goes without it.
fn ribbon_button(ui: &Ui, label_width: f32) -> bool {
    ui.ctx().data_mut(|d| {
        let f = d.get_temp_mut_or_default::<RibbonFit>(ribbon_fit_id());
        if !f.active {
            return false;
        }
        let i = f.count;
        f.count += 1;
        f.labels.push(label_width + 4.0);
        i >= f.icons_from
    })
}

fn reached(ui: &Ui, rect: egui::Rect) {
    ui.ctx().data_mut(|d| {
        let f = d.get_temp_mut_or_default::<RibbonFit>(ribbon_fit_id());
        if f.active {
            f.right = f.right.max(rect.right());
        }
    });
}

/// An icon alone, its label as the tooltip (a ribbon too wide for the window).
/// A button's background as the pointer comes and goes: the hover fades in and out (quickly),
/// a press shows at once.
fn hover_fill(ui: &Ui, resp: &Response, rect: egui::Rect, t: &Tokens, enabled: bool) {
    let k = crate::motion::toward(ui.ctx(), resp.id.with("hover"), enabled && resp.hovered(), crate::motion::FAST);
    if enabled && resp.is_pointer_button_down_on() {
        ui.painter().rect_filled(rect, 6.0, t.accent_soft);
    } else if k > 0.0 {
        ui.painter().rect_filled(rect, 6.0, t.hover.gamma_multiply(k));
    }
}

/// A drawn button's response at `rect`: clicked when `enabled`; else greyed out, which egui must
/// know of for the reason a caller gives (`on_disabled_hover_text`) to show as the pointer rests
/// on it. A button sensing only the pointer in a `Ui` that is on is on to egui: the reason why
/// it was greyed out never showed. The caller paints it greyed (egui doesn't fade it).
pub(crate) fn pressable(ui: &Ui, rect: egui::Rect, id: egui::Id, enabled: bool) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    ui.interact_opt(rect, id, sense, egui::InteractOptions { enabled, ..Default::default() })
}

/// Room for a drawn button of `size` where the layout puts it, and its response ([`pressable`]).
pub(crate) fn allocate_pressable(ui: &mut Ui, size: egui::Vec2, enabled: bool) -> (egui::Rect, Response) {
    let (id, rect) = ui.allocate_space(size);
    let resp = pressable(ui, rect, id, enabled);
    (ui.layout().align_size_within_rect(size, rect), resp)
}

/// What a drawn button is to a screen reader: a button (or a toggle, `on` given) named `label`
/// (translated), as egui's own buttons say; without it, AccessKit reads an unnamed button.
pub(crate) fn named(ui: &Ui, resp: &Response, label: &str, enabled: bool, on: Option<bool>) {
    let enabled = enabled && ui.is_enabled();
    resp.widget_info(|| match on {
        Some(on) => egui::WidgetInfo::selected(egui::Role::Button, enabled, on, label),
        None => egui::WidgetInfo::labeled(egui::Role::Button, enabled, label),
    });
    key_tips::drawn(ui, resp, label, enabled);
}

/// To a screen reader a row drawn by hand is one of its list's, chosen (`on`) or not: `say` is what
/// it shows (translated).
pub(crate) fn listed(resp: &Response, on: bool, say: impl Fn() -> String) {
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, on, say()));
}

/// The same with what `parts` say, those that say something.
pub(crate) fn listed_as(resp: &Response, on: bool, parts: &[&str]) {
    listed(resp, on, || parts.iter().map(|p| p.trim()).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(", "));
}

/// To a screen reader a colour to pick is told by its number among those shown, from 1.
pub(crate) fn swatch(resp: &Response, on: bool, number: usize) {
    listed(resp, on, || tf!("Color {n}", n = number));
}

/// A checkbox on the ribbon, named `label` (translated), with its letter.
pub fn ribbon_checkbox(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let r = ui.checkbox(on, label);
    key_tips::name(ui, &r, label);
    r
}

/// A choice on the ribbon, named `label` (translated), with its letter.
pub fn ribbon_radio(ui: &mut Ui, on: bool, label: &str) -> Response {
    let r = ui.radio(on, label);
    key_tips::name(ui, &r, label);
    r
}

fn icon_button(ui: &mut Ui, icon: Icon, label: &str, t: &Tokens, enabled: bool, on: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(32.0, 30.0), if enabled { Sense::click() } else { Sense::hover() });
    reached(ui, rect);
    if on {
        ui.painter().rect(rect, 6.0, t.accent_soft, Stroke::new(1.0, t.accent.gamma_multiply(0.5)), egui::StrokeKind::Inside);
    } else {
        hover_fill(ui, &resp, rect, t, enabled);
    }
    let ir = egui::Rect::from_min_size(rect.min + vec2(8.0, 7.0), vec2(16.0, 16.0));
    icons::paint(ui.painter(), ir, icon, if enabled { t.accent } else { t.faint });
    resp.on_hover_text(label)
}

pub fn tool_button(ui: &mut Ui, icon: Icon, label: &str, t: &Tokens, enabled: bool) -> Response {
    let label = tl!(label);
    let font = theme::regular(13.0);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, t.text);
    if ribbon_button(ui, galley.size().x) {
        let resp = icon_button(ui, icon, label, t, enabled, false);
        named(ui, &resp, label, enabled, None);
        return resp;
    }
    let size = vec2(galley.size().x + 36.0, 30.0);
    let (rect, resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    named(ui, &resp, label, enabled, None);
    reached(ui, rect);
    let color = if enabled { t.text } else { t.quiet_text() };
    hover_fill(ui, &resp, rect, t, enabled);
    let ir = egui::Rect::from_min_size(rect.min + vec2(8.0, 7.0), vec2(16.0, 16.0));
    icons::paint(ui.painter(), ir, icon, if enabled { t.accent } else { t.faint });
    ui.painter().galley_with_override_text_color(rect.min + vec2(30.0, (30.0 - galley.size().y) / 2.0), galley, color);
    resp
}

/// The filled "New mail" button.
pub fn accent_button(ui: &mut Ui, icon: Icon, label: &str, t: &Tokens, enabled: bool) -> Response {
    let label = tl!(label);
    let font = theme::bold(13.0);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, t.on_accent);
    let size = vec2(galley.size().x + 40.0, 30.0);
    let (rect, resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    named(ui, &resp, label, enabled, None);
    let fill = if !enabled {
        t.faint
    } else if resp.hovered() {
        t.accent.gamma_multiply(0.88)
    } else {
        t.accent
    };
    ui.painter().rect_filled(rect, 6.0, fill);
    let ir = egui::Rect::from_min_size(rect.min + vec2(10.0, 7.0), vec2(16.0, 16.0));
    icons::paint(ui.painter(), ir, icon, t.on_accent);
    ui.painter().galley_with_override_text_color(rect.min + vec2(32.0, (30.0 - galley.size().y) / 2.0), galley, t.on_accent);
    resp
}

/// How wide [`primary_button`] draws `label` (translated here), in the language shown: for a
/// dialog made as wide as its row of buttons needs (upstream #376).
pub(crate) fn primary_button_w(ui: &Ui, label: &str) -> f32 {
    (ui.painter().layout_no_wrap(tl!(label).to_string(), theme::bold(13.0), Color32::PLACEHOLDER).size().x + 28.0).max(76.0)
}

/// How wide `ui.button(tl!(label))` draws `label`, in the language shown (its padding included).
pub(crate) fn plain_button_w(ui: &Ui, label: &str) -> f32 {
    let style = ui.style();
    let font = style.text_styles.get(&egui::TextStyle::Button).cloned().unwrap_or_default();
    ui.painter().layout_no_wrap(tl!(label).to_string(), font, Color32::PLACEHOLDER).size().x + 2.0 * style.spacing.button_padding.x
}

/// A dialog's main button (OK, Connect, Remove…): filled in the app colour, words only.
pub fn primary_button(ui: &mut Ui, label: &str, t: &Tokens, enabled: bool) -> Response {
    primary_button_as(ui, tl!(label), t, enabled)
}

/// [`primary_button`] whose words are translated already ("Attach 3 files").
pub(crate) fn primary_button_as(ui: &mut Ui, label: &str, t: &Tokens, enabled: bool) -> Response {
    let galley = ui.painter().layout_no_wrap(label.to_string(), theme::bold(13.0), t.on_accent);
    let size = vec2((galley.size().x + 28.0).max(76.0), 30.0);
    let (rect, resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    named(ui, &resp, label, enabled, None);
    let fill = if !enabled {
        t.faint
    } else if resp.hovered() {
        t.accent.gamma_multiply(0.88)
    } else {
        t.accent
    };
    ui.painter().rect_filled(rect, 6.0, fill);
    ui.painter().galley_with_override_text_color(rect.center() - galley.size() / 2.0, galley, t.on_accent);
    resp
}

/// Width of the labels and label buttons left of a form's fields (the message's To, Cc…).
pub(crate) const FIELD_LABEL_W: f32 = 76.0;
/// Height of a form's row: a field and the label button naming it.
pub(crate) const FIELD_ROW_H: f32 = 30.0;

/// Margin left and right of a field button's label.
const FIELD_BUTTON_MARGIN: f32 = 8.0;

/// The id under which a form sets the width of its labels' column (button and its gap;
/// [`FIELD_LABEL_W`] when none does): the message's fields all start after the same column.
pub(crate) fn label_column_id() -> egui::Id {
    egui::Id::unique("field-label-column")
}

/// Width of the button [`field_button`] draws for `label` (translated here): the form's labels'
/// column ([`label_column_id`], [`FIELD_LABEL_W`] when none set) less its gap, or wider when the
/// label as it reads in the language shown needs it ("Calendrier ->").
pub(crate) fn field_button_w(ui: &Ui, label: &str, menu: bool) -> f32 {
    let text = ui.painter().layout_no_wrap(tl!(label).to_string(), theme::regular(13.0), egui::Color32::PLACEHOLDER).size().x;
    let chevron = if menu { 14.0 } else { 0.0 };
    let column = ui.data(|d| d.get_temp::<f32>(label_column_id())).unwrap_or(FIELD_LABEL_W);
    (text + chevron + 2.0 * FIELD_BUTTON_MARGIN).max(column - 8.0)
}

/// A small framed button naming a field (To, Cc…), as in Outlook's message window; with `menu`, a
/// small drawn chevron after its label, the two centred together. `label` is translated here.
pub(crate) fn field_button(ui: &mut Ui, t: &Tokens, label: &str, enabled: bool, menu: bool) -> Response {
    let (rect, resp) =
        ui.allocate_exact_size(vec2(field_button_w(ui, label, menu), FIELD_ROW_H - 4.0), if enabled { Sense::click() } else { Sense::hover() });
    named(ui, &resp, tl!(label), enabled, None);
    let fill = if resp.hovered() && enabled { t.hover } else { t.surface };
    ui.painter().rect(rect, 3.0, fill, Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
    let color = if enabled { t.text } else { t.dim };
    let galley = ui.painter().layout_no_wrap(tl!(label).to_string(), theme::regular(13.0), color);
    let chevron = if menu { 14.0 } else { 0.0 };
    let left = rect.center().x - (galley.size().x + chevron) / 2.0;
    let text_pos = egui::pos2(left, rect.center().y - galley.size().y / 2.0);
    let text_w = galley.size().x;
    ui.painter().galley(text_pos, galley, color);
    if menu {
        let r = egui::Rect::from_center_size(egui::pos2(left + text_w + 4.0 + 5.0, rect.center().y + 0.5), vec2(10.0, 10.0));
        icons::paint(ui.painter(), r, Icon::ChevronDown, t.dim);
    }
    ui.add_space(8.0);
    resp
}

/// An icon button on the coloured title bar.
pub fn bar_icon_button(ui: &mut Ui, icon: Icon, tip: &str, t: &Tokens) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
    named(ui, &resp, tl!(tip), true, None);
    if resp.hovered() {
        ui.painter().rect_filled(rect, 4.0, t.hover);
    }
    icons::paint(ui.painter(), icons::centered(rect, 16.0), icon, if resp.hovered() { t.text } else { t.dim });
    resp.on_hover_text(tl!(tip))
}

/// How wide (and tall) a [`tiny_icon_button`] is.
pub const TINY_ICON_BUTTON: f32 = 22.0;

/// A small icon button inside panes.
pub fn tiny_icon_button(ui: &mut Ui, icon: Icon, tip: &str, t: &Tokens) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(TINY_ICON_BUTTON, TINY_ICON_BUTTON), Sense::click());
    named(ui, &resp, tl!(tip), true, None);
    if resp.hovered() {
        ui.painter().rect_filled(rect, 4.0, t.hover);
    }
    icons::paint(ui.painter(), icons::centered(rect, 13.0), icon, if resp.hovered() { t.text } else { t.dim });
    resp.on_hover_text(tl!(tip))
}

/// Same-height chips in columns that share the width and wrap onto more rows, as Outlook lays out
/// attachments; past `max_rows` rows they scroll. `chip(ui, i, width)` draws chip `i`.
pub fn chip_grid(ui: &mut Ui, id: egui::Id, n: usize, min_w: f32, max_w: f32, h: f32, max_rows: usize, mut chip: impl FnMut(&mut Ui, usize, f32)) {
    if n == 0 {
        return;
    }
    let gap = 6.0;
    let fits = |avail: f32| {
        let mut cols = 1usize;
        while (cols + 1) as f32 * min_w + cols as f32 * gap <= avail {
            cols += 1;
        }
        cols
    };
    let mut avail = ui.available_width().max(min_w);
    let max_rows = max_rows.max(1);
    // Leave room for the scroll bar when the chips will scroll.
    if n.div_ceil(fits(avail)) > max_rows {
        avail = (avail - egui::style::ScrollStyle::solid().bar_width - 6.0).max(min_w);
    }
    let cols = fits(avail);
    let w = ((avail - (cols - 1) as f32 * gap) / cols as f32).clamp(min_w.min(avail), max_w);
    let rows = n.div_ceil(cols);
    ui.scope(|ui| {
        // A solid scroll bar, always shown, so it's plain that there are more.
        ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
        egui::ScrollArea::vertical().id_salt(id).max_height(max_rows as f32 * (h + gap) - gap).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(gap, gap);
            for r in 0..rows {
                ui.horizontal(|ui| {
                    for i in r * cols..((r + 1) * cols).min(n) {
                        chip(ui, i, w);
                    }
                });
            }
        });
    });
}

/// Text cut to one line of `width`, ending in "…" when it doesn't fit.
pub fn one_line(ui: &Ui, text: &str, font: egui::FontId, color: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping { max_width: width.max(1.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    ui.painter().layout_job(job)
}

/// An on/off switch (a setting that applies at once). `label` (translated) is for screen readers
/// only; the row shows its own. Clicking it flips `on`; the response says it changed.
pub fn switch(ui: &mut Ui, t: &Tokens, on: &mut bool, label: &str) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(36.0, 20.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let label = label.to_string();
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), *on, &label));
    let k = ui.ctx().animate_bool_responsive(resp.id, *on);
    let enabled = ui.is_enabled();
    let track = if *on {
        t.accent
    } else if resp.hovered() {
        t.hover
    } else {
        t.surface
    };
    let track = if enabled { track } else { track.gamma_multiply(0.5) };
    let edge = if *on { t.accent } else { t.dim };
    ui.painter().rect(rect, 10.0, track, Stroke::new(1.0, if enabled { edge } else { t.border }), egui::StrokeKind::Inside);
    let x = egui::lerp(rect.left() + 10.0..=rect.right() - 10.0, k);
    let knob = if *on { t.on_accent } else { t.dim };
    ui.painter().circle_filled(egui::pos2(x, rect.center().y), if resp.hovered() && enabled { 6.5 } else { 6.0 }, knob);
    if resp.has_focus() {
        ui.painter().rect_stroke(rect.expand(2.0), 12.0, Stroke::new(1.5, t.accent), egui::StrokeKind::Outside);
    }
    resp
}

/// One choice among a few, as joined buttons (Theme: System, Light, Dark), labels translated.
/// The picked one is raised; returns the index clicked, if any.
pub fn segmented(ui: &mut Ui, t: &Tokens, id: &str, options: &[&str], selected: usize) -> Option<usize> {
    let font = theme::regular(13.0);
    let labels: Vec<String> = options.iter().map(|o| o.to_string()).collect();
    let widths: Vec<f32> = labels.iter().map(|l| ui.painter().layout_no_wrap(l.clone(), font.clone(), t.text).size().x + 24.0).collect();
    let total: f32 = widths.iter().sum::<f32>() + 4.0;
    let (rect, _) = ui.allocate_exact_size(vec2(total, 28.0), Sense::hover());
    ui.painter().rect(rect, 6.0, t.bg, Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
    let mut x = rect.left() + 2.0;
    let mut clicked = None;
    for (i, (label, w)) in labels.iter().zip(&widths).enumerate() {
        let r = egui::Rect::from_min_size(egui::pos2(x, rect.top() + 2.0), vec2(*w, 24.0));
        let resp = ui.interact(r, ui.scope_id().with(("segment", id, i)), Sense::click());
        let on = i == selected;
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, ui.is_enabled(), on, label));
        if on {
            ui.painter().rect(r, 4.0, t.surface, Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
        } else if resp.hovered() {
            ui.painter().rect_filled(r, 4.0, t.hover);
        }
        let color = if on { t.text } else { t.dim };
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, label, if on { theme::bold(13.0) } else { font.clone() }, color);
        if resp.clicked() && !on {
            clicked = Some(i);
        }
        x += w;
    }
    clicked
}

pub fn group_sep(ui: &mut Ui, t: &Tokens) {
    ui.add_space(4.0);
    let (r, _) = ui.allocate_exact_size(vec2(1.0, 26.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, t.border);
    ui.add_space(4.0);
}

/// A round avatar with initials.
pub fn avatar(ui: &Ui, center: egui::Pos2, radius: f32, initials: &str, color: Color32) {
    ui.painter().circle_filled(center, radius, color);
    ui.painter().text(center, egui::Align2::CENTER_CENTER, initials, theme::bold(radius * 0.8), Color32::WHITE);
}

/// How full something is, as a bar on its track (red past nine tenths): the mailbox on its
/// server.
pub fn meter(ui: &mut Ui, t: &Tokens, frac: f32, width: f32) -> Response {
    let frac = if frac.is_finite() { frac.clamp(0.0, 1.0) } else { 0.0 };
    let (r, resp) = ui.allocate_exact_size(vec2(width, 8.0), Sense::hover());
    ui.painter().rect_filled(r, 4.0, t.border);
    if frac > 0.0 {
        let full = egui::Rect::from_min_size(r.min, vec2((r.width() * frac).max(r.height()), r.height()));
        ui.painter().rect_filled(full, 4.0, if frac > 0.9 { t.danger } else { t.accent });
    }
    resp
}

/// A whole number with its thousands set apart, as the interface's language writes them
/// (`18,412`, `18 412`, `18.412`).
pub fn count_text(n: u64) -> String {
    let digits = n.to_string();
    let sep = crate::i18n::current().thousands();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 * sep.len_utf8());
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(sep);
        }
        out.push(c);
    }
    out
}

pub fn human_size(bytes: usize) -> String {
    size_text(u64::try_from(bytes).unwrap_or(u64::MAX))
}

/// A size as people read it, in the interface's language: `12 KB`, `3.4 MB`, `41.2 GB` (`Ko`,
/// `Mo`, `Go` in French, with a decimal comma where the language writes one).
pub fn size_text(bytes: u64) -> String {
    const K: f64 = 1024.0;
    let b = bytes as f64;
    // Three figures at most: 2.8 GB, 96.0 MB, 830 MB.
    let tenths = |v: f64| {
        let s = if v < 100.0 { format!("{v:.1}") } else { format!("{v:.0}") };
        if crate::i18n::current().decimal_comma() { s.replace('.', ",") } else { s }
    };
    if b < K {
        tf!("{size} B", size = bytes)
    } else if b < K * K {
        tf!("{size} KB", size = format!("{:.0}", b / K))
    } else if b < K * K * K {
        tf!("{size} MB", size = tenths(b / K / K))
    } else {
        tf!("{size} GB", size = tenths(b / K / K / K))
    }
}

pub fn shorten(s: &str, max: usize) -> String {
    if s.chars().count() <= max { s.to_string() } else { format!("{}…", s.chars().take(max.saturating_sub(1)).collect::<String>()) }
}

/// First run: no accounts yet.
pub fn welcome(ui: &mut Ui, t: &Tokens, jmap_only: bool, acts: &mut Vec<Action>) {
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.18).max(20.0));
        egui::Frame::new().fill(t.surface).stroke(Stroke::new(1.0, t.border)).corner_radius(CornerRadius::same(12)).inner_margin(egui::Margin::same(32)).show(ui, |ui| {
            ui.set_max_width(460.0);
            ui.vertical_centered(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(64.0, 64.0), Sense::hover());
                ui.painter().rect_filled(r, 14.0, t.accent);
                icons::paint(ui.painter(), icons::centered(r, 38.0), Icon::Unread, t.on_accent);
                ui.add_space(12.0);
                ui.label(RichText::new(tl!("Welcome to Quatrelle")).font(theme::bold(22.0)).color(t.text));
                ui.add_space(4.0);
                let about = if jmap_only {
                    "Your mail in the browser. Add a JMAP account (such as Fastmail): Quatrelle talks to your mail server directly, and your password stays in this tab only."
                } else {
                    "Your mail, on your computer. Add any IMAP account: messages are kept on this device so they're fast to search and readable offline. Your password stays in the system keychain."
                };
                ui.label(RichText::new(tl!(about)).color(t.dim));
                ui.add_space(18.0);
                if accent_button(ui, Icon::Plus, "Add an account", t, true).clicked() {
                    acts.push(Action::Dialog(Dialog::add_account()));
                }
            });
        });
    });
}
