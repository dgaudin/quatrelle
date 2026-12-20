// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The system's file dialogs (attach, save as, pick a folder…), opened without holding the
//! window. A blocking dialog stopped the window's event loop for as long as it was open: the
//! window answered nothing, and GNOME, calling it "not responding", offered to kill it (and
//! did, with a message being written, 03/11).
//!
//! The window says what it asks ([`FileRequest`]) and polls the answer each frame:
//! - **Linux and the BSDs:** the XDG file chooser portal (`file_dialogs/portal.rs`), asked on a
//!   thread of its own over the session bus connection every portal shares
//!   (`appearance/portal.rs`). Quatrelle's process is closed to other programs, which leaves
//!   the portal unable to tell who asks on a connection opened later, as rfd's are; the shared
//!   one was opened, and the portal told, before that. Without a session bus, or when the
//!   portal fails, rfd's dialog.
//! - **Windows and macOS:** rfd's async dialogs: on Windows rfd runs the dialog on a thread of
//!   its own; on macOS, where AppKit's panels belong to the main thread, it begins the panel
//!   there as a sheet on the window and answers through the main loop, which goes on running.
//!
//! Each dialog belongs to Quatrelle's window (rfd's `set_parent`, the portal's parent), above it
//! and modal to it where the system allows. The portal is told the window as `x11:` and its id
//! under X11 and XWayland; under native Wayland as `wayland:` and a handle the compositor gives
//! when the window is exported for that dialog (xdg-foreign, `quatrelle-shield`'s
//! `wayland_export`), the export revoked once the dialog is answered. Without it (a compositor
//! without xdg-foreign), the dialog opens on its own, as before, with a line in the log.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

#[cfg(all(unix, not(target_os = "macos")))]
mod portal;

/// A dialog's answer to come: the paths picked (none on Cancel).
type Answer = Pin<Box<dyn Future<Output = Vec<PathBuf>> + Send>>;

/// What a file dialog asks, made on the window's thread in the interface's language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FileRequest {
    pub title: String,
    /// The folder it opens at (`None`: where the system says).
    pub folder: Option<PathBuf>,
    /// The name filled in, to save as.
    pub file_name: Option<String>,
    /// The kinds of file offered: a name, and its extensions (`*`: any file).
    pub filters: Vec<(String, Vec<String>)>,
    pub kind: FileKind,
}

/// What the dialog picks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FileKind {
    /// One file to open.
    Open,
    /// Files to open, one or more.
    OpenMany,
    /// Where to save a file.
    Save,
    /// A folder.
    Folder,
}

impl FileRequest {
    pub(crate) fn new(title: &str, kind: FileKind) -> Self {
        Self { title: title.to_string(), folder: None, file_name: None, filters: Vec::new(), kind }
    }

    /// Opening at `folder` (`None`: where the system says).
    pub(crate) fn at(self, folder: Option<PathBuf>) -> Self {
        Self { folder, ..self }
    }

    /// The name `name` filled in.
    pub(crate) fn named(self, name: &str) -> Self {
        Self { file_name: Some(name.to_string()), ..self }
    }

    /// One more kind of file offered: its name, and its extensions (`*`: any file).
    pub(crate) fn filter(mut self, name: impl Into<String>, extensions: &[&str]) -> Self {
        self.filters.push((name.into(), extensions.iter().map(|e| e.to_string()).collect()));
        self
    }
}

/// The file dialog open, if one is.
#[derive(Default)]
pub(crate) struct FileDialogs {
    /// What rfd's dialogs start from: Quatrelle's window as their parent (none in tests).
    base: rfd::AsyncFileDialog,
    /// Quatrelle's window as the portal names a parent: `x11:` and its id under X11 (and
    /// XWayland); `""` where it can't be named, and the dialog opens on its own.
    #[cfg(all(unix, not(target_os = "macos")))]
    parent: String,
    /// Under native Wayland, Quatrelle's window, exported again for each dialog (none otherwise).
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    wayland: Option<quatrelle_shield::wayland_export::Exporter>,
    /// The dialog open: its answer to come, and whether its folder is the next one's
    /// (`Some(true)`: the folder picked; `Some(false)`: the folder of the file picked).
    open: Option<(Answer, Option<bool>)>,
}

impl FileDialogs {
    /// Dialogs that belong to Quatrelle's window.
    pub(crate) fn over(window: &eframe::CreationContext<'_>) -> Self {
        Self {
            base: rfd::AsyncFileDialog::new().set_parent(window),
            #[cfg(all(unix, not(target_os = "macos")))]
            parent: {
                use raw_window_handle::HasWindowHandle;
                parent_named(window.window_handle().ok().map(|h| h.as_raw()))
            },
            // Kept with the app's state: eframe drops it before the event loop that holds the
            // Wayland connection, as the shield asks.
            #[cfg(any(target_os = "linux", target_os = "freebsd"))]
            wayland: quatrelle_shield::wayland_export::Exporter::of(window, window),
            open: None,
        }
    }

