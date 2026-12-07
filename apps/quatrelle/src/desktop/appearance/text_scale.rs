// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The text size the system asks for (issue #306), under Quatrelle's own Text size (File ›
//! Options › General), which scales it again: Windows' Accessibility › Text size, and on Linux
//! and the BSDs the desktop's interface font size against the size that desktop has unchanged
//! (GNOME's times its text scaling factor; KDE's). A Mac has no such setting.

use std::ops::RangeInclusive;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

/// The scales taken: one past them is no setting a desktop makes (Windows' goes from 100 % to
/// 225 %, GNOME's factor from 0.5 to 3).
const SCALES: RangeInclusive<f32> = 0.5..=3.0;
/// The interface font's size on a GNOME desktop left as it came (Cantarell 11, Adwaita Sans 11):
/// one chosen larger is text that much larger.
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) const GNOME_POINTS: f32 = 11.0;
/// KDE Plasma's (Noto Sans 10).
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) const KDE_POINTS: f32 = 10.0;

/// What the system asks of the window's text, shared with the thread that follows the desktop.
#[derive(Clone, Default)]
pub(crate) struct SystemScale(Arc<AtomicU32>);

impl SystemScale {
    /// How much larger text is to be: 1 for none said.
    pub(crate) fn scale(&self) -> f32 {
        match self.0.load(Ordering::Relaxed) {
            0 => 1.0,
            bits => f32::from_bits(bits),
        }
    }

    /// The scale, as the system said it (`None`, or one out of range: as it comes). Whether it
    /// changed.
    pub(crate) fn set_scale(&self, scale: Option<f32>) -> bool {
        let bits = scale.filter(|s| s.is_finite() && SCALES.contains(s) && (s - 1.0).abs() > f32::EPSILON).map_or(0, f32::to_bits);
        self.0.swap(bits, Ordering::Relaxed) != bits
    }
}

/// Windows' Text size, kept as a percent (`TextScaleFactor`, 100 to 225; missing until it's
/// changed).
#[cfg(any(test, windows))]
pub(crate) fn from_windows(percent: Option<u32>) -> Option<f32> {
    percent.filter(|p| (100..=225).contains(p)).map(|p| p as f32 / 100.0)
}

/// GNOME's interface font, a Pango description: its family, any style words, then its size in
/// points (`Cantarell 11`, `Noto Sans Bold 10`). The family and the size; `None` for one without
/// a size.
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) fn pango_font(description: &str) -> Option<(String, f32)> {
    const STYLES: [&str; 14] = [
        "Thin",
        "Light",
        "Book",
        "Regular",
        "Medium",
        "Semi-Bold",
        "SemiBold",
        "Bold",
        "Heavy",
        "Black",
        "Italic",
        "Oblique",
        "Condensed",
        "Expanded",
    ];
    let (rest, size) = description.trim().rsplit_once(' ')?;
    let size: f32 = size.trim_end_matches("px").parse().ok().filter(|s: &f32| s.is_finite() && *s > 0.0)?;
    let mut words: Vec<&str> = rest.split_whitespace().collect();
    while words.len() > 1 && words.last().is_some_and(|w| STYLES.iter().any(|s| s.eq_ignore_ascii_case(w))) {
        words.pop();
    }
    let family = words.join(" ").trim_end_matches(',').to_string();
    (!family.is_empty()).then_some((family, size))
}

/// KDE's general font, as `kdeglobals` keeps it: `Noto Sans,10,-1,5,400,0,0,0,0,0,0,0,0,0,0,1`
/// (its family, then its size in points).
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) fn kde_font(value: &str) -> Option<(String, f32)> {
    let mut fields = value.split(',');
    let family = fields.next()?.trim();
    let size: f32 = fields.next()?.trim().parse().ok().filter(|s: &f32| s.is_finite() && *s > 0.0)?;
    (!family.is_empty()).then(|| (family.to_string(), size))
}

/// Whether the desktop (`XDG_CURRENT_DESKTOP`, lowercased) is GNOME itself or Unity, whose
/// interface font left as it came is [`GNOME_POINTS`]: its relatives keep theirs in the same
/// setting at other sizes (Cinnamon's 10, Pantheon's 9), and against 11 their window came out
/// smaller than it was asked.
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) fn gnome_sized(desktop: &str) -> bool {
    let names = || desktop.split(':').map(str::trim);
    let relative = names().any(|d| ["cinnamon", "x-cinnamon", "mate", "budgie", "pantheon", "xfce"].contains(&d));
    !relative && names().any(|d| d == "gnome" || d == "unity")
}

