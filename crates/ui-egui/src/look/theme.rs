// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Design tokens (light, dark and high contrast) and the egui style.

use std::sync::Arc;

use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Stroke, Visuals};

mod high;
mod ink;

pub use high::{Contrast, ContrastColors};
pub use ink::draw_light_text_fuller;

/// Quatrelle's app colour: a deep teal, distinct from the other Craft apps.
pub const APP_COLOR: Color32 = Color32::from_rgb(0x0E, 0x7C, 0x86);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tokens {
    pub dark: bool,
    /// High contrast: colours that stand well apart, for who reads the others with difficulty.
    pub contrast: bool,
    /// Window background (behind the panes).
    pub bg: Color32,
    /// Panes: message list, reading pane.
    pub surface: Color32,
    /// The folder pane and toolbar.
    pub chrome: Color32,
    pub border: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub faint: Color32,
    pub accent: Color32,
    /// Text on an accent fill.
    pub on_accent: Color32,
    /// Selection background.
    pub accent_soft: Color32,
    /// Buttons under the pointer.
    pub hover: Color32,
    /// Rows under the pointer (folders, messages, people, attachment chips): a tint of the app
    /// colour, lighter than the selection.
    pub hover_row: Color32,
    pub danger: Color32,
    pub flag: Color32,
    pub ok: Color32,
    pub warn: Color32,
}

impl Tokens {
    /// The label of a command that is off, in the ribbon: a grey that still reads (4.5:1 on the
    /// ribbon's colour); `faint` is for what isn't text to read.
    pub fn quiet_text(&self) -> Color32 {
        if self.contrast {
            self.dim
        } else if self.dark {
            Color32::from_rgb(0x8F, 0x96, 0x9F)
        } else {
            Color32::from_rgb(0x66, 0x6E, 0x78)
        }
    }

    /// The least contrast text has with what's under it (WCAG's AA, or AAA in high contrast).
    pub fn text_contrast(&self) -> f32 {
        if self.contrast { 7.0 } else { 4.5 }
    }

    pub fn light() -> Tokens {
        Tokens {
            dark: false,
            contrast: false,
            bg: Color32::from_rgb(0xF3, 0xF4, 0xF6),
            surface: Color32::WHITE,
            chrome: Color32::from_rgb(0xF7, 0xF8, 0xFA),
            border: Color32::from_rgb(0xE1, 0xE4, 0xE8),
            text: Color32::from_rgb(0x1F, 0x23, 0x28),
            dim: Color32::from_rgb(0x5B, 0x63, 0x6E),
            faint: Color32::from_rgb(0x8C, 0x93, 0x9D),
            accent: APP_COLOR,
            on_accent: Color32::WHITE,
            accent_soft: Color32::from_rgb(0xD2, 0xEB, 0xEE),
            hover: Color32::from_rgb(0xE8, 0xEB, 0xEE),
            hover_row: Color32::from_rgb(0xE8, 0xF5, 0xF6),
            danger: Color32::from_rgb(0xC4, 0x2B, 0x1C),
            flag: Color32::from_rgb(0xC5, 0x3B, 0x2F),
            ok: Color32::from_rgb(0x1E, 0x8E, 0x3E),
            warn: Color32::from_rgb(0xB2, 0x6B, 0x00),
        }
    }

    pub fn dark() -> Tokens {
        Tokens {
            dark: true,
            contrast: false,
            bg: Color32::from_rgb(0x17, 0x18, 0x1B),
            surface: Color32::from_rgb(0x22, 0x24, 0x28),
            chrome: Color32::from_rgb(0x1C, 0x1E, 0x21),
            border: Color32::from_rgb(0x34, 0x37, 0x3C),
            text: Color32::from_rgb(0xE8, 0xEA, 0xED),
            dim: Color32::from_rgb(0xA9, 0xAF, 0xB7),
            faint: Color32::from_rgb(0x7C, 0x83, 0x8C),
            accent: Color32::from_rgb(0x3F, 0xB8, 0xC4),
            on_accent: Color32::from_rgb(0x0B, 0x1E, 0x21),
            accent_soft: Color32::from_rgb(0x1D, 0x3B, 0x40),
            hover: Color32::from_rgb(0x31, 0x35, 0x3B),
            hover_row: Color32::from_rgb(0x27, 0x33, 0x36),
            danger: Color32::from_rgb(0xF0, 0x6A, 0x5C),
            flag: Color32::from_rgb(0xF0, 0x6A, 0x5C),
            ok: Color32::from_rgb(0x5C, 0xC9, 0x7B),
            warn: Color32::from_rgb(0xE8, 0xA8, 0x3C),
        }
    }

