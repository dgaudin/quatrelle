// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the ribbon by its letters: Alt pressed and let go alone, or F10, shows them; a tab's
//! then a button's letters press it; Escape goes back a level; a click goes out. Alt with another
//! key, AltGr, Alt+Tab and a character typed by its code show nothing, and nothing typed for the
//! ribbon goes into the text being written.

use super::*;
use crate::RibbonTab;
use crate::app::key_tips;

const ALT: Modifiers = Modifiers { alt: true, ..Modifiers::NONE };

fn released(k: Key) -> Event {
    Event::Key { key: k, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE }
}

/// Not on a Mac, whose Option key types characters: F10 alone shows the letters there.
const ALT_ALONE: bool = !cfg!(target_os = "macos");

/// The key that shows the letters: Alt pressed and let go, or a Mac's F10.
fn alt_tap() -> Vec<Event> {
    if ALT_ALONE { vec![key(Key::AltLeft, ALT), released(Key::AltLeft)] } else { vec![key(Key::F10, Modifiers::NONE)] }
}

/// A letter as a keyboard sends it: the key, then its text.
fn letters(code: &str) -> Vec<Event> {
    code.chars().flat_map(|c| [key(Key::from_name(&c.to_string()).unwrap(), Modifiers::NONE), Event::Text(c.to_lowercase().to_string())]).collect()
}

fn code_of(ctx: &egui::Context, name: &str) -> String {
    let shown = key_tips::on_screen(ctx).unwrap_or_else(|| panic!("no letters shown, {name} looked for"));
    shown.iter().find(|(n, ..)| n == name).map(|(_, c, ..)| c.clone()).unwrap_or_else(|| panic!("{name} in {shown:?}"))
}

fn started(name: &str) -> (MailApp, std::path::PathBuf, egui::Context) {
    let (mut a, dir) = app(name);
    let ctx = egui::Context::default();
    for _ in 0..4 {
        frame(&ctx, &mut a, vec![]);
    }
    (a, dir, ctx)
}

fn go(ctx: &egui::Context, a: &mut MailApp, name: &str) {
    let code = code_of(ctx, name);
    frame(ctx, a, letters(&code));
    // A letter waits for its level to be drawn and settled.
    for _ in 0..4 {
        frame(ctx, a, vec![]);
    }
}

fn shown(ctx: &egui::Context) -> bool {
    key_tips::on_screen(ctx).is_some()
}

#[test]
fn alt_then_letters_go_to_a_tab_and_press_its_button() {
    let (mut a, dir, ctx) = started("tips-press");
    frame(&ctx, &mut a, vec![key(Key::AltLeft, ALT)]);
    assert!(!shown(&ctx), "not while it's held");
    frame(&ctx, &mut a, vec![released(Key::AltLeft)]);
    assert_eq!(shown(&ctx), ALT_ALONE);
    if !ALT_ALONE {
        frame(&ctx, &mut a, alt_tap());
    }
    go(&ctx, &mut a, "View");
    assert_eq!(a.ui.tab, RibbonTab::View);
    let was = a.session.prefs.compact;
    go(&ctx, &mut a, "Compact");
    assert_ne!(a.session.prefs.compact, was, "the box is ticked");
    assert!(!shown(&ctx), "and they're gone");
    // The whole way typed at once, faster than a frame.
    frame(&ctx, &mut a, alt_tap());
    let home = code_of(&ctx, "Home");
    go(&ctx, &mut a, "Home");
    let new = code_of(&ctx, "New mail");
    frame(&ctx, &mut a, vec![key(Key::F10, Modifiers::NONE)]);
    assert!(!shown(&ctx));
    let mut all = vec![key(Key::F10, Modifiers::NONE)];
    all.extend(letters(&format!("{home}{new}")));
    frame(&ctx, &mut a, all);
    for _ in 0..8 {
        frame(&ctx, &mut a, vec![]);
    }
    assert!(a.session.compose.is_some(), "a new message");
    let _ = std::fs::remove_dir_all(dir);
}

