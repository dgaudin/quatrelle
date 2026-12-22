// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The store: where Quatrelle keeps its data, and the folders of its own for the files it hands
//! to other apps (attachments opened, pictures and video frames made of them, messages printed
//! at once) and for the voice it records ([`VOICE`]), cleared as it closes ([`handed`]).

use crate::*;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod handed;

/// The app folder (the account list, the app's state): the per-user one
/// ([`location::base_root`]); `QUATRELLE_DATA` overrides it. The accounts' data files are in
/// [`location::files_dir`].
pub fn default_root() -> Option<PathBuf> {
    if let Some(d) = env_data_dir() {
        return Some(d);
    }
    location::base_root()
}

/// Where `QUATRELLE_DATA` says to keep everything, when it does; the fork's old variable is
/// still read, so a start script written before the rename keeps working.
pub fn env_data_dir() -> Option<PathBuf> {
    let set = |name: &str| std::env::var_os(name).filter(|d| !d.is_empty()).map(PathBuf::from);
    set("QUATRELLE_DATA").or_else(|| set(legacy::OLD_DATA_VAR))
}

/// A folder of this user's own for files Quatrelle hands to other apps (an attachment opened with
/// its app, a video's frames): `name` inside it, made when missing. Not the shared temporary
/// folder on Linux and the BSDs, where `/tmp` is everyone's: a folder of a predictable name there
/// could be made first by another user, who could then read the attachments put in it or plant
/// links that a write would follow (PdfCraft and GridCraft found). There it is under
/// `$XDG_RUNTIME_DIR` (the user's own, 0700) or the user's cache folder, owner-only. Windows' and
/// macOS's temporary folders are the user's already. For the kinds of files handed to other apps
/// ([`HANDED`]) it is this Quatrelle's own folder inside, which it clears as it closes and no
/// other Quatrelle running touches ([`handed`]). `None` in the browser, or when it can't be made.
#[cfg(not(target_arch = "wasm32"))]
pub fn scratch_dir(name: &str) -> Option<PathBuf> {
    let dir = shared_dir(name)?;
    if !HANDED.contains(&name) && name != VOICE {
        return Some(dir);
    }
    let own = dir.join(&handed::instance().tag);
    fs::create_dir_all(&own).ok()?;
    Some(own)
}

/// Whether `dir` is one of this Quatrelle's own folders of files handed to other apps (a kind
/// of [`HANDED`], where [`scratch_dir`] puts it), or a numbered folder in one (a print preview
/// made while the viewer still had the last). A file there is Quatrelle's copy, written over
/// when it's handed again. Nothing is made to find out.
#[cfg(not(target_arch = "wasm32"))]
pub fn handed_folder(dir: &Path) -> bool {
    // Before this Quatrelle has a tag, it has handed nothing over.
    let Some(me) = handed::instance_taken() else { return false };
    let own = |d: &Path| HANDED.iter().any(|k| scratch_path(k).is_some_and(|p| p.join(&me.tag) == d));
    let numbered = dir.file_name().and_then(|n| n.to_str()).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    own(dir) || (numbered && dir.parent().is_some_and(own))
}

/// No files in the browser.
#[cfg(target_arch = "wasm32")]
pub fn handed_folder(_dir: &Path) -> bool {
    false
}

/// Whether `path` is of the voice the user recorded ([`VOICE`]), here or in another Quatrelle,
/// however it is written: `..` and links are followed. Nothing is made to find out.
#[cfg(not(target_arch = "wasm32"))]
pub fn is_recorded_voice(path: &Path) -> bool {
    let Some(voices) = scratch_path(VOICE).and_then(|d| fs::canonicalize(d).ok()) else { return false };
    fs::canonicalize(path).is_ok_and(|p| p.starts_with(voices))
}

/// No files in the browser.
#[cfg(target_arch = "wasm32")]
pub fn is_recorded_voice(_path: &Path) -> bool {
    false
}

