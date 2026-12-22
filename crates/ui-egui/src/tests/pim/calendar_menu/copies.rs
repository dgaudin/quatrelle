// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: a meeting in the user's calendar and in a colleague's opened here (one UID). What
//! the user does from the colleague's calendar, in the grid or in the window it opens, names
//! that calendar: the colleague's copy changes (or the command is refused, the calendar
//! read-only), never the user's own, as Outlook acts on the item clicked.

use quatrelle_engine::model::pim::{CalendarInfo, LOCAL, StoredEvent, shared_calendar_id};

use super::*;

/// The sample's Day view with Lunch with Jun in Ana's calendar as well (`read_only` or not, a
/// calendar the user opened, ticked): her copy of it, as the grid shows it.
fn with_anas_copy(name: &str, read_only: bool) -> (MailApp, std::path::PathBuf, egui::Context, AgendaItem, String) {
    let (mut a, dir, ctx) = day_view(name, 0);
    let lunch = shown(&a, "Lunch with Jun");
    let theirs = shared_calendar_id("ana@example.com");
    let p = a.session.pim_mut("sample");
    p.calendars.push(CalendarInfo { id: theirs.clone(), name: "Ana".into(), read_only, ..Default::default() });
    let mine = p.events.iter().find(|e| e.event.uid == lunch.uid).cloned().expect("the user's lunch");
    p.events.push(StoredEvent { calendar: theirs.clone(), ..mine });
    a.session.pim_revision += 1;
    for _ in 0..5 {
        frame(&ctx, &mut a, vec![]);
    }
    let (d0, d1) = a.session.cal_days();
    let items = a.session.agenda(a.session.local_midnight(d0), a.session.local_midnight(d1));
    let hers = items.into_iter().find(|i| i.uid == lunch.uid && i.calendar == theirs).expect("Ana's copy shown");
    (a, dir, ctx, hers, theirs)
}

/// The copy of the lunch in `calendar`.
fn copy_in(a: &MailApp, calendar: &str, uid: &str) -> Option<StoredEvent> {
    a.session.pim["sample"].events.iter().find(|e| e.calendar == calendar && e.event.uid == uid).cloned()
}

/// From Ana's calendar, one the user may change: Private, then Delete, change her copy alone.
#[test]
fn the_menu_on_a_colleagues_copy_changes_hers_alone() {
    let (mut a, dir, ctx, hers, theirs) = with_anas_copy("copies-menu", false);
    let menu = right_click(&ctx, &mut a, &hers);
    assert!(menu.iter().any(|t| t == "Private"), "{menu:?}");
    choose(&ctx, &mut a, &["Private"]);
    assert_eq!(copy_in(&a, &theirs, &hers.uid).map(|e| e.event.private), Some(false), "hers no longer private");
    assert_eq!(copy_in(&a, LOCAL, &hers.uid).map(|e| e.event.private), Some(true), "the user's own unchanged");
    for _ in 0..5 {
        frame(&ctx, &mut a, vec![]);
    }
    right_click(&ctx, &mut a, &hers);
    choose(&ctx, &mut a, &["Delete"]);
    assert_eq!(copy_in(&a, &theirs, &hers.uid), None, "hers deleted");
    assert!(copy_in(&a, LOCAL, &hers.uid).is_some(), "the user's own stays");
    let _ = std::fs::remove_dir_all(dir);
}

/// Opened from Ana's calendar, the window is her copy's, and its commands name her calendar:
/// one the user may only read opens read-only, though the user has the meeting too.
#[test]
fn the_window_opened_from_a_colleagues_calendar_is_her_copys() {
    for read_only in [false, true] {
        let (mut a, dir, ctx, hers, theirs) = with_anas_copy(&format!("copies-window-{read_only}"), read_only);
        a.session.pim_mut("sample").events.iter_mut().filter(|e| e.calendar == theirs).for_each(|e| e.event.location = "Ana's office".into());
        let menu = right_click(&ctx, &mut a, &hers);
        assert!(menu.iter().any(|t| t == "Open"), "{menu:?}");
        choose(&ctx, &mut a, &["Open"]);
        let f = super::super::calendar_clicks::form(&a).expect("its window");
        assert_eq!((f.location.as_str(), f.read_only), ("Ana's office", read_only), "her copy");
        let p = f.params();
        assert_eq!((p["calendar"].as_str(), p["account"].as_str()), (Some(theirs.as_str()), Some("sample")), "{p}");
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Ana's copy dragged an hour down, in a calendar the user may change: hers moves, the user's
/// own stays where it was.
#[test]
fn a_colleagues_copy_dragged_moves_hers_alone() {
    let (mut a, dir, ctx, hers, theirs) = with_anas_copy("copies-drag", false);
    let from = ctx.read_response(chip_id(&hers)).map(|r| r.rect.center()).expect("her chip is drawn");
    let to = from + egui::vec2(0.0, crate::calendar::HOUR);
    let press = |pos, pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    frame(&ctx, &mut a, vec![Event::PointerMoved(from)]);
    frame(&ctx, &mut a, vec![press(from, true)]);
    frame(&ctx, &mut a, vec![Event::PointerMoved(from + egui::vec2(0.0, 14.0))]);
    frame(&ctx, &mut a, vec![Event::PointerMoved(to)]);
    frame(&ctx, &mut a, vec![press(to, false)]);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(copy_in(&a, &theirs, &hers.uid).map(|e| e.event.start), Some(hers.start + 3600), "hers moved");
    assert_eq!(copy_in(&a, LOCAL, &hers.uid).map(|e| e.event.start), Some(hers.start), "the user's own where it was");
    let _ = std::fs::remove_dir_all(dir);
}
