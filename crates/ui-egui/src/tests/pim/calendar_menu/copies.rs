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

/// Ana's calendar as Microsoft 365 lists it among the user's own (an ordinary id, `not_own`), one
/// the user may change, with her copy of a meeting the user organizes; both copies in the grid.
fn with_my_meeting(name: &str) -> (MailApp, std::path::PathBuf, egui::Context, AgendaItem, AgendaItem) {
    use quatrelle_engine::model::ical::Attendee;
    let (mut a, dir, ctx) = day_view(name, 0);
    let lunch = shown(&a, "Lunch with Jun");
    let who = |email: &str| Attendee { email: email.into(), partstat: "NEEDS-ACTION".into(), ..Default::default() };
    let p = a.session.pim_mut("sample");
    p.calendars.push(CalendarInfo { id: ANAS.into(), name: "Ana".into(), not_own: true, ..Default::default() });
    let mine = p.events.iter_mut().find(|e| e.event.uid == lunch.uid).expect("the user's lunch");
    mine.event.organizer = Some(who("riley@studio.example"));
    mine.event.attendees = vec![who("ana@example.com"), who("jun@studio.example")];
    mine.event.private = false;
    let hers = StoredEvent { calendar: ANAS.into(), href: "AAMkItem".into(), ..mine.clone() };
    p.events.push(hers);
    a.session.pim_revision += 1;
    for _ in 0..5 {
        frame(&ctx, &mut a, vec![]);
    }
    let (d0, d1) = a.session.cal_days();
    let items = a.session.agenda(a.session.local_midnight(d0), a.session.local_midnight(d1));
    let of = |calendar: &str| items.iter().find(|i| i.uid == lunch.uid && i.calendar == calendar).cloned().expect("shown");
    let (mine, hers) = (of(LOCAL), of(ANAS));
    (a, dir, ctx, mine, hers)
}

const ANAS: &str = "AAMkAna=";

