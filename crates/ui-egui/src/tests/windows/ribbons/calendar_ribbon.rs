// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the Calendar's ribbon. Home's new appointment and meeting, Next 7 days, Open
//! calendar, Email calendar (its dialog writing a message with the calendar file, nothing sent),
//! the address book; Folder's Copy calendar (its dialog copying), Move calendar greyed where the
//! server can't, Calendar properties; View's time scale, overlay, working hours, colour and
//! daily task list.

use quatrelle_engine::CalMode;
use quatrelle_engine::sample::STUDIO_CALENDAR;

use super::main_ribbon::{click, texts};
use super::*;
use crate::RibbonTab;

/// The sample's calendar shown, on `tab`.
fn calendar(name: &str, tab: RibbonTab) -> (MailApp, std::path::PathBuf, egui::Context) {
    let (mut a, dir) = app(name);
    let ctx = egui::Context::default();
    a.run("view.module", json!({"name": "calendar"}));
    a.ui.tab = tab;
    (a, dir, ctx)
}

fn has(drawn: &[String], text: &str) -> bool {
    drawn.iter().any(|t| t == text)
}

/// Home: a new appointment over what's selected, a meeting (guests to invite), seven days from
/// today, the views, a calendar opened from a link, the address book; Calendar groups greyed
/// where no server keeps them; Email calendar's dialog writes a message with the file of the
/// user's own calendar, nobody's address in it.
#[test]
fn calendar_home_tab_buttons_run_their_commands() {
    let (mut a, dir, ctx) = calendar("ribbon-calendar-home", RibbonTab::Home);
    let drawn = texts(&ctx, &mut a);
    for shown in [
        "New event",
        "New meeting",
        "Today",
        "Next 7 days",
        "Work week",
        "Schedule view",
        "Open calendar",
        "Calendar groups",
        "Email calendar",
        "Search people",
        "Address book",
        "Manage calendars",
        "Share",
        "Find",
    ] {
        assert!(has(&drawn, shown), "{shown} is on Home: {drawn:?}");
    }
    // Opened as a dialog, or already in a window of its own.
    let event = |a: &mut MailApp| match a.ui.dialog.take() {
        Some(Dialog::Event(f)) => Some(f.inviting),
        _ => a.ui.event_windows.pop().map(|(_, f)| f.inviting),
    };
    click(&ctx, &mut a, "New event");
    assert_eq!(event(&mut a), Some(false), "an appointment");
    click(&ctx, &mut a, "New meeting");
    assert_eq!(event(&mut a), Some(true), "a meeting, guests to invite");
    click(&ctx, &mut a, "Next 7 days");
    assert_eq!(a.session.cal_mode, CalMode::SevenDays);
    click(&ctx, &mut a, "Week");
    assert_eq!(a.session.cal_mode, CalMode::Week);
    click(&ctx, &mut a, "Schedule view");
    assert_eq!(a.session.cal_mode, CalMode::Schedule);
    click(&ctx, &mut a, "Week");
    assert_eq!(a.session.cal_mode, CalMode::Week);
    click(&ctx, &mut a, "Open calendar");
    click(&ctx, &mut a, "From the Internet…");
    assert!(matches!(a.ui.dialog.take(), Some(Dialog::SubscribeCalendar { .. })));
    click(&ctx, &mut a, "Calendar groups");
    assert!(!has(&texts(&ctx, &mut a), "Save as new calendar group…"), "the sample keeps no groups on a server: no menu");
    click(&ctx, &mut a, "Address book");
    assert!(matches!(a.ui.dialog.take(), Some(Dialog::AddressBook(_))));
    // Email calendar: the user's own calendars to choose from, not a colleague's or a room's.
    click(&ctx, &mut a, "Email calendar");
    match &a.ui.dialog {
        Some(Dialog::SendCalendar(f)) => {
            let ids: Vec<&str> = f.calendars.iter().map(|c| c.1.as_str()).collect();
            assert_eq!(ids, [quatrelle_engine::model::pim::LOCAL, STUDIO_CALENDAR], "the user's own");
        }
        other => panic!("the Email calendar dialog: {other:?}"),
    }
    let drawn = texts(&ctx, &mut a);
    assert!(has(&drawn, "Include private appointments"), "{drawn:?}");
    click(&ctx, &mut a, "Write message");
    assert!(a.ui.dialog.is_none(), "written: the dialog closes");
    let c = a.session.compose.as_ref().expect("a new message");
    assert_eq!(c.attachments.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["Calendar.ics"]);
    assert!(c.to.is_empty() && !c.sending, "left to address and send");
    let _ = std::fs::remove_dir_all(dir);
}