/// Escape: a level back, then out. A click, Alt again, a key with Ctrl: out at once.
#[test]
fn escape_goes_back_a_level_and_a_click_goes_out() {
    let (mut a, dir, ctx) = started("tips-escape");
    let escape = || vec![key(Key::Escape, Modifiers::NONE)];
    frame(&ctx, &mut a, alt_tap());
    go(&ctx, &mut a, "Folder");
    assert!(key_tips::on_screen(&ctx).unwrap().iter().all(|(n, ..)| n != "Home"), "the buttons', not the tabs'");
    frame(&ctx, &mut a, escape());
    code_of(&ctx, "Home");
    frame(&ctx, &mut a, escape());
    assert!(!shown(&ctx));
    assert_eq!(a.ui.tab, RibbonTab::Folder, "the tab chosen stays");
    let click =
        |pressed| Event::PointerButton { pos: egui::pos2(700.0, 500.0), button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    for out in [vec![click(true), click(false)], alt_tap(), vec![key(Key::E, Modifiers::COMMAND)], vec![Event::WindowFocused(false)]] {
        frame(&ctx, &mut a, vec![key(Key::F10, Modifiers::NONE)]);
        assert!(shown(&ctx));
        frame(&ctx, &mut a, out.clone());
        assert!(!shown(&ctx), "{out:?}");
        frame(&ctx, &mut a, vec![]);
        assert!(!shown(&ctx), "{out:?}, a frame later");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// What isn't Alt alone shows nothing.
#[test]
fn alt_with_anything_else_shows_nothing() {
    let (mut a, dir, ctx) = started("tips-alt");
    let up = || released(Key::AltLeft);
    let down = || key(Key::AltLeft, ALT);
    let ways: Vec<(&str, Vec<Event>)> = vec![
        ("Alt+S", vec![down(), key(Key::S, ALT), released(Key::S), up()]),
        ("Alt+Down", vec![down(), key(Key::ArrowDown, ALT), up()]),
        ("AltGr", vec![key(Key::AltRight, ALT), released(Key::AltRight)]),
        ("AltGr after Ctrl", vec![key(Key::AltLeft, Modifiers { ctrl: true, ..ALT }), key(Key::AltRight, ALT), released(Key::AltRight), up()]),
        ("Alt+Tab", vec![down(), Event::ModifiersChanged(Modifiers::NONE), Event::WindowFocused(false), up()]),
        ("Shift+Alt", vec![down(), Event::ModifiersChanged(Modifiers { shift: true, ..ALT }), up()]),
        (
            "Alt+wheel",
            vec![
                down(),
                Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: egui::vec2(0.0, 1.0),
                    modifiers: ALT,
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                },
                up(),
            ],
        ),
        ("Alt let go here only", vec![up()]),
    ];
    for (what, events) in ways {
        // At once, and an event a frame.
        frame(&ctx, &mut a, events.clone());
        assert!(!shown(&ctx), "{what}");
        for e in events {
            frame(&ctx, &mut a, vec![e]);
            assert!(!shown(&ctx), "{what}, a frame each");
        }
        frame(&ctx, &mut a, vec![Event::WindowFocused(true)]);
    }
    // É by its code: its digits are taken out before anything sees them (Windows).
    for events in [vec![down()], vec![key(Key::Num0, ALT)], vec![key(Key::Num2, ALT)], vec![up()]] {
        let mut raw =
            RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), events, ..Default::default() };
        crate::alt_codes(&ctx, &mut raw);
        let mut out = ctx.run_ui(raw, |ui| a.ui(ui));
        out.textures_delta.clear();
        assert!(!shown(&ctx), "Alt+02");
    }
    // The last of all: alone, it does.
    frame(&ctx, &mut a, alt_tap());
    assert!(shown(&ctx));
    let _ = std::fs::remove_dir_all(dir);
}

/// While a message is written, letters go to the ribbon and not into its text, which keeps the
/// keyboard; a letter of no button is nobody's.
#[test]
fn nothing_typed_for_the_ribbon_goes_into_the_message() {
    let (mut a, dir, ctx) = started("tips-text");
    a.run("mail.new", json!({}));
    for _ in 0..6 {
        frame(&ctx, &mut a, vec![]);
    }
    let typed = |a: &MailApp| {
        let c = a.session.compose.as_ref().unwrap();
        (c.to.clone(), c.subject.clone(), c.body.clone())
    };
    frame(&ctx, &mut a, vec![Event::Text("ana".into())]);
    frame(&ctx, &mut a, vec![]);
    assert!(ctx.text_edit_focused());
    let was = typed(&a);
    assert!(was.0.contains("ana") || was.2.contains("ana") || was.1.contains("ana"), "{was:?}");
    let focus = ctx.memory(|m| m.focused());
    frame(&ctx, &mut a, alt_tap());
    // The main window's tabs and the message's, told apart.
    code_of(&ctx, "Send / Receive");
    frame(&ctx, &mut a, vec![key(Key::Num7, Modifiers::NONE), Event::Text("7".into()), key(Key::Backspace, Modifiers::NONE)]);
    frame(&ctx, &mut a, vec![key(Key::Delete, Modifiers::NONE), key(Key::Enter, Modifiers::NONE)]);
    assert!(shown(&ctx));
    go(&ctx, &mut a, "Options");
    assert_eq!(ctx.memory(|m| m.focused()), focus, "the text keeps the keyboard");
    let cc = a.session.compose.as_ref().unwrap().show_cc;
    go(&ctx, &mut a, "Bcc");
    assert_ne!(a.session.compose.as_ref().unwrap().show_cc, cc);
    assert_eq!(typed(&a), was);
    let _ = std::fs::remove_dir_all(dir);
}

