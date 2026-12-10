// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: File › Options › Mail's Read receipts card turns an account's read receipts on, its
//! switch named by the account's address under the card's words, and a new message from it then
//! asks for one (issue #418).

use super::*;
use egui::accesskit::{Role, Toggled};

const SIZE: egui::Vec2 = egui::vec2(1280.0, 5000.0);

/// The account's switch on the Options page, drawn `size`, as a screen reader is told of it:
/// where it is, and whether it's on.
fn switch(ctx: &egui::Context, a: &mut MailApp, email: &str) -> Option<(egui::Pos2, bool)> {
    ctx.enable_accesskit();
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SIZE)), ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    let nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
    let (_, n) = nodes.iter().find(|(_, n)| n.role() == Role::CheckBox && n.label() == Some(email))?;
    let r = n.bounds()?;
    Some((egui::pos2(((r.x0 + r.x1) / 2.0) as f32, ((r.y0 + r.y1) / 2.0) as f32), n.toggled() == Some(Toggled::True)))
}

/// Whether some text drawn once the page has settled says `part`.
fn drawn(ctx: &egui::Context, a: &mut MailApp, part: &str) -> bool {
    let mut seen = false;
    for _ in 0..10 {
        seen = frame_shapes(ctx, a, vec![], SIZE).iter().any(|s| matches!(s, egui::Shape::Text(t) if t.galley.text().contains(part)));
        if seen {
            return true;
        }
    }
    seen
}

/// File › Options › Mail: the Read receipts card, its words under its heading, a switch named by
/// the account's address, off at first; a click turns it on, and a new message from the account
/// then asks for a read receipt.
#[test]
fn an_account_asks_for_read_receipts_from_options() {
    let (mut a, dir) = app("options-receipts");
    let ctx = egui::Context::default();
    crate::tests::open_at(&mut a, crate::backstage::Page::Options, "mail");
    let email = a.session.accounts[0].config.email.clone();
    assert!(drawn(&ctx, &mut a, "Read receipts"), "the Read receipts card");
    assert!(drawn(&ctx, &mut a, "ask for a read receipt. You can turn it off"), "its words");
    let (at, on) = switch(&ctx, &mut a, &email).expect("the account's switch");
    assert!(!on && !a.session.accounts[0].config.read_receipt, "off at first");
    click_at(&ctx, &mut a, at, 1, SIZE);
    assert!(a.session.accounts[0].config.read_receipt, "turned on");
    assert_eq!(switch(&ctx, &mut a, &email).map(|s| s.1), Some(true), "the switch says on");
    a.act(crate::Action::Run("mail.new", json!({})));
    assert!(a.session.compose.as_ref().is_some_and(|c| c.read_receipt), "a new message asks for one");
    let _ = std::fs::remove_dir_all(dir);
}
