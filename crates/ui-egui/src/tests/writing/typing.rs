// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Typing: Alt+numpad character codes (issue #23), the keys Quatrelle keeps from the browser,
//! and Find and Replace in the text written (`typing/find.rs`); the spelling dialog
//! (`typing/spelling.rs`).

use super::*;

mod find;
mod mentions;
mod signatures;
mod spelling;
mod templates;
mod text_menu;

/// A frame whose input goes through the Alt codes first, as the app's windows' does.
fn alt_frame(ctx: &egui::Context, a: &mut MailApp, events: Vec<Event>) {
    let mut input =
        RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), events, ..Default::default() };
    crate::alt_codes(ctx, &mut input);
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
}

/// Alt held, the digits, Alt let go, and the character Windows types then, as the window library
/// hands it on (storytold/winit W36): `typed` (none for a code Windows drops).
fn code(digits: &str, typed: Option<&str>) -> Vec<Event> {
    let alt = Modifiers::ALT;
    let mut v = vec![Event::ModifiersChanged(alt)];
    for d in digits.chars() {
        let k = Key::from_name(&d.to_string()).unwrap();
        v.push(Event::Key { key: k, physical_key: Some(k), pressed: true, repeat: false, modifiers: alt });
        v.push(Event::Key { key: k, physical_key: Some(k), pressed: false, repeat: false, modifiers: alt });
    }
    v.push(Event::ModifiersChanged(Modifiers::NONE));
    v.extend(typed.map(|t| Event::Text(t.to_string())));
    v
}

/// In a message's text and its subject, as French typists type É, È and Ç (Alt+0201…): each
/// once, as Windows types it, the digits nothing of their own; a code another key interrupts
/// types nothing, and neither does Alt alone.
#[test]
fn alt_codes_type_their_characters() {
    let (mut a, dir) = app("alt-codes");
    let ctx = egui::Context::default();
    a.session.prefs.new_mail_window = false;
    frame(&ctx, &mut a, vec![]);
    a.run("mail.new", json!({}));
    frame(&ctx, &mut a, vec![]);
    let body = crate::rich_edit::body_id(a.session.compose.as_ref().unwrap());
    ctx.memory_mut(|m| m.request_focus(body));
    frame(&ctx, &mut a, vec![]);
    let mut events = Vec::new();
    for (c, typed) in [("0201", "É"), ("0200", "È"), ("0199", "Ç"), ("130", "é")] {
        events.extend(code(c, Some(typed)));
    }
    alt_frame(&ctx, &mut a, events);
    frame(&ctx, &mut a, vec![]);
    let body_text = |a: &MailApp| a.session.compose.as_ref().unwrap().body.clone();
    assert!(body_text(&a).contains("ÉÈÇé") && body_text(&a).matches('É').count() == 1, "{:?}", body_text(&a));
    // Interrupted (Alt+0 then Tab), or Alt alone: nothing.
    let mut cut = code("0201", None);
    cut.insert(3, Event::Key { key: Key::Tab, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::ALT });
    ctx.memory_mut(|m| m.request_focus(body));
    alt_frame(&ctx, &mut a, cut);
    alt_frame(&ctx, &mut a, vec![Event::ModifiersChanged(Modifiers::ALT), Event::ModifiersChanged(Modifiers::NONE)]);
    frame(&ctx, &mut a, vec![]);
    // (the Tab is the editor's; with the rest of the code dropped, as Windows drops it; typed
    // from the text's start, above the signature, #436)
    assert!(body_text(&a).starts_with("ÉÈÇé\t") && !body_text(&a).contains('╔'), "nothing more: {:?}", body_text(&a));
    // A code spread over two frames (Alt held across them).
    let both = code("0199", Some("Ç"));
    let (first, second) = both.split_at(4);
    ctx.memory_mut(|m| m.request_focus(body));
    alt_frame(&ctx, &mut a, first.to_vec());
    alt_frame(&ctx, &mut a, second.to_vec());
    frame(&ctx, &mut a, vec![]);
    assert!(body_text(&a).starts_with("ÉÈÇé\tÇ"), "{:?}", body_text(&a));
    let _ = std::fs::remove_dir_all(dir);
}

/// In the browser, the keys Quatrelle takes from it: Ctrl or ⌘ with a key that runs a command
/// (Ctrl+R replies; the browser reloaded the page), and a function key that does (F9); not one it
/// doesn't use, a key that types, copy, cut and paste, nor AltGr's Ctrl and Alt.
#[test]
fn in_the_browser_quatrelles_keys_are_its_own() {
    use crate::browser_claims_key as claims;
    assert!(claims("r", true, false, false, false), "Ctrl+R");
    assert!(claims("R", false, false, false, true), "⌘R");
    assert!(claims("R", true, false, true, false), "Ctrl+Shift+R");
    assert!(claims("F9", false, false, false, false), "F9");
    assert!(!claims("t", true, false, false, false), "Ctrl+T isn't Quatrelle's");
    assert!(!claims("F12", false, false, false, false), "F12 isn't");
    assert!(!claims("r", false, false, false, false), "typing r");
    for clipboard in ["c", "x", "v"] {
        assert!(!claims(clipboard, true, false, false, false), "Ctrl+{clipboard}");
    }
    assert!(!claims("v", true, false, true, false), "Ctrl+Shift+V: the browser's, it pastes the text alone (#464)");
    assert!(!claims("e", true, true, false, false), "AltGr+E types €");
    assert!(!claims("Unidentified", true, false, false, false));
    assert!(!claims("", true, false, false, false));
}