    pub(crate) fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// The answer to `req`, to come. On Linux and the BSDs, the file chooser portal over the
    /// shared session bus when there's one (rfd's dialog without one, or if the portal fails);
    /// elsewhere, rfd's. Called on the window's thread: macOS begins its panel at once, and under
    /// native Wayland the window is exported here for the portal's dialog.
    pub(crate) fn answer(&mut self, req: FileRequest) -> Answer {
        // Nothing begun until it's awaited: rfd starts its thread when first polled.
        #[cfg(all(unix, not(target_os = "macos")))]
        return portal::start(self.parent_now(), req.clone(), self.with_rfd(req));
        #[cfg(not(all(unix, not(target_os = "macos"))))]
        self.with_rfd(req)
    }

    /// The parent of the dialog about to open: under native Wayland, the window exported for it
    /// (`wayland:` and its handle, the export kept until the portal answers); otherwise the X11
    /// id, or `""` when the window can't be named and the dialog opens on its own.
    #[cfg(all(unix, not(target_os = "macos")))]
    fn parent_now(&mut self) -> Parent {
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        if let Some(exported) = self.wayland.as_mut().and_then(|w| w.export()) {
            let name = wayland_parent(exported.handle());
            return Parent { name, kept: Some(Box::new(exported)) };
        }
        Parent { name: self.parent.clone(), kept: None }
    }

    /// rfd's dialog for `req`.
    fn with_rfd(&self, req: FileRequest) -> Answer {
        let mut d = self.base.clone().set_title(req.title);
        if let Some(folder) = req.folder {
            d = d.set_directory(folder);
        }
        if let Some(name) = req.file_name {
            d = d.set_file_name(name);
        }
        for (name, extensions) in req.filters {
            d = d.add_filter(name, extensions.as_slice());
        }
        match req.kind {
            FileKind::Open => one(d.pick_file()),
            FileKind::OpenMany => many(d.pick_files()),
            FileKind::Save => one(d.save_file()),
            FileKind::Folder => one(d.pick_folder()),
        }
    }

    /// The dialog whose answer is `answer` is open (its thread, where it has one, starts at the
    /// first look, the next frame's).
    pub(crate) fn start(&mut self, answer: Answer, remember: Option<bool>) {
        self.open = Some((answer, remember));
    }

    /// The open dialog's answer once it's given, and where the next dialog opens (as
    /// [`FileDialogs::start`] was told); `None` while it's still open, or when none is.
    pub(crate) fn poll(&mut self) -> Option<(Vec<PathBuf>, Option<bool>)> {
        let (answer, _) = self.open.as_mut()?;
        // Nothing to wake: the window looks again each frame while a dialog is open.
        let mut cx = Context::from_waker(Waker::noop());
        match answer.as_mut().poll(&mut cx) {
            Poll::Ready(paths) => self.open.take().map(|(_, remember)| (paths, remember)),
            Poll::Pending => None,
        }
    }
}

/// The window a dialog belongs to, as the portal names it, and what keeps that name valid while
/// the dialog is open.
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) struct Parent {
    /// `x11:` and the window's id, `wayland:` and its exported handle, or `""` (nothing named).
    pub name: String,
    /// Under native Wayland, the window's export: the handle in `name` names the window until
    /// this is dropped, on the window's side once the portal has answered (`portal.rs`).
    pub kept: Option<Box<dyn Send>>,
}

/// The portal's name for a window exported under the compositor's `handle`.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
fn wayland_parent(handle: &str) -> String {
    format!("wayland:{handle}")
}

/// Quatrelle's window as the portal names a parent: `x11:` and the window's id in hexadecimal
/// under X11 and XWayland; `""` otherwise (a native Wayland window is named by its export).
#[cfg(all(unix, not(target_os = "macos")))]
fn parent_named(window: Option<raw_window_handle::RawWindowHandle>) -> String {
    use raw_window_handle::RawWindowHandle;
    match window {
        Some(RawWindowHandle::Xlib(h)) if h.window != 0 => format!("x11:{:x}", h.window),
        Some(RawWindowHandle::Xcb(h)) => format!("x11:{:x}", h.window.get()),
        _ => String::new(),
    }
}

/// The answer of a dialog that picks several files.
fn many(f: impl Future<Output = Option<Vec<rfd::FileHandle>>> + Send + 'static) -> Answer {
    Box::pin(async move { f.await.unwrap_or_default().iter().map(|h| h.path().to_path_buf()).collect() })
}

