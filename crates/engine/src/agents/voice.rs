// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The sound an AI agent asks to have sent as a voice message (`talk.sendVoice`), copied before the
//! user is asked about it: what they are asked about is this copy, and it is what goes. The
//! agent's own file is read once, here, and can change or go afterwards without a word.
//!
//! The copy is in the window's folder of recordings, for the user alone: the engine deletes it
//! once it is sent, as it does a recording, and one left is deleted with the old recordings.
//!
//! What is hostile here: the path (an agent's: a folder, a device, a link, a file that grows), so
//! only a file is opened, read up to what a voice message can be, off the window's thread
//! ([`hold_sound`] is slow on a slow disk); and its bytes, looked at only to tell a WAV.

use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use quatrelle_model::pim::talk::VOICE_MAX;

/// The longest path taken, in bytes.
const PATH_MAX: usize = 4096;

/// Why a file can't be held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotHeld {
    /// It isn't there, isn't a file or can't be read; or no copy can be made here.
    Unreadable,
    /// It isn't a WAV, or is bigger than a voice message can be.
    NotAVoice,
}

/// A sound copied, to be sent as it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldSound {
    /// The copy.
    path: String,
    /// Its size, and when it was written.
    was: (u64, Option<SystemTime>),
}

impl HeldSound {
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Its size, in bytes.
    pub fn size(&self) -> u64 {
        self.was.0
    }

    /// The copy is still the one made.
    pub fn unchanged(&self) -> bool {
        as_it_is(&self.path) == Some(self.was)
    }

    /// It isn't to be sent: the copy goes.
    pub fn let_go(&self) {
        if let Err(e) = std::fs::remove_file(&self.path)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            log::warn!("an agent's sound that wasn't sent couldn't be deleted: {:?}", e.kind());
        }
    }
}

/// A file's size and when it was last changed; none for what isn't a file.
fn as_it_is(path: &str) -> Option<(u64, Option<SystemTime>)> {
    let meta = std::fs::metadata(path).ok().filter(std::fs::Metadata::is_file)?;
    Some((meta.len(), meta.modified().ok()))
}

/// The sound at `path` copied, to be asked about and sent.
pub fn hold_sound(path: &str) -> Result<HeldSound, NotHeld> {
    let given = Path::new(path);
    if path.len() > PATH_MAX || path.chars().any(char::is_control) || !given.is_absolute() {
        return Err(NotHeld::Unreadable);
    }
    // Looked at before it is opened: opening a pipe waits for whoever writes to it.
    let (size, _) = as_it_is(path).ok_or(NotHeld::Unreadable)?;
    if size > VOICE_MAX {
        return Err(NotHeld::NotAVoice);
    }
    let mut bytes = Vec::new();
    let file = std::fs::File::open(given).map_err(|_| NotHeld::Unreadable)?;
    if !file.metadata().is_ok_and(|m| m.is_file()) {
        return Err(NotHeld::Unreadable);
    }
    file.take(VOICE_MAX.saturating_add(1)).read_to_end(&mut bytes).map_err(|_| NotHeld::Unreadable)?;
    let wav = bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WAVE");
    if !wav || u64::try_from(bytes.len()).unwrap_or(u64::MAX) > VOICE_MAX {
        return Err(NotHeld::NotAVoice);
    }
    copied(&bytes).ok_or(NotHeld::Unreadable)
}

/// `bytes` in a new file of the folder of recordings, for the user alone.
fn copied(bytes: &[u8]) -> Option<HeldSound> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let dir = crate::store::scratch_dir("voice")?;
    let mut options = std::fs::OpenOptions::new();
    // One there already, or a link, is never opened.
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    for _ in 0..100 {
        let name = format!("agent-{}-{}.wav", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let path = dir.join(name);
        let mut file = match options.open(&path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return None,
        };
        let written = file.write_all(bytes).and_then(|()| file.sync_all());
        drop(file);
        let held = path.to_str().and_then(|p| Some(HeldSound { path: p.to_string(), was: as_it_is(p)? }));
        return match (written, held) {
            (Ok(()), Some(held)) => Some(held),
            _ => {
                let _ = std::fs::remove_file(&path);
                None
            }
        };
    }
    None
}
