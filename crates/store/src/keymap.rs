// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The user's own keyboard shortcuts: `keymap.json` beside the account list, a file the person
//! writes by hand. It binds a key, or two keys one after the other (`g i`), to a command by its
//! id, with its params; `null` takes a key's own command away; every key it doesn't name keeps
//! Quatrelle's shortcut. Quatrelle only reads it, as it starts, and reads it as hostile: at most
//! [`LARGEST`] bytes and [`MOST`] entries; a command it doesn't have, a key it doesn't know, a
//! command it asks about first ([`ASKED_FIRST`]) or a key the window keeps ([`WINDOWS_OWN`]) is
//! left out with why, never a panic. Which names keys have and which commands there are is the
//! caller's to say (the window's keys, the command registry): this crate knows neither.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

/// The file's name, in the folder of the account list.
pub const FILE: &str = "keymap.json";
/// The most of it read: a larger file is no list of keys.
pub const LARGEST: usize = 64 * 1024;
/// The most entries taken from it.
pub const MOST: usize = 500;
/// The most characters of an entry's keys shown when it's left out.
pub const SHOWN_CHARS: usize = 40;
/// The commands Quatrelle asks about before doing them (they can't be undone, or trust a server
/// with something): never run from a key unasked. Deleting mail for good is one too, whichever
/// command asks for it (a `"permanent"` param).
pub const ASKED_FIRST: &[&str] = &[
    "account.remove",
    "account.trustDomain",
    "account.useGraph",
    "archive.byAge",
    "book.delete",
    "calendar.delete",
    "calendar.group.delete",
    "contact.delete",
    "folder.delete",
    "folder.empty",
    "folder.recoverPurge",
    "link.trustShareServer",
    "mail.deleteForGood",
    "pgp.forget",
    "rules.replaceOutlookCopy",
    "rules.server.delete",
    "task.delete",
    "taskList.delete",
    "teams.delete",
    "teams.signOut",
];
/// The keys the window keeps for itself, as the registry writes them: Esc puts away and clears,
/// Ctrl+E goes to the search box, Ctrl+F1 folds the ribbon.
pub const WINDOWS_OWN: &[&str] = &["Escape", "Mod+E", "Mod+F1"];
/// The keys Windows keeps from the window: Alt and a digit type a character by its code there
/// (Alt+0201 → É), so bound, they'd never run.
pub const WINDOWS_ALT_CODES: &[&str] = &["Alt+0", "Alt+1", "Alt+2", "Alt+3", "Alt+4", "Alt+5", "Alt+6", "Alt+7", "Alt+8", "Alt+9"];

/// What a key does by the file.
#[derive(Clone, Debug, PartialEq)]
pub enum Bound {
    /// A command, with the params the file gives it (else those the key would give).
    Run { id: &'static str, params: Option<Value> },
    /// Nothing: the key's own command taken away.
    Off,
}

/// An entry left out: its keys as written (cut to [`SHOWN_CHARS`], no control or direction
/// characters, so it can be shown), and why (in English, for the log).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftOut {
    pub keys: String,
    pub why: &'static str,
}

/// The keys the file binds, by their shortcuts as the registry writes them (`Mod+Shift+R`).
#[derive(Default, Debug)]
pub struct Keymap {
    keys: HashMap<String, Bound>,
    /// Two keys one after the other: by the first, by the second.
    pairs: HashMap<String, HashMap<String, Bound>>,
    /// Every key that is one of two.
    in_pairs: HashSet<String>,
}

impl Keymap {
    /// What a key does alone by the file (`None`: what Quatrelle has it do).
    pub fn key(&self, combo: &str) -> Option<&Bound> {
        self.keys.get(combo)
    }

    /// What two keys one after the other do by the file.
    pub fn pair(&self, first: &str, second: &str) -> Option<&Bound> {
        self.pairs.get(first).and_then(|p| p.get(second))
    }

    /// Whether a key begins two keys (it waits for the second, and does nothing alone).
    pub fn begins_pair(&self, combo: &str) -> bool {
        self.pairs.contains_key(combo)
    }

