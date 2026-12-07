// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The interface's text size (the comment on issue #267): egui's zoom over every window, kept
//! with the preferences, its keys Quatrelle's (and said); windows keep their size and place on
//! the screen at any text size.

use super::*;
use crate::WindowPlace;

const SIZE: egui::Vec2 = egui::vec2(1280.0, 800.0);

/// The text size zooms every window, as chosen; Ctrl and +, − and 0 change it, kept, each saying
/// where it's left; egui's own keys, which kept nothing, are off.
#[test]
fn the_text_size_zooms_the_window_and_its_keys_keep_it() {
    let (mut a, _) = app("text-size-keys");
    let ctx = egui::Context::default();
    // The first frame loads the fonts alone.
    frame_sized(&ctx, &mut a, vec![], SIZE);
    frame_sized(&ctx, &mut a, vec![], SIZE);
    assert_eq!(ctx.zoom_factor(), 1.0);
    assert!(!ctx.options(|o| o.zoom_with_keyboard), "egui's own keys are off");
    a.run("view.textSize", json!({"percent": 150}));
    frame_sized(&ctx, &mut a, vec![], SIZE);
    frame_sized(&ctx, &mut a, vec![], SIZE);
    assert_eq!(ctx.zoom_factor(), 1.5);

    frame_sized(&ctx, &mut a, vec![key(Key::Plus, Modifiers::COMMAND)], SIZE);
    assert_eq!(a.session.prefs.text_size, 160);
    assert_eq!(a.session.notices.last().map(|n| n.text.as_str()), Some("Text size: 160%"), "the key says it");
    // egui zooms from the pass after it's set.
    frame_sized(&ctx, &mut a, vec![], SIZE);
    frame_sized(&ctx, &mut a, vec![], SIZE);
    assert_eq!(ctx.zoom_factor(), 1.6);
    frame_sized(&ctx, &mut a, vec![key(Key::Equals, Modifiers::COMMAND)], SIZE);
    assert_eq!(a.session.prefs.text_size, 170, "Ctrl and = (the plus key unshifted)");
    frame_sized(&ctx, &mut a, vec![key(Key::Minus, Modifiers::COMMAND)], SIZE);
    assert_eq!(a.session.prefs.text_size, 160);
    frame_sized(&ctx, &mut a, vec![key(Key::Num0, Modifiers::COMMAND)], SIZE);
    assert_eq!(a.session.prefs.text_size, 100);
    assert_eq!(a.session.notices.last().map(|n| n.text.as_str()), Some("Text size: 100%"));
    frame_sized(&ctx, &mut a, vec![], SIZE);
    frame_sized(&ctx, &mut a, vec![], SIZE);
    assert_eq!(ctx.zoom_factor(), 1.0);
}

/// File › Options › General's Text size shows the size kept, at whatever it is.
#[test]
fn the_text_size_is_shown_in_options() {
    let (mut a, _) = app("text-size-options");
    let ctx = egui::Context::default();
    a.act(crate::Action::Backstage(crate::backstage::Page::Options));
    frame_sized(&ctx, &mut a, vec![], SIZE);
    let shapes = frame_shapes(&ctx, &mut a, vec![], SIZE);
    assert!(text_at(&shapes, "Text size").is_some(), "the row");
    assert!(text_at(&shapes, "100%").is_some(), "the size shown");
    a.run("view.textSize", json!({"percent": 150}));
    let shapes = frame_shapes(&ctx, &mut a, vec![], SIZE);
    assert!(text_at(&shapes, "150%").is_some(), "the new size shown");
}

/// A window's place is kept in its monitor's own points: at 200 % it opens where and as large as
/// it was on the screen; a monitor is measured at the text size, so a window past its monitor at
/// 200 % (which at 100 % would seem on it) comes back; the size a window opens at and its least
/// stay as on the screen.
#[test]
fn windows_keep_their_size_and_place_on_the_screen_at_any_text_size() {
    let kept = WindowPlace { x: 200.0, y: 100.0, w: 1600.0, h: 1200.0, maximized: false, monitor: Some([1920.0, 1080.0]) };
    let at_200 = kept.at_zoom(2.0);
    assert_eq!(at_200, WindowPlace { x: 100.0, y: 50.0, w: 800.0, h: 600.0, maximized: false, monitor: Some([960.0, 540.0]) });
    assert_eq!(at_200.at_zoom(0.5), kept, "and back");
    assert_eq!(kept.at_zoom(f32::NAN), kept, "a zoom that makes no sense is the interface's own");
    let b = kept.apply(crate::os_windows::os_window(), 2.0);
    assert_eq!((b.position, b.inner_size), (Some(egui::pos2(100.0, 50.0)), Some(egui::vec2(800.0, 600.0))));

    // The monitor as egui reports it at 200 % (own points 1920×1080): the same monitor, no rescue.
    let info = |monitor: egui::Vec2| egui::ViewportInfo { monitor_size: Some(monitor), ..Default::default() };
    assert_eq!(kept.rescue(&info(egui::vec2(960.0, 540.0)), 2.0), None, "its monitor");
    // The monitor went (a smaller one now, 800×600 own points): brought back, centred.
    assert_eq!(kept.rescue(&info(egui::vec2(400.0, 300.0)), 2.0), Some(egui::pos2(0.0, 0.0)), "its monitor went");
    // The taskbar is the screen's: at 200 % its 48 pixels are 24 of the window's points.
    let mut big = egui::ViewportInfo {
        monitor_size: Some(egui::vec2(960.0, 540.0)),
        inner_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 600.0))),
        outer_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 620.0))),
        ..Default::default()
    };
    assert!(WindowPlace::fit(&big, false, 2.0).is_some(), "too big at 200 %");
    big.monitor_size = Some(egui::vec2(2000.0, 1200.0));
    assert_eq!(WindowPlace::fit(&big, false, 2.0), None, "fits on a big screen at 200 %");
    assert_eq!(crate::app::at_zoom([520.0, 420.0], 2.0), [260.0, 210.0]);
    assert_eq!(crate::app::at_zoom([520.0, 420.0], 0.0), [520.0, 420.0]);
}

/// The window's zoom is Quatrelle's own Text size over the system's text size (#306), kept within
/// what the window can be laid out at.
#[test]
fn the_system_text_size_scales_the_window_too() {
    assert_eq!(crate::app::frame_zoom(100, 1.0), 1.0);
    assert_eq!(crate::app::frame_zoom(100, 1.5), 1.5, "the system's 150 %");
    assert_eq!(crate::app::frame_zoom(120, 1.25), 1.5, "both together");
    assert_eq!(crate::app::frame_zoom(200, 3.0), 4.0, "6 would be too much to lay out");
    assert_eq!(crate::app::frame_zoom(50, 0.5), 0.5, "kept within 0.5 to 4");
}

/// One notch of a mouse wheel scrolls a pane three rows, as the desktop's lists do (#392):
/// egui's own 40 points, a row and a half, made a long folder list slow to get through. A
/// touchpad scrolls as before (it gives points, not notches).
#[test]
fn a_wheel_notch_scrolls_three_rows() {
    let (mut a, _) = app("wheel-notch");
    let ctx = egui::Context::default();
    // The first frame installs the fonts and draws nothing.
    for _ in 0..2 {
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    // A Mac keeps egui's own: its wheel's lines are a few points each.
    let want = if cfg!(target_os = "macos") { egui::InputOptions::default().line_scroll_speed } else { crate::app::WHEEL_NOTCH };
    assert_eq!(ctx.options(|o| o.input_options.line_scroll_speed), want);
}
