// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: an appointment or a meeting changed or deleted elsewhere (a sync, another window,
//! the organizer's update) while its window is open. Save says so once instead of putting it back
//! as it was, and Save again keeps what's in the window; one deleted isn't made again. Of a
//! series, the series and the occurrence the window opened at count, not the others; of a
//! meeting, what the organizer changes counts, not the guests' answers; and what the window did
//! itself (its answer) is no change from elsewhere.

use super::*;
use crate::Action;
use crate::pim_dialogs::EventForm;
use quatrelle_engine::model::ical::{Attendee, CalEvent};
use quatrelle_engine::sample::SAMPLE_ACCOUNT;

const CHANGED: &str = "It was changed since you opened it. Save again to keep what's here instead.";
const DELETED: &str = "It was deleted since you opened it. Copy what you need, then close it.";

/// The appointment `uid` opened at `occurrence`, from the calendar, in a window of its own: its
/// number.
fn open(ctx: &egui::Context, a: &mut MailApp, uid: &str, occurrence: i64) -> u64 {
    a.ui.dialog = Dialog::open_event(&a.session, uid, occurrence);
    frame(ctx, a, vec![]);
    a.ui.event_windows.last().map(|(w, _)| *w).expect("its window")
}

/// The windows open.
fn windows(a: &MailApp) -> Vec<u64> {
    a.ui.event_windows.iter().map(|(w, _)| *w).collect()
}

/// The form in the window `w`.
fn form(a: &mut MailApp, w: u64) -> &mut EventForm {
    match a.ui.event_windows.iter_mut().find(|(x, _)| *x == w) {
        Some((_, f)) => f,
        None => panic!("window {w} is open"),
    }
}

/// Save (or Send Update) pressed in the window `w`.
fn save(a: &mut MailApp, w: u64) {
    let p = form(a, w).params();
    a.act(Action::ForEvent(w, "event.update", p));
}

/// The event `uid` as the calendar keeps it (the series, not an occurrence of it).
fn event(a: &MailApp, uid: &str) -> Option<CalEvent> {
    a.session.find_event(uid).map(|(_, e)| e.event.clone())
}

/// The sample's event `uid` itself, as a sync would write it.
fn stored<'a>(a: &'a mut MailApp, uid: &str) -> &'a mut quatrelle_engine::model::pim::StoredEvent {
    let p = a.session.pim.get_mut(SAMPLE_ACCOUNT).expect("the sample's calendar");
    p.events.iter_mut().find(|e| e.event.uid == uid && e.event.recurrence_id.is_none()).expect("the event")
}