/// Where the user's folder `name` is ([`scratch_dir`]), whether it's there or not.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn scratch_path(name: &str) -> Option<PathBuf> {
    if cfg!(all(unix, not(target_os = "macos"))) {
        let base = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| p.is_absolute()).or_else(dirs::cache_dir)?;
        Some(base.join("quatrelle").join(name))
    } else {
        Some(std::env::temp_dir().join(format!("quatrelle-{name}")))
    }
}

/// The user's folder `name`, shared by every Quatrelle they run, made when missing (owner-only on
/// Linux and the BSDs).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn shared_dir(name: &str) -> Option<PathBuf> {
    let dir = scratch_path(name)?;
    #[cfg(unix)]
    if cfg!(not(target_os = "macos"))
        && let Some(own) = dir.parent()
    {
        use std::os::unix::fs::PermissionsExt;
        fs::create_dir_all(own).ok()?;
        fs::set_permissions(own, fs::Permissions::from_mode(0o700)).ok()?;
    }
    fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

/// No files in the browser.
#[cfg(target_arch = "wasm32")]
pub fn scratch_dir(_name: &str) -> Option<PathBuf> {
    None
}

/// The kinds of files handed to other apps, each in a [`scratch_dir`] of this Quatrelle's own:
/// attachments opened, the pictures and video frames made of them, and messages printed at once
/// (the PDF the printing program reads).
pub const HANDED: [&str; 4] = ["open", "thumbs", "frames", "print"];

/// The user's voice, as the window records it for a voice message: in a [`scratch_dir`] of this
/// Quatrelle's own, like [`HANDED`], but no other app's to open. A recording is shown for as long as
/// its Quatrelle runs, and nowhere after: it goes as that closes, however recent, or at the next
/// start when it ended without closing.
pub const VOICE: &str = "voice";

/// As Quatrelle closes, a file handed to another app this long ago or less stays: that app may
/// not have opened it yet. Quatrelle hands a file over and goes on (Windows' shell, `open` on a
/// Mac, `xdg-open`, each started without waiting), and the app reads it once it has started,
/// seconds later for a viewer, longer for Word or LibreOffice: removed meanwhile, it isn't
/// found. It goes at the next close.
pub const JUST_HANDED: std::time::Duration = std::time::Duration::from_secs(2 * 60);

/// As Quatrelle starts, what a Quatrelle that has ended left (a crash, or a file an app held at
/// its last close) goes once it's this old: an app may have it open still.
pub const LEFT_OVER: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);

/// How long a picture pasted in a Teams conversation's box is kept in its [`scratch_dir`] past
/// its last change, across restarts: a message still waiting in the outbox may name it (one too
/// big to go inside its message goes up as a file, read from there when its turn comes).
pub const PASTED_KEPT: std::time::Duration = std::time::Duration::from_secs(7 * 86_400);
/// The most entries of a folder [`remove_older`] looks at.
#[cfg(not(target_arch = "wasm32"))]
const REMOVE_OLDER_MAX: usize = 100_000;

/// Remove the files of `dir` last changed before `now` less `older_than`: not the folders in it,
/// nor what a link points to, nor `dir` itself; at most [`REMOVE_OLDER_MAX`] entries looked at.
/// How many went.
#[cfg(not(target_arch = "wasm32"))]
pub fn remove_older(dir: &Path, older_than: std::time::Duration, now: std::time::SystemTime) -> usize {
    let (Some(before), Ok(entries)) = (now.checked_sub(older_than), fs::read_dir(dir)) else { return 0 };
    let mut gone = 0;
    for e in entries.take(REMOVE_OLDER_MAX).flatten() {
        // The entry's own (a link isn't followed): a file, changed before then.
        let old = e.metadata().ok().filter(fs::Metadata::is_file).and_then(|m| m.modified().ok()).is_some_and(|t| t < before);
        if old && fs::remove_file(e.path()).is_ok() {
            gone += 1;
        }
    }
    gone
}
