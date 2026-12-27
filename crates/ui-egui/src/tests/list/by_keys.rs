// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the keys that open something from any module (a new item's form, a folder by its
//! name, the Inbox and the Outbox, the advanced search, a flag's dates, a person), and F6 and
//! Shift+F6 round the window's panes. None acts while the text typed in has a use for it.

use quatrelle_engine::{Module, View};

use super::*;
use crate::SearchDrop;

const SHIFTED: Modifiers = Modifiers { command: true, ctrl: true, shift: true, ..Modifiers::NONE };
/// The name of the key the shortcuts are with, as this system's keyboards have it.
const CTRL: &str = if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" };

fn started(name: &str) -> (MailApp, std::path::PathBuf, egui::Context) {
    let (mut a, dir) = app(name);
    let ctx = egui::Context::default();
    frames(&ctx, &mut a, 4);
    (a, dir, ctx)
}

fn frames(ctx: &egui::Context, a: &mut MailApp, n: usize) {
    for _ in 0..n {
        frame(ctx, a, vec![]);
    }
}

fn press(ctx: &egui::Context, a: &mut MailApp, k: Key, m: Modifiers) {
    frame(ctx, a, vec![key(k, m)]);
    frames(ctx, a, 3);
}

/// Every module's window opens the same form, and nothing is made by it.
#[test]
fn a_new_items_form_opens_from_any_module() {
    let (mut a, dir, ctx) = started("keys-new-items");
    for module in ["mail", "calendar", "people", "tasks", "notes"] {
        let form = |a: &MailApp| crate::tests::pim::calendar_clicks::form(a).map(|f| (f.uid.is_none(), f.inviting));
        for (k, inviting) in [(Key::A, false), (Key::Q, true)] {
            a.run("view.module", json!({"name": module}));
            press(&ctx, &mut a, k, SHIFTED);
            assert_eq!(form(&a), Some((true, inviting)), "{module}: {k:?}");
            a.ui.dialog = None;
            a.ui.event_windows.clear();
            frames(&ctx, &mut a, 2);
        }
        a.run("view.module", json!({"name": module}));
        press(&ctx, &mut a, Key::C, SHIFTED);
        assert!(matches!(a.ui.dialog, Some(Dialog::Contact(_))), "{module}: a contact");
        a.ui.dialog = None;
        press(&ctx, &mut a, Key::L, SHIFTED);
        assert!(matches!(a.ui.dialog, Some(Dialog::Group(_))), "{module}: a contact group");
        // A dialog open: the keys are its.
        press(&ctx, &mut a, Key::K, SHIFTED);
        assert!(a.ui.tasks.draft.is_none());
        a.ui.dialog = None;
        press(&ctx, &mut a, Key::K, SHIFTED);
        assert_eq!(a.session.module, Module::Tasks, "{module}: a task's form is with the tasks");
        assert!(a.ui.tasks.draft.is_some());
        a.ui.tasks.draft = None;
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Ctrl+Y: a folder found by its name, picked by the arrows, opened by Enter, from any module.
#[test]
fn a_folder_is_gone_to_by_its_name() {
    let (mut a, dir, ctx) = started("keys-go-to");
    a.run("view.module", json!({"name": "calendar"}));
    press(&ctx, &mut a, Key::Y, Modifiers::COMMAND);
    assert!(matches!(a.ui.dialog, Some(Dialog::GoToFolder(_))));
    let was = a.session.view.clone();
    frame(&ctx, &mut a, vec![Event::Text("sent".into())]);
    frames(&ctx, &mut a, 2);
    press(&ctx, &mut a, Key::Enter, Modifiers::NONE);
    assert!(a.ui.dialog.is_none());
    assert_ne!(a.session.view, was);
    assert_eq!(a.session.module, Module::Mail);
    assert_eq!(a.session.view_role(), Some(quatrelle_engine::model::FolderRole::Sent));
    // The arrows go from the folder shown; one that's found by nothing opens nothing.
    press(&ctx, &mut a, Key::Y, Modifiers::COMMAND);
    let sent = a.session.view.clone();
    press(&ctx, &mut a, Key::ArrowDown, Modifiers::NONE);
    press(&ctx, &mut a, Key::Enter, Modifiers::NONE);
    assert_ne!(a.session.view, sent, "the next folder");
    press(&ctx, &mut a, Key::Y, Modifiers::COMMAND);
    let shown = a.session.view.clone();
    frame(&ctx, &mut a, vec![Event::Text("no such folder".into())]);
    frames(&ctx, &mut a, 2);
    press(&ctx, &mut a, Key::Enter, Modifiers::NONE);
    assert_eq!(a.session.view, shown);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_inbox_the_outbox_the_search_and_the_flag() {
    let (mut a, dir, ctx) = started("keys-places");
    a.run("view.module", json!({"name": "people"}));
    press(&ctx, &mut a, Key::O, SHIFTED);
    assert_eq!((a.session.module, a.session.view.clone()), (Module::Mail, View::Outbox));
    a.run("view.module", json!({"name": "notes"}));
    press(&ctx, &mut a, Key::I, SHIFTED);
    assert_eq!(a.session.module, Module::Mail);
    assert_eq!(a.session.view_role(), Some(quatrelle_engine::model::FolderRole::Inbox));
    // Nothing selected: said, no window.
    a.run("list.selectNone", json!({}));
    a.session.notices.clear();
    press(&ctx, &mut a, Key::G, SHIFTED);
    assert!(a.ui.dialog.is_none());
    a.run("list.first", json!({}));
    let flagged = a.session.first_selected().unwrap().flags.flagged;
    press(&ctx, &mut a, Key::G, SHIFTED);
    assert!(matches!(a.ui.dialog, Some(Dialog::FollowUp(_))));
    assert_eq!(a.session.first_selected().unwrap().flags.flagged, flagged, "nothing flagged yet");
    a.ui.dialog = None;
    // In the Calendar, the messages selected in Mail aren't on screen: no flag for them.
    a.run("view.module", json!({"name": "calendar"}));
    press(&ctx, &mut a, Key::G, SHIFTED);
    assert!(a.ui.dialog.is_none());
    press(&ctx, &mut a, Key::F, SHIFTED);
    assert_eq!(a.session.module, Module::Mail);
    assert!(matches!(a.ui.search_drop, SearchDrop::Advanced(_)));
    frame(&ctx, &mut a, vec![Event::Text("budget".into())]);
    frames(&ctx, &mut a, 2);
    assert!(matches!(&a.ui.search_drop, SearchDrop::Advanced(f) if f.words == "budget"), "its first field has the keyboard: {:?}", a.ui.search_drop);
    let _ = std::fs::remove_dir_all(dir);
}

/// F11: Search people where it's drawn, else the address book.
#[test]
fn a_person_is_looked_for() {
    let (mut a, dir, ctx) = started("keys-person");
    press(&ctx, &mut a, Key::F11, Modifiers::NONE);
    assert!(ctx.text_edit_focused() && a.ui.dialog.is_none());
    frame(&ctx, &mut a, vec![Event::Text("zoe".into())]);
    frames(&ctx, &mut a, 2);
    assert_eq!(a.ui.contact_search, "zoe");
    a.ui.contact_search.clear();
    a.ui.ribbon_collapsed = true;
    frames(&ctx, &mut a, 3);
    press(&ctx, &mut a, Key::F11, Modifiers::NONE);
    assert!(matches!(a.ui.dialog, Some(Dialog::AddressBook(_))));
    let _ = std::fs::remove_dir_all(dir);
}

/// While a message is written: Ctrl+Y and Ctrl+Shift+L are its text's; the others open what they
/// open. In the search box, a letter is a letter.
#[test]
fn the_text_keeps_the_keys_it_uses() {
    let (mut a, dir, ctx) = started("keys-text");
    a.run("mail.new", json!({}));
    frames(&ctx, &mut a, 6);
    assert!(ctx.text_edit_focused());
    press(&ctx, &mut a, Key::Y, Modifiers::COMMAND);
    press(&ctx, &mut a, Key::L, SHIFTED);
    press(&ctx, &mut a, Key::G, SHIFTED);
    assert!(a.ui.dialog.is_none());
    press(&ctx, &mut a, Key::C, SHIFTED);
    assert!(matches!(a.ui.dialog, Some(Dialog::Contact(_))));
    a.ui.dialog = None;
    assert!(a.session.compose.is_some(), "the message is still there");
    a.run("compose.discard", json!({}));
    a.ui.focus_search = true;
    frames(&ctx, &mut a, 3);
    let view = a.session.view.clone();
    press(&ctx, &mut a, Key::Y, Modifiers::COMMAND);
    assert!(a.ui.dialog.is_none(), "Ctrl+Y is the box's");
    assert_eq!(a.session.view, view);
    let _ = std::fs::remove_dir_all(dir);
}

/// A key of the user's own comes first: theirs in place of the form, or with its params, and one
/// taken away does nothing.
#[test]
fn the_users_own_keys_come_before_the_forms() {
    let (mut a, dir, ctx) = started("keys-first");
    let reg = a.session.registry();
    let file = r#"{"Ctrl+Shift+C": "view.calendar", "Ctrl+Shift+I": null, "Ctrl+Y": {"command": "folder.unified", "params": {"role": "inbox"}}, "F6": "view.people", "Ctrl+J": "contact.create"}"#;
    a.ui.keymap = crate::app::keymap::from_text(file, &reg).0;
    a.run("folder.outbox", json!({}));
    press(&ctx, &mut a, Key::I, SHIFTED);
    assert_eq!(a.session.view, View::Outbox);
    press(&ctx, &mut a, Key::Y, Modifiers::COMMAND);
    assert!(a.ui.dialog.is_none() && matches!(a.session.view, View::Unified { .. }));
    press(&ctx, &mut a, Key::C, SHIFTED);
    assert!(a.ui.dialog.is_none());
    assert_eq!(a.session.module, Module::Calendar);
    press(&ctx, &mut a, Key::F6, Modifiers::NONE);
    assert_eq!(a.session.module, Module::People);
    press(&ctx, &mut a, Key::J, Modifiers::COMMAND);
    assert!(matches!(a.ui.dialog, Some(Dialog::Contact(_))), "a form by a key of one's own");
    // The list of keys says the same.
    let list = format!("{:?}", crate::dialogs::ShortcutList::new(&a.session, &a.ui.keymap));
    assert!(list.contains(&format!(r#"keys: "{CTRL}+J", does: "New contact", own: true"#)), "{list}");
    assert!(!list.contains(&format!(r#"keys: "{CTRL}+Shift+I""#)) && !list.contains(r#"keys: "F6", does: "Next pane""#));
    let _ = std::fs::remove_dir_all(dir);
}

/// The keys are listed as they're written on the keyboard, in the window's language; the list's
/// search has the keyboard as it opens.
#[test]
fn the_list_of_keys_speaks_the_language() {
    let (mut a, dir, ctx) = started("keys-named");
    a.ui.language = "fr".into();
    frames(&ctx, &mut a, 2);
    let list = crate::dialogs::ShortcutList::new(&a.session, &a.ui.keymap);
    let text = format!("{list:?}");
    let with_ctrl = ["Maj+L", "-"].map(|k| format!("{CTRL}+{k}"));
    for keys in ["Maj+Suppr", "Retour arrière", "Inser", "Alt+Haut", "Maj+Page suiv."].into_iter().chain(with_ctrl.iter().map(String::as_str)) {
        assert!(text.contains(&format!("{keys}\"")) || text.contains(&format!("{keys} /")), "{keys}: {text}");
    }
    assert!(!text.contains("Shift") && !text.contains("PageDown") && !text.contains("Escape"), "{text}");
    a.ui.dialog = Some(Dialog::Shortcuts(Box::new(list)));
    frames(&ctx, &mut a, 3);
    frame(&ctx, &mut a, vec![Event::Text("suppr".into())]);
    let shapes = frame_shapes(&ctx, &mut a, vec![], egui::vec2(1280.0, 800.0));
    assert!(text_at(&shapes, "Maj+Suppr").is_some() && text_at(&shapes, &format!("{CTRL}+R")).is_none(), "what's typed looks in it");
    a.ui.language = "en".into();
    frames(&ctx, &mut a, 2);
    let _ = std::fs::remove_dir_all(dir);
}

/// The live words a screen reader is told in a frame with `events`.
fn said(ctx: &egui::Context, a: &mut MailApp, events: Vec<Event>) -> Vec<String> {
    let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 800.0)));
    let mut out = ctx.run_ui(RawInput { screen_rect, events, ..Default::default() }, |ui| a.ui(ui));
    out.textures_delta.clear();
    let nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
    nodes.iter().filter(|(_, n)| n.live() == Some(egui::accesskit::Live::Polite)).filter_map(|(_, n)| n.label().map(str::to_string)).collect()
}

/// F6 goes round the panes, its name said; Shift+F6 goes back.
#[test]
fn f6_goes_round_the_panes_and_says_each() {
    let (mut a, dir) = app("keys-panes");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    a.run("view.todoBar", json!({"calendar": true, "people": false, "tasks": false}));
    for _ in 0..6 {
        said(&ctx, &mut a, vec![]);
    }
    let step = |a: &mut MailApp, m: Modifiers| {
        said(&ctx, a, vec![key(Key::F6, m)]);
        said(&ctx, a, vec![])
    };
    for pane in ["Reading pane", "To-Do bar", "Ribbon", "Folder pane", "Message list", "Reading pane"] {
        let now = step(&mut a, Modifiers::NONE);
        assert!(now.iter().any(|s| s == pane), "{pane} in {now:?}");
    }
    for pane in ["Message list", "Folder pane", "Ribbon", "To-Do bar"] {
        let now = step(&mut a, Modifiers::SHIFT);
        assert!(now.iter().any(|s| s == pane), "back to {pane} in {now:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// In the folder pane the arrows and Enter are the folders'; Delete there deletes no message; in
/// the reading pane they scroll it; back in the list they're the list's, as they are after a click.
#[test]
fn a_panes_plain_keys_are_its_own() {
    let (mut a, dir, ctx) = started("keys-pane-keys");
    press(&ctx, &mut a, Key::Home, Modifiers::NONE);
    let (focus, count) = (a.session.focus.clone(), a.session.list.len());
    press(&ctx, &mut a, Key::F6, Modifiers::SHIFT);
    let row = ctx.memory(|m| m.focused()).expect("the folder open has the keyboard");
    press(&ctx, &mut a, Key::ArrowDown, Modifiers::NONE);
    press(&ctx, &mut a, Key::Delete, Modifiers::NONE);
    press(&ctx, &mut a, Key::J, Modifiers::NONE);
    assert_eq!((a.session.focus.clone(), a.session.list.len()), (focus.clone(), count));
    assert!(a.ui.dialog.is_none());
    assert_ne!(ctx.memory(|m| m.focused()), Some(row), "the next folder");
    let view = a.session.view.clone();
    press(&ctx, &mut a, Key::Enter, Modifiers::NONE);
    assert_ne!(a.session.view, view, "Enter opens it");
    a.run("folder.inbox", json!({}));
    press(&ctx, &mut a, Key::F6, Modifiers::NONE);
    press(&ctx, &mut a, Key::Home, Modifiers::NONE);
    press(&ctx, &mut a, Key::ArrowDown, Modifiers::NONE);
    assert_eq!(a.session.focus.as_ref(), a.session.row_keys().get(1), "the list's again");
    let focus = a.session.focus.clone();
    press(&ctx, &mut a, Key::F6, Modifiers::NONE);
    press(&ctx, &mut a, Key::ArrowDown, Modifiers::NONE);
    press(&ctx, &mut a, Key::PageDown, Modifiers::NONE);
    assert_eq!(a.session.focus, focus, "the reading pane's");
    // A click anywhere: the window's keys are the list's, as ever.
    click_at(&ctx, &mut a, egui::pos2(640.0, 787.0), 1, egui::vec2(1280.0, 800.0));
    ctx.memory_mut(|m| m.stop_text_input());
    press(&ctx, &mut a, Key::ArrowDown, Modifiers::NONE);
    assert_ne!(a.session.focus, focus);
    let _ = std::fs::remove_dir_all(dir);
}

/// The window's own list of its keys, drawn; the browser keeps F6 and F11.
#[test]
fn the_shortcuts_are_listed_and_the_browser_keeps_two() {
    let (mut a, dir, ctx) = started("keys-list");
    a.ui.dialog = Some(Dialog::Shortcuts(Box::new(crate::dialogs::ShortcutList::new(&a.session, &a.ui.keymap))));
    let size = egui::vec2(1280.0, 800.0);
    assert!(settled_text_at(&ctx, &mut a, "Keyboard shortcuts", size).is_some());
    let shapes = frame_shapes(&ctx, &mut a, vec![], size);
    assert!(text_at(&shapes, "Ctrl+Y").is_some() || text_at(&shapes, "Close").is_some());
    press(&ctx, &mut a, Key::Escape, Modifiers::NONE);
    assert!(a.ui.dialog.is_none());
    assert!(!crate::browser_claims_key("F6", false, false, false, false) && !crate::browser_claims_key("F11", false, false, false, false));
    assert!(crate::browser_claims_key("F10", false, false, false, false));
    let _ = std::fs::remove_dir_all(dir);
}