    pub fn for_dark(dark: bool) -> Tokens {
        if dark { Tokens::dark() } else { Tokens::light() }
    }

    /// These tokens in another accent colour (the desktop's), its selection and hover tints
    /// worked out from it. A colour too light or too dark to read on the panes (a yellow on
    /// white) is darkened or lightened until it does; `None` keeps Quatrelle's own.
    pub fn with_accent(self, accent: Option<Color32>) -> Tokens {
        let Some(c) = accent else { return self };
        let surface = rgb(self.surface);
        let towards = if self.dark { [255, 255, 255] } else { [0, 0, 0] };
        let mut a = rgb(c);
        for _ in 0..12 {
            if contrast(a, surface) >= 4.5 {
                break;
            }
            a = mix(a, towards, 0.15);
        }
        let on_accent =
            if contrast([255, 255, 255], a) >= contrast([0x10, 0x14, 0x18], a) { Color32::WHITE } else { Color32::from_rgb(0x10, 0x14, 0x18) };
        let (soft, row) = if self.dark { (0.24, 0.11) } else { (0.19, 0.095) };
        let tint = |k: f32| {
            let m = mix(surface, a, k);
            Color32::from_rgb(m[0], m[1], m[2])
        };
        Tokens { accent: Color32::from_rgb(a[0], a[1], a[2]), on_accent, accent_soft: tint(soft), hover_row: tint(row), ..self }
    }
}

/// What the desktop says of its own style, for the UI to follow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SystemStyle {
    /// Dark or light, when the desktop says and the window system doesn't tell egui (Linux).
    pub dark: Option<bool>,
    /// The accent colour chosen in the desktop's settings.
    pub accent: Option<Color32>,
    /// More contrast, when the desktop asks for it (an accessibility setting).
    pub contrast: Option<Contrast>,
}

/// Avatar colours, picked by a hash of the address so a sender always gets the same one.
pub fn avatar_color(key: &str, dark: bool) -> Color32 {
    const LIGHT: [Color32; 10] = [
        Color32::from_rgb(0x0E, 0x7C, 0x86),
        Color32::from_rgb(0x8E, 0x44, 0xAD),
        Color32::from_rgb(0xC0, 0x56, 0x2B),
        Color32::from_rgb(0x2E, 0x7D, 0x32),
        Color32::from_rgb(0x34, 0x5E, 0xC9),
        Color32::from_rgb(0xAD, 0x1F, 0x5C),
        Color32::from_rgb(0x6D, 0x6A, 0x12),
        Color32::from_rgb(0x00, 0x7A, 0x5E),
        Color32::from_rgb(0x7B, 0x4F, 0x2C),
        Color32::from_rgb(0x52, 0x5C, 0xB8),
    ];
    let mut h: u32 = 2_166_136_261;
    for b in key.to_lowercase().bytes() {
        h = (h ^ u32::from(b)).wrapping_mul(16_777_619);
    }
    let c = LIGHT.get((h % 10) as usize).copied().unwrap_or(APP_COLOR);
    if dark { c.gamma_multiply(1.25) } else { c }
}

/// Account marker colours (the account's `color` index).
pub fn account_color(i: u8) -> Color32 {
    const C: [Color32; 8] = [
        Color32::from_rgb(0x0E, 0x7C, 0x86),
        Color32::from_rgb(0xC0, 0x56, 0x2B),
        Color32::from_rgb(0x8E, 0x44, 0xAD),
        Color32::from_rgb(0x2E, 0x7D, 0x32),
        Color32::from_rgb(0x34, 0x5E, 0xC9),
        Color32::from_rgb(0xAD, 0x1F, 0x5C),
        Color32::from_rgb(0x6D, 0x6A, 0x12),
        Color32::from_rgb(0x52, 0x5C, 0xB8),
    ];
    C.get(usize::from(i) % C.len()).copied().unwrap_or(APP_COLOR)
}