    /// Whether a key is one of two keys: each press of it goes alone, not as a run of them.
    pub fn in_pair(&self, combo: &str) -> bool {
        self.in_pairs.contains(combo)
    }

    /// The keys bound alone, with what they do.
    pub fn singles(&self) -> impl Iterator<Item = (&str, &Bound)> {
        self.keys.iter().map(|(k, b)| (k.as_str(), b))
    }

    /// The keys that begin two keys.
    pub fn firsts(&self) -> impl Iterator<Item = &str> {
        self.pairs.keys().map(String::as_str)
    }

    /// The two keys bound one after the other, as the file writes them (`G I`), with what they do.
    pub fn pairs(&self) -> impl Iterator<Item = (String, &Bound)> {
        self.pairs.iter().flat_map(|(first, then)| then.iter().map(move |(second, b)| (format!("{first} {second}"), b)))
    }

    /// How many entries it holds (keys alone and pairs).
    pub fn len(&self) -> usize {
        self.keys.len().saturating_add(self.pairs.values().map(HashMap::len).sum())
    }

    /// Whether it binds nothing.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// The file's text: its keys, and the entries left out; an error when it's too large or isn't
/// a JSON object of keys. `key_name` names a key as the registry writes it (`g` → `G`,
/// `ArrowDown` → `Down`), `None` for one there isn't; `command` is a command's id as the
/// registry has it, `None` for one there isn't. `system` is the keys the system keeps from the
/// window there ([`WINDOWS_ALT_CODES`] on Windows), left out too.
pub fn parse(
    text: &str,
    key_name: impl Fn(&str) -> Option<&'static str>,
    command: impl Fn(&str) -> Option<&'static str>,
    system: &[&str],
) -> Result<(Keymap, Vec<LeftOut>), String> {
    if text.len() > LARGEST {
        return Err(too_large());
    }
    // A file saved with a byte order mark (Notepad's "UTF-8 with BOM", PowerShell 5.1's
    // `Out-File`) is read as one without; serde_json refused it whole.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let Value::Object(entries) = serde_json::from_str::<Value>(text).map_err(|e| e.to_string())? else {
        return Err("it isn't a JSON object of keys and commands".into());
    };
    let mut map = Keymap::default();
    let mut left_out = Vec::new();
    for (keys, what) in entries.iter().take(MOST) {
        let out = |why| LeftOut { keys: shown(keys), why };
        let bound = match bound(what, &command) {
            Ok(b) => b,
            Err(why) => {
                left_out.push(out(why));
                continue;
            }
        };
        // Three are enough to know it's more than two.
        let combos: Option<Vec<String>> = keys.split_whitespace().take(3).map(|k| combo(k, &key_name)).collect();
        match combos.as_deref() {
            None => left_out.push(out("a key it doesn't know")),
            Some(c) if c.iter().any(|c| WINDOWS_OWN.contains(&c.as_str())) => left_out.push(out("the window keeps that key")),
            Some(c) if c.iter().any(|c| system.contains(&c.as_str())) => {
                left_out.push(out("the system keeps that key (on Windows, Alt and a digit type a character's code)"));
            }
            Some([one]) => {
                map.keys.insert(one.clone(), bound);
            }
            Some([first, second]) => {
                map.pairs.entry(first.clone()).or_default().insert(second.clone(), bound);
            }
            Some(_) => left_out.push(out("one key, or two one after the other")),
        }
    }
    if entries.len() > MOST {
        left_out.push(LeftOut { keys: "…".into(), why: "more keys than are read" });
    }
    // A key that begins two keys waits for the second: it can't run a command alone too.
    let firsts: Vec<String> = map.pairs.keys().cloned().collect();
    for first in firsts {
        if map.keys.remove(&first).is_some() {
            left_out.push(LeftOut { keys: shown(&first), why: "it begins two keys too" });
        }
    }
    map.in_pairs = map.pairs.iter().flat_map(|(first, seconds)| std::iter::once(first).chain(seconds.keys())).cloned().collect();
    Ok((map, left_out))
}