/// The user's own F10 stays theirs, a key of their own shows the letters, and a dialog or a menu
/// over the ribbon keeps them away.
#[test]
fn the_users_own_keys_and_dialogs_come_first() {
    let (mut a, dir, ctx) = started("tips-own");
    let reg = a.session.registry();
    a.ui.keymap = crate::app::keymap::from_text(r#"{"F10": "view.calendar", "Ctrl+Shift+F10": "view.keyTips"}"#, &reg).0;
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![key(Key::F10, Modifiers::NONE)]);
    assert!(!shown(&ctx));
    assert_eq!(a.session.module, quatrelle_engine::Module::Calendar);
    frame(&ctx, &mut a, vec![key(Key::F10, Modifiers::COMMAND | Modifiers::SHIFT)]);
    frame(&ctx, &mut a, vec![]);
    assert!(shown(&ctx));
    frame(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)]);
    a.ui.dialog = Some(Dialog::new_contact());
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    frame(&ctx, &mut a, alt_tap());
    assert!(!shown(&ctx), "a dialog has the window");
    a.ui.dialog = None;
    a.act(crate::Action::Backstage(crate::backstage::Page::Info));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    frame(&ctx, &mut a, alt_tap());
    assert!(!shown(&ctx), "no ribbon on the File page");
    let _ = std::fs::remove_dir_all(dir);
}

/// A button's menu opened by its letter has the keyboard: the arrows go through it and leave the
/// message list where it is, Escape closes it. A disabled button does nothing.
#[test]
fn a_menu_opened_by_a_letter_has_the_keyboard() {
    let (mut a, dir, ctx) = started("tips-menu");
    let focus = a.session.focus.clone();
    frame(&ctx, &mut a, alt_tap());
    go(&ctx, &mut a, "View");
    go(&ctx, &mut a, "To-Do bar");
    for _ in 0..5 {
        frame(&ctx, &mut a, vec![]);
    }
    assert!(egui::Popup::is_any_open(&ctx));
    let first = ctx.memory(|m| m.focused()).expect("its first item has the keyboard");
    frame(&ctx, &mut a, vec![key(Key::ArrowDown, Modifiers::NONE)]);
    frame(&ctx, &mut a, vec![]);
    assert_ne!(ctx.memory(|m| m.focused()), Some(first), "the next one");
    assert_eq!(a.session.focus, focus, "the list didn't move");
    frame(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)]);
    frame(&ctx, &mut a, vec![]);
    assert!(!egui::Popup::is_any_open(&ctx));
    // Nothing selected: Delete is off, its letter shown dimmed, and pressing it does nothing.
    a.run("list.selectNone", json!({}));
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, alt_tap());
    go(&ctx, &mut a, "Home");
    let off = key_tips::on_screen(&ctx).unwrap().into_iter().find(|(.., on)| !on).expect("a button that's off");
    let messages = a.session.list.len();
    frame(&ctx, &mut a, letters(&off.1));
    assert!(shown(&ctx), "still there");
    assert_eq!(a.session.list.len(), messages);
    let _ = std::fs::remove_dir_all(dir);
}

