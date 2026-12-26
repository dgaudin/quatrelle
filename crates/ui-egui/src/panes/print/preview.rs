// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The pages as they'll print, drawn here from the PDF that's sent: one under the other, as wide
//! as the window, whole, several side by side, or at a size chosen. Only those on screen are
//! drawn, off the window's thread, and only so much of them is kept.
//!
//! What's hostile here is what's printed: a document of hundreds of pages, an attachment made to
//! break what draws it. The attachments were turned to pictures before they got into the PDF
//! (`attached.rs`), pages are drawn behind the guard PDFs attached are (`look/thumbs.rs`), and
//! past [`KEPT_MAX`] bytes the pages out of sight are let go.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

use egui::{Color32, Rect, Sense, TextureHandle, Vec2, pos2};

use super::*;

/// Most bytes of drawn pages kept (those on screen are, whatever they take).
pub(crate) const KEPT_MAX: usize = 96 << 20;
/// The widest a page is drawn, in dots, and the step its width goes by (a window being resized
/// doesn't draw it again at each).
const WIDEST: u32 = 2_200;
const STEP: u32 = 128;
/// The room around a page, and the smallest and largest it's shown (1 is its size on paper).
const GAP: f32 = 18.0;
const ZOOMS: std::ops::RangeInclusive<f32> = 0.1..=4.0;
/// A point on paper, on a screen at 100 %.
const POINT: f32 = 96.0 / 72.0;

/// How large the pages are shown.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Zoom {
    /// A whole page.
    #[default]
    Page,
    /// As wide as there's room.
    Width,
    /// Several at once, as many as fit side by side.
    Several,
    /// So many times its size on paper.
    By(f32),
}

/// The PDF shown: made once for each change of what's chosen.
#[derive(Clone)]
pub(crate) struct Shown {
    pub(crate) pdf: Arc<Vec<u8>>,
    /// What it was laid out from: some of its pages, or copies of them, are written from it.
    pub(crate) doc: Arc<Doc>,
    pub(crate) pages: usize,
    /// A page's width and height, in points.
    pub(crate) size: (f32, f32),
    /// Counted up with each: a page drawn from one before is shown until its own is.
    pub(crate) version: u64,
}

/// A page drawn.
struct Drawn {
    picture: TextureHandle,
    /// How wide it was asked for, and from which PDF.
    px: u32,
    version: u64,
    bytes: usize,
    /// The last frame it was on screen.
    seen: u64,
}

/// A page as the drawing thread gives it back.
pub(crate) struct Done {
    pub(crate) page: usize,
    pub(crate) px: u32,
    pub(crate) version: u64,
    pub(crate) picture: Option<egui::ColorImage>,
}

/// The preview's own state.
pub(crate) struct Preview {
    pub(crate) shown: Option<Shown>,
    drawn: HashMap<usize, Drawn>,
    /// Being drawn, and at what width: not asked for twice.
    drawing: HashMap<usize, (u32, u64)>,
    /// Those that couldn't be, by version.
    failed: HashSet<(usize, u64)>,
    /// Asked for by this frame.
    pub(crate) wanted: Vec<(usize, u32)>,
    pub(crate) done: (mpsc::Sender<Done>, mpsc::Receiver<Done>),
    /// Told to the work under way when it's of no use any more.
    pub(crate) stale: Arc<AtomicBool>,
    zoom: Zoom,
    /// The scale the pages were last shown at.
    scale: f32,
    /// The page at the top of what's shown, and the one to go to.
    at: usize,
    go: Option<usize>,
    frame: u64,
}

impl Default for Preview {
    fn default() -> Self {
        Preview {
            shown: None,
            drawn: HashMap::new(),
            drawing: HashMap::new(),
            failed: HashSet::new(),
            wanted: Vec::new(),
            done: mpsc::channel(),
            stale: Arc::new(AtomicBool::new(false)),
            zoom: Zoom::default(),
            scale: 1.0,
            at: 0,
            go: None,
            frame: 0,
        }
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.stale.store(true, Ordering::Relaxed);
    }
}

impl Preview {
    /// How many pages there are, once the document is made.
    pub(crate) fn pages(&self) -> Option<usize> {
        self.shown.as_ref().map(|s| s.pages)
    }