/// Category colours (the category's `color` index).
pub fn category_color(i: u8, dark: bool) -> Color32 {
    // Quatrelle's eight, then the rest of Outlook's 25 by name (`organize::outlook_color`), in
    // shades of Quatrelle's own.
    const C: [Color32; quatrelle_engine::model::organize::CATEGORY_COLORS as usize] = [
        Color32::from_rgb(0xD1, 0x34, 0x38),
        Color32::from_rgb(0xE0, 0x7A, 0x1F),
        Color32::from_rgb(0x2E, 0x8B, 0x57),
        Color32::from_rgb(0x2F, 0x6D, 0xD4),
        Color32::from_rgb(0x8A, 0x4F, 0xC7),
        Color32::from_rgb(0xC9, 0xA2, 0x00),
        Color32::from_rgb(0x1C, 0x95, 0x9F),
        Color32::from_rgb(0xB0, 0x4A, 0x8C),
        // Peach, olive, maroon, steel, dark steel, gray, dark gray, black.
        Color32::from_rgb(0xE8, 0xA3, 0x6A),
        Color32::from_rgb(0x8C, 0x9A, 0x2E),
        Color32::from_rgb(0xA3, 0x3A, 0x5F),
        Color32::from_rgb(0x7C, 0x93, 0xA8),
        Color32::from_rgb(0x4F, 0x6B, 0x82),
        Color32::from_rgb(0x9A, 0xA0, 0xA6),
        Color32::from_rgb(0x5F, 0x63, 0x68),
        Color32::from_rgb(0x2B, 0x2B, 0x2B),
        // The dark ones: red, orange, peach, yellow, green, teal, olive, blue, purple, maroon.
        Color32::from_rgb(0x8E, 0x1F, 0x23),
        Color32::from_rgb(0xA6, 0x54, 0x10),
        Color32::from_rgb(0xA8, 0x6A, 0x3B),
        Color32::from_rgb(0x8F, 0x74, 0x00),
        Color32::from_rgb(0x1E, 0x5E, 0x3A),
        Color32::from_rgb(0x13, 0x68, 0x70),
        Color32::from_rgb(0x5B, 0x64, 0x20),
        Color32::from_rgb(0x1F, 0x4A, 0x93),
        Color32::from_rgb(0x5A, 0x34, 0x90),
        Color32::from_rgb(0x6E, 0x22, 0x40),
    ];
    let c = C.get(usize::from(i) % C.len()).copied().unwrap_or(APP_COLOR);
    if dark { c.gamma_multiply(1.15) } else { c }
}

/// Every other message's shade when the list is striped (#352): a step from the pane toward its
/// lines, plain in light and dark, lighter than a row under the pointer.
pub fn striped_row(t: &Tokens) -> Color32 {
    let m = mix(rgb(t.surface), rgb(t.border), 0.3);
    Color32::from_rgb(m[0], m[1], m[2])
}

/// A tagged message's ground when the list tints them (#356): a pale wash of its category's
/// colour `c` (as [`category_color`] gives it), paler where the row's text, its quieter text or
/// the accent's marks (the unread bar) wouldn't read on it, in light and dark.
pub fn category_wash(t: &Tokens, c: Color32) -> Color32 {
    readable_wash(t, c, if t.dark { 0.22 } else { 0.12 }, true)
}

/// Text of the colour `c` on `ground`: `c` itself, or as much nearer the theme's text as it takes
/// to read there ([`Tokens::text_contrast`]).
pub fn readable_on(t: &Tokens, c: Color32, ground: Color32) -> Color32 {
    const STEPS: u8 = 20;
    let (from, to, ground) = (rgb(c), rgb(t.text), rgb(ground));
    let read = (0..STEPS).map(|k| mix(from, to, f32::from(k) / f32::from(STEPS))).find(|x| contrast(*x, ground) >= t.text_contrast());
    let [r, g, b] = read.unwrap_or(to);
    Color32::from_rgb(r, g, b)
}

/// A category's label in the list (#356): its name in the theme's text on a pale ground of its
/// colour `c`, paler where the name wouldn't read.
pub fn category_label_fill(t: &Tokens, c: Color32) -> Color32 {
    readable_wash(t, c, if t.dark { 0.28 } else { 0.16 }, false)
}

/// The pane moved at most `most` of the way toward `c`, less as needed for the text (and, when
/// `quiet`, the dim text at 4.5:1 and the accent's marks at 3:1) to read on it.
fn readable_wash(t: &Tokens, c: Color32, most: f32, quiet: bool) -> Color32 {
    const STEPS: u8 = 40;
    let (surface, c) = (rgb(t.surface), rgb(c));
    let least = t.text_contrast();
    let reads = |w: [u8; 3]| contrast(rgb(t.text), w) >= least && (!quiet || contrast(rgb(t.dim), w) >= least && contrast(rgb(t.accent), w) >= 3.0);
    let mut w = surface;
    for step in 0..=STEPS {
        let k = most * f32::from(STEPS - step) / f32::from(STEPS);
        w = mix(surface, c, k);
        if reads(w) {
            break;
        }
    }
    Color32::from_rgb(w[0], w[1], w[2])
}

