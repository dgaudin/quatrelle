// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The user's own keyboard shortcuts (`keymap.json`, issue #348), read as the window starts with
//! its key names and the commands there are; what can't be used is logged with why and said in a
//! notice, by its keys.

use std::path::Path;

use egui::Key;
use quatrelle_engine::Registry;
use quatrelle_engine::store::keymap::{self, LeftOut};

pub(crate) use keymap::{Bound, Keymap};

/// How long the first of two keys waits for the second, in seconds.
pub(crate) const SECOND_KEY_WAIT: f64 = 2.0;
/// The most left-out entries named in the notice (the log has them all).
const NAMED: usize = 10;

/// A key's name as the registry writes shortcuts (`g` → `G`, `ArrowDown` → `Down`, `/` →
/// `Slash`), whatever case the file writes it in; `None` for a key the window doesn't have.
pub(crate) fn key_name(name: &str) -> Option<&'static str> {
    let key = Key::from_name(name).or_else(|| Key::ALL.iter().copied().find(|k| k.name().eq_ignore_ascii_case(name)))?;
    Some(key.name())
}

/// The user's keys in `folder` (the account list's), and what to say about them: nothing when
/// there's no file; a file that can't be read leaves Quatrelle's keys as they are, and says so.
pub(crate) fn read(folder: &Path, reg: &Registry) -> (Keymap, Option<String>) {
    match text_in(folder) {
        Ok(None) => (Keymap::default(), None),
        Ok(Some(text)) => from_text(&text, reg),
        Err(e) => failed(e),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn text_in(folder: &Path) -> Result<Option<String>, String> {
    keymap::read(folder)
}

/// The browser keeps no files: its keys are Quatrelle's.
#[cfg(target_arch = "wasm32")]
fn text_in(_: &Path) -> Result<Option<String>, String> {
    Ok(None)
}

/// The keys a file's text binds, and what to say about it.
pub(crate) fn from_text(text: &str, reg: &Registry) -> (Keymap, Option<String>) {
    from_text_on(text, reg, cfg!(windows))
}

/// [`from_text`], on Windows or not (`windows`): there Alt and a digit type a character by its
/// code (`app/alt_code.rs`), never reaching the window as keys, so they're left out and said.
fn from_text_on(text: &str, reg: &Registry, windows: bool) -> (Keymap, Option<String>) {
    let system = if windows { keymap::WINDOWS_ALT_CODES } else { &[] };
    let (map, left_out) = match keymap::parse(text, key_name, |id| reg.get(id).map(|spec| spec.id), system) {
        Ok(read) => read,
        Err(e) => return failed(e),
    };
    for LeftOut { keys, why } in &left_out {
        log::warn!("{}: {keys} left out: {why}", keymap::FILE);
    }
    // Quatrelle's shortcuts stay, but for the keys the file takes: each is said in the log.
    for (combo, bound) in map.singles() {
        if let Some(spec) = reg.by_shortcut(combo) {
            let now = match bound {
                Bound::Run { id, .. } => *id,
                Bound::Off => "nothing",
            };
            log::info!("{}: {combo} runs {now}, no longer {}", keymap::FILE, spec.id);
        }
    }
    for combo in map.firsts() {
        if let Some(spec) = reg.by_shortcut(combo) {
            log::info!("{}: {combo} waits for a second key, no longer runs {}", keymap::FILE, spec.id);
        }
    }
    log::info!("{}: {} keys of your own", keymap::FILE, map.len());
    if left_out.is_empty() {
        return (map, None);
    }
    let mut keys = left_out.iter().take(NAMED).map(|l| l.keys.as_str()).collect::<Vec<_>>().join(", ");
    if left_out.len() > NAMED {
        keys.push_str(", …");
    }
    (map, Some(tf!("Some keys in {file} were left out: {keys}", file = keymap::FILE, keys = keys)))
}

/// A file that can't be read: Quatrelle's keys, and why, said.
fn failed(error: String) -> (Keymap, Option<String>) {
    log::warn!("{} couldn't be read: {error}", keymap::FILE);
    let said = tf!("Your keyboard shortcuts in {file} couldn't be read: Quatrelle's own are used. {error}", file = keymap::FILE, error = error);
    (Keymap::default(), Some(said))
}

#[cfg(test)]
mod tests;