/// The desktop's interface font family and text scale, from what it said (`None` where it said
/// nothing): KDE's font against KDE's own size; else GNOME's against GNOME's where its size is
/// known (`gnome_sized`), times its text scaling factor — but in an X11 window (`x11`): GNOME's
/// and Cinnamon's settings daemons put the factor in `Xft.dpi`, which winit makes an X11
/// window's scale of, so the text was made larger twice (#287: magnified on Linux Mint's
/// Cinnamon, right at 80 to 90 %).
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) fn chosen(
    gnome_font: Option<&str>,
    gnome_sized: bool,
    factor: Option<f64>,
    kde: Option<&str>,
    x11: bool,
) -> (Option<String>, Option<f32>) {
    let (font, base) = match kde.and_then(kde_font) {
        Some(font) => (Some(font), Some(KDE_POINTS)),
        None => (gnome_font.and_then(pango_font), gnome_sized.then_some(GNOME_POINTS)),
    };
    let factor = factor.filter(|f| f.is_finite() && !x11).map_or(1.0, |f| f as f32);
    let sized = match (&font, base) {
        (Some((_, points)), Some(base)) => points / base,
        _ => 1.0,
    };
    (font.map(|(family, _)| family), Some(sized * factor))
}

/// GNOME's interface font (a Pango description, `Cantarell 11`) and its text scaling factor, as
/// the desktop said them.
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) type GnomeSaid = (Option<String>, Option<f64>);

/// How often `gsettings` is run at most, where the portal doesn't have GNOME's settings.
#[cfg(all(unix, not(target_os = "macos")))]
const GSETTINGS_EVERY: std::time::Duration = std::time::Duration::from_secs(60);

/// Where GNOME's settings for the text size are read from, turn after turn: the desktop's portal,
/// on the connection already open, where it has them (`org.gnome.desktop.interface`, as GTK reads
/// them in a sandbox); else `gsettings`, two programs run, so once a minute at most (they ran every
/// three seconds as long as Quatrelle did).
#[cfg(all(unix, not(target_os = "macos")))]
#[derive(Default)]
pub(crate) struct GnomeText {
    /// When `gsettings` was last run, and what it said.
    ran: Option<(std::time::Instant, GnomeSaid)>,
}