/// Apply the tokens to egui's style.
pub fn apply(ctx: &egui::Context, t: &Tokens) {
    let mut v = if t.dark { Visuals::dark() } else { Visuals::light() };
    v.panel_fill = t.surface;
    v.window_fill = t.surface;
    // Text boxes: a touch darker than the pane, so fields read as fields.
    v.extreme_bg_color = if t.dark { Color32::from_rgb(0x1A, 0x1C, 0x1F) } else { Color32::WHITE };
    v.faint_bg_color = t.chrome;
    v.window_stroke = Stroke::new(1.0, t.border);
    v.selection.bg_fill = t.accent.gamma_multiply(if t.dark { 0.55 } else { 0.35 });
    v.selection.stroke = Stroke::new(1.0, t.accent);
    v.hyperlink_color = t.accent;
    v.override_text_color = Some(t.text);
    let r = CornerRadius::same(6);
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(8);
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = r;
    }
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, t.border);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, t.text);
    v.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    v.widgets.inactive.bg_fill = if t.dark { Color32::from_rgb(0x2C, 0x2F, 0x34) } else { Color32::from_rgb(0xF1, 0xF3, 0xF5) };
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, t.text);
    // A hairline so text boxes and drop-downs read as fields on any background.
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, if t.dark { Color32::from_rgb(0x3E, 0x42, 0x48) } else { Color32::from_rgb(0xCF, 0xD4, 0xDA) });
    v.widgets.hovered.weak_bg_fill = t.hover;
    v.widgets.hovered.bg_fill = t.hover;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, t.border);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, t.text);
    v.widgets.active.weak_bg_fill = t.accent_soft;
    v.widgets.active.bg_fill = t.accent_soft;
    v.widgets.active.fg_stroke = Stroke::new(1.0, t.text);
    v.widgets.open.weak_bg_fill = t.accent_soft;
    if t.contrast {
        high::edges(&mut v, t);
    }
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(8.0, 4.0);
        s.spacing.interact_size.y = 26.0;
        s.spacing.menu_margin = egui::Margin::same(6);
        // Scroll bars in a strip of their own, the same on every screen, never floating over
        // what they scroll (the ribbons' alone float: `widgets::floating_scroll_bars`).
        s.spacing.scroll = egui::style::ScrollStyle { bar_outer_margin: s.spacing.scroll.bar_outer_margin, ..egui::style::ScrollStyle::solid() };
        s.text_styles.insert(egui::TextStyle::Body, egui::FontId::proportional(14.0));
        s.text_styles.insert(egui::TextStyle::Button, egui::FontId::proportional(13.5));
        s.text_styles.insert(egui::TextStyle::Small, egui::FontId::proportional(12.0));
        s.text_styles.insert(egui::TextStyle::Heading, egui::FontId::proportional(20.0));
    });
}

/// Use an installed system UI font when the app found one (never bundled: see AGENTS.md).
/// WCAG relative luminance of an sRGB colour.
fn luminance(c: [u8; 3]) -> f32 {
    let ch = |v: u8| {
        let v = f32::from(v) / 255.0;
        if v <= 0.039_28 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * ch(c[0]) + 0.7152 * ch(c[1]) + 0.0722 * ch(c[2])
}

fn contrast(a: [u8; 3], b: [u8; 3]) -> f32 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

fn rgb(c: Color32) -> [u8; 3] {
    [c.r(), c.g(), c.b()]
}

/// `a` moved `k` (0…1) of the way towards `b`.
fn mix(a: [u8; 3], b: [u8; 3], k: f32) -> [u8; 3] {
    let k = k.clamp(0.0, 1.0);
    let ch = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * k).round().clamp(0.0, 255.0) as u8;
    [ch(a[0], b[0]), ch(a[1], b[1]), ch(a[2], b[2])]
}

/// How saturated a colour is (0 grey … 1 pure).
fn saturation(c: [u8; 3]) -> f32 {
    let (hi, lo) = (c.iter().max().copied().unwrap_or(0), c.iter().min().copied().unwrap_or(0));
    if hi == 0 { 0.0 } else { f32::from(hi - lo) / f32::from(hi) }
}

/// The colours to draw a message's text with: the sender's text colour and highlight when they
/// read well on this theme, else adjusted. Grey or white boxes behind text are dropped in dark
/// mode (the page is dark), real highlights kept with dark or light text as fits.
pub fn mail_colors(fg: Option<[u8; 3]>, bg: Option<[u8; 3]>, t: &Tokens, default: Color32) -> (Color32, Option<Color32>) {
    mail_colors_on(fg, bg, rgb(t.surface), t, default)
}