/// A narrow window's folded group opens by its letter, its buttons have theirs, and it closes with
/// the one pressed, or by Escape.
#[test]
fn a_folded_groups_buttons_are_reached_too() {
    let (mut a, dir, ctx) = started("tips-folded");
    let size = egui::vec2(700.0, 800.0);
    a.ui.tab = RibbonTab::View;
    for _ in 0..8 {
        frame_sized(&ctx, &mut a, vec![], size);
    }
    let layout = tl!("Layout");
    for way in ["escape", "press"] {
        frame_sized(&ctx, &mut a, alt_tap(), size);
        let view = code_of(&ctx, "View");
        frame_sized(&ctx, &mut a, letters(&view), size);
        for _ in 0..4 {
            frame_sized(&ctx, &mut a, vec![], size);
        }
        let fold = code_of(&ctx, layout);
        frame_sized(&ctx, &mut a, letters(&fold), size);
        for _ in 0..4 {
            frame_sized(&ctx, &mut a, vec![], size);
        }
        let inside = code_of(&ctx, "Compact");
        let was = a.session.prefs.compact;
        if way == "escape" {
            frame_sized(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)], size);
            frame_sized(&ctx, &mut a, vec![], size);
            code_of(&ctx, layout);
            assert_eq!(a.session.prefs.compact, was);
            frame_sized(&ctx, &mut a, vec![key(Key::F10, Modifiers::NONE)], size);
        } else {
            frame_sized(&ctx, &mut a, letters(&inside), size);
            for _ in 0..4 {
                frame_sized(&ctx, &mut a, vec![], size);
            }
            assert_ne!(a.session.prefs.compact, was);
            assert!(!shown(&ctx));
        }
        frame_sized(&ctx, &mut a, vec![], size);
        // Closed: its buttons are drawn no more.
        let open = ctx.viewport(|v| {
            v.prev_pass.widgets.layers().any(|(l, w)| l.order == egui::Order::Foreground && w.iter().any(|w| w.visible && w.sense.senses_click()))
        });
        assert!(!open, "{way}: the group's menu closed");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Typed all at once, a tab's letters then a button's: the tab just opened folds its groups over
/// a few frames, and the letters wait for the buttons it ends with.
#[test]
fn letters_typed_ahead_wait_for_the_tab_to_settle() {
    let (mut a, dir, ctx) = started("tips-ahead");
    let size = egui::vec2(700.0, 800.0);
    let settle = |a: &mut MailApp| (0..8).for_each(|_| frame_sized(&ctx, a, vec![], size));
    a.ui.tab = RibbonTab::View;
    settle(&mut a);
    frame_sized(&ctx, &mut a, alt_tap(), size);
    let view = code_of(&ctx, "View");
    frame_sized(&ctx, &mut a, letters(&view), size);
    settle(&mut a);
    let fold = code_of(&ctx, tl!("Layout"));
    frame_sized(&ctx, &mut a, vec![key(Key::F10, Modifiers::NONE)], size);
    // Never drawn in this window yet.
    a.ui.tab = RibbonTab::Home;
    settle(&mut a);
    a.ui.ribbon_groups.clear();
    frame_sized(&ctx, &mut a, alt_tap(), size);
    frame_sized(&ctx, &mut a, letters(&format!("{view}{fold}")), size);
    settle(&mut a);
    code_of(&ctx, "Compact");
    let _ = std::fs::remove_dir_all(dir);
}

/// A dialog that opens on its own (a password asked again) while the letters are shown puts them
/// away: what's typed is for it, and presses nothing under it.
#[test]
fn a_dialog_that_opens_takes_the_keys_from_the_letters() {
    let (mut a, dir, ctx) = started("tips-dialog");
    let first = a.session.list[0].key.to_id();
    a.run("list.open", json!({"key": first}));
    frame(&ctx, &mut a, alt_tap());
    go(&ctx, &mut a, "Home");
    let delete = code_of(&ctx, "Delete");
    let there = a.session.list.len();
    a.ui.dialog = Some(crate::Dialog::Password { account: "sample".into(), email: "zoe@studio.example".into(), password: Default::default() });
    frame(&ctx, &mut a, vec![]);
    assert!(!shown(&ctx), "gone as the dialog is drawn");
    frame(&ctx, &mut a, letters(&delete));
    for _ in 0..4 {
        frame(&ctx, &mut a, vec![]);
    }
    assert!(a.session.list.len() == there && a.session.list[0].key.to_id() == first, "nothing deleted");
    match &a.ui.dialog {
        Some(crate::Dialog::Password { password, .. }) => assert_eq!(password.0.as_str(), delete.to_lowercase(), "it's the dialog's"),
        other => panic!("{:?}", other.is_some()),
    }
    let _ = std::fs::remove_dir_all(dir);
}