#[cfg(all(unix, not(target_os = "macos")))]
impl GnomeText {
    /// What the desktop says at `now`: `portal`'s answer; else `gsettings`', run again once
    /// [`GSETTINGS_EVERY`] has gone by since it last was.
    pub(crate) fn read(
        &mut self,
        portal: impl FnOnce() -> Option<GnomeSaid>,
        gsettings: impl FnOnce() -> GnomeSaid,
        now: std::time::Instant,
    ) -> GnomeSaid {
        if let Some(said) = portal() {
            return said;
        }
        if let Some((at, said)) = &self.ran
            && now.saturating_duration_since(*at) < GSETTINGS_EVERY
        {
            return said.clone();
        }
        let said = gsettings();
        self.ran = Some((now, said.clone()));
        said
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Review 1.8, Z4-2: following GNOME's text size runs no program turn after turn. The portal
    /// has its settings: none at all; it hasn't: `gsettings` once a minute at most, not twice
    /// every three seconds.
    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn gnome_text_runs_no_program_every_turn() {
        use std::time::{Duration, Instant};
        let start = Instant::now();
        let turn = |n: u32| start + Duration::from_secs(3) * n;
        let mut gnome = GnomeText::default();
        let mut ran = 0;
        for n in 0..10 {
            let said = gnome.read(
                || Some((Some("Cantarell 11".into()), Some(1.25))),
                || {
                    ran += 2;
                    (None, None)
                },
                turn(n),
            );
            assert_eq!(said, (Some("Cantarell 11".into()), Some(1.25)));
        }
        assert_eq!(ran, 0, "the portal had them: no program run");
        let mut gnome = GnomeText::default();
        for n in 0..30 {
            let said = gnome.read(
                || None,
                || {
                    ran += 2;
                    (Some("Cantarell 12".into()), None)
                },
                turn(n),
            );
            assert_eq!(said.0.as_deref(), Some("Cantarell 12"), "what gsettings said is kept between runs");
        }
        assert_eq!(ran, 4, "without the portal: gsettings at the start, then a minute on");
    }

    /// Windows' Text size, as the registry keeps it: missing is 100 %, and only its own range counts.
    #[test]
    fn windows_text_size_is_its_percent() {
        assert_eq!(from_windows(None), None);
        assert_eq!(from_windows(Some(150)), Some(1.5));
        assert_eq!(from_windows(Some(225)), Some(2.25));
        assert_eq!(from_windows(Some(99)), None);
        assert_eq!(from_windows(Some(4000)), None);
    }

    /// The scale kept: 1 when none was said or it's out of range; a change is said once.
    #[test]
    fn the_scale_is_kept_within_reason() {
        let scale = SystemScale::default();
        assert_eq!(scale.scale(), 1.0);
        assert!(scale.set_scale(Some(1.25)));
        assert!(!scale.set_scale(Some(1.25)), "the same again isn't a change");
        assert_eq!(scale.scale(), 1.25);
        for odd in [Some(f32::NAN), Some(9.0), Some(0.1), None] {
            scale.set_scale(odd);
            assert_eq!(scale.scale(), 1.0, "{odd:?}");
        }
    }

    /// GNOME's font descriptions: the family without its style words, and the size.
    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn gnome_fonts_are_read_from_their_description() {
        assert_eq!(pango_font("Cantarell 11"), Some(("Cantarell".into(), 11.0)));
        assert_eq!(pango_font("Adwaita Sans 11"), Some(("Adwaita Sans".into(), 11.0)));
        assert_eq!(pango_font("Noto Sans Bold Italic 10.5"), Some(("Noto Sans".into(), 10.5)));
        assert_eq!(pango_font("Inter, 12"), Some(("Inter".into(), 12.0)));
        assert_eq!(pango_font("Cantarell"), None, "no size");
        assert_eq!(pango_font("Cantarell -3"), None);
        assert_eq!(pango_font(""), None);
    }

    /// KDE's font, from its value and from `kdeglobals`' `[General]` section alone.
    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn kde_fonts_are_read_from_kdeglobals() {
        assert_eq!(kde_font("Noto Sans,10,-1,5,400,0,0,0,0,0,0,0,0,0,0,1"), Some(("Noto Sans".into(), 10.0)));
        assert_eq!(kde_font("Inter,12.5,-1,5,50,0,0,0,0,0"), Some(("Inter".into(), 12.5)));
        assert_eq!(kde_font("Noto Sans"), None);
    }

    /// What a desktop said, as the window takes it: GNOME's font against 11 points times its text
    /// scaling factor, KDE's against 10, nothing said as it comes.
    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn the_desktops_font_and_size_are_chosen() {
        assert_eq!(chosen(Some("Cantarell 11"), true, Some(1.0), None, false), (Some("Cantarell".into()), Some(1.0)));
        assert_eq!(chosen(Some("Inter 13.75"), true, Some(1.2), None, false), (Some("Inter".into()), Some(1.5)));
        assert_eq!(chosen(None, true, Some(1.25), None, false), (None, Some(1.25)), "the factor alone");
        assert_eq!(
            chosen(Some("Cantarell 11"), true, None, Some("Noto Sans,12,-1,5,400"), false),
            (Some("Noto Sans".into()), Some(1.2)),
            "KDE's first"
        );
        assert_eq!(chosen(Some("Cantarell 11"), true, Some(f64::NAN), None, false), (Some("Cantarell".into()), Some(1.0)));
        assert_eq!(chosen(None, true, None, None, false), (None, Some(1.0)));
        // A relative of GNOME's: its font as it came, not against GNOME's 11 points.
        assert_eq!(chosen(Some("Noto Sans 10"), false, Some(1.0), None, false), (Some("Noto Sans".into()), Some(1.0)), "Cinnamon");
        assert_eq!(chosen(Some("Inter 9"), false, Some(1.25), None, false), (Some("Inter".into()), Some(1.25)), "Pantheon, its factor");
    }

    /// Issue #287: on Linux Mint's Cinnamon (X11) text was made larger twice, magnified until set
    /// to 80 or 90 %: the text scaling factor is in `Xft.dpi`, so in the window's scale already.
    /// An X11 window takes the font's size alone; a Wayland one the factor too.
    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn an_x11_windows_scale_has_the_factor_already() {
        assert_eq!(chosen(None, true, Some(1.25), None, true), (None, Some(1.0)), "the factor alone: in the window's scale");
        assert_eq!(chosen(Some("Inter 13.75"), true, Some(1.2), None, true), (Some("Inter".into()), Some(1.25)), "the font's size alone");
        assert_eq!(chosen(Some("Inter 13.75"), true, Some(1.2), None, false), (Some("Inter".into()), Some(1.5)), "on Wayland both");
    }

    /// GNOME's own desktops, told from its relatives that keep their font in the same setting.
    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn gnome_is_told_from_its_relatives() {
        for gnome in ["gnome", "ubuntu:gnome", "unity", "gnome-classic:gnome"] {
            assert!(gnome_sized(gnome), "{gnome}");
        }
        for other in ["x-cinnamon", "mate", "budgie:gnome", "pantheon", "xfce", "kde", ""] {
            assert!(!gnome_sized(other), "{other}");
        }
    }
}
