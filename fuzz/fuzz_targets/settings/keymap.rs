// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The user's own keyboard shortcuts (`keymap.json`) read as the hostile file it may be: never
//! more entries than are read, never a command Quatrelle asks about first nor a key the window
//! keeps, a key that begins two keys never bound alone, and what's left out shown short and
//! without control characters. The input is the file's bytes.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_store::keymap::{self, Bound};

/// The window's key names, as the registry writes them (a few of egui's stand in).
fn key_name(name: &str) -> Option<&'static str> {
    const KEYS: &[&str] = &[
        "A",
        "B",
        "E",
        "G",
        "I",
        "J",
        "K",
        "R",
        "S",
        "1",
        "2",
        "Enter",
        "Escape",
        "Delete",
        "Down",
        "Up",
        "PageUp",
        "F1",
        "F5",
        "Plus",
        "Slash",
        "Questionmark",
    ];
    let name = match name {
        "ArrowDown" => "Down",
        "ArrowUp" => "Up",
        "+" => "Plus",
        "/" => "Slash",
        "?" => "Questionmark",
        n => n,
    };
    KEYS.iter().copied().find(|k| k.eq_ignore_ascii_case(name))
}

/// The commands there are, some of those asked about first among them.
fn command(id: &str) -> Option<&'static str> {
    const IDS: &[&str] =
        &["list.next", "list.prev", "folder.unified", "mail.new", "mail.delete", "mail.deleteForGood", "folder.empty", "account.remove"];
    IDS.iter().copied().find(|c| *c == id)
}

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    for word in text.split_whitespace().take(8) {
        let _ = keymap::combo(word, key_name);
    }
    // Half the inputs read as on Windows, whose system keeps Alt and a digit.
    let system = if data.first().is_some_and(|b| b & 1 == 1) { keymap::WINDOWS_ALT_CODES } else { &[] };
    let Ok((map, left_out)) = keymap::parse(&text, key_name, command, system) else { return };
    assert!(map.len() <= keymap::MOST);
    // Each entry is bound or left out; a key that begins two keys is left out alone too.
    assert!(left_out.len() <= keymap::MOST.saturating_mul(2).saturating_add(1));
    let check = |combo: &str, bound: &Bound| {
        assert!(!keymap::WINDOWS_OWN.contains(&combo) && !system.contains(&combo), "{combo}");
        if let Bound::Run { id, params } = bound {
            assert!(!keymap::ASKED_FIRST.contains(id), "{id}");
            assert!(params.as_ref().is_none_or(|p| p.is_object() && p.get("permanent").is_none()));
        }
    };
    for (combo, bound) in map.singles() {
        check(combo, bound);
        assert!(!map.begins_pair(combo), "{combo} bound alone and as the first of two");
    }
    for first in map.firsts() {
        assert!(map.in_pair(first) && !keymap::WINDOWS_OWN.contains(&first));
    }
    for l in &left_out {
        assert!(l.keys.chars().count() <= keymap::SHOWN_CHARS + 1, "{:?}", l.keys);
        assert!(!l.keys.chars().any(char::is_control), "{:?}", l.keys);
        assert!(!l.why.is_empty());
    }
});