/// Saved with nothing changed elsewhere, it's written and its window closes. Changed elsewhere
/// since the window opened, it isn't put back: Save says so once, and Save again keeps the
/// window's. Deleted elsewhere, it isn't made again: Save says it was, the window stays to copy
/// from. The main window's dialog (a message's page in the browser) says the same.
#[test]
fn save_in_an_appointments_window_says_what_changed_elsewhere() {
    let (mut a, dir) = app("event-windows-save");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    let [lunch, poster, opening] = ["lunch", "poster", "opening"].map(|u| format!("{u}@sample.quatrelle"));
    let start = |a: &MailApp, uid: &str| event(a, uid).map(|e| e.start).expect("in the sample");
    let (at_lunch, at_poster, at_opening) = (start(&a, &lunch), start(&a, &poster), start(&a, &opening));
    let saved = open(&ctx, &mut a, &lunch, at_lunch);
    let changed = open(&ctx, &mut a, &poster, at_poster);
    let deleted = open(&ctx, &mut a, &opening, at_opening);

    form(&mut a, saved).location = "Noodle bar".into();
    save(&mut a, saved);
    assert_eq!(event(&a, &lunch).map(|e| e.location), Some("Noodle bar".into()));
    assert_eq!(windows(&a), [changed, deleted], "its window closed");

    a.session.run("event.update", &json!({"uid": poster, "location": "Print shop"})).expect("changed elsewhere");
    form(&mut a, changed).description = "Typed in the window".into();
    save(&mut a, changed);
    assert_eq!(event(&a, &poster).map(|e| e.location), Some("Print shop".into()), "not put back");
    assert_eq!(form(&mut a, changed).error.as_deref(), Some(CHANGED));
    save(&mut a, changed);
    let now = event(&a, &poster).expect("the poster");
    assert_eq!((now.location.as_str(), now.description.as_str()), ("", "Typed in the window"), "the window's kept");
    assert_eq!(windows(&a), [deleted]);

    a.session.run("event.delete", &json!({"uid": opening})).expect("deleted elsewhere");
    save(&mut a, deleted);
    save(&mut a, deleted);
    assert!(event(&a, &opening).is_none(), "not made again");
    assert_eq!(form(&mut a, deleted).error.as_deref(), Some(DELETED));
    assert_eq!(windows(&a), [deleted], "the window stays");

    a.ui.dialog = Dialog::open_event(&a.session, &lunch, at_lunch);
    a.session.run("event.update", &json!({"uid": lunch, "summary": "Lunch with Jun and Sam"})).expect("changed elsewhere");
    let Some(Dialog::Event(f)) = a.ui.dialog.as_ref() else { panic!("the dialog") };
    let p = f.params();
    a.act(Action::Submit("event.update", p));
    assert_eq!(event(&a, &lunch).map(|e| e.summary), Some("Lunch with Jun and Sam".into()), "not put back");
    assert!(matches!(&a.ui.dialog, Some(Dialog::Event(f)) if f.error.as_deref() == Some(CHANGED)), "{:?}", a.ui.dialog.as_ref().map(|_| ()));
    let _ = std::fs::remove_dir_all(dir);
}

/// A window opened at an occurrence of a series holds the series: the series changed elsewhere
/// counts, and so does that occurrence changed or deleted on its own; another occurrence moved
/// doesn't (the window neither shows it nor puts it back). Save again keeps the window's, and an
/// occurrence deleted stays so.
#[test]
fn a_series_window_counts_its_series_and_the_occurrence_it_opened_at() {
    let (mut a, dir) = app("event-windows-series");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    let uid = "standup@sample.quatrelle";
    let week = a.session.agenda(NOW - 3 * 86_400, NOW + 4 * 86_400);
    let at: Vec<i64> = week.iter().filter(|i| i.uid == uid).map(|i| i.occurrence).collect();
    let [monday, wednesday, friday] = at[..] else { panic!("three stand-ups this week: {at:?}") };
    let moved = |a: &mut MailApp, at: i64| {
        a.session.run("event.move", &json!({"uid": uid, "occurrence": at, "start": at + 3600})).expect("moved on its own");
    };
    let location = |a: &MailApp| event(a, uid).map(|e| e.location).expect("the series");

    let w = open(&ctx, &mut a, uid, wednesday);
    moved(&mut a, friday);
    form(&mut a, w).location = "Kitchen".into();
    save(&mut a, w);
    assert!(!windows(&a).contains(&w), "saved: {:?}", a.ui.event_windows.first().map(|(_, f)| f.error.clone()));
    assert_eq!(location(&a), "Kitchen");

    let w = open(&ctx, &mut a, uid, wednesday);
    moved(&mut a, wednesday);
    form(&mut a, w).location = "Roof".into();
    save(&mut a, w);
    assert_eq!(form(&mut a, w).error.as_deref(), Some(CHANGED), "its occurrence moved");
    assert_eq!(location(&a), "Kitchen", "not put back");
    save(&mut a, w);
    assert!(!windows(&a).contains(&w));
    assert_eq!(location(&a), "Roof", "the window's kept");

    let w = open(&ctx, &mut a, uid, monday);
    a.session.run("event.update", &json!({"uid": uid, "summary": "Morning stand-up"})).expect("the series changed");
    save(&mut a, w);
    assert_eq!(form(&mut a, w).error.as_deref(), Some(CHANGED), "the series changed");
    assert_eq!(event(&a, uid).map(|e| e.summary), Some("Morning stand-up".into()), "not put back");
    save(&mut a, w);
    assert_eq!(event(&a, uid).map(|e| e.summary), Some("Team stand-up".into()), "the window's kept");

    let w = open(&ctx, &mut a, uid, monday);
    a.session.run("event.delete", &json!({"uid": uid, "occurrence": monday})).expect("its occurrence deleted");
    save(&mut a, w);
    assert_eq!(form(&mut a, w).error.as_deref(), Some(CHANGED), "its occurrence deleted, the series there");
    save(&mut a, w);
    assert!(!windows(&a).contains(&w));
    assert!(event(&a, uid).is_some_and(|e| e.exdates.contains(&monday)), "the occurrence stays deleted");
    let _ = std::fs::remove_dir_all(dir);
}

