// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The user's own keys read with the window's key names and Quatrelle's commands.

use super::*;

/// Keys as the file writes them are named as the registry writes its shortcuts.
#[test]
fn keys_are_named_as_the_registry_names_them() {
    for (written, name) in [
        ("g", "G"),
        ("KeyG", "G"),
        ("ArrowDown", "Down"),
        ("down", "Down"),
        ("escape", "Escape"),
        ("/", "Slash"),
        ("?", "Questionmark"),
        ("+", "Plus"),
        ("f9", "F9"),
        ("1", "1"),
    ] {
        assert_eq!(key_name(written), Some(name), "{written}");
    }
    for nothing in ["", "Hyper", "ĝ", "Num"] {
        assert_eq!(key_name(nothing), None, "{nothing}");
    }
}

/// A file read with Quatrelle's commands: its keys bound, a command there isn't, or one
/// Quatrelle asks about first, left out and named in the notice, ten at most.
#[test]
fn a_file_is_read_with_quatrelles_commands() {
    let reg = quatrelle_engine::cmd::registry();
    let (map, said) = from_text(r#"{"j": "list.prev", "g s": "folder.unified", "x": "account.remove", "q": "no.such"}"#, &reg);
    assert_eq!(map.key("J"), Some(&Bound::Run { id: "list.prev", params: None }));
    assert!(map.pair("G", "S").is_some());
    assert_eq!(map.len(), 2);
    let said = said.unwrap();
    assert!(said.contains("keymap.json") && said.contains('q') && said.contains('x'), "{said}");
    let many: Vec<String> = (0..30).map(|i| format!("\"Ctrl+Shift+F{}\": \"no.such\"", i % 24 + 1)).collect();
    let (_, said) = from_text(&format!("{{\"x{}\": \"no.such\", {}}}", 0, many.join(",")), &reg);
    let said = said.unwrap();
    assert!(said.ends_with(", …") && said.matches(", ").count() <= 10, "{said}");
    assert_eq!(from_text("{}", &reg).1, None, "nothing to say");
}

/// A file that can't be read keeps Quatrelle's keys, and says why; no file says nothing.
#[test]
fn a_file_that_cant_be_read_keeps_quatrelles_keys() {
    let reg = quatrelle_engine::cmd::registry();
    let (map, said) = from_text("[\"j\"]", &reg);
    assert!(map.is_empty());
    assert!(said.is_some_and(|s| s.contains("keymap.json")));
    let dir = std::env::temp_dir().join(format!("quatrelle-ui-keymap-read-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (map, said) = read(&dir, &reg);
    assert!(map.is_empty() && said.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Review 1.8, Z5-4: on Windows, Alt and a digit type a character by its code (`alt_code.rs`),
/// so the window never sees them as keys: bound in the file, they're left out and named in the
/// notice, not counted among the keys of one's own that never run. With Shift or Ctrl, or
/// elsewhere, they're keys like any.
#[test]
fn alt_and_a_digit_are_windows_own() {
    let reg = quatrelle_engine::cmd::registry();
    let text = r#"{"Alt+1": "folder.unified", "g Alt+2": "mail.new", "Alt+Shift+3": "mail.new"}"#;
    let (map, said) = from_text_on(text, &reg, true);
    assert_eq!(map.len(), 1, "Alt+Shift+3 alone");
    assert!(map.key("Alt+Shift+3").is_some());
    let said = said.unwrap_or_default();
    assert!(said.contains("Alt+1") && said.contains("g Alt+2"), "{said}");
    let (map, said) = from_text_on(text, &reg, false);
    assert_eq!((map.len(), said), (3, None), "elsewhere, keys like any");
}