/// Folder: Copy calendar's dialog copies Zoe's appointments into one of the user's own; Move
/// calendar offers nothing where no server keeps groups; Calendar properties says what the
/// Studio calendar is.
#[test]
fn calendar_folder_tab_copies_and_says_what_a_calendar_is() {
    let (mut a, dir, ctx) = calendar("ribbon-calendar-folder", RibbonTab::Folder);
    let drawn = texts(&ctx, &mut a);
    for shown in ["New calendar", "Rename calendar", "Copy calendar", "Move calendar", "Delete calendar", "Open calendar", "Calendar properties"] {
        assert!(has(&drawn, shown), "{shown} is on Folder: {drawn:?}");
    }
    let mine = |drawn: &[String]| drawn.iter().filter(|t| *t == "My calendars").count();
    let before = mine(&texts(&ctx, &mut a));
    click(&ctx, &mut a, "Move calendar");
    assert_eq!(mine(&texts(&ctx, &mut a)), before, "greyed: no menu");
    click(&ctx, &mut a, "Calendar properties");
    click(&ctx, &mut a, "Studio");
    assert!(matches!(&a.ui.dialog, Some(Dialog::CalendarProperties { calendar, .. }) if calendar == STUDIO_CALENDAR));
    let drawn = texts(&ctx, &mut a);
    for shown in ["Studio Properties", "Your own", "Studio team", "Can be changed", "riley@studio.example"] {
        assert!(has(&drawn, shown), "{shown} in the properties: {drawn:?}");
    }
    click(&ctx, &mut a, "Close");
    assert!(a.ui.dialog.is_none());
    // Zoe's calendar, copied into the first of the user's own.
    let zoe = quatrelle_engine::model::pim::shared_calendar_id("zoe@studio.example");
    click(&ctx, &mut a, "Copy calendar");
    click(&ctx, &mut a, "Zoe Park");
    let into = match &a.ui.dialog {
        Some(Dialog::CopyCalendar(f)) => {
            assert_eq!(f.calendar, zoe);
            assert!(f.targets.iter().all(|t| t.1 != zoe && !t.1.starts_with("shared:")), "only the user's own: {:?}", f.targets);
            f.targets.first().map(|t| t.1.clone()).expect("a calendar to copy into")
        }
        other => panic!("the Copy calendar dialog: {other:?}"),
    };
    let drawn = texts(&ctx, &mut a);
    assert!(has(&drawn, "2 appointments"), "{drawn:?}");
    let count = |a: &MailApp| a.session.pim["sample"].events.iter().filter(|e| e.calendar == into).count();
    let before = count(&a);
    click(&ctx, &mut a, "Copy");
    assert!(a.ui.dialog.is_none(), "copied: the dialog closes");
    assert_eq!(count(&a), before + 2);
    let _ = std::fs::remove_dir_all(dir);
}