/// An invitation's window: the organizer's copy read again with the guests' answers in it (and
/// its new version numbers) changes nothing the window shows, and Save goes; the organizer moving
/// the meeting counts. The window's own answer, which changed the calendar's copy before its mail
/// couldn't be kept, is no change from elsewhere either.
#[test]
fn a_meetings_window_counts_the_organizers_changes_not_the_answers_nor_its_own() {
    let (mut a, dir) = app("event-windows-meeting");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    let mix = "mix@sample.quatrelle";
    let guest = Attendee { email: "sam@studio.example".into(), name: "Sam Okafor".into(), partstat: "NEEDS-ACTION".into(), ..Default::default() };
    stored(&mut a, mix).event.attendees.push(guest);
    let start = event(&a, mix).map(|e| e.start).expect("the meeting");

    let w = open(&ctx, &mut a, mix, start);
    let e = stored(&mut a, mix);
    e.etag = "\"2\"".into();
    e.event.dtstamp = NOW;
    for g in e.event.attendees.iter_mut().filter(|g| g.email == "sam@studio.example") {
        g.partstat = "ACCEPTED".into();
    }
    form(&mut a, w).reminder = Some(30);
    save(&mut a, w);
    assert!(!windows(&a).contains(&w), "saved: {:?}", a.ui.event_windows.first().map(|(_, f)| f.error.clone()));
    assert_eq!(event(&a, mix).map(|e| e.reminder), Some(Some(30)));

    let w = open(&ctx, &mut a, mix, start);
    let e = stored(&mut a, mix);
    (e.event.start, e.event.end, e.event.sequence) = (e.event.start + 3600, e.event.end + 3600, e.event.sequence + 1);
    save(&mut a, w);
    assert_eq!(form(&mut a, w).error.as_deref(), Some(CHANGED), "the organizer moved it");
    assert_eq!(event(&a, mix).map(|e| e.start), Some(start + 3600), "not put back");
    a.ui.event_windows.retain(|(x, _)| *x != w);

    let start = start + 3600;
    let w = open(&ctx, &mut a, mix, start);
    // Its mail can't be kept: the answer stays in the calendar, and the window says why.
    a.session.store = None;
    a.act(Action::ForEvent(w, "event.respond", json!({"uid": mix, "answer": "tentative"})));
    assert!(form(&mut a, w).error.as_deref().is_some_and(|e| e != CHANGED), "{:?}", form(&mut a, w).error);
    assert!(event(&a, mix).is_some_and(|e| e.attendees.iter().any(|g| g.email == "riley@studio.example" && g.partstat == "TENTATIVE")));
    save(&mut a, w);
    assert!(!windows(&a).contains(&w), "saved: {:?}", a.ui.event_windows.first().map(|(_, f)| f.error.clone()));
    let _ = std::fs::remove_dir_all(dir);
}
