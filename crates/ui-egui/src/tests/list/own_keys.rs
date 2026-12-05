// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the user's own keyboard shortcuts (`keymap.json`, issue #348).

use super::*;

/// The app over the sample mailbox, with `keymap` written beside its account list first.
fn app_with_keys(name: &str, keymap: &str) -> (MailApp, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("quatrelle-ui-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    std::fs::write(dir.join("keymap.json"), keymap).unwrap();
    sample::seed_if_empty(&store, NOW).unwrap();
    let s = Session::open(Some(store), Clock::new(NOW, 0));
    (MailApp::new(s, Box::new(NullBackend), Box::new(NullServices(NOW))), dir)
}

fn unified(a: &MailApp) -> bool {
    matches!(a.session.view, quatrelle_engine::View::Unified { .. })
}

/// A key of one's own runs its command in place of Quatrelle's (J goes up, a run of them as one
/// step), one taken away does nothing (Ctrl+R writes no reply), two keys one after the other run
/// theirs, not while a text box has the keyboard, and an entry that can't be used is said.
#[test]
fn keys_of_ones_own_run_their_commands() {
    let file = r#"{"j": "list.prev", "ctrl+r": null, "g i": {"command": "folder.unified", "params": {"role": "inbox"}}, "q": "no.such"}"#;
    let (mut a, dir) = app_with_keys("own-keys", file);
    assert!(a.session.notices.iter().any(|n| n.error && n.text.contains("keymap.json") && n.text.ends_with(": q")), "{:?}", a.session.notices);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![key(Key::Home, Modifiers::NONE)]);
    frame(&ctx, &mut a, vec![key(Key::ArrowDown, Modifiers::NONE), key(Key::ArrowDown, Modifiers::NONE)]);
    let keys = a.session.row_keys();
    assert_eq!(a.session.focus.as_ref(), Some(&keys[2]));
    let shown = a.session.messages_shown();
    frame(&ctx, &mut a, vec![key(Key::J, Modifiers::NONE), key(Key::J, Modifiers::NONE)]);
    assert_eq!(a.session.focus.as_ref(), Some(&keys[0]), "J went up, twice");
    assert_eq!(a.session.messages_shown(), shown + 1, "in one step");
    assert!(a.session.reading.is_some());
    frame(&ctx, &mut a, vec![key(Key::R, Modifiers::COMMAND)]);
    assert!(a.session.compose.is_none(), "Ctrl+R wrote a reply");
    // Typed in the search box: not run.
    frame(&ctx, &mut a, vec![key(Key::E, Modifiers::COMMAND)]);
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.search_focused);
    for k in [Key::G, Key::I] {
        frame(&ctx, &mut a, vec![key(k, Modifiers::NONE)]);
    }
    assert!(!unified(&a), "run from the search box");
    ctx.memory_mut(|m| m.stop_text_input());
    frame(&ctx, &mut a, vec![]);
    // G alone does nothing; then I runs the pair's command.
    frame(&ctx, &mut a, vec![key(Key::G, Modifiers::NONE)]);
    assert!(!unified(&a));
    frame(&ctx, &mut a, vec![key(Key::I, Modifiers::NONE)]);
    assert!(unified(&a), "{:?}", a.session.view);
    let _ = std::fs::remove_dir_all(dir);
}

/// The second of two keys waits two seconds: later, or after another key, it's a key alone.
#[test]
fn the_second_of_two_keys_waits_only_so_long() {
    let (mut a, dir) = app_with_keys("own-keys-wait", r#"{"g i": {"command": "folder.unified", "params": {"role": "inbox"}}}"#);
    assert!(a.session.notices.iter().all(|n| !n.error), "{:?}", a.session.notices);
    let ctx = egui::Context::default();
    let at = |t: f64, events: Vec<Event>| RawInput { time: Some(t), events, ..Default::default() };
    let run = |a: &mut MailApp, input: RawInput| {
        let mut out = ctx.run_ui(input, |ui| a.ui(ui));
        out.textures_delta.clear();
    };
    run(&mut a, at(1.0, vec![]));
    run(&mut a, at(1.0, vec![key(Key::G, Modifiers::NONE)]));
    run(&mut a, at(3.5, vec![key(Key::I, Modifiers::NONE)]));
    assert!(!unified(&a), "too late");
    run(&mut a, at(4.0, vec![key(Key::G, Modifiers::NONE)]));
    run(&mut a, at(4.1, vec![key(Key::Home, Modifiers::NONE)]));
    run(&mut a, at(4.2, vec![key(Key::I, Modifiers::NONE)]));
    assert!(!unified(&a), "another key between");
    run(&mut a, at(5.0, vec![key(Key::G, Modifiers::NONE), key(Key::I, Modifiers::NONE)]));
    assert!(unified(&a), "{:?}", a.session.view);
    let _ = std::fs::remove_dir_all(dir);
}

/// A key of one's own on Quatrelle's Ctrl+P (print the message read) or on its Ctrl+N outside
/// Mail (the module's new item) runs the user's command instead.
#[test]
fn a_key_of_ones_own_comes_before_the_windows_ctrl_n_and_ctrl_p() {
    let (mut a, dir) = app_with_keys("own-keys-ctrl-p", r#"{"Ctrl+P": "mail.new", "Ctrl+N": "view.people"}"#);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![key(Key::Home, Modifiers::NONE)]);
    assert!(a.session.reading.is_some());
    frame(&ctx, &mut a, vec![key(Key::P, Modifiers::COMMAND)]);
    assert!(a.session.compose.is_some(), "Ctrl+P wrote a message");
    a.session.compose = None;
    a.session.run("view.calendar", &json!({})).unwrap();
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![key(Key::N, Modifiers::COMMAND)]);
    assert_eq!(a.session.module, quatrelle_engine::Module::People, "Ctrl+N showed People");
    assert!(a.ui.dialog.is_none(), "no new appointment");
    let _ = std::fs::remove_dir_all(dir);
}

/// A key of one's own with Shift on punctuation: `Ctrl+Shift+/` comes as the system sends it,
/// the key typing `?` where `/` is, and its command runs; Ctrl and Shift with the key typing `+`
/// keeps Quatrelle's larger text, which names it as typed.
#[test]
fn a_shifted_punctuation_key_of_ones_own_runs() {
    let (mut a, dir) = app_with_keys("own-shifted-keys", r#"{"ctrl+shift+/": "list.prev", "ctrl+shift+=": "list.prev"}"#);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![key(Key::Home, Modifiers::NONE)]);
    frame(&ctx, &mut a, vec![key(Key::ArrowDown, Modifiers::NONE)]);
    let keys = a.session.row_keys();
    assert_eq!(a.session.focus.as_ref(), Some(&keys[1]));
    let shifted = Modifiers::COMMAND | Modifiers::SHIFT;
    let typed = |k: Key, placed: Key| Event::Key { key: k, physical_key: Some(placed), pressed: true, repeat: false, modifiers: shifted };
    frame(&ctx, &mut a, vec![typed(Key::Questionmark, Key::Slash)]);
    assert_eq!(a.session.focus.as_ref(), Some(&keys[0]), "Ctrl+Shift+/ went up");
    let size = a.session.prefs.text_size;
    frame(&ctx, &mut a, vec![typed(Key::Plus, Key::Equals)]);
    assert!(a.session.prefs.text_size > size, "Ctrl+Shift++ made the text larger");
    let _ = std::fs::remove_dir_all(dir);
}
