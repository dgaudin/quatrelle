// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! UI tests: Next free time in the Scheduling Assistant (upstream issue #277).

use super::*;

/// The form's start and end, as typed.
fn times(a: &MailApp) -> (String, String, String) {
    match a.ui.event_windows.first() {
        Some((_, f)) => (f.date.clone(), f.start.clone(), f.end.clone()),
        None => panic!("no event window"),
    }
}

/// Next free time moves the meeting to the next time its guest and the user are both free,
/// past the user's own appointment, as long as it was; pressed again, to the next one after.
#[test]
fn next_free_time_moves_the_meeting_past_whoever_is_taken() {
    let (mut a, dir) = app("next-free");
    let ctx = egui::Context::default();
    let size = egui::vec2(1280.0, 900.0);
    frame_sized(&ctx, &mut a, vec![], size);
    let day = quatrelle_engine::model::dates::day_string(NOW.div_euclid(86_400));
    // Wednesday 14:00 to 15:00, the user taken from 14:30 to 15:30.
    a.run("event.create", json!({"summary": "Mix notes", "start": format!("{day}T14:30"), "end": format!("{day}T15:30")}));
    let start = NOW + 2 * 3600;
    let mut d = Dialog::new_event(&a.session, Some(start));
    if let Dialog::Event(f) = &mut d {
        f.summary = "Foley review".into();
        f.guests = "Zoe Park <zoe@studio.example>".into();
        f.end = "15:00".into();
        f.scheduling = true;
    }
    a.ui.dialog = Some(d);
    let at = settled_text_at(&ctx, &mut a, crate::i18n::t("Next free time"), size).expect("Next free time is offered");
    click_at(&ctx, &mut a, at, 1, size);
    for _ in 0..3 {
        frame_sized(&ctx, &mut a, vec![], size);
    }
    let guests = ["zoe@studio.example".to_string()];
    let expected = match a.session.next_free_time("sample", &guests, start + 1, 3600, None) {
        quatrelle_engine::NextFree::At(t) => t,
        other => panic!("{other:?}"),
    };
    assert!(expected >= NOW + 3 * 3600 + 1800 && expected % 1800 == 0, "past the user's appointment, on the half hour: {expected}");
    let hm = |t: i64| format!("{:02}:{:02}", t.div_euclid(3600).rem_euclid(24), t.div_euclid(60).rem_euclid(60));
    let (date, s0, e0) = times(&a);
    assert_eq!((date, s0, e0), (quatrelle_engine::model::dates::day_string(expected.div_euclid(86_400)), hm(expected), hm(expected + 3600)));
    // Again: the next time after that one.
    let at = settled_text_at(&ctx, &mut a, crate::i18n::t("Next free time"), size).expect("still offered");
    click_at(&ctx, &mut a, at, 1, size);
    for _ in 0..3 {
        frame_sized(&ctx, &mut a, vec![], size);
    }
    let (_, s1, _) = times(&a);
    let again = match a.session.next_free_time("sample", &guests, expected + 1, 3600, None) {
        quatrelle_engine::NextFree::At(t) => t,
        other => panic!("{other:?}"),
    };
    assert!(again > expected);
    assert_eq!(s1, hm(again));
    let _ = std::fs::remove_dir_all(dir);
}