/// The answer of a dialog that picks one file or folder, or where to save.
fn one(f: impl Future<Output = Option<rfd::FileHandle>> + Send + 'static) -> Answer {
    Box::pin(async move { f.await.map(|h| h.path().to_path_buf()).into_iter().collect() })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An answer is given once, then the dialog is closed; none open answers nothing.
    #[test]
    fn an_answer_closes_the_dialog() {
        let mut d = FileDialogs::default();
        assert!(d.poll().is_none() && !d.is_open());
        d.start(Box::pin(async { vec![PathBuf::from("/tmp/a.txt")] }), Some(false));
        assert!(d.is_open());
        assert_eq!(d.poll(), Some((vec![PathBuf::from("/tmp/a.txt")], Some(false))));
        assert!(!d.is_open() && d.poll().is_none());
        // Still open: asked again later.
        d.start(Box::pin(std::future::pending()), None);
        assert!(d.poll().is_none() && d.is_open());
    }

    /// The portal's parent is the X11 window's id in hexadecimal; any other window, or none,
    /// is named by nothing.
    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn the_parent_is_the_x11_window() {
        use raw_window_handle::{RawWindowHandle, XcbWindowHandle, XlibWindowHandle};
        assert_eq!(parent_named(Some(RawWindowHandle::Xlib(XlibWindowHandle::new(0x4a0_0003)))), "x11:4a00003");
        assert_eq!(parent_named(Some(RawWindowHandle::Xlib(XlibWindowHandle::new(0)))), "");
        let xcb = std::num::NonZeroU32::new(0x1c0_0007).map(|w| RawWindowHandle::Xcb(XcbWindowHandle::new(w)));
        assert_eq!(parent_named(xcb), "x11:1c00007");
        assert_eq!(parent_named(None), "");
    }

    /// Without a native Wayland window (the CI's case: no compositor), nothing is exported and
    /// the dialog's parent is `""`; a Wayland window is named only by its export, `wayland:` and
    /// the compositor's handle.
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    #[test]
    fn wayland_parent_or_nothing() {
        use quatrelle_shield::wayland_export::{Exporter, export};
        use raw_window_handle::{DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawWindowHandle, WaylandWindowHandle, WindowHandle};
        struct NoWindow;
        impl HasWindowHandle for NoWindow {
            fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
                Err(HandleError::Unavailable)
            }
        }
        impl HasDisplayHandle for NoWindow {
            fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
                Err(HandleError::Unavailable)
            }
        }
        assert!(export(&NoWindow, &NoWindow).is_none());
        let mut d = FileDialogs { wayland: Exporter::of(&NoWindow, &NoWindow), parent: parent_named(None), ..FileDialogs::default() };
        assert!(d.wayland.is_none());
        let parent = d.parent_now();
        assert_eq!(parent.name, "");
        assert!(parent.kept.is_none());
        let surface = RawWindowHandle::Wayland(WaylandWindowHandle::new(std::ptr::NonNull::dangling()));
        assert_eq!(parent_named(Some(surface)), "", "a Wayland window isn't named by its raw handle");
        assert_eq!(wayland_parent("4c0ffee0-1f2e"), "wayland:4c0ffee0-1f2e");
    }

    /// The Wayland export must go before the connection it was made on (the shield's rule,
    /// `wayland_export`). It does because it is kept in `FileDialogs`, part of the app's state,
    /// which eframe drops before its event loop as long as its option `run_and_return` stays on.
    /// Moved out of `FileDialogs`, this doesn't build; that option off, by eframe's default or
    /// anywhere in Quatrelle, it fails.
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    #[test]
    fn the_wayland_export_goes_before_its_connection() {
        let kept: fn(&FileDialogs) -> &Option<quatrelle_shield::wayland_export::Exporter> = |d| &d.wayland;
        assert!(kept(&FileDialogs::default()).is_none());
        assert!(eframe::NativeOptions::default().run_and_return, "eframe's default changed");
        let option = ["run", "and", "return"].join("_");
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let (mut folders, mut set, mut read) = (vec![src], Vec::new(), 0);
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).expect("the sources").flatten() {
                let path = entry.path();
                if path.is_dir() {
                    folders.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    read += 1;
                    let text = std::fs::read_to_string(&path).expect("a source");
                    // The option given a value (`option: …` or `.option = …`), not named in a comment.
                    let given = text.match_indices(&option).any(|(at, _)| {
                        text.get(at + option.len()..).and_then(|rest| rest.trim_start().chars().next()).is_some_and(|c| c == ':' || c == '=')
                    });
                    if given {
                        set.push(path.display().to_string());
                    }
                }
            }
        }
        assert!(read > 50, "the sources weren't found: {read} files read");
        assert!(set.is_empty(), "eframe's run_and_return set here: {set:?}");
    }
}
