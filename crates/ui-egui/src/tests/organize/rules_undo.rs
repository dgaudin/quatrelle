// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! UI tests: in the Rules dialog, a deleted rule comes back by Undo, and each rule moves up
//! and down the list (they run in its order).

use super::*;
/// Rules: one deleted goes at once and Undo, over the list, puts it back where it was; one moved
/// down changes places with the next (rules run in the list's order; a local rule couldn't be
/// moved before).
#[test]
fn rules_deleted_come_back_by_undo_and_move_up_down() {
    let (mut a, dir) = app("rules-undo");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    frame_sized(&ctx, &mut a, vec![], SIZE);
    let rule = |name: &str| json!({"name": name, "conditions": [{"if": "from", "value": name}], "actions": [{"do": "markRead"}]});
    for name in ["First", "Second", "Third"] {
        a.run("rules.add", json!({"rule": rule(name)}));
    }
    let names = |a: &MailApp| a.session.rules.iter().map(|r| r.name.clone()).collect::<Vec<_>>();
    a.ui.dialog = Some(Dialog::Rules);
    frame_sized(&ctx, &mut a, vec![], SIZE);
    // The nth enabled button named `label`, top to bottom, as a screen reader names it.
    let nth_button = |ctx: &egui::Context, a: &mut MailApp, label: &str, n: usize| {
        let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SIZE)), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| a.ui(ui));
        out.textures_delta.clear();
        let mut at: Vec<egui::Pos2> = out
            .platform_output
            .accesskit_update
            .expect("AccessKit is on")
            .nodes
            .iter()
            .filter(|(_, x)| x.role() == egui::accesskit::Role::Button && !x.is_disabled() && x.label().or(x.value()).is_some_and(|l| l == label))
            .filter_map(|(_, x)| x.bounds().map(|b| egui::pos2((b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0)))
            .collect();
        at.sort_by(|p, q| p.y.total_cmp(&q.y));
        at[n]
    };
    let at = nth_button(&ctx, &mut a, "Delete", 1);
    click_at(&ctx, &mut a, at, 1, SIZE);
    frame_sized(&ctx, &mut a, vec![], SIZE);
    assert_eq!(names(&a), ["First", "Third"], "deleted at once");
    let shapes = frame_shapes(&ctx, &mut a, vec![], SIZE);
    let drawn: Vec<String> =
        shapes.iter().filter_map(|s| if let egui::Shape::Text(t) = s { Some(t.galley.text().to_string()) } else { None }).collect();
    assert!(drawn.iter().any(|d| d.contains("“Second” deleted.")), "named over the list: {drawn:?}");
    let undo = settled_text_at(&ctx, &mut a, "Undo", SIZE).expect("the Undo link");
    click_at(&ctx, &mut a, undo, 1, SIZE);
    frame_sized(&ctx, &mut a, vec![], SIZE);
    assert_eq!(names(&a), ["First", "Second", "Third"], "back where it was");
    let at = nth_button(&ctx, &mut a, "Move down", 0);
    click_at(&ctx, &mut a, at, 1, SIZE);
    frame_sized(&ctx, &mut a, vec![], SIZE);
    assert_eq!(names(&a), ["Second", "First", "Third"], "the first moved down one");
    let _ = std::fs::remove_dir_all(dir);
}