    /// A document made: what was being drawn of the last one is dropped.
    pub(crate) fn show(&mut self, doc: Arc<Doc>, pdf: Vec<u8>, pages: usize) {
        let size = doc.setup.size();
        self.stale.store(true, Ordering::Relaxed);
        self.stale = Arc::new(AtomicBool::new(false));
        self.drawing.clear();
        let version = self.shown.as_ref().map_or(1, |s| s.version + 1);
        // A page the other way round isn't shown stretched meanwhile.
        if self.shown.as_ref().is_some_and(|s| (s.size.0 > s.size.1) != (size.0 > size.1)) {
            self.drawn.clear();
        }
        self.drawn.retain(|n, _| *n < pages);
        self.failed.clear();
        self.at = self.at.min(pages.saturating_sub(1));
        self.shown = Some(Shown { pdf: Arc::new(pdf), doc, pages, size, version });
    }

    /// The pages drawn since last asked, made textures; those of another document dropped. Whether
    /// there were any.
    pub(crate) fn take_done(&mut self, ctx: &egui::Context) -> bool {
        let version = self.shown.as_ref().map(|s| s.version);
        let mut any = false;
        while let Ok(d) = self.done.1.try_recv() {
            if Some(d.version) != version {
                continue;
            }
            any = true;
            self.drawing.remove(&d.page);
            match d.picture {
                Some(picture) => {
                    let bytes = picture.pixels.len().saturating_mul(4);
                    let picture = ctx.load_texture(format!("print-page-{}", d.page), picture, egui::TextureOptions::LINEAR);
                    self.drawn.insert(d.page, Drawn { picture, px: d.px, version: d.version, bytes, seen: self.frame });
                }
                None => {
                    self.failed.insert((d.page, d.version));
                }
            }
        }
        if any {
            self.let_go();
        }
        any
    }

    /// Past [`KEPT_MAX`], the pages longest out of sight are let go, never those on screen.
    fn let_go(&mut self) {
        let mut kept: usize = self.drawn.values().map(|d| d.bytes).sum();
        let mut unseen: Vec<(u64, usize)> = self.drawn.iter().filter(|(_, d)| d.seen + 1 < self.frame).map(|(n, d)| (d.seen, *n)).collect();
        unseen.sort_unstable();
        for (_, n) in unseen {
            if kept <= KEPT_MAX {
                break;
            }
            kept -= self.drawn.remove(&n).map_or(0, |d| d.bytes);
        }
    }

    /// The bytes of pages kept drawn.
    #[cfg(test)]
    pub(crate) fn kept(&self) -> usize {
        self.drawn.values().map(|d| d.bytes).sum()
    }

    /// The pages drawn, from the document shown.
    #[cfg(test)]
    pub(crate) fn drawn_pages(&self) -> Vec<usize> {
        let version = self.shown.as_ref().map(|s| s.version);
        let mut v: Vec<usize> = self.drawn.iter().filter(|(_, d)| Some(d.version) == version).map(|(n, _)| *n).collect();
        v.sort_unstable();
        v
    }

    /// The page at the top of what's shown (from 0), and one to go to.
    #[cfg(test)]
    pub(crate) fn at(&self) -> usize {
        self.at
    }

    pub(crate) fn go_to(&mut self, page: usize) {
        self.go = Some(page.min(self.pages().unwrap_or(1).saturating_sub(1)));
    }

    pub(crate) fn set_zoom(&mut self, zoom: Zoom) {
        self.zoom = zoom;
        self.go = Some(self.at);
    }

    /// The page `n` wanted `px` wide: asked for unless it's there, or on its way.
    fn want(&mut self, n: usize, px: u32, version: u64) {
        let there = self.drawn.get(&n).is_some_and(|d| d.version == version && d.px == px);
        let coming = self.drawing.get(&n).is_some_and(|(p, v)| *v == version && *p == px);
        if !there && !coming && !self.failed.contains(&(n, version)) {
            self.drawing.insert(n, (px, version));
            self.wanted.push((n, px));
        }
    }
}

