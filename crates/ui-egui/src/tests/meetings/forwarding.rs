// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: forwarding a meeting the user is invited to, from its card and from its menu in the
//! calendar or its window (`invite.forward`); the user's own meeting takes more guests in its form
//! instead.

use super::from_window::settle;
use super::*;
use crate::tests::pim::calendar_menu::{choose, day_view, right_click, shown};
use crate::tests::reading::header_actions::edit_subject::{at, click_in, desktop, pass, told_in};

/// The invitation of "Sound mix, version 3" open in the reading pane, its card drawn.
pub(super) fn invitation(name: &str) -> (MailApp, std::path::PathBuf, egui::Context) {
    let (mut a, dir) = app(name);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let k = a.session.list.iter().find(|m| m.subject == "Sound mix, version 3").map(|m| m.key.clone()).unwrap();
    a.run("list.open", json!({"key": k.to_id()}));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    (a, dir, ctx)
}

pub(super) fn sent_to(a: &MailApp, subject: &str, to: &str) -> bool {
    let sent = a.session.store.as_ref().unwrap().load_folder("sample", "Sent").unwrap();
    sent.messages.iter().any(|m| m.subject == subject && m.to.iter().any(|t| t.email == to))
}

/// A REQUEST the user is invited to offers Forward on its card, beside the answers; one its
/// organizer doesn't let be forwarded doesn't.
#[test]
fn the_card_offers_forward() {
    let (mut a, dir, ctx) = invitation("forward-card");
    let nodes = mail_test_nodes(&ctx, &mut a);
    // The message's own Forward is in the ribbon: the card's is the one on the answers' line.
    let at = |label: &str| nodes.iter().filter(|(n, _)| n == label).map(|(_, at)| *at).collect::<Vec<_>>();
    let accept = at("Accept");
    assert!(!accept.is_empty(), "no Accept on the card: {nodes:?}");
    for button in ["Tentative", "Decline", "Forward"] {
        assert!(at(button).iter().any(|p| (p.y - accept[0].y).abs() < 4.0), "no {button} beside Accept: {:?}", at(button));
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Forward asks to whom, in the contacts field: the form sends `invite.forward` with the people
/// typed, by the account the invitation is in; a refusal is said in the form, which stays.
#[test]
fn the_forward_form_sends_invite_forward() {
    let (mut a, dir, ctx) = invitation("forward-form");
    click_named(&ctx, &mut a, "Forward");
    let Some(Dialog::ForwardMeeting(f)) = a.ui.dialog.as_mut() else { panic!("asked to whom: {:?}", a.ui.dialog) };
    assert_eq!(f.account, "sample", "by the account of the invitation");
    assert_eq!(f.occurrence, None, "the meeting, not an occurrence");
    // The organizer is told nothing new by forwarding to them: refused, said, and the form stays.
    f.to = "Ana Exemple <ana@soundlab.example>".into();
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    click_named(&ctx, &mut a, "Forward");
    for _ in 0..4 {
        frame(&ctx, &mut a, vec![]);
    }
    let Some(Dialog::ForwardMeeting(f)) = a.ui.dialog.as_ref() else { panic!("stays open: {:?}", a.ui.dialog) };
    assert!(f.error.is_some(), "the refusal is said");
    assert!(!sent_to(&a, "Fwd: Sound mix playback", "ana@soundlab.example"), "nothing sent");
    // Someone else: it goes, and the form closes.
    let Some(Dialog::ForwardMeeting(f)) = a.ui.dialog.as_mut() else { panic!("still open: {:?}", a.ui.dialog) };
    f.to = "Sam Okafor <sam@studio.example>".into();
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    click_named(&ctx, &mut a, "Forward");
    for _ in 0..4 {
        frame(&ctx, &mut a, vec![]);
    }
    assert!(a.ui.dialog.is_none(), "sent: {:?}", a.ui.dialog);
    assert!(sent_to(&a, "Fwd: Sound mix playback", "sam@studio.example"));
    let _ = std::fs::remove_dir_all(dir);
}

/// Forward meeting… in the menu of someone else's meeting asks to whom, for that account's copy;
/// on the user's own meeting it opens the meeting's form, to add guests there.
#[test]
fn forward_on_ones_own_meeting_opens_its_form() {
    let (mut a, dir, ctx) = day_view("forward-menu", 1);
    // Someone else's: the question.
    let mix = shown(&a, "Sound mix playback");
    let menu = right_click(&ctx, &mut a, &mix);
    assert!(menu.iter().any(|t| t == "Forward meeting…"), "offered: {menu:?}");
    choose(&ctx, &mut a, &["Forward meeting…"]);
    let Some(Dialog::ForwardMeeting(f)) = a.ui.dialog.as_ref() else { panic!("asked to whom: {:?}", a.ui.dialog) };
    assert_eq!((f.uid.as_str(), f.account.as_str()), (mix.uid.as_str(), mix.account.as_str()));
    a.ui.dialog = None;
    // The user's own: its form.
    let day = quatrelle_engine::model::dates::day_string(a.session.cal_days().0);
    a.run(
        "event.create",
        json!({"summary": "Budget review", "start": format!("{day}T10:00"), "end": format!("{day}T10:30"), "attendees": "Zoe Park <zoe@studio.example>"}),
    );
    for _ in 0..5 {
        frame(&ctx, &mut a, vec![]);
    }
    let own = shown(&a, "Budget review");
    assert!(own.organized);
    let menu = right_click(&ctx, &mut a, &own);
    assert!(menu.iter().any(|t| t == "Forward meeting…"), "offered: {menu:?}");
    choose(&ctx, &mut a, &["Forward meeting…"]);
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    assert!(!matches!(a.ui.dialog, Some(Dialog::ForwardMeeting(_))), "no question: {:?}", a.ui.dialog);
    let form = match &a.ui.dialog {
        Some(Dialog::Event(f)) => Some(f.summary.clone()),
        _ => a.ui.event_windows.last().map(|(_, f)| f.summary.clone()),
    };
    assert_eq!(form.as_deref(), Some("Budget review"), "the meeting's form opened");
    let _ = std::fs::remove_dir_all(dir);
}

/// The window of a meeting someone else organizes has Forward meeting in its ribbon, as its menu
/// in the calendar does: it asks to whom, for that meeting. An appointment without guests has
/// none.
#[test]
fn a_meeting_window_offers_forward() {
    let (mut a, dir) = app("forward-window");
    let (ctx, d) = desktop();
    pass(&ctx, &mut a, vec![]);
    let window = |a: &mut MailApp, uid: &str| {
        let start = a.session.find_event(uid).map(|(_, e)| e.event.start).unwrap();
        a.ui.dialog = Dialog::open_event(&a.session, uid, start);
        settle(&ctx, a, &d);
        let w = a.ui.event_windows.last().map(|(w, _)| *w).unwrap();
        (w, egui::ViewportId::from_hash_of(("event-window", w)))
    };
    let (_, lunch) = window(&mut a, "lunch@sample.quatrelle");
    let drawn = settle(&ctx, &mut a, &d);
    assert!(at(&told_in(&drawn, lunch), "Save & Close").is_some(), "the window drawn: {drawn:?}");
    assert!(at(&told_in(&drawn, lunch), "Forward meeting").is_none(), "no guests, nothing to forward");
    // Closed: the next click is the other window's (the first window drawn takes the input).
    a.ui.event_windows.clear();
    let (_, review) = window(&mut a, "review@sample.quatrelle");
    let drawn = settle(&ctx, &mut a, &d);
    let Some(button) = at(&told_in(&drawn, review), "Forward meeting") else { panic!("offered in the ribbon: {drawn:?}") };
    click_in(&ctx, &mut a, &d, button);
    settle(&ctx, &mut a, &d);
    let Some(Dialog::ForwardMeeting(f)) = a.ui.dialog.as_ref() else { panic!("asked to whom: {:?}", a.ui.dialog) };
    assert_eq!((f.uid.as_str(), f.account.as_str(), f.occurrence), ("review@sample.quatrelle", "sample", None));
    assert_eq!(f.summary, "Storyboard review");
    let _ = std::fs::remove_dir_all(dir);
}

/// The menu of a meeting someone else organizes, which its organizer neither lets be forwarded
/// nor takes new times for: no Forward meeting…, and no line left for it, two lines in a row.
#[test]
fn a_meeting_not_forwarded_leaves_no_empty_section_in_its_menu() {
    use crate::tests::pim::calendar_menu::SIZE;
    let (mut a, dir, ctx) = day_view("forward-closed-menu", 1);
    let mix = a.session.pim_mut("sample").events.iter_mut().find(|e| e.event.summary == "Sound mix playback").unwrap();
    mix.event.extra.push("X-MICROSOFT-DONOTFORWARDMEETING:TRUE".into());
    mix.event.no_new_times = true;
    a.session.pim_revision += 1;
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    // The menu's lines: those the frame draws once it's open, across, by their height.
    let lines = |shapes: &[egui::Shape]| -> Vec<f32> {
        shapes
            .iter()
            .filter_map(|s| match s {
                egui::Shape::LineSegment { points: [p, q], .. } if (p.y - q.y).abs() < 0.5 && (q.x - p.x).abs() > 20.0 => Some(p.y),
                _ => None,
            })
            .collect()
    };
    let before = lines(&frame_shapes(&ctx, &mut a, vec![], SIZE));
    let mix = shown(&a, "Sound mix playback");
    let menu = right_click(&ctx, &mut a, &mix);
    assert!(menu.iter().any(|t| t == "Accept") && !menu.iter().any(|t| t == "Forward meeting…"), "{menu:?}");
    let mut drawn: Vec<f32> = lines(&frame_shapes(&ctx, &mut a, vec![], SIZE)).into_iter().filter(|y| !before.contains(y)).collect();
    drawn.sort_by(f32::total_cmp);
    assert!(drawn.len() >= 2, "the menu's lines: {drawn:?}");
    assert!(drawn.windows(2).all(|w| w[1] - w[0] > 12.0), "an entry between two lines: {drawn:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The invitation the user sent, opened (from Sent Items, say): their own meeting, nothing on its
/// card to answer, forward or propose (forwarding it was refused only once the names were typed).
#[test]
fn ones_own_invitation_offers_nothing_to_answer() {
    use quatrelle_engine::model::ical::{Attendee, CalEvent};
    let (mut a, dir) = app("forward-own-card");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let riley = ("Riley Moreno", "riley@studio.example");
    let own = CalEvent {
        uid: "budget@studio.example".into(),
        summary: "Budget review".into(),
        start: NOW + 2 * 86_400,
        end: NOW + 2 * 86_400 + 3600,
        organizer: Some(Attendee { email: riley.1.into(), name: riley.0.into(), partstat: "ACCEPTED".into(), ..Default::default() }),
        attendees: vec![Attendee {
            email: "zoe@studio.example".into(),
            name: "Zoe Park".into(),
            partstat: "NEEDS-ACTION".into(),
            rsvp: true,
            ..Default::default()
        }],
        ..Default::default()
    };
    super::proposing::deliver(&mut a, riley, "REQUEST", &own, 1);
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    assert!(a.session.invite().is_some_and(|c| c.organized), "the user's own meeting");
    let nodes = mail_test_nodes(&ctx, &mut a);
    let at = |label: &str| nodes.iter().filter(|(n, _)| n == label).map(|(_, at)| *at).collect::<Vec<_>>();
    for button in ["Accept", "Tentative", "Decline", "Propose new time"] {
        assert!(at(button).is_empty(), "no {button}: {nodes:?}");
    }
    // The message's own Forward stays, in the ribbon and beside Reply all above the card.
    let Some(header) = at("Reply all").iter().map(|p| p.y).max_by(f32::total_cmp) else { panic!("the message open: {nodes:?}") };
    assert!(at("Forward").iter().all(|p| p.y <= header + 1.0), "no Forward on the card: {:?} {header}", at("Forward"));
    let _ = std::fs::remove_dir_all(dir);
}
