// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! High contrast: the interface in few colours that stand well apart, as the system asks for it
//! (Windows' contrast themes, GNOME's and KDE's setting, a Mac's Increase contrast) or as chosen
//! in Quatrelle. Text at 7:1 at least on what's under it (WCAG's AAA), a chosen row at 3:1 from
//! the others, edges round the fields. A Windows contrast theme gives its own colours: they're
//! taken, brought to those contrasts where a pair of them doesn't have it.

use egui::{Color32, Stroke, Visuals};

use super::{Tokens, contrast, luminance, mix, readable_on, rgb};

/// More contrast, asked for by the system; with its colours, where it has some.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Contrast {
    pub colors: Option<ContrastColors>,
}

/// The colours of a contrast theme, as Windows names them: a window's ground and its text, a
/// link, what's off, and what's chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContrastColors {
    pub window: Color32,
    pub text: Color32,
    pub link: Color32,
    pub off: Color32,
    pub chosen: Color32,
}

const fn hex(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

/// The least contrast a chosen row, an icon or an edge has with what's round it.
const EDGE: f32 = 3.0;

impl Tokens {
    /// The high-contrast tokens: the system's own colours when it gives some, else light or dark.
    pub fn high_contrast(dark: bool, colors: Option<ContrastColors>) -> Tokens {
        match colors {
            Some(c) => from_system(c),
            None if dark => dark_tokens(),
            None => light_tokens(),
        }
    }
}

fn dark_tokens() -> Tokens {
    Tokens {
        dark: true,
        contrast: true,
        bg: Color32::BLACK,
        surface: Color32::BLACK,
        chrome: Color32::BLACK,
        border: hex(0xB8_B8B8),
        text: Color32::WHITE,
        dim: hex(0xE4_E4E4),
        faint: hex(0xC8_C8C8),
        accent: hex(0x6F_E3EE),
        on_accent: Color32::BLACK,
        accent_soft: hex(0x00_636E),
        hover: hex(0x3A_3A3A),
        hover_row: hex(0x12_363B),
        danger: hex(0xFF_9B8E),
        flag: hex(0xFF_9B8E),
        ok: hex(0x7B_E495),
        warn: hex(0xFF_C83D),
    }
}

fn light_tokens() -> Tokens {
    Tokens {
        dark: false,
        contrast: true,
        bg: Color32::WHITE,
        surface: Color32::WHITE,
        chrome: Color32::WHITE,
        border: hex(0x4A_4A4A),
        text: Color32::BLACK,
        dim: hex(0x26_2626),
        faint: hex(0x4D_4D4D),
        accent: hex(0x00_4C54),
        on_accent: Color32::WHITE,
        accent_soft: hex(0x4D_A1AB),
        hover: hex(0xCF_CFCF),
        hover_row: hex(0xD3_ECEF),
        danger: hex(0x8A_1206),
        flag: hex(0x8A_1206),
        ok: hex(0x0A_5220),
        warn: hex(0x5E_3A00),
    }
}

/// The tokens a contrast theme's colours make. A theme can be anyone's: a pair of its colours that
/// can't be told apart is put right rather than drawn unreadable.
fn from_system(c: ContrastColors) -> Tokens {
    let window = rgb(c.window);
    let dark = luminance(window) < 0.18;
    let best = if contrast([255; 3], window) >= contrast([0; 3], window) { Color32::WHITE } else { Color32::BLACK };
    let text = if contrast(rgb(c.text), window) >= 7.0 { c.text } else { best };
    let base = if dark { dark_tokens() } else { light_tokens() };
    let to = |k: f32| {
        let m = mix(window, rgb(text), k);
        Color32::from_rgb(m[0], m[1], m[2])
    };
    let t = Tokens {
        dark,
        bg: c.window,
        surface: c.window,
        chrome: c.window,
        text,
        dim: text,
        border: text,
        hover: to(0.2),
        hover_row: to(0.12),
        ..base
    };
    let read = |x: Color32| readable_on(&t, x, c.window);
    let accent = read(c.link);
    let on_accent = if contrast([255; 3], rgb(accent)) >= contrast([0; 3], rgb(accent)) { Color32::WHITE } else { Color32::BLACK };
    Tokens {
        accent,
        on_accent,
        faint: read(c.off),
        accent_soft: chosen(c.chosen, window, rgb(text)),
        danger: read(t.danger),
        flag: read(t.flag),
        ok: read(t.ok),
        warn: read(t.warn),
        ..t
    }
}

/// The ground of what's chosen: the theme's colour `c` as near as it can be while `text` is read on
/// it, and it's told from the window. The theme writes on it in a colour of its own; here the row
/// keeps its text's.
fn chosen(c: Color32, window: [u8; 3], text: [u8; 3]) -> Color32 {
    const STEPS: u8 = 40;
    let toward = |k: u8| mix(rgb(c), window, f32::from(k) / f32::from(STEPS));
    let reads = |m: &[u8; 3], least: f32| contrast(*m, text) >= least;
    let found = [7.0, 4.5]
        .into_iter()
        .find_map(|least| (0..=STEPS).map(toward).find(|m| reads(m, least) && contrast(*m, window) >= EDGE))
        .or_else(|| (0..=STEPS).map(toward).find(|m| reads(m, 4.5)))
        .unwrap_or(window);
    Color32::from_rgb(found[0], found[1], found[2])
}

/// egui's own controls in high contrast: an edge round each, a thicker one under the pointer.
pub(super) fn edges(v: &mut Visuals, t: &Tokens) {
    v.extreme_bg_color = t.surface;
    v.window_stroke = Stroke::new(2.0, t.border);
    v.selection.bg_fill = t.accent_soft;
    v.selection.stroke = Stroke::new(1.0, t.text);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, t.border);
    v.widgets.inactive.bg_fill = t.surface;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, t.text);
    v.widgets.hovered.bg_stroke = Stroke::new(2.0, t.accent);
    v.widgets.active.bg_stroke = Stroke::new(2.0, t.text);
    v.widgets.open.bg_stroke = Stroke::new(1.0, t.text);
    // What's off, and the grey words of an empty box, fainter but read.
    v.disabled_alpha = 0.75;
    v.weak_text_alpha = 0.8;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Everything read at 7:1, what's chosen told from the rest at `edge` and read at 4.5:1 at least.
    #[track_caller]
    fn stands_apart(t: &Tokens, edge: f32) {
        let ground = rgb(t.surface);
        for (name, c) in [
            ("text", t.text),
            ("dim", t.dim),
            ("faint", t.faint),
            ("accent", t.accent),
            ("danger", t.danger),
            ("flag", t.flag),
            ("ok", t.ok),
            ("warn", t.warn),
            ("quiet", t.quiet_text()),
        ] {
            assert!(contrast(rgb(c), ground) >= 7.0, "{name}: {:.1} on {ground:?}", contrast(rgb(c), ground));
        }
        let soft = rgb(t.accent_soft);
        assert!(contrast(soft, ground) >= edge, "chosen: {:.2} from the ground", contrast(soft, ground));
        assert!(contrast(soft, rgb(t.text)) >= 4.5, "chosen: text at {:.2}", contrast(soft, rgb(t.text)));
        assert!(contrast(rgb(t.on_accent), rgb(t.accent)) >= 7.0);
        assert!(contrast(rgb(t.border), ground) >= EDGE);
        for h in [t.hover, t.hover_row] {
            assert!(contrast(rgb(t.text), rgb(h)) >= 4.5);
        }
    }

    #[test]
    fn high_contrast_stands_apart_light_and_dark() {
        for dark in [false, true] {
            let t = Tokens::high_contrast(dark, None);
            assert_eq!((t.dark, t.contrast), (dark, true));
            stands_apart(&t, 2.99);
            // On a chosen row too, nearly as much: with 3:1 from the ground there's no more to have.
            assert!(contrast(rgb(t.accent_soft), rgb(t.text)) >= 6.9);
        }
    }

    /// Windows' four contrast themes (black on white, white on black, and two between), as their
    /// colours are documented, are taken as they are where they can be.
    #[test]
    fn a_contrast_themes_colours_are_taken() {
        for (window, text, link, off, chosen) in [
            (0x20_2020, 0xFF_FFFF, 0x75_E9FC, 0xA6_A6A6, 0x8E_E3F0),
            (0x00_0000, 0xFF_FFFF, 0x80_80FF, 0xA6_A6A6, 0xD6_B4FD),
            (0xFF_FAEF, 0x3D_3D3D, 0x1C_5E75, 0x67_6767, 0x90_3909),
            (0x2D_3236, 0xFF_FFFF, 0x70_EBDE, 0xA6_A6A6, 0xA1_BFDE),
        ] {
            let c = ContrastColors { window: hex(window), text: hex(text), link: hex(link), off: hex(off), chosen: hex(chosen) };
            let t = Tokens::high_contrast(true, Some(c));
            assert_eq!((t.surface, t.text), (c.window, c.text));
            assert_eq!(t.dark, window != 0xFF_FAEF);
            // Where a chosen row can't be both read and at 3:1 from the window (its ground isn't
            // black, or its text isn't), it's read first, and told apart as much as is left.
            stands_apart(&t, 2.3);
        }
    }

    /// A theme whose text can't be told from its window, or all of one colour, is readable still.
    #[test]
    fn a_theme_nobody_could_read_is_put_right() {
        for window in [0x00_0000, 0x80_8080, 0xFF_FFFF, 0x00_00FF] {
            let c = hex(window);
            let t = Tokens::high_contrast(false, Some(ContrastColors { window: c, text: c, link: c, off: c, chosen: c }));
            assert_eq!(t.surface, c);
            assert!(contrast(rgb(t.text), rgb(c)) >= 4.5, "{window:06X}");
            assert!(contrast(rgb(t.accent_soft), rgb(t.text)) >= 4.5, "{window:06X}");
        }
    }
}
