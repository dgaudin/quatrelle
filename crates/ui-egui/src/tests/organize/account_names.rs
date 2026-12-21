// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! An account shown by a name of its own (upstream #450, Outlook's Account name).

use super::*;

const SIZE: egui::Vec2 = egui::vec2(1280.0, 800.0);

/// Whether the window shows exactly `what`, or a text starting so.
fn shows(ctx: &egui::Context, a: &mut MailApp, what: &str) -> bool {
    frame_shapes(ctx, a, vec![], SIZE).iter().any(|s| matches!(s, egui::Shape::Text(t) if t.galley.text().starts_with(what)))
}

/// Renamed from its menu in the folder pane, the account is shown there by that name, where its
/// address was, and in File › Info; named nothing, by its address again.
#[test]
fn the_folder_pane_shows_an_account_by_its_name() {
    let (mut a, dir) = app("rename-account");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    frame(&ctx, &mut a, vec![]);
    let at = settled_text_at(&ctx, &mut a, "riley@studio.example (sample)", SIZE).expect("shown by its address");
    let press = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Secondary, pressed, modifiers: Modifiers::NONE };
    frame(&ctx, &mut a, vec![Event::PointerMoved(at), press(true)]);
    frame(&ctx, &mut a, vec![press(false)]);
    frame(&ctx, &mut a, vec![]);
    let item = settled_text_at(&ctx, &mut a, "Rename account…", SIZE).expect("in its menu");
    click_at(&ctx, &mut a, item, 1, SIZE);
    frame(&ctx, &mut a, vec![]);
    assert!(shows(&ctx, &mut a, "Rename account"), "its box");
    // The box is ready for the name; Enter is OK.
    frame(&ctx, &mut a, vec![Event::Text("Band mail".into())]);
    frame(&ctx, &mut a, vec![key(Key::Enter, Modifiers::NONE)]);
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.dialog.is_none(), "renamed: {:?}", a.ui.dialog);
    assert!(shows(&ctx, &mut a, "Band mail") && !shows(&ctx, &mut a, "riley@studio.example (sample)"));
    a.act(crate::Action::Run("account.rename", json!({"account": "sample", "name": ""})));
    assert!(shows(&ctx, &mut a, "riley@studio.example (sample)") && !shows(&ctx, &mut a, "Band mail"));
    let _ = std::fs::remove_dir_all(dir);
}