/// An entry's command: an id, `{"command": id, "params": {…}}`, or `null` for none.
fn bound(what: &Value, command: &impl Fn(&str) -> Option<&'static str>) -> Result<Bound, &'static str> {
    let (id, params) = match what {
        Value::Null => return Ok(Bound::Off),
        Value::String(id) => (id.as_str(), None),
        Value::Object(o) => {
            let Some(id) = o.get("command").and_then(Value::as_str) else { return Err("it names no \"command\"") };
            let params = match o.get("params") {
                None | Some(Value::Null) => None,
                Some(p @ Value::Object(_)) => Some(p.clone()),
                Some(_) => return Err("its \"params\" aren't an object"),
            };
            (id, params)
        }
        _ => return Err("it isn't a command's id"),
    };
    let Some(id) = command(id) else { return Err("no command has that id") };
    if ASKED_FIRST.contains(&id) || params.as_ref().is_some_and(|p| p.get("permanent").is_some()) {
        return Err("Quatrelle asks before doing that");
    }
    Ok(Bound::Run { id, params })
}

/// A key as the file writes it (`Ctrl+Shift+r`, `g`, `Ctrl++`), as the registry writes
/// shortcuts (`Mod+Shift+R`, `G`, `Mod+Plus`): Ctrl and Cmd are both `Mod`, then `Alt`, then
/// `Shift`, then the key as `key_name` names it. `None` for one it doesn't know.
pub fn combo(text: &str, key_name: impl Fn(&str) -> Option<&'static str>) -> Option<String> {
    let (mods, name) = if text == "+" {
        ("", "+")
    } else if let Some(mods) = text.strip_suffix("++") {
        (mods, "+")
    } else {
        text.rsplit_once('+').unwrap_or(("", text))
    };
    if name.is_empty() {
        return None;
    }
    let (mut ctrl, mut alt, mut shift) = (false, false, false);
    if !mods.is_empty() {
        for part in mods.split('+') {
            let is = |names: &[&str]| names.iter().any(|n| part.eq_ignore_ascii_case(n));
            if is(&["ctrl", "control", "cmd", "command", "mod"]) {
                ctrl = true;
            } else if is(&["alt", "option"]) {
                alt = true;
            } else if is(&["shift"]) {
                shift = true;
            } else {
                return None;
            }
        }
    }
    let name = key_name(name)?;
    let mut combo = String::new();
    for (on, part) in [(ctrl, "Mod+"), (alt, "Alt+"), (shift, "Shift+")] {
        if on {
            combo.push_str(part);
        }
    }
    combo.push_str(name);
    Some(combo)
}

/// An entry's keys as they can be shown: the first [`SHOWN_CHARS`] characters, a control or
/// direction character as `�`, and `…` when cut.
pub fn shown(keys: &str) -> String {
    let unsafe_char =
        |c: char| c.is_control() || matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let mut s: String = keys.chars().take(SHOWN_CHARS).map(|c| if unsafe_char(c) { '\u{fffd}' } else { c }).collect();
    if keys.chars().nth(SHOWN_CHARS).is_some() {
        s.push('…');
    }
    s
}

fn too_large() -> String {
    format!("it's larger than {} KB", LARGEST / 1024)
}

/// The file in `folder`, its text: `None` when there's none. An error, said in English, for one
/// that isn't a plain file (a device or a pipe would read forever, or never), can't be read, is
/// larger than [`LARGEST`] or isn't UTF-8 text.
#[cfg(not(target_arch = "wasm32"))]
pub fn read(folder: &std::path::Path) -> Result<Option<String>, String> {
    use std::io::Read;
    let path = folder.join(FILE);
    let meta = match std::fs::metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
        Ok(m) => m,
    };
    if !meta.is_file() {
        return Err("it isn't a file".into());
    }
    if meta.len() > LARGEST as u64 {
        return Err(too_large());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(&path).and_then(|f| f.take(LARGEST as u64 + 1).read_to_end(&mut bytes)).map_err(|e| e.to_string())?;
    if bytes.len() > LARGEST {
        return Err(too_large());
    }
    String::from_utf8(bytes).map(Some).map_err(|_| "it isn't UTF-8 text".into())
}
