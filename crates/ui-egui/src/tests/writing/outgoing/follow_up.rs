// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! UI tests: Follow up on the ribbon of a message being written (adapted from upstream d2f0df6),
//! as Outlook's Follow Up in a message window: a day picked flags it, the button says when it's
//! due; Custom… and Add Reminder… open the small window for its day and reminder; Clear flag
//! takes it off.

use super::markdown::{compose, writing};
use super::*;

/// Wide enough for the whole Message tab of the message written beside the list.
const SIZE: egui::Vec2 = egui::vec2(2600.0, 900.0);

/// Where `label` is drawn on top, once things stay put.
fn at(ctx: &egui::Context, a: &mut MailApp, label: &str) -> egui::Pos2 {
    settled_text_at(ctx, a, label, SIZE).unwrap_or_else(|| panic!("{label} is drawn"))
}

#[test]
fn a_message_being_written_is_flagged_from_its_ribbon() {
    let (mut a, dir, ctx) = writing("follow-up-ribbon");
    let today = quatrelle_engine::model::dates::today(&a.session.clock);
    let button = at(&ctx, &mut a, "Follow up");
    click_at(&ctx, &mut a, button, 1, SIZE);
    let tomorrow = at(&ctx, &mut a, "Tomorrow");
    click_at(&ctx, &mut a, tomorrow, 1, SIZE);
    let f = compose(&a).follow_up.expect("flagged");
    assert_eq!((f.due, f.reminder), (Some(today + 1), None));
    let day = crate::i18n::date(&quatrelle_engine::model::dates::day_label(today + 1));
    let label = format!("Follow up · Due {day}");
    let button = at(&ctx, &mut a, &label);

    // Custom…: the small window for its day and reminder, over the message, its title and start
    // left out; what it says goes to the message.
    click_at(&ctx, &mut a, button, 1, SIZE);
    let custom = at(&ctx, &mut a, "Custom…");
    click_at(&ctx, &mut a, custom, 1, SIZE);
    for _ in 0..4 {
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    let shapes = frame_shapes(&ctx, &mut a, vec![], SIZE);
    assert!(text_at(&shapes, "Due date").is_some(), "the form is shown");
    assert!(text_at(&shapes, "Start date").is_none() && text_at(&shapes, "Title").is_none(), "a message's day and reminder alone");
    let form = crate::dialogs::FollowUpForm::for_compose(&compose(&a), &a.session.clock, true);
    assert!(crate::Dialog::FollowUp(Box::new(form.clone())).for_compose(), "shown with the message");
    let mut form = form;
    form.due = quatrelle_engine::model::dates::day_string(today + 3);
    form.remind = true;
    form.remind_day = quatrelle_engine::model::dates::day_string(today + 2);
    form.remind_time = "09:30".into();
    assert_eq!(form.check(), None);
    let (id, params) = form.command();
    a.run(id, params);
    let f = compose(&a).follow_up.expect("still flagged");
    assert_eq!(f.due, Some(today + 3));
    assert_eq!(f.reminder, Some(a.session.clock.utc((today + 2) * 86_400 + 9 * 3600 + 30 * 60)));

    // Clear flag: taken off.
    let day = crate::i18n::date(&quatrelle_engine::model::dates::day_label(today + 3));
    let button = at(&ctx, &mut a, &format!("Follow up · Due {day}"));
    a.ui.dialog = None;
    click_at(&ctx, &mut a, button, 1, SIZE);
    let clear = at(&ctx, &mut a, "Clear flag");
    click_at(&ctx, &mut a, clear, 1, SIZE);
    assert_eq!(compose(&a).follow_up, None);
    let _ = std::fs::remove_dir_all(dir);
}
