// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: an invitation open in a window of its own while the reading pane shows another.
//! Propose new time and Forward, asked from that window, act on that window's invitation,
//! never on the reading pane's.

use std::cell::RefCell;
use std::rc::Rc;

use super::forwarding::sent_to;
use super::proposing::deliver;
use super::*;
use crate::tests::reading::header_actions::edit_subject::{Desktop, click_in, desktop, in_window, pass, told_in};

use quatrelle_engine::model::ical::{Attendee, CalEvent};

const BO: (&str, &str) = ("Bo Lindqvist", "bo@contoso.example");

type Drawn = Vec<(egui::ViewportId, Vec<(String, egui::Pos2)>)>;

/// The lowest control named `label` among those told (a menu's entry or a form's button is
/// under the card's own of that name).
pub(super) fn lowest(told: &[(String, egui::Pos2)], label: &str) -> Option<egui::Pos2> {
    told.iter().filter(|(n, _)| n == label).map(|(_, p)| *p).max_by(|a, b| a.y.total_cmp(&b.y))
}

/// A few passes: the windows drawn, settled.
pub(super) fn settle(ctx: &egui::Context, a: &mut MailApp, d: &Rc<RefCell<Desktop>>) -> Drawn {
    for _ in 0..3 {
        in_window(ctx, a, d, vec![]);
    }
    in_window(ctx, a, d, vec![])
}

/// A click at `pos` in the main window.
fn click_main(ctx: &egui::Context, a: &mut MailApp, pos: egui::Pos2) {
    let press = |pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    pass(ctx, a, vec![Event::PointerMoved(pos)]);
    pass(ctx, a, vec![press(true)]);
    pass(ctx, a, vec![press(false)]);
}

/// The open form's button `label` pressed where the form is shown: in the message's window, or
/// in the main window.
pub(super) fn press_form_button(ctx: &egui::Context, a: &mut MailApp, d: &Rc<RefCell<Desktop>>, window: egui::ViewportId, label: &str) {
    let drawn = settle(ctx, a, d);
    if a.ui.window_dialog.is_some() {
        let at = lowest(&told_in(&drawn, window), label).unwrap_or_else(|| panic!("no {label} in the window: {drawn:?}"));
        click_in(ctx, a, d, at);
    } else {
        let told = pass(ctx, a, vec![]);
        let at = lowest(&told, label).unwrap_or_else(|| panic!("no {label} in the main window: {told:?}"));
        click_main(ctx, a, at);
    }
    settle(ctx, a, d);
}

/// Bo's invitation to "Lighting check" in its own window, not taken into the calendar yet; the
/// sample's "Sound mix, version 3" (Ana's) in the reading pane.
pub(super) fn two_invitations(name: &str) -> (MailApp, std::path::PathBuf, egui::Context, Rc<RefCell<Desktop>>, MessageKey, egui::ViewportId) {
    let (mut a, dir) = app(name);
    let (ctx, d) = desktop();
    pass(&ctx, &mut a, vec![]);
    let lights = CalEvent {
        uid: "lights@contoso.example".into(),
        summary: "Lighting check".into(),
        start: NOW + 2 * 86_400,
        end: NOW + 2 * 86_400 + 3600,
        organizer: Some(Attendee { email: BO.1.into(), name: BO.0.into(), partstat: "ACCEPTED".into(), ..Default::default() }),
        attendees: vec![Attendee {
            email: "riley@studio.example".into(),
            name: "Riley Moreno".into(),
            partstat: "NEEDS-ACTION".into(),
            rsvp: true,
            ..Default::default()
        }],
        ..Default::default()
    };
    deliver(&mut a, BO, "REQUEST", &lights, 1);
    let mine = a.session.reading.as_ref().map(|r| r.key.clone()).unwrap();
    assert!(a.session.find_event("lights@contoso.example").is_none(), "not in the calendar yet");
    a.run("message.popOut", json!({"key": mine.to_id()}));
    let mix = a.session.list.iter().find(|m| m.subject == "Sound mix, version 3").map(|m| m.key.clone()).unwrap();
    a.run("list.open", json!({"key": mix.to_id()}));
    let window = egui::ViewportId::from_hash_of(("message-window", mine.to_id()));
    let drawn = settle(&ctx, &mut a, &d);
    assert!(told_in(&drawn, window).iter().any(|(n, _)| n == "Accept"), "the card in the window: {drawn:?}");
    assert_eq!(a.session.reading.as_ref().map(|r| r.key.clone()), Some(mix), "the other invitation in the reading pane");
    (a, dir, ctx, d, mine, window)
}

/// Propose new time from the window: the new time goes to that invitation's organizer, for its
/// meeting; the reading pane's invitation is neither answered nor sent anything.
#[test]
fn propose_new_time_in_a_window_is_for_its_invitation() {
    let (mut a, dir, ctx, d, _, window) = two_invitations("window-propose");
    let mix = a.session.find_event_in(Some("sample"), "mix@sample.quatrelle").map(|(_, e)| e.event.clone());
    let drawn = settle(&ctx, &mut a, &d);
    let at = lowest(&told_in(&drawn, window), "Propose new time").expect("Propose new time on the window's card");
    click_in(&ctx, &mut a, &d, at);
    let drawn = settle(&ctx, &mut a, &d);
    let at = lowest(&told_in(&drawn, window), "Tentative").expect("its Tentative entry");
    click_in(&ctx, &mut a, &d, at);
    settle(&ctx, &mut a, &d);
    match (&mut a.ui.window_dialog, &mut a.ui.dialog) {
        (Some((_, Dialog::ProposeTime(f))), _) | (_, Some(Dialog::ProposeTime(f))) => {
            assert_eq!(f.summary, "Lighting check");
            (f.start, f.end) = ("15:00".into(), "16:00".into());
        }
        other => panic!("the form: {other:?}"),
    }
    press_form_button(&ctx, &mut a, &d, window, "Propose new time");
    assert!(sent_to(&a, "New time proposed: Lighting check", BO.1), "to the window's organizer: {:?} {:?}", a.ui.window_dialog, a.ui.dialog);
    assert!(!sent_to(&a, "New time proposed: Sound mix playback", "ana@soundlab.example"), "nothing to the reading pane's");
    assert_eq!(a.session.find_event_in(Some("sample"), "mix@sample.quatrelle").map(|(_, e)| e.event.clone()), mix, "its meeting unanswered");
    let _ = std::fs::remove_dir_all(dir);
}

/// Forward from the window, its invitation not in the calendar yet: it goes, as that invitation.
#[test]
fn forward_in_a_window_is_for_its_invitation() {
    let (mut a, dir, ctx, d, _, window) = two_invitations("window-forward");
    let drawn = settle(&ctx, &mut a, &d);
    let at = lowest(&told_in(&drawn, window), "Forward").expect("Forward on the window's card");
    click_in(&ctx, &mut a, &d, at);
    settle(&ctx, &mut a, &d);
    match (&mut a.ui.window_dialog, &mut a.ui.dialog) {
        (Some((_, Dialog::ForwardMeeting(f))), _) | (_, Some(Dialog::ForwardMeeting(f))) => {
            assert_eq!(f.summary, "Lighting check");
            f.to = "Sam Okafor <sam@studio.example>".into();
        }
        other => panic!("the form: {other:?}"),
    }
    press_form_button(&ctx, &mut a, &d, window, "Forward");
    assert!(sent_to(&a, "Fwd: Lighting check", "sam@studio.example"), "forwarded: {:?} {:?}", a.ui.window_dialog, a.ui.dialog);
    let _ = std::fs::remove_dir_all(dir);
}