/// View: the time scale chosen, the working hours alone and back, the daily task list, Overlay
/// greyed with one calendar shown and the other way round from side by side with two, a
/// calendar's colour by its name.
#[test]
fn calendar_view_tab_sets_the_scale_overlay_working_hours_and_tasks() {
    let (mut a, dir, ctx) = calendar("ribbon-calendar-view", RibbonTab::View);
    let drawn = texts(&ctx, &mut a);
    for shown in ["Arrangement", "Time scale", "Overlay", "Working hours", "Color", "Daily task list", "Layout", "Window", "Month"] {
        assert!(has(&drawn, shown), "{shown} is on View: {drawn:?}");
    }
    click(&ctx, &mut a, "Time scale");
    click(&ctx, &mut a, "15 minutes");
    assert_eq!(a.session.prefs.calendar_look.scale(), 15);
    click(&ctx, &mut a, "Working hours");
    assert!(a.session.prefs.calendar_look.working_hours_only);
    click(&ctx, &mut a, "Working hours");
    assert!(!a.session.prefs.calendar_look.working_hours_only);
    click(&ctx, &mut a, "Daily task list");
    assert!(a.session.prefs.calendar_look.daily_tasks);
    // One calendar shown: nothing to overlay.
    a.run("calendar.showOnly", json!({"account": "sample", "calendar": quatrelle_engine::model::pim::LOCAL}));
    assert_eq!(a.session.shown_calendars().len(), 1);
    click(&ctx, &mut a, "Overlay");
    assert!(!a.session.prefs.calendars_side_by_side, "greyed");
    a.run("calendar.show", json!({"account": "sample", "calendar": STUDIO_CALENDAR, "shown": true}));
    click(&ctx, &mut a, "Overlay");
    assert!(a.session.prefs.calendars_side_by_side, "overlaid before: side by side now");
    click(&ctx, &mut a, "Overlay");
    assert!(!a.session.prefs.calendars_side_by_side, "overlaid again");
    // Color: each calendar shown, its palette under it (the button, not its group's name under
    // it, also "Color").
    let button = frame_shapes(&ctx, &mut a, vec![], super::main_ribbon::size())
        .into_iter()
        .find_map(|sh| match sh {
            egui::Shape::Text(t) if t.galley.text() == "Color" => Some(t.pos + t.galley.rect.center().to_vec2()),
            _ => None,
        })
        .expect("the Color button");
    click_at(&ctx, &mut a, button, 1, super::main_ribbon::size());
    click(&ctx, &mut a, "Studio");
    assert!(has(&texts(&ctx, &mut a), "Automatic"), "the palette");
    let _ = std::fs::remove_dir_all(dir);
}

/// Each of the Calendar's tabs fits a narrow window, its last groups drawn compact (Home's then
/// folded where that isn't enough), and Home in French too, its longer names folding more.
#[test]
fn the_calendars_tabs_fit_a_narrow_window() {
    let (mut a, dir, ctx) = calendar("ribbon-calendar-fit", RibbonTab::Home);
    let fits = |a: &mut MailApp, tab: RibbonTab, width: f32, lang: &str| {
        for _ in 0..4 {
            frame_sized(&ctx, a, vec![], egui::vec2(width, 800.0));
        }
        let f = crate::RibbonGroups::of(&a.ui, quatrelle_engine::Module::Calendar, tab).cloned().unwrap_or_default();
        assert!(f.overflow <= 0.5, "{lang}: {tab:?} at {width} px: {} px past the window ({f:?})", f.overflow);
        frame_sized(&ctx, a, vec![], egui::vec2(width, 800.0));
        assert!(crate::RibbonGroups::of(&a.ui, quatrelle_engine::Module::Calendar, tab).is_some_and(|g| g.draws_as(&f, f.columns.len())), "steady");
    };
    for tab in [RibbonTab::Home, RibbonTab::Folder, RibbonTab::View] {
        a.ui.tab = tab;
        for width in [1320.0, 1100.0] {
            fits(&mut a, tab, width, "en");
        }
    }
    a.ui.language = "fr".into();
    a.ui.tab = RibbonTab::Home;
    for width in [1320.0, 1100.0] {
        fits(&mut a, RibbonTab::Home, width, "fr");
    }
    assert!(texts(&ctx, &mut a).iter().any(|t| t == "Planification"), "Schedule view's own name in French");
    crate::i18n::set_current(crate::i18n::Lang::EN);
    let _ = std::fs::remove_dir_all(dir);
}
