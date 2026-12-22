// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The sound an AI agent asks to have sent as a voice message (`talk.sendVoice`), copied before the
//! user is asked about it: what they are asked about is this copy, and it is what goes. The
//! agent's own file is read once, here, and can change or go afterwards without a word.
//!
//! The copy is in a folder of its own ([`FOLDER`]), for the user alone, never among the recordings of
//! their voice: it goes once it is sent or can't be ([`Session::send_held_sound`]), and one left
//! behind with the next one made a day later.
//!
//! What is hostile here: the path (an agent's: a folder, a device, a link, a file that grows), so
//! only a file is opened, read up to what a voice message can be, off the window's thread
//! ([`hold_sound`] is slow on a slow disk); and its bytes, looked at only to tell a WAV.

use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use quatrelle_model::pim::talk::{VOICE_MAX, split_row_id};
use serde_json::Value;

use crate::{CmdResult, Session};

/// The folder of the copies (`store::scratch_dir`).
const FOLDER: &str = "agent-sounds";
/// How long a copy nobody let go of is left there.
#[cfg(not(target_arch = "wasm32"))]
const LEFT: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);
/// The most copies on their way that are followed.
const GOING_MAX: usize = 64;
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
    // What the user recorded is theirs alone to send: a copy of it would no longer be told as theirs.
    if crate::store::is_recorded_voice(given) {
        return Err(NotHeld::NotAVoice);
    }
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

impl Session {
    /// `talk.sendVoice` with `params`, asked for by an agent and allowed: `held` is what goes, in the
    /// place of the file they name.
    pub fn send_held_sound(&mut self, params: &Value, held: HeldSound) -> CmdResult {
        let mut params = params.clone();
        if let Some(o) = params.as_object_mut() {
            o.insert("path".into(), Value::String(held.path().to_string()));
        }
        let ran = self.run_for_agent("talk.sendVoice", &params);
        let ask = ran.as_ref().ok().and_then(|v| v.get("ask")).and_then(Value::as_u64);
        let account = params.get("chat").and_then(Value::as_str).and_then(split_row_id).map(|(a, _)| a.to_string());
        match ask.zip(account) {
            Some((ask, account)) => {
                let going = &mut self.talk_chats.agent_sounds;
                going.insert(ask, (account, held));
                while going.len() > GOING_MAX {
                    if let Some((_, (_, old))) = going.pop_first() {
                        old.let_go();
                    }
                }
            }
            None => held.let_go(),
        }
        ran
    }

    /// The voice message `ask` of `account` went, or not: an agent's has no place in the window, so
    /// that it didn't is said as a notice, and its copy goes either way.
    pub(crate) fn held_sound_ended(&mut self, account: &str, ask: u64, sent: bool) {
        let going = &mut self.talk_chats.agent_sounds;
        if going.get(&ask).is_none_or(|(a, _)| a != account) {
            return;
        }
        if let Some((_, held)) = going.remove(&ask) {
            held.let_go();
        }
        if !sent {
            self.notice("This message couldn't be sent", true);
        }
    }
}

/// `bytes` in a new file of [`FOLDER`], for the user alone.
fn copied(bytes: &[u8]) -> Option<HeldSound> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let dir = crate::store::scratch_dir(FOLDER)?;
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
            (Ok(()), Some(held)) => {
                // Those a Quatrelle that ended left there, by the time this one was written.
                #[cfg(not(target_arch = "wasm32"))]
                if let Some(now) = held.was.1 {
                    crate::store::remove_older(&dir, LEFT, now);
                }
                Some(held)
            }
            _ => {
                let _ = std::fs::remove_file(&path);
                None
            }
        };
    }
    None
}
