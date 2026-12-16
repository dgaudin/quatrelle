// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the Reminders window's buttons, clear of each other in every language, and a
//! minute away said in the singular (upstream issue #239).

use super::*;

/// Every text drawn, with where it was drawn.
fn drawn(shapes: &[egui::Shape]) -> Vec<(String, egui::Rect)> {
    shapes
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) => Some((t.galley.text().to_string(), t.galley.rect.translate(t.pos.to_vec2()))),
            _ => None,
        })
        .collect()
}

/// In German, Dismiss All was drawn over Join meeting (upstream issue #239: the buttons wider
/// than the window had room for on one line); and one minute off read "In 1 Minuten". Join
/// meeting has a line of its own, the others wrap, none drawn over another, in every language;
/// one minute away is said in the singular.
#[test]
fn a_reminders_buttons_stand_clear_and_say_one_minute() {
    let (mut a, dir) = app("reminder-buttons");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    let day = quatrelle_engine::model::dates::day_string(NOW.div_euclid(86_400));
    let at = |s: i64| format!("{day}T{:02}:{:02}", s.div_euclid(3600).rem_euclid(24), s.div_euclid(60).rem_euclid(60));
    let link = "https://meet.jit.si/studio-stand-up";
    a.run("event.create", json!({"summary": "Stand-up", "start": at(NOW + 90), "reminder": 15, "location": link}));
    let size = egui::vec2(1280.0, 800.0);
    for lang in crate::i18n::Lang::all() {
        crate::i18n::set_current(lang);
        let mut shown = Vec::new();
        for _ in 0..3 {
            shown = drawn(&frame_shapes(&ctx, &mut a, vec![], size));
        }
        let rect = |what: &str| shown.iter().rev().find(|(text, _)| text == crate::i18n::t(what)).map(|(_, r)| *r);
        let buttons: Vec<egui::Rect> = ["Join meeting", "Dismiss All", "Open Item", "Dismiss"].iter().filter_map(|b| rect(b)).collect();
        assert_eq!(buttons.len(), 4, "{}: every button drawn", lang.code());
        for (i, x) in buttons.iter().enumerate() {
            for y in buttons.iter().skip(i + 1) {
                assert!(!x.intersects(*y), "{}: {x:?} over {y:?}", lang.code());
            }
        }
        // Join meeting above the others.
        assert!(buttons.iter().skip(1).all(|b| b.min.y > buttons[0].max.y), "{}: {buttons:?}", lang.code());
        let one = crate::i18n::t("In 1 minute");
        assert!(shown.iter().any(|(text, _)| text.contains(one)), "{}: one minute, in the singular", lang.code());
    }
    crate::i18n::set_current(crate::i18n::Lang::EN);
    // The singulars, and the plurals past them.
    let due = |minutes: i64| quatrelle_engine::DueReminder {
        key: String::new(),
        account: String::new(),
        uid: String::new(),
        occurrence: 0,
        summary: String::new(),
        location: String::new(),
        start: NOW + minutes * 60,
        end: NOW + minutes * 60 + 1800,
        all_day: false,
        due: NOW,
        task: false,
        message: None,
        chat: None,
    };
    let said: Vec<String> = [1, 2, 60, 120, 1440, 2880].iter().map(|m| crate::reminders::due_in(&due(*m), NOW)).collect();
    assert_eq!(said, ["In 1 minute", "In 2 minutes", "In 1 hour", "In 2 hours", "In 1 day", "In 2 days"]);
    let _ = std::fs::remove_dir_all(dir);
}