/// The pages and the bar over them.
pub(super) fn show(ui: &mut Ui, page: &mut PrintPage, t: &Tokens) {
    page.preview.frame += 1;
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let bar = egui::Frame::new().fill(t.bg).inner_margin(Margin::symmetric(12, 5)).stroke(egui::Stroke::new(1.0, t.border));
    bar.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
        ui.horizontal_wrapped(|ui| toolbar(ui, page, t));
    });
    let Some(shown) = page.preview.shown.clone() else {
        ui.centered_and_justified(|ui| {
            if page.broken.is_some() {
                ui.label(RichText::new(tl!("There's nothing to show")).color(t.dim));
            } else {
                ui.add(egui::Spinner::new().color(t.dim));
            }
        });
        return;
    };
    pages(ui, &mut page.preview, &shown, t);
}

/// Which page, of how many, and how large.
fn toolbar(ui: &mut Ui, page: &mut PrintPage, t: &Tokens) {
    let p = &mut page.preview;
    let total = p.pages().unwrap_or(0);
    let rtl = crate::i18n::current().rtl();
    let (before, after) = if rtl { (Icon::ChevronRight, Icon::ChevronLeft) } else { (Icon::ChevronLeft, Icon::ChevronRight) };
    if ui.add_enabled_ui(p.at > 0, |ui| widgets::tiny_icon_button(ui, before, "Previous page", t)).inner.clicked() && p.at > 0 {
        p.go_to(p.at - 1);
    }
    // The page typed goes to it.
    let mut at = (p.at + 1).min(total.max(1));
    let field = ui.add_enabled(total > 1, egui::DragValue::new(&mut at).range(1..=total.max(1)).speed(0.1).update_while_editing(false));
    widgets::named(ui, &field, tl!("Page"), total > 1, None);
    if field.changed() {
        p.go_to(at - 1);
    }
    ui.label(RichText::new(tf!("of {total}", total = total)).color(t.dim));
    if ui.add_enabled_ui(p.at + 1 < total, |ui| widgets::tiny_icon_button(ui, after, "Next page", t)).inner.clicked() && p.at + 1 < total {
        p.go_to(p.at + 1);
    }
    ui.add_space(10.0);
    for (label, zoom) in [("One page", Zoom::Page), ("Page width", Zoom::Width), ("Several pages", Zoom::Several)] {
        if ui.add(egui::Button::selectable(p.zoom == zoom, tl!(label))).clicked() {
            p.set_zoom(zoom);
        }
    }
    ui.add_space(10.0);
    let by = |k: f32| (p.scale * k).clamp(*ZOOMS.start(), *ZOOMS.end());
    let (less, more) = (by(1.0 / 1.25), by(1.25));
    let mut to = None;
    if step_button(ui, "−", tl!("Smaller")).clicked() {
        to = Some(less);
    }
    ui.label(RichText::new(format!("{:.0} %", p.scale * 100.0)).color(t.dim));
    if step_button(ui, "+", tl!("Larger")).clicked() {
        to = Some(more);
    }
    if let Some(k) = to {
        p.set_zoom(Zoom::By(k));
    }
    if page.changed || page.sending {
        ui.add(egui::Spinner::new().size(14.0).color(t.dim));
    }
}

fn step_button(ui: &mut Ui, sign: &str, name: &str) -> egui::Response {
    let r = ui.add(egui::Button::new(sign).min_size(vec2(24.0, 22.0)));
    widgets::named(ui, &r, name, true, None);
    r.on_hover_text(name)
}

