// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Whether the system asks for more contrast, as Windows and macOS keep it (the desktops of Linux
//! say it through the portal: `portal.rs`). Windows' contrast themes have colours of their own,
//! which are read with it.

#[cfg(any(windows, test))]
use egui::Color32;
#[cfg(any(windows, target_os = "macos"))]
use quatrelle_ui_egui::theme::Contrast;
#[cfg(any(windows, test))]
use quatrelle_ui_egui::theme::ContrastColors;

/// Settings › Accessibility › Contrast themes: on, and the colours it put in the user's registry.
#[cfg(windows)]
pub(super) fn windows() -> Option<Contrast> {
    let user = windows_registry::CURRENT_USER;
    let flags = user.open(r"Control Panel\Accessibility\HighContrast").and_then(|k| k.get_string("Flags")).ok()?;
    if !is_on(&flags) {
        return None;
    }
    let colors = user.open(r"Control Panel\Colors").ok();
    Some(Contrast { colors: colors.and_then(|k| colors_of(|name| k.get_string(name).ok())) })
}

/// `Flags`, a number in words: its first bit says it's on (`HCF_HIGHCONTRASTON`), the others how
/// it can be turned on.
#[cfg(any(windows, test))]
fn is_on(flags: &str) -> bool {
    flags.trim().parse::<u32>().is_ok_and(|f| f & 1 == 1)
}

/// The theme's colours, each asked for by its name (`Window`: `32 32 32`); none unless the ground
/// and its text are there, as one without the other could be read by nobody.
#[cfg(any(windows, test))]
fn colors_of(read: impl Fn(&str) -> Option<String>) -> Option<ContrastColors> {
    let color = |name: &str| read(name).as_deref().and_then(color_of);
    let (window, text) = (color("Window")?, color("WindowText")?);
    Some(ContrastColors {
        window,
        text,
        link: color("HotTrackingColor").unwrap_or(text),
        off: color("GrayText").unwrap_or(text),
        chosen: color("Hilight").unwrap_or(text),
    })
}

/// A colour as the registry writes it: red, green and blue, from 0 to 255.
#[cfg(any(windows, test))]
fn color_of(text: &str) -> Option<Color32> {
    let mut parts = text.split_whitespace().map(str::parse::<u8>);
    let rgb = [parts.next()?.ok()?, parts.next()?.ok()?, parts.next()?.ok()?];
    parts.next().is_none().then(|| Color32::from_rgb(rgb[0], rgb[1], rgb[2]))
}

/// System Settings › Accessibility › Display › Increase contrast.
#[cfg(target_os = "macos")]
pub(super) fn mac() -> Option<Contrast> {
    let out = std::process::Command::new("defaults").args(["read", "com.apple.universalaccess", "increaseContrast"]).output().ok()?;
    (out.status.success() && String::from_utf8_lossy(&out.stdout).trim() == "1").then(Contrast::default)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 127 is on, 126 off (what Windows writes with no contrast theme), anything else isn't on.
    #[test]
    fn windows_says_whether_its_on_by_the_first_bit() {
        assert!(is_on("127") && is_on(" 1 "));
        for off in ["126", "0", "", "on", "-1", "99999999999"] {
            assert!(!is_on(off), "{off:?}");
        }
    }

    #[test]
    fn a_themes_colours_are_read_as_windows_writes_them() {
        let theme = |name: &str| {
            let written = match name {
                "Window" => "32 32 32",
                "WindowText" => "255 255 255",
                "HotTrackingColor" => "117 233 252",
                "Hilight" => "142 227 240",
                _ => return None,
            };
            Some(written.to_string())
        };
        let c = colors_of(theme).unwrap();
        assert_eq!((c.window, c.text), (Color32::from_rgb(32, 32, 32), Color32::WHITE));
        assert_eq!((c.link, c.chosen), (Color32::from_rgb(117, 233, 252), Color32::from_rgb(142, 227, 240)));
        assert_eq!(c.off, Color32::WHITE, "one that's missing is the text's");
        assert_eq!(colors_of(|name| theme(name).filter(|_| name != "WindowText")), None);
    }

    #[test]
    fn a_colour_badly_written_is_none() {
        for bad in ["", "1 2", "1 2 3 4", "256 0 0", "-1 0 0", "a b c", "1,2,3"] {
            assert_eq!(color_of(bad), None, "{bad:?}");
        }
        assert_eq!(color_of(" 1  2 3 "), Some(Color32::from_rgb(1, 2, 3)));
    }
}