/// Issue #436: Tab from Subject put the cursor at the end of the text, under the signature in a
/// new message and under the quote in a reply, where egui's text box starts one it gains with
/// the keyboard. It's at the text's start, where the window puts it opening in the text, so
/// what's typed comes first.
#[test]
fn tab_from_the_subject_starts_at_the_texts_top() {
    const SIZE: egui::Vec2 = egui::vec2(1280.0, 900.0);
    for reply in [false, true] {
        let (mut a, dir) = app(if reply { "tab-to-text-reply" } else { "tab-to-text-new" });
        a.session.prefs.new_mail_window = false;
        let ctx = egui::Context::default();
        frame_sized(&ctx, &mut a, vec![], SIZE);
        if reply {
            a.run("folder.open", json!({"account": "sample", "folder": "INBOX"}));
            let k = a.session.list.first().map(|m| m.key.clone()).unwrap();
            a.run("list.open", json!({"key": k.to_id()}));
            a.run("mail.reply", json!({}));
        } else {
            a.run("mail.new", json!({}));
        }
        for _ in 0..3 {
            frame_sized(&ctx, &mut a, vec![], SIZE);
        }
        let before = a.session.compose.as_ref().expect("written").body.clone();
        assert!(!before.trim().is_empty(), "reply {reply}: a signature or a quote below: {before:?}");
        // The subject's box: the single-line input on the row of the form's "Subject" label.
        let label_at = text_at(&frame_shapes(&ctx, &mut a, vec![], SIZE), "Subject").unwrap_or_else(|| panic!("reply {reply}: the Subject label"));
        ctx.enable_accesskit();
        let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SIZE)), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| a.ui(ui));
        out.textures_delta.clear();
        let nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
        let r = nodes
            .iter()
            .filter(|(_, n)| n.role() == egui::accesskit::Role::TextInput)
            .find_map(|(_, n)| {
                let b = n.bounds()?;
                ((b.y0..=b.y1).contains(&(label_at.y as f64)) && b.x0 > label_at.x as f64).then_some(b)
            })
            .unwrap_or_else(|| panic!("reply {reply}: the subject's box"));
        let at = egui::pos2(((r.x0 + r.x1) / 2.0) as f32, ((r.y0 + r.y1) / 2.0) as f32);
        click_at(&ctx, &mut a, at, 1, SIZE);
        frame_sized(&ctx, &mut a, vec![key(Key::Tab, Modifiers::NONE)], SIZE);
        frame_sized(&ctx, &mut a, vec![], SIZE);
        frame_sized(&ctx, &mut a, vec![Event::Text("Hi Ana".into())], SIZE);
        frame_sized(&ctx, &mut a, vec![], SIZE);
        let c = a.session.compose.as_ref().expect("written");
        assert!(!c.subject.contains("Hi Ana"), "reply {reply}: typed in the text, not the subject: {:?}", c.subject);
        assert!(c.body.starts_with("Hi Ana"), "reply {reply}: at the text's top: {:?}", c.body);
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Issue #464: in the text being written, Ctrl+Shift+V pastes the clipboard's text alone — the
/// key taken out of the window's input (elsewhere it's Move to's), the paste asked of the
/// system, and the text box's own paste left as it is, as Keep text only.
#[test]
fn ctrl_shift_v_in_the_text_pastes_the_text_alone() {
    let (mut a, dir, ctx) = super::markdown::writing("plain-paste");
    // The window's input hook (apps/quatrelle's): Ctrl+Shift+V while the text's box has the keyboard.
    let mut raw = RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))),
        events: vec![key(Key::V, Modifiers::COMMAND | Modifiers::SHIFT)],
        ..Default::default()
    };
    crate::app::plain_paste_input(&ctx, &mut raw);
    assert!(raw.events.is_empty(), "the key taken out: not Move to's");
    // The system's paste comes in the window's input: the text alone goes in.
    frame(&ctx, &mut a, vec![Event::Paste("budget 2026".into())]);
    let c = super::markdown::compose(&a);
    assert!(c.body.contains("budget 2026"), "pasted: {:?}", c.body);
    assert!(a.ui.dialog.is_none(), "no Move to's dialog: {:?}", a.ui.dialog);
    let _ = std::fs::remove_dir_all(dir);
}
