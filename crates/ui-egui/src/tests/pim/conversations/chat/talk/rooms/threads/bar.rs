// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the bar of a conversation that has threads, however wide: the name isn't cut short by
//! their button, nothing is drawn over anything, and what has no room is in ⋯. The column keeps the
//! width the user gave it, and leaves the messages theirs.

use quatrelle_engine::model::pim::talk::TalkPerson;

use super::*;

/// `r1` with all its buttons: people, what was shared, its bell, in a call or not.
fn full(name: &str, title: &str, marks: bool) -> (MailApp, std::path::PathBuf) {
    let (mut a, dir, _) = threaded(name, true, true);
    let caps = NextcloudCaps { talk: true, chat: true, threads: true, shared_items: true, notification_levels: true, ..Default::default() };
    a.session.apply(MailEvent::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    let kind = if marks { ChatKind::Public } else { ChatKind::Group };
    rooms(&mut a, "sample", vec![TalkRoom { kind, call: marks, ..room("r1", title, 300) }], vec![]);
    let people = vec![TalkPerson { who: bob(), status: None }; 12];
    a.session.talk_chats.people = Some((r1(), people));
    a.session.talk_chats.people_count = 12;
    (a, dir)
}

/// The controls and texts of the bar, from left to right, by what a screen reader is told.
fn bar(ctx: &egui::Context, a: &mut MailApp, wide: f32) -> Vec<(String, egui::Rect)> {
    seen(ctx, a, wide);
    let size = egui::vec2(wide, SIZE.1 as f32);
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    let nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
    let rect = |b: egui::accesskit::Rect| egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32));
    let all: Vec<(String, egui::Rect)> = nodes.iter().filter_map(|(_, n)| Some((n.label().or(n.value())?.to_string(), rect(n.bounds()?)))).collect();
    let line = all.iter().filter(|(l, r)| l == "Join the call" && r.top() > 170.0).map(|(_, r)| r.y_range()).next().expect("the bar");
    let mut there: Vec<_> =
        all.into_iter().filter(|(l, r)| !l.is_empty() && line.contains(r.center().y) && r.left() > 300.0 && r.height() < 40.0).collect();
    there.sort_by(|x, y| x.1.left().total_cmp(&y.1.left()));
    there
}

/// At every width, with a thread beside the conversation or not, the name keeps enough of itself to be
/// read and nothing overlaps; the call, the threads and the rest are always within reach.
#[test]
fn the_threads_button_never_cuts_the_name_short() {
    const NAME: &str = "Budget of the year 2027";
    for marks in [false, true] {
        let (mut a, dir) = full(&format!("talk-threads-bar-{marks}"), NAME, marks);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        for beside_it in [false, true] {
            if beside_it {
                beside(&mut a);
            }
            for wide in [1100.0, 1200.0, 1280.0, 1440.0, 1600.0, 1920.0, 2560.0] {
                let there = bar(&ctx, &mut a, wide);
                let edge = there.iter().find(|(l, _)| l == "Follow this thread").map_or(wide, |(_, r)| r.left() - 200.0);
                let ours: Vec<_> = there.iter().filter(|(_, r)| r.right() < edge).collect();
                let of = |l: &str| ours.iter().find(|(x, _)| x.starts_with(l)).map(|(_, r)| *r);
                let name = of(NAME).unwrap_or_else(|| panic!("{wide} {marks} {beside_it}: {ours:?}"));
                assert!(name.width() >= if marks { 60.0 } else { 119.0 }, "{wide} {marks} {beside_it}: {name:?}");
                for pair in ours.windows(2) {
                    let [(l, x), (m, y)] = pair else { continue };
                    assert!(
                        x.right() <= y.left() + 1.0 || x.contains_rect(*y) || y.contains_rect(*x),
                        "{wide} {marks} {beside_it}: {l:?} {x:?} over {m:?} {y:?}"
                    );
                }
                assert!(of("Threads").is_some() && of("Join the call").is_some(), "{ours:?}");
                assert!(of("More actions").is_some() || (of("Participants: 12").is_some() && of("Files and links").is_some()), "{ours:?}");
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// What the bar has no room for is in ⋯: the people, the link, and the conversation's own menu.
#[test]
fn what_the_bar_has_no_room_for_is_a_menu() {
    let (mut a, dir) = full("talk-threads-bar-more", "Agenda", false);
    beside(&mut a);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let wide = 1120.0;
    let more = bar(&ctx, &mut a, wide).into_iter().find(|(l, _)| l == "More actions").expect("⋯").1.center();
    click_at(&ctx, &mut a, more, 1, egui::vec2(wide, SIZE.1 as f32));
    let menu = panes(&ctx, &mut a, wide);
    for wanted in ["Participants: 12", "Send the link by mail", "Notifications", "Files and links", "Copy the link"] {
        assert_eq!(where_is(&menu, wanted).len(), 1, "{wanted:?} in {menu:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// The column is as wide as it was made, a small window or another conversation in between; it never
/// takes more than its half of the narrowest pane.
#[test]
fn the_column_keeps_its_width() {
    let (mut a, dir, _) = threaded("talk-threads-width", true, true);
    beside(&mut a);
    let ctx = egui::Context::default();
    let wide = |ctx: &egui::Context, a: &mut MailApp, window: f32| {
        let title = where_is(&panes(ctx, a, window), "in Agenda")[0];
        window - title.left() + 16.0
    };
    let first = wide(&ctx, &mut a, 1700.0);
    assert!((first - 380.0).abs() < 4.0, "{first}");
    // Its edge dragged.
    let (x, y, size) = (1700.0 - first, 500.0, egui::vec2(1700.0, SIZE.1 as f32));
    let press =
        |x: f32, pressed| Event::PointerButton { pos: egui::pos2(x, y), button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    for events in [
        vec![Event::PointerMoved(egui::pos2(x, y))],
        vec![press(x, true)],
        vec![Event::PointerMoved(egui::pos2(x - 60.0, y))],
        vec![Event::PointerMoved(egui::pos2(x - 120.0, y))],
        vec![press(x - 120.0, false)],
        vec![],
    ] {
        frame_shapes(&ctx, &mut a, events, size);
    }
    let made = wide(&ctx, &mut a, 1700.0);
    assert!((made - 500.0).abs() < 8.0, "{made}");
    // Squeezed: the messages keep their own.
    let squeezed = wide(&ctx, &mut a, 1100.0);
    assert!(squeezed < made - 20.0 && squeezed >= 320.0, "{squeezed}");
    assert_eq!(where_is(&panes(&ctx, &mut a, 1100.0), "Good morning").len(), 1);
    assert!((wide(&ctx, &mut a, 1700.0) - made).abs() < 2.0);
    a.session.talk_chats.thread = None;
    panes(&ctx, &mut a, 1700.0);
    beside(&mut a);
    assert!((wide(&ctx, &mut a, 1700.0) - made).abs() < 2.0);
    // Alone, the engine is told that the conversation isn't seen.
    let alone = |ctx: &egui::Context, a: &mut MailApp, window: f32| {
        panes(ctx, a, window);
        a.logic(ctx);
        a.session.talk_chats.thread.as_ref().map(|t| t.alone)
    };
    assert_eq!((alone(&ctx, &mut a, 900.0), alone(&ctx, &mut a, 1700.0)), (Some(true), Some(false)));
    let _ = std::fs::remove_dir_all(dir);
}
