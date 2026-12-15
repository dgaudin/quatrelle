// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
//! Which windowing system the window opens on, on Linux and the BSDs.
//!
//! Quatrelle's attachments drag out to other apps through X11's drag and drop (`xdnd.rs`; the
//! Craft apps' winit takes files dropped on Wayland too, but has no drag out), so on a Wayland
//! desktop the window opens through XWayland when it's there (as the other Craft apps do).
//! But the compositor draws an XWayland window at scale 1 and stretches it on a scaled screen,
//! which blurs the text (issue #4): when any screen is scaled (`probe.rs` asks the compositor)
//! the window opens on Wayland instead, and attachments can't be dragged out of it.
//! `QUATRELLE_WAYLAND=1` keeps it on Wayland whatever the screens; `QUATRELLE_X11=1` keeps
//! XWayland whatever the screens (sharp text or drag out, the user's call). A stale `DISPLAY`
//! (an ended `ssh -X` session, or XWayland turned off) made such a start fail with "failed to
//! open display" while a Wayland compositor was running (DeckCraft found): a local `DISPLAY` whose
//! X socket isn't there opens on Wayland instead.

// The choice is tested everywhere; only Linux and the BSDs use it.
#![cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]

#[cfg(all(unix, not(target_os = "macos")))]
mod probe;

use std::path::Path;
use std::sync::OnceLock;

/// The windowing system to ask winit for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    X11,
    /// winit's own choice (Wayland when `WAYLAND_DISPLAY` is set).
    Default,
}

/// The X server number of a local `DISPLAY` (`:1`, `:1.0`, `unix:1`); `None` for a remote one
/// (`host:10.0`, as `ssh -X` sets) or one that can't be read, which are left to X11 itself.
fn local_display_number(display: &str) -> Option<u32> {
    let rest = display.strip_prefix(':').or_else(|| display.strip_prefix("unix:"))?;
    rest.split('.').next()?.parse().ok()
}

/// The choice for `display` (`DISPLAY`) and `wayland` (`WAYLAND_DISPLAY`); `force_wayland` and
/// `force_x11` are `QUATRELLE_WAYLAND` and `QUATRELLE_X11` (Wayland wins if both are set);
/// `scaled` says a screen is scaled, which blurs a window on XWayland; `socket_exists` checks an
/// X socket's path.
pub fn choose(
    display: Option<&str>,
    wayland: Option<&str>,
    force_wayland: bool,
    force_x11: bool,
    scaled: bool,
    socket_exists: impl Fn(&Path) -> bool,
) -> Choice {
    let wayland = wayland.is_some_and(|w| !w.is_empty());
    match display.filter(|d| !d.is_empty()) {
        None => Choice::Default,
        Some(_) if force_wayland && wayland => Choice::Default,
        Some(d) => match local_display_number(d) {
            Some(n) if wayland && !socket_exists(&Path::new("/tmp/.X11-unix").join(format!("X{n}"))) => {
                log::warn!("DISPLAY={d} has no X server; opening on Wayland");
                Choice::Default
            }
            Some(_) if wayland && scaled && !force_x11 => {
                log::info!("screen scaled: the window opens on Wayland, attachments can't be dragged out");
                Choice::Default
            }
            _ => Choice::X11,
        },
    }
}

/// Whether a screen is scaled; only the Linux and BSD builds can ask.
#[cfg(all(unix, not(target_os = "macos")))]
fn screens_scaled() -> bool {
    probe::screens_scaled()
}
#[cfg(not(all(unix, not(target_os = "macos"))))]
fn screens_scaled() -> bool {
    false
}

fn flag(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| !v.is_empty() && v != "0")
}

/// [`choose`] for this process, decided once: the window, its drag out and the rest of the app
/// all read the same answer. The screens are probed only when that could change it.
pub fn choose_from_env() -> Choice {
    static CHOICE: OnceLock<Choice> = OnceLock::new();
    *CHOICE.get_or_init(|| {
        let display = std::env::var("DISPLAY").ok();
        let wayland = std::env::var("WAYLAND_DISPLAY").ok();
        let (force_wayland, force_x11) = (flag("QUATRELLE_WAYLAND"), flag("QUATRELLE_X11"));
        let local_x = display.as_deref().is_some_and(|d| local_display_number(d).is_some());
        let on_wayland = wayland.as_deref().is_some_and(|w| !w.is_empty());
        let scaled = local_x && on_wayland && !force_wayland && !force_x11 && screens_scaled();
        choose(display.as_deref(), wayland.as_deref(), force_wayland, force_x11, scaled, |p| p.exists())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On a Wayland desktop with XWayland the window opens on X11, where files drag and drop.
    #[test]
    fn xwayland_when_there_is_one() {
        let all = |_: &Path| true;
        assert_eq!(choose(Some(":0"), Some("wayland-0"), false, false, false, all), Choice::X11);
        assert_eq!(choose(Some(":0"), None, false, false, false, all), Choice::X11);
        // Asked to stay on Wayland, or with no X display at all: winit's choice.
        assert_eq!(choose(Some(":0"), Some("wayland-0"), true, false, false, all), Choice::Default);
        assert_eq!(choose(None, Some("wayland-0"), false, false, false, all), Choice::Default);
        assert_eq!(choose(Some(""), Some("wayland-0"), false, false, false, all), Choice::Default);
        // Forced without a compositor: X11 is all there is.
        assert_eq!(choose(Some(":0"), None, true, false, false, all), Choice::X11);
    }

    /// A stale local DISPLAY opens on Wayland rather than failing; a remote one stays X11's.
    #[test]
    fn a_stale_local_display_falls_back_to_wayland() {
        let none = |_: &Path| false;
        for d in [":1", ":1.0", "unix:1"] {
            assert_eq!(choose(Some(d), Some("wayland-0"), false, false, false, none), Choice::Default, "{d}");
        }
        assert_eq!(choose(Some(":1"), None, false, false, false, none), Choice::X11);
        assert_eq!(choose(Some("host:10.0"), Some("wayland-0"), false, false, false, none), Choice::X11);
        // The socket checked is the display's own.
        assert_eq!(choose(Some(":3"), Some("w"), false, false, false, |p: &Path| p.ends_with("X3")), Choice::X11);
        assert_eq!(choose(Some(":3"), Some("w"), false, false, false, |p: &Path| p.ends_with("X0")), Choice::Default);
    }

    /// A scaled screen makes XWayland blurry (issue #4): the window opens on Wayland there.
    #[test]
    fn a_scaled_screen_opens_on_wayland() {
        let all = |_: &Path| true;
        assert_eq!(choose(Some(":0"), Some("wayland-0"), false, false, true, all), Choice::Default);
        assert_eq!(choose(Some(":0"), Some("wayland-0"), false, false, false, all), Choice::X11);
        // QUATRELLE_X11 keeps XWayland, QUATRELLE_WAYLAND forces Wayland.
        assert_eq!(choose(Some(":0"), Some("wayland-0"), false, true, true, all), Choice::X11);
        assert_eq!(choose(Some(":0"), Some("wayland-0"), true, false, false, all), Choice::Default);
        assert_eq!(choose(Some(":0"), Some("wayland-0"), true, true, true, all), Choice::Default);
        // No Wayland session, or a remote display: scaling changes nothing.
        assert_eq!(choose(Some(":0"), None, false, false, true, all), Choice::X11);
        assert_eq!(choose(Some("host:10.0"), Some("wayland-0"), false, false, true, all), Choice::X11);
        assert_eq!(choose(None, Some("wayland-0"), false, true, false, all), Choice::Default);
    }
}