/// The page colour messages are drawn on.
pub fn surface_rgb(t: &Tokens) -> [u8; 3] {
    rgb(t.surface)
}

/// A box's colour (a highlight, a table cell's background) on `page`, when it's kept: one too
/// close to the page to see goes (a report's light grey stripes, #f0f0f0 on white, stay), and grey
/// or white ones go in dark mode (the page is dark). A pale tint that can be told from the page
/// stays though its contrast with it is slight (a newsletter's light yellow blocks on its light
/// grey, 1.055, upstream issue #41): one of its channels 12 or more off the page's.
pub fn box_color(bg: Option<[u8; 3]>, page: [u8; 3], t: &Tokens) -> Option<[u8; 3]> {
    let apart = |b: [u8; 3]| b.iter().zip(page).map(|(x, y)| x.abs_diff(y)).max().unwrap_or(0) >= 12;
    bg.filter(|b| (contrast(*b, page) > 1.06 || apart(*b)) && !(t.dark && luminance(*b) > 0.35 && saturation(*b) < 0.25))
}

/// The colour a message's border (a table's grid, a signature's rule) is drawn in on `page`:
/// its own when that shows at all, else the theme's rule colour (a dark grey line on the dark
/// theme's page would vanish).
pub fn line_color(c: [u8; 3], page: [u8; 3], t: &Tokens) -> Color32 {
    if contrast(c, page) >= 1.2 { Color32::from_rgb(c[0], c[1], c[2]) } else { t.border }
}

/// [`mail_colors`] for text on `page` (a coloured table cell's background).
pub fn mail_colors_on(fg: Option<[u8; 3]>, bg: Option<[u8; 3]>, page: [u8; 3], t: &Tokens, default: Color32) -> (Color32, Option<Color32>) {
    let bg = box_color(bg, page, t);
    let under = bg.unwrap_or(page);
    let least = if t.contrast { t.text_contrast() } else { 3.0 };
    let fg = match fg {
        Some(c) if contrast(c, under) >= least => Some(c),
        // Too close to what's under it: a lighter or darker version of the same hue, if that reads.
        Some(c) => {
            let towards = if luminance(under) < 0.3 { 255.0 } else { 0.0 };
            let mix = |v: u8| (f32::from(v) * 0.45 + towards * 0.55) as u8;
            let m = [mix(c[0]), mix(c[1]), mix(c[2])];
            (contrast(m, under) >= least).then_some(m)
        }
        None => None,
    };
    let black_or_white = |b: [u8; 3]| if contrast([0, 0, 0], b) >= contrast([255, 255, 255], b) { Color32::BLACK } else { Color32::WHITE };
    let text = match (fg, bg) {
        (Some(c), _) => Color32::from_rgb(c[0], c[1], c[2]),
        // A highlight without its own text colour: black or white, whichever reads.
        (None, Some(b)) => black_or_white(b),
        // On a cell of its own colour the theme's text doesn't read on (a light blue row in
        // dark mode, a dark heading row in light mode): the same.
        (None, None) if contrast([default.r(), default.g(), default.b()], under) < least => black_or_white(under),
        (None, None) => default,
    };
    (text, bg.map(|b| Color32::from_rgb(b[0], b[1], b[2])))
}

pub fn install_fonts(ctx: &egui::Context, regular: Option<Vec<u8>>, bold: Option<Vec<u8>>) {
    install_fonts_with(ctx, regular, bold, Vec::new(), None);
}

/// [`install_fonts`] with fallbacks, used after the others: for Chinese, Japanese and Korean
/// (font files and their index in a collection, first preferred), and for Arabic and Hebrew
/// when the main font hasn't them.
pub fn install_fonts_with(ctx: &egui::Context, regular: Option<Vec<u8>>, bold: Option<Vec<u8>>, cjk: Vec<(Vec<u8>, u32)>, rtl: Option<Vec<u8>>) {
    crate::bidi::set_coverage(regular.as_deref());
    ctx.set_fonts(definitions(regular, bold, cjk, rtl));
    // The editor's typefaces (Arial, Calibri…) went with the old definitions.
    crate::look::typefaces::forget(ctx);
}

