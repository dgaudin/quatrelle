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
//! Each dialog belongs to Quatrelle's window (rfd's `set_parent`, the portal's `x11:` parent),
//! above it and modal to it where the system allows.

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
            open: None,
        }
    }

    pub(crate) fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// The answer to `req`, to come. On Linux and the BSDs, the file chooser portal over the
    /// shared session bus when there's one (rfd's dialog if the portal fails); elsewhere, and
    /// without a bus, rfd's. Called on the window's thread: macOS begins its panel at once.
    pub(crate) fn answer(&self, req: FileRequest) -> Answer {
        #[cfg(all(unix, not(target_os = "macos")))]
        if let Some(bus) = crate::desktop::appearance::portal::bus() {
            // Nothing begun until it's awaited: rfd starts its thread when first polled here.
            let fallback = self.with_rfd(req.clone());
            return portal::start(bus, self.parent.clone(), req, fallback);
        }
        self.with_rfd(req)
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

/// Quatrelle's window as the portal names a parent: `x11:` and the window's id in hexadecimal
/// under X11 and XWayland; `""` otherwise.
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
}