/// Ana's copy of the user's own meeting opens as a guest's: no guests to change, no update to
/// send, and nothing asked of how the guests are told; the user's own copy is offered, from the
/// window and from the menu, and opens as the organizer's.
#[test]
fn ones_own_meeting_opened_from_a_guests_calendar_offers_ones_own_copy() {
    let (mut a, dir, ctx, mine, hers) = with_my_meeting("copies-organized");
    let menu = right_click(&ctx, &mut a, &hers);
    assert!(menu.iter().any(|t| t == "Open in my calendar"), "{menu:?}");
    assert!(!menu.iter().any(|t| t == "Accept" || t == "Forward meeting…"), "{menu:?}");
    choose(&ctx, &mut a, &["Open"]);
    let f = super::super::calendar_clicks::form(&a).expect("its window");
    assert!(!f.can_invite && !f.asks_cancel && f.answer.is_none(), "a guest's copy");
    let p = f.params();
    assert!(p.get("attendees").is_none() && p["calendar"] == ANAS, "{p}");
    for _ in 0..5 {
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    let drawn = texts(&frame_shapes(&ctx, &mut a, vec![], SIZE));
    assert!(!drawn.iter().any(|t| t == "Send update" || t == "Send Update" || t == "Send"), "{drawn:?}");
    assert!(drawn.iter().any(|t| t.contains("Ana") && t.contains("guests")), "whose copy it is: {drawn:?}");
    choose(&ctx, &mut a, &["Open in my calendar"]);
    let f = super::super::calendar_clicks::form(&a).expect("the user's own window");
    assert!(f.can_invite && f.params()["calendar"] == LOCAL, "{}", f.params());
    let _ = std::fs::remove_dir_all(dir);
    // From the menu; the user's own copy offers no such thing.
    let (mut a, dir, ctx, mine2, hers) = with_my_meeting("copies-organized-menu");
    assert_eq!(mine2.uid, mine.uid);
    right_click(&ctx, &mut a, &hers);
    choose(&ctx, &mut a, &["Open in my calendar"]);
    let f = super::super::calendar_clicks::form(&a).expect("the user's own window");
    assert!(f.can_invite && f.params()["calendar"] == LOCAL, "{}", f.params());
    let _ = std::fs::remove_dir_all(dir);
}

/// The window of Ana's copy reads all of it there: the user's copy called off, with a file of its
/// own, says nothing of hers.
#[test]
fn the_window_of_a_colleagues_copy_reads_it_alone() {
    use quatrelle_engine::model::vcard::base64_encode;
    let (mut a, dir, _, mine, hers) = with_my_meeting("copies-reads");
    let file = |name: &str| vec![format!("ATTACH;ENCODING=BASE64;VALUE=BINARY;X-FILENAME=\"{name}\":{}", base64_encode(b"x"))];
    for e in a.session.pim_mut("sample").events.iter_mut().filter(|e| e.event.uid == mine.uid) {
        let own = e.calendar == LOCAL;
        e.event.organizer = Some(quatrelle_engine::model::ical::Attendee { email: "jun@studio.example".into(), ..Default::default() });
        e.event.status = if own { "CANCELLED".into() } else { String::new() };
        e.event.extra = file(if own { "mine.txt" } else { "hers.txt" });
    }
    let form = |item: &AgendaItem| {
        let copy = crate::dialogs::pim_dialogs::EventCopy::of(item);
        let f = crate::dialogs::pim_dialogs::EventForm::open_in(&a.session, &copy, &item.uid, item.occurrence).expect("opened");
        (f.cancelled, f.files.iter().map(|f| f.name.clone()).collect::<Vec<_>>())
    };
    assert_eq!(form(&hers), (false, vec!["hers.txt".to_string()]), "her copy");
    assert_eq!(form(&mine), (true, vec!["mine.txt".to_string()]), "the user's own");
    let card = crate::calendar::card_rows(&a.session, &hers);
    assert!(card.iter().any(|(_, t)| t == "hers.txt"), "{card:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Ana's private appointment, as Exchange sends it (whole): the grid says when, and that it's
/// private, in every view; its card and its window say no more, its menu changes nothing, though
/// the user may change her calendar.
#[test]
fn a_colleagues_private_appointment_says_when_and_no_more() {
    use quatrelle_engine::model::pim::DavSync;
    let (mut a, dir, ctx, lunch, theirs) = with_anas_copy("copies-private", false);
    let mut event = copy_in(&a, &theirs, &lunch.uid).expect("her copy").event;
    (event.uid, event.private) = ("xylophone-1".into(), true);
    (event.summary, event.location, event.description) = ("Xylophone lesson".into(), "Xylophone hall".into(), "Bring the Xylophone".into());
    let calendars = Some(vec![CalendarInfo { id: theirs.clone(), name: "Ana".into(), ..Default::default() }]);
    let events = vec![StoredEvent { calendar: theirs.clone(), href: "AAMkX".into(), event, ..Default::default() }];
    let sync = DavSync { calendars, events, synced_calendars: vec![theirs.clone()], partial: true, ..Default::default() };
    a.session.apply(MailEvent::DavSynced { account: "sample".into(), sync: Box::new(sync) });
    let words = |ctx: &egui::Context, a: &mut MailApp| {
        for _ in 0..4 {
            frame_sized(ctx, a, vec![], SIZE);
        }
        texts(&frame_shapes(ctx, a, vec![], SIZE))
    };
    for mode in ["month", "week", "workWeek", "schedule", "day"] {
        a.run("calendar.view", json!({"mode": mode}));
        let drawn = words(&ctx, &mut a);
        assert!(!drawn.iter().any(|t| t.contains("Xylophone")), "{mode}: {drawn:?}");
    }
    let drawn = words(&ctx, &mut a);
    assert!(drawn.iter().any(|t| t.contains("Private appointment")), "{drawn:?}");
    let (d0, d1) = a.session.cal_days();
    let items = a.session.agenda(a.session.local_midnight(d0), a.session.local_midnight(d1));
    let hers = items.into_iter().find(|i| i.uid == "xylophone-1").expect("shown");
    let card = crate::calendar::card_rows(&a.session, &hers);
    assert!(!card.iter().any(|(_, t)| t.contains("Xylophone")), "{card:?}");
    let menu = right_click(&ctx, &mut a, &hers);
    assert!(!menu.iter().any(|t| t == "Delete" || t == "Private" || t == "Show As"), "{menu:?}");
    choose(&ctx, &mut a, &["Open"]);
    let f = super::super::calendar_clicks::form(&a).expect("its window");
    assert!(f.read_only && f.summary == "Private appointment" && f.location.is_empty() && f.description.is_empty());
    // One the server itself gives with no title (it's private there), of a calendar whose private
    // ones the user may see but not change: never an empty title.
    for c in a.session.pim_mut("sample").calendars.iter_mut().filter(|c| c.id == theirs) {
        (c.sees_private, c.read_only) = (true, true);
    }
    for e in a.session.pim_mut("sample").events.iter_mut().filter(|e| e.event.uid == "xylophone-1") {
        (e.event.private, e.event.summary) = (true, String::new());
    }
    let f =
        crate::dialogs::pim_dialogs::EventForm::open_in(&a.session, &crate::dialogs::pim_dialogs::EventCopy::of(&hers), &hers.uid, hers.occurrence);
    assert_eq!(f.map(|f| (f.read_only, f.summary)), Some((true, "Private appointment".to_string())));
    let _ = std::fs::remove_dir_all(dir);
}