/// The fonts [`install_fonts_with`] installs: of those the system gave, each egui can read (a
/// file it can't, a PostScript font say, would stop the window at its next frame), then egui's
/// own.
fn definitions(regular: Option<Vec<u8>>, bold: Option<Vec<u8>>, cjk: Vec<(Vec<u8>, u32)>, rtl: Option<Vec<u8>>) -> FontDefinitions {
    use crate::look::typefaces::readable;
    let regular = regular.filter(|b| readable("the interface font", b, 0));
    let bold = bold.filter(|b| readable("the interface font (bold)", b, 0));
    let rtl = rtl.filter(|b| readable("the font for Arabic and Hebrew", b, 0));
    let cjk = cjk.into_iter().filter(|(b, index)| readable("a font for Chinese, Japanese and Korean", b, *index));
    let mut fonts = FontDefinitions::default();
    if let Some(bytes) = rtl {
        fonts.font_data.insert("rtl".into(), Arc::new(FontData::from_owned(bytes)));
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            if let Some(f) = fonts.families.get_mut(&family) {
                f.push("rtl".into());
            }
        }
    }
    for (i, (bytes, index)) in cjk.enumerate() {
        let mut data = FontData::from_owned(bytes);
        data.index = index;
        let name = format!("cjk-{i}");
        fonts.font_data.insert(name.clone(), Arc::new(data));
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            if let Some(f) = fonts.families.get_mut(&family) {
                f.push(name.clone());
            }
        }
    }
    add_craft_fallbacks(&mut fonts);
    if let Some(bytes) = regular {
        fonts.font_data.insert("system".into(), Arc::new(FontData::from_owned(bytes)));
        if let Some(f) = fonts.families.get_mut(&FontFamily::Proportional) {
            f.insert(0, "system".into());
        }
    }
    let bold_family = FontFamily::Name("bold".into());
    let mut bold_list = Vec::new();
    if let Some(bytes) = bold {
        fonts.font_data.insert("system-bold".into(), Arc::new(FontData::from_owned(bytes)));
        bold_list.push("system-bold".to_string());
    }
    bold_list.extend(fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default());
    fonts.families.insert(bold_family, bold_list);
    fonts
}

/// Last of all, the fonts built in from craft-fonts (none unless built with them).
pub(crate) fn add_craft_fallbacks(fonts: &mut FontDefinitions) {
    for (i, f) in crate::craft_fonts::fallbacks().enumerate() {
        let name = format!("craft-{i}");
        fonts.font_data.insert(name.clone(), Arc::new(FontData::from_static(f.bytes)));
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            if let Some(list) = fonts.families.get_mut(&family) {
                list.push(name.clone());
            }
        }
    }
}

/// The fonts the window falls back to for what the system's doesn't have (egui's emoji and
/// symbols, then the Craft apps' scripts), for a PDF to draw them too (upstream issue #291):
/// what's built in, in the window's order; then `rtl`, the system's for Arabic and Hebrew when
/// the window's own has neither.
pub fn print_fallbacks(rtl: Option<&[u8]>) -> Vec<Arc<dyn AsRef<[u8]> + Send + Sync>> {
    let defaults = FontDefinitions::default();
    let mut list: Vec<Arc<dyn AsRef<[u8]> + Send + Sync>> = defaults
        .families
        .get(&FontFamily::Proportional)
        .into_iter()
        .flatten()
        .filter_map(|name| defaults.font_data.get(name))
        .map(|d| d.font.clone())
        .collect();
    list.extend(rtl.map(|f| Arc::new(f.to_vec()) as Arc<dyn AsRef<[u8]> + Send + Sync>));
    list.extend(crate::craft_fonts::fallbacks().map(|f| Arc::new(f.bytes) as Arc<dyn AsRef<[u8]> + Send + Sync>));
    list
}

/// The window's font of code, for a PDF to have it too.
pub(crate) fn print_monospace() -> Vec<quatrelle_engine::PrintTypeface> {
    let defaults = FontDefinitions::default();
    let first = defaults.families.get(&FontFamily::Monospace).and_then(|l| l.first()).and_then(|name| defaults.font_data.get(name));
    first
        .map(|d| quatrelle_engine::PrintTypeface { name: quatrelle_engine::print::MONOSPACE.into(), regular: d.font.clone(), bold: None })
        .into_iter()
        .collect()
}

pub fn bold(size: f32) -> egui::FontId {
    egui::FontId::new(size, FontFamily::Name("bold".into()))
}