/// The pages one under the other, those on screen drawn.
fn pages(ui: &mut Ui, p: &mut Preview, shown: &Shown, t: &Tokens) {
    // Beside the bar that goes down the pages.
    let room = ui.available_size() - vec2(ui.spacing().scroll.allocated_width() + 1.0, 0.0);
    // Ctrl and the wheel (or a pinch) over them: larger or smaller.
    if ui.rect_contains_pointer(ui.available_rect_before_wrap()) {
        let k = ui.input(|i| i.zoom_delta());
        if (k - 1.0).abs() > 0.001 {
            p.zoom = Zoom::By((p.scale * k).clamp(*ZOOMS.start(), *ZOOMS.end()));
        }
    }
    let paper = vec2(shown.size.0, shown.size.1) * POINT;
    let across = ((room.x - 2.0 * GAP) / paper.x).max(0.05);
    let whole = across.min(((room.y - 2.0 * GAP) / paper.y).max(0.05));
    let scale = match p.zoom {
        Zoom::Page => whole,
        Zoom::Width => across.min(2.5),
        // Small enough for two beside each other at least.
        Zoom::Several => (whole * 0.62).min((room.x - 3.0 * GAP) / 2.0 / paper.x).max(0.08),
        Zoom::By(k) => k,
    }
    .clamp(0.05, *ZOOMS.end());
    p.scale = scale;
    let size = paper * scale;
    let columns = if matches!(p.zoom, Zoom::Several) { (((room.x - GAP) / (size.x + GAP)).floor() as usize).clamp(1, 12) } else { 1 };
    let columns = columns.min(shown.pages.max(1));
    let row = size.y + GAP;
    let rows = shown.pages.div_ceil(columns);
    let wide = columns as f32 * (size.x + GAP) + GAP;
    let content = vec2(wide.max(room.x), rows as f32 * row + GAP);
    let mut area = egui::ScrollArea::both().auto_shrink(false).id_salt("print-pages");
    if let Some(go) = p.go.take() {
        area = area.vertical_scroll_offset((go / columns) as f32 * row);
    }
    let rtl = crate::i18n::current().rtl();
    let px = drawn_width(ui, size.x);
    area.show_viewport(ui, |ui, view| {
        let (all, _) = ui.allocate_exact_size(content, Sense::hover());
        let left = all.min.x + (content.x - wide) / 2.0 + GAP;
        let first = ((view.min.y / row).floor().max(0.0) as usize).min(rows.saturating_sub(1));
        let last = ((view.max.y / row).ceil().max(0.0) as usize).min(rows);
        // The page most of which is at the top.
        p.at = (((view.min.y + row * 0.4) / row).floor().max(0.0) as usize * columns).min(shown.pages.saturating_sub(1));
        for r in first..last {
            for c in 0..columns {
                let n = r * columns + c;
                if n >= shown.pages {
                    break;
                }
                let c = if rtl { columns - 1 - c } else { c };
                let at = pos2(left + c as f32 * (size.x + GAP), all.min.y + GAP + r as f32 * row);
                sheet(ui, p, shown, n, Rect::from_min_size(at, size), px, t);
            }
        }
    });
}

/// How many dots wide a page shown `points` wide is drawn.
fn drawn_width(ui: &Ui, points: f32) -> u32 {
    let limit = ui.input(|i| i.max_texture_side).try_into().unwrap_or(u32::MAX);
    let dots = (points * ui.pixels_per_point()).ceil().clamp(1.0, WIDEST as f32) as u32;
    dots.div_ceil(STEP).saturating_mul(STEP).min(WIDEST).min(limit).max(1)
}

/// A page on the desk: white paper, what's drawn of it once it is.
fn sheet(ui: &mut Ui, p: &mut Preview, shown: &Shown, n: usize, r: Rect, px: u32, t: &Tokens) {
    let shadow = egui::Shadow { offset: [0, 2], blur: 8, spread: 0, color: Color32::from_black_alpha(if t.dark { 120 } else { 50 }) };
    ui.painter().add(shadow.as_shape(r, 0.0));
    ui.painter().rect_filled(r, 0.0, Color32::WHITE);
    let resp = ui.interact(r, ui.scope_id().with(("print-sheet", n)), Sense::hover());
    let name = tf!("Page {n} of {total}", n = n + 1, total = shown.pages);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &name));
    p.want(n, px, shown.version);
    let frame = p.frame;
    if let Some(d) = p.drawn.get_mut(&n) {
        d.seen = frame;
        ui.painter().image(d.picture.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    } else if p.failed.contains(&(n, shown.version)) {
        let said = widgets::one_line(ui, tl!("This page can't be shown here"), theme::regular(13.0), Color32::DARK_GRAY, r.width() - 12.0);
        ui.painter().galley(r.center() - said.size() / 2.0, said, Color32::DARK_GRAY);
    } else {
        egui::Spinner::new().color(Color32::GRAY).paint_at(ui, Rect::from_center_size(r.center(), vec2(22.0, 22.0)));
    }
}
