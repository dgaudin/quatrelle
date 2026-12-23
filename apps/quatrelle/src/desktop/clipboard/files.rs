// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The files copied in the system's file manager, read off the clipboard ([`copied`]) when Ctrl+V is
//! pressed in a box that takes files: Explorer's (`CF_HDROP`), Finder's (its file addresses), and on
//! Linux and the BSDs `text/uri-list`, through X11, or through the compositor where it lets a program
//! read the clipboard without a window (KDE's; GNOME's gives XWayland what Wayland's programs copy).
//! Only their paths are read here, never the files.
//!
//! On Windows a clipboard with files has no text, and egui then says nothing of Ctrl+V: whether it was
//! pressed is asked of the keyboard ([`Watch`]). Elsewhere a file manager gives the names as text too,
//! and Ctrl+V comes with it. Not under native Wayland with files copied in a Qt file manager
//! (Dolphin), which gives no text: there "Paste" in the box's menu takes them, or a drag.
//!
//! What is hostile here: what another program put on the clipboard. Its list is bounded ([`MOST`]),
//! only full paths are kept, and the box looks at each before it takes it.

use std::path::{Path, PathBuf};

/// The most files read of one paste.
const MOST: usize = 100;

/// The files on the clipboard: none when it holds something else, or can't be read.
pub(crate) fn copied() -> Vec<PathBuf> {
    if !offered() {
        return Vec::new();
    }
    kept(super::super::read_clipboard(|c| c.get().file_list().ok()).unwrap_or_default())
}

/// The full paths among `list`, the first [`MOST`].
fn kept(list: Vec<PathBuf>) -> Vec<PathBuf> {
    list.into_iter().filter(|p| Path::is_absolute(p)).take(MOST).collect()
}

/// Whether the clipboard is worth reading for files. What X11's owner offers says so, but on a
/// Wayland desktop another program may own the clipboard than X11 knows of: it's read there anyway
/// (a program that offers none gives none).
#[cfg(all(unix, not(target_os = "macos")))]
fn offered() -> bool {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|w| !w.is_empty());
    wayland || super::offered::may_hold(super::offered::Kind::Files)
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
fn offered() -> bool {
    true
}

/// A key held, and whether it was pressed an odd number of times: Windows turns that over at each
/// press, so one pressed and let go between two looks is told all the same.
#[cfg(any(test, windows))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct KeyState {
    down: bool,
    odd: bool,
}

#[cfg(any(test, windows))]
impl KeyState {
    /// Whether it went down between the look that saw `before` and this one.
    fn pressed_since(self, before: KeyState) -> bool {
        (self.down && !before.down) || self.odd != before.odd
    }
}

/// The keys of a paste, as they are at one look: Ctrl+V, and Shift+Insert, which Windows pastes with
/// too.
#[cfg(any(test, windows))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Keys {
    ctrl: KeyState,
    shift: KeyState,
    alt: KeyState,
    v: KeyState,
    insert: KeyState,
}

/// What was last seen of the keys of a paste.
#[cfg(any(test, windows))]
#[derive(Debug, Default)]
pub(crate) struct Watch {
    last: Option<Keys>,
}

#[cfg(any(test, windows))]
impl Watch {
    /// Whether a paste was pressed since the last look, `now` being how the keys are. Ctrl+Shift+V
    /// isn't one (the text alone), nor is anything with Alt (AltGr types characters).
    fn looked(&mut self, now: Keys) -> bool {
        let Some(before) = self.last.replace(now) else { return false };
        // Held at this look, or pressed and let go since the last with the other key.
        let with = |now: KeyState, before: KeyState| now.down || now.pressed_since(before);
        let (ctrl, shift, alt) = (with(now.ctrl, before.ctrl), with(now.shift, before.shift), with(now.alt, before.alt));
        !alt && ((ctrl && !shift && now.v.pressed_since(before.v)) || (shift && !ctrl && now.insert.pressed_since(before.insert)))
    }

    /// Whether a paste was pressed since this was last asked, by the keys as the window's thread has
    /// them: only what was pressed in one of Quatrelle's windows.
    #[cfg(windows)]
    pub(crate) fn pressed(&mut self) -> bool {
        use winsafe::co::VK;
        let state = |key: VK| {
            let (down, odd) = winsafe::GetKeyState(key);
            KeyState { down, odd }
        };
        self.looked(Keys { ctrl: state(VK::CONTROL), shift: state(VK::SHIFT), alt: state(VK::MENU), v: state(VK::CHAR_V), insert: state(VK::INSERT) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_full_paths_are_kept_and_a_long_list_is_cut() {
        let root = std::env::temp_dir();
        let mut list = vec![PathBuf::from("notes.txt"), PathBuf::from("host/share/a"), PathBuf::new()];
        list.extend((0..200).map(|i| root.join(format!("f{i}"))));
        let read = kept(list);
        assert_eq!((read.len(), read.first()), (MOST, Some(&root.join("f0"))));
    }

    /// The keys as they are after `presses` of one, held or not.
    fn at(ctrl: (bool, bool), v: (bool, bool)) -> Keys {
        let key = |(down, odd)| KeyState { down, odd };
        Keys { ctrl: key(ctrl), v: key(v), ..Keys::default() }
    }

    /// Told once for each press, V still held or already let go when the window looks, and Ctrl too.
    #[test]
    fn a_paste_is_told_once_for_each_press() {
        let mut w = Watch::default();
        assert!(!w.looked(at((true, true), (true, true))), "the first look knows no before");
        let mut w = Watch::default();
        w.looked(Keys::default());
        assert!(!w.looked(at((true, true), (false, false))), "Ctrl alone");
        assert!(w.looked(at((true, true), (true, true))));
        assert!(!w.looked(at((true, true), (true, true))), "V held: once");
        assert!(!w.looked(at((true, true), (false, true))), "V let go");
        assert!(w.looked(at((true, true), (false, false))), "pressed again and let go between two looks");
        assert!(!w.looked(at((false, true), (false, false))));
        assert!(w.looked(at((false, false), (false, true))), "both pressed and let go between two looks");
    }

    #[test]
    fn typing_and_other_shortcuts_are_no_paste() {
        let press = KeyState { down: true, odd: true };
        let seen = |now: Keys| {
            let mut w = Watch::default();
            w.looked(Keys::default());
            w.looked(now)
        };
        assert!(!seen(Keys { v: press, ..Keys::default() }), "a v typed");
        assert!(!seen(Keys { ctrl: press, shift: press, v: press, ..Keys::default() }), "Ctrl+Shift+V: the text alone");
        assert!(!seen(Keys { ctrl: press, alt: press, v: press, ..Keys::default() }), "AltGr+V");
        assert!(
            !seen(Keys { insert: press, ..Keys::default() }) && !seen(Keys { ctrl: press, insert: press, ..Keys::default() }),
            "Ctrl+Insert copies"
        );
        assert!(seen(Keys { shift: press, insert: press, ..Keys::default() }));
    }
}