pub fn regular(size: f32) -> egui::FontId {
    egui::FontId::proportional(size)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Text that sets no colour, in a cell of its own colour that the theme's text doesn't read
    /// on (a newsletter's light blue row in dark mode, a dark heading row in light mode): black
    /// or white, whichever reads, as a highlight's; on the page, the theme's own.
    #[test]
    fn plain_text_reads_on_a_coloured_cell() {
        for t in [Tokens::light(), Tokens::dark()] {
            for cell in [[0xb8, 0xdc, 0xff], [0x1f, 0x5f, 0x8b], [0xf0, 0xb8, 0x00]] {
                let (fg, _) = mail_colors_on(None, None, cell, &t, t.text);
                let c = [fg.r(), fg.g(), fg.b()];
                assert!(contrast(c, cell) >= 3.0, "{c:?} on {cell:?}, dark {}", t.dark);
            }
            assert_eq!(mail_colors_on(None, None, rgb(t.surface), &t, t.text).0, t.text);
        }
    }

    /// Upstream issue #41: a pale tint on a pale page is still a box (a newsletter's light yellow
    /// blocks on light grey, as Outlook shows them); the page's own colour, or one a shade off
    /// it, isn't.
    #[test]
    fn a_pale_tint_is_a_box() {
        let t = Tokens::light();
        let grey = [0xf2, 0xf2, 0xf2];
        assert_eq!(box_color(Some([0xff, 0xf8, 0xcc]), grey, &t), Some([0xff, 0xf8, 0xcc]));
        assert_eq!(box_color(Some([0xcc, 0xe8, 0xff]), grey, &t), Some([0xcc, 0xe8, 0xff]));
        assert_eq!(box_color(Some(grey), grey, &t), None);
        assert_eq!(box_color(Some([0xf4, 0xf4, 0xf4]), grey, &t), None);
        assert_eq!(box_color(Some([0xff, 0xff, 0xff]), [0xff, 0xff, 0xff], &t), None);
    }

    /// Upstream issue #45: a command that is off kept a label at 3:1 on the ribbon, hard to read.
    #[test]
    fn the_label_of_a_command_that_is_off_reads_on_the_ribbon() {
        for t in [Tokens::light(), Tokens::dark()] {
            let ratio = contrast(rgb(t.quiet_text()), rgb(t.chrome));
            assert!(ratio >= 4.5, "dark {}: {ratio}", t.dark);
            // Still quieter than the text of a command that is on.
            assert!(contrast(rgb(t.quiet_text()), rgb(t.chrome)) < contrast(rgb(t.text), rgb(t.chrome)));
        }
    }

    #[test]
    fn a_system_accent_stays_readable() {
        // None: Quatrelle's own colours, untouched.
        let own = Tokens::light().with_accent(None);
        assert_eq!((own.accent, own.accent_soft, own.hover_row), (Tokens::light().accent, Tokens::light().accent_soft, Tokens::light().hover_row));
        // Windows' blue reads on white as it is.
        let blue = Color32::from_rgb(0x00, 0x78, 0xD4);
        assert_eq!(Tokens::light().with_accent(Some(blue)).accent, blue);
        for dark in [false, true] {
            let base = Tokens::for_dark(dark);
            // A yellow, a pale grey, a deep navy and pure black, on light and dark panes.
            for c in [[0xFF, 0xC6, 0x00], [0xEE, 0xEE, 0xEE], [0x10, 0x18, 0x60], [0, 0, 0], [255, 255, 255]] {
                let t = base.with_accent(Some(Color32::from_rgb(c[0], c[1], c[2])));
                assert!(contrast(rgb(t.accent), rgb(t.surface)) >= 4.5, "{c:?} dark={dark}: {:?}", t.accent);
                assert!(contrast(rgb(t.on_accent), rgb(t.accent)) >= 4.5, "{c:?} dark={dark}: on {:?}", t.accent);
                // The tints sit between the pane and the accent, the selection the stronger.
                assert!(contrast(rgb(t.accent_soft), rgb(t.surface)) >= contrast(rgb(t.hover_row), rgb(t.surface)));
                assert_ne!(t.accent_soft, t.surface);
            }
        }
    }

    /// A tagged message's wash and a category's label, every category colour, light and dark:
    /// the row's text and its quieter text read (4.5), the unread bar stands out (3), the name on
    /// its label reads; a tagged row stays tinted, and the striped shade keeps the dim text.
    #[test]
    fn category_washes_keep_the_list_readable() {
        for t in [Tokens::light(), Tokens::dark()] {
            for i in 0..quatrelle_engine::model::organize::CATEGORY_COLORS {
                let c = category_color(i, t.dark);
                let wash = rgb(category_wash(&t, c));
                let at = format!("colour {i}, dark {}", t.dark);
                assert!(contrast(rgb(t.text), wash) >= 4.5, "{at}");
                assert!(contrast(rgb(t.dim), wash) >= 4.5, "{at}");
                assert!(contrast(rgb(t.accent), wash) >= 3.0, "{at}");
                assert_ne!(wash, rgb(t.surface), "{at}: still tinted");
                let label = rgb(category_label_fill(&t, c));
                assert!(contrast(rgb(t.text), label) >= 4.5, "{at}");
                assert_ne!(label, rgb(t.surface), "{at}: still tinted");
            }
            assert!(contrast(rgb(t.dim), rgb(striped_row(&t))) >= 4.5, "dark {}", t.dark);
        }
    }

    /// Whatever colour a rule gives a row's text, it reads (4.5) on every ground a row has: the
    /// pane's, the pointer's, the selection's, the striped shade and every wash, light and dark,
    /// with the system's accent too; one that read already is left as it is.
    #[test]
    fn a_rules_colour_reads_on_every_ground() {
        let colors = 0..quatrelle_engine::model::organize::CATEGORY_COLORS;
        for own in [Tokens::light(), Tokens::dark()] {
            let yellow = own.with_accent(Some(Color32::from_rgb(0xFF, 0xC6, 0x00)));
            for t in [own, yellow] {
                let mut grounds = vec![t.surface, t.hover_row, t.accent_soft, striped_row(&t)];
                grounds.extend(colors.clone().map(|i| category_wash(&t, category_color(i, t.dark))));
                for (i, ground) in colors.clone().flat_map(|i| grounds.iter().map(move |g| (i, *g))) {
                    let c = category_color(i, t.dark);
                    let read = readable_on(&t, c, ground);
                    assert!(contrast(rgb(read), rgb(ground)) >= 4.5, "colour {i} on {ground:?}, dark {}: {read:?}", t.dark);
                    if contrast(rgb(c), rgb(ground)) >= 4.5 {
                        assert_eq!(rgb(read), rgb(c));
                    }
                }
            }
        }
    }

    /// The app colour and the status colours where they're drawn (gridcraft's contrast test
    /// taught this: its dark danger red and a selected heading fell short). Text on the New
    /// mail button and in links, unread times and selected rows reads (4.5); icons, flags and
    /// marks stand out (3).
    #[test]
    fn accent_and_status_colours_stand_out() {
        for t in [Tokens::light(), Tokens::dark()] {
            let c = |a: Color32, b: Color32| contrast(rgb(a), rgb(b));
            let which = if t.dark { "dark" } else { "light" };
            let mut short = Vec::new();
            let mut need = |what: &str, a: Color32, b: Color32, min: f32| {
                if c(a, b) < min {
                    short.push(format!("{what} {:.2} < {min}", c(a, b)));
                }
            };
            need("on_accent on accent", t.on_accent, t.accent, 4.5);
            for (name, under) in [("surface", t.surface), ("chrome", t.chrome), ("bg", t.bg)] {
                // Text in the app colour is drawn on the panes, not on the window behind them.
                if name != "bg" {
                    need(&format!("accent text on {name}"), t.accent, under, 4.5);
                }
                for (s, col) in [("danger", t.danger), ("flag", t.flag), ("ok", t.ok), ("warn", t.warn)] {
                    need(&format!("{s} on {name}"), col, under, 3.0);
                }
            }
            for (name, under) in [("accent_soft", t.accent_soft), ("hover", t.hover), ("hover_row", t.hover_row)] {
                need(&format!("text on {name}"), t.text, under, 7.0);
                need(&format!("dim on {name}"), t.dim, under, 4.5);
                need(&format!("accent on {name}"), t.accent, under, 3.0);
            }
            assert!(short.is_empty(), "{which}: {}", short.join("; "));
        }
    }

    /// Fonts from the system egui can't read (a PostScript Type 1 file, as fontconfig gives on
    /// Linux for some names) are left out: the window draws in egui's own instead of stopping.
    #[test]
    fn a_system_font_egui_cant_read_is_left_out() {
        let junk = || Some(b"%!PS-AdobeFont-1.0: StandardSymbolsPS 1.00".to_vec());
        let ctx = egui::Context::default();
        ctx.set_fonts(definitions(junk(), junk(), vec![(b"%!PS".to_vec(), 0)], junk()));
        let mut out = ctx.run_ui(Default::default(), |ui| {
            for family in [FontFamily::Proportional, FontFamily::Monospace, FontFamily::Name("bold".into())] {
                let g = ui.fonts_mut(|f| f.layout_no_wrap("Hello".into(), egui::FontId::new(14.0, family), Color32::WHITE));
                assert!(g.size().x > 0.0);
            }
        });
        out.textures_delta.clear();
    }
}
