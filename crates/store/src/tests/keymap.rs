// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Store tests: the user's own keyboard shortcuts (`keymap.json`), read as the hostile file a
//! person writes by hand.

use serde_json::json;

use crate::keymap::{self, Bound, Keymap, LeftOut};

/// The window's key names, as the registry writes them (the egui ones stand in here).
fn key_name(name: &str) -> Option<&'static str> {
    const KEYS: &[&str] =
        &["A", "E", "G", "I", "J", "K", "Q", "R", "W", "X", "1", "Enter", "Escape", "Delete", "Down", "PageUp", "F1", "F9", "Plus", "Slash"];
    let name = match name {
        "ArrowDown" => "Down",
        "+" => "Plus",
        "/" => "Slash",
        n => n,
    };
    KEYS.iter().copied().find(|k| k.eq_ignore_ascii_case(name))
}

/// The commands there are.
fn command(id: &str) -> Option<&'static str> {
    const IDS: &[&str] =
        &["list.next", "list.prev", "folder.unified", "mail.new", "mail.delete", "mail.deleteForGood", "folder.empty", "account.remove"];
    IDS.iter().copied().find(|c| *c == id)
}

fn parse(text: &str) -> (Keymap, Vec<LeftOut>) {
    keymap::parse(text, key_name, command, &[]).unwrap()
}

fn left_out(out: &[LeftOut]) -> Vec<&str> {
    let mut keys: Vec<&str> = out.iter().map(|l| l.keys.as_str()).collect();
    keys.sort_unstable();
    keys
}

/// Keys as people write them, as the registry writes shortcuts.
#[test]
fn keys_are_read_as_the_registry_writes_them() {
    let combo = |t: &str| keymap::combo(t, key_name);
    assert_eq!(combo("g").as_deref(), Some("G"));
    assert_eq!(combo("Ctrl+Shift+r").as_deref(), Some("Mod+Shift+R"));
    assert_eq!(combo("shift+cmd+alt+Down").as_deref(), Some("Mod+Alt+Shift+Down"));
    assert_eq!(combo("ArrowDown").as_deref(), Some("Down"));
    assert_eq!(combo("Ctrl++").as_deref(), Some("Mod+Plus"));
    assert_eq!(combo("+").as_deref(), Some("Plus"));
    assert_eq!(combo("F9").as_deref(), Some("F9"));
    for nothing in ["Hyper+G", "Ctrl+Nothing", "Ctrl+", "", "++G", "Ctrl+Ctrl+", "\u{0}", "Ｇ"] {
        assert_eq!(combo(nothing), None, "{nothing:?}");
    }
}

/// One key, two one after the other, a command with params and a key taken away; what can't be
/// used is left out with why, the rest kept.
#[test]
fn a_file_binds_keys_and_pairs_and_leaves_out_what_it_cant_use() {
    let (map, out) = parse(
        r#"{
            "j": "list.next",
            "g i": {"command": "folder.unified", "params": {"role": "inbox"}},
            "Ctrl+R": null,
            "q": "no.such.command",
            "a b c": "mail.new",
            "Hyper+Q": "mail.new",
            "w": 7,
            "k": {"params": {}},
            "1": {"command": "mail.new", "params": [1]}
        }"#,
    );
    assert_eq!(map.key("J"), Some(&Bound::Run { id: "list.next", params: None }));
    assert_eq!(map.pair("G", "I"), Some(&Bound::Run { id: "folder.unified", params: Some(json!({"role": "inbox"})) }));
    assert_eq!(map.key("Mod+R"), Some(&Bound::Off));
    assert!(map.begins_pair("G") && !map.begins_pair("I") && map.in_pair("I") && !map.in_pair("J"));
    assert_eq!((map.key("G"), map.len()), (None, 3));
    assert_eq!(left_out(&out), ["1", "Hyper+Q", "a b c", "k", "q", "w"]);
    assert!(out.iter().all(|l| !l.why.is_empty()));
}

/// Issue #348's rule kept: what Quatrelle asks about before doing it (removing an account,
/// emptying a folder, deleting for good, by its command or a `"permanent"` param) never runs
/// from a key, and the keys the window keeps for itself (Esc, Ctrl+E, Ctrl+F1) stay its own,
/// alone or as one of two.
#[test]
fn what_quatrelle_asks_about_first_and_the_windows_keys_are_left_out() {
    let (map, out) = parse(
        r#"{
            "x": "account.remove",
            "Ctrl+1": "folder.empty",
            "Delete": "mail.deleteForGood",
            "e": {"command": "mail.delete", "params": {"permanent": true}},
            "r": {"command": "mail.delete", "params": {"permanent": false}},
            "Escape": "mail.new",
            "Ctrl+E": "list.next",
            "Ctrl+F1": "list.next",
            "g Escape": "list.next",
            "a": {"command": "mail.delete"}
        }"#,
    );
    assert_eq!(left_out(&out), ["Ctrl+1", "Ctrl+E", "Ctrl+F1", "Delete", "Escape", "e", "g Escape", "r", "x"]);
    assert_eq!(map.key("A"), Some(&Bound::Run { id: "mail.delete", params: None }), "Delete asks first in Deleted Items");
    assert_eq!(map.len(), 1);
    let asked = out.iter().find(|l| l.keys == "x").map(|l| l.why);
    assert_eq!(asked, Some("Quatrelle asks before doing that"));
}

/// A key bound alone that begins two keys too waits for the second: left out alone.
#[test]
fn a_key_beginning_two_keys_does_nothing_alone() {
    let (map, out) = parse(r#"{"g": "mail.new", "g i": "folder.unified"}"#);
    assert_eq!(map.key("G"), None);
    assert!(map.pair("G", "I").is_some());
    assert_eq!(out, [LeftOut { keys: "G".into(), why: "it begins two keys too" }]);
}

/// A file saved with a byte order mark, as Notepad and PowerShell 5.1 save one, is read; a
/// second mark, or one further in, is no JSON.
#[test]
fn a_file_with_a_byte_order_mark_is_read() {
    let (map, out) = parse("\u{feff}{\"j\": \"list.next\"}");
    assert_eq!((map.key("J"), out.len()), (Some(&Bound::Run { id: "list.next", params: None }), 0));
    for text in ["\u{feff}\u{feff}{}", "{\u{feff}}"] {
        assert!(keymap::parse(text, key_name, command, &[]).is_err(), "{text:?}");
    }
}

/// A file that isn't an object of keys is an error (said, and Quatrelle's keys kept); so is
/// one past the size read, or nested past what the JSON reader follows.
#[test]
fn a_file_that_isnt_keys_is_an_error() {
    for text in ["[1, 2]", "{\"j\": ", "", "null", "\"j\""] {
        assert!(keymap::parse(text, key_name, command, &[]).is_err(), "{text:?}");
    }
    let large = format!("{{\"j\": \"list.next\"}}{}", " ".repeat(keymap::LARGEST));
    assert!(keymap::parse(&large, key_name, command, &[]).is_err_and(|e| e.contains("64 KB")));
    let deep = format!("{{\"j\": {{\"command\": \"mail.new\", \"params\": {}{}}}}}", "[".repeat(5000), "]".repeat(5000));
    assert!(keymap::parse(&deep, key_name, command, &[]).is_err());
}

/// A hostile file: entries past the most read are left unread (and said), a long or strange
/// key is shown cut, without control or direction characters, and many keys of nothing are
/// refused one by one.
#[test]
fn a_hostile_file_is_read_within_its_caps() {
    let many: Vec<String> = (0..keymap::MOST + 50).map(|i| format!("\"Ctrl+{i}\": \"mail.new\"")).collect();
    let (map, out) = parse(&format!("{{{}}}", many.join(",")));
    assert!(map.len() <= keymap::MOST);
    assert!(out.iter().any(|l| l.keys == "…" && l.why == "more keys than are read"));
    assert!(out.len() <= keymap::MOST + 1);
    let odd = format!("\u{202e}\u{7}{}", "x".repeat(10_000));
    let (map, out) = parse(&serde_json::to_string(&json!({ odd: "mail.new", "g g g g g": "mail.new" })).unwrap());
    assert!(map.is_empty());
    let shown = out.iter().map(|l| l.keys.as_str()).find(|k| k.starts_with('\u{fffd}')).unwrap();
    assert_eq!(shown.chars().count(), keymap::SHOWN_CHARS + 1);
    assert!(shown.starts_with("\u{fffd}\u{fffd}x") && shown.ends_with('…'));
    assert!(out.iter().any(|l| l.keys == "g g g g g" && l.why == "one key, or two one after the other"));
}

/// The file in a folder: none is no text and no error; a folder, a file too large or one that
/// isn't text is an error that says why.
#[test]
fn the_file_is_read_from_its_folder() {
    let dir = std::env::temp_dir().join(format!("quatrelle-store-keymap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    assert_eq!(keymap::read(&dir), Ok(None));
    let file = dir.join(keymap::FILE);
    std::fs::write(&file, r#"{"j": "list.prev"}"#).unwrap();
    assert_eq!(keymap::read(&dir), Ok(Some(r#"{"j": "list.prev"}"#.to_string())));
    std::fs::write(&file, vec![b' '; keymap::LARGEST + 1]).unwrap();
    assert!(keymap::read(&dir).is_err_and(|e| e.contains("KB")));
    std::fs::write(&file, b"{\"j\": \"\xff\"}").unwrap();
    assert!(keymap::read(&dir).is_err_and(|e| e.contains("UTF-8")));
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    assert_eq!(keymap::read(&dir), Err("it isn't a file".to_string()));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Review 1.8, Z5-4: the keys the system keeps from the window (Alt and a digit on Windows) are
/// left out, alone or in two keys, with why; with Shift or Ctrl they're keys like any.
#[test]
fn the_keys_the_system_keeps_are_left_out() {
    let text = r#"{"Alt+1": "folder.unified", "g Alt+1": "mail.new", "Alt+Shift+1": "mail.new", "Ctrl+1": "list.next"}"#;
    let (map, out) = keymap::parse(text, key_name, command, keymap::WINDOWS_ALT_CODES).unwrap();
    assert_eq!(left_out(&out), ["Alt+1", "g Alt+1"]);
    assert!(out.iter().all(|l| l.why.contains("Alt and a digit")), "{out:?}");
    assert_eq!(map.len(), 2);
    assert!(map.key("Alt+Shift+1").is_some() && map.key("Mod+1").is_some());
}
