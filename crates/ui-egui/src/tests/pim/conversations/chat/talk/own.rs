// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: one's own presence in Talk. The button at the top of the list names the status and its
//! message (and is not there without a server that has the user status app), a choice in its menu
//! runs `talk.setStatus` for the account, the window of a message runs `talk.setStatusMessage`
//! (a ready-made message by its id, or the text typed), and a window quiet for five minutes tells
//! the engine, a key or a movement telling it again that the user is back. With
//! `QUATRELLE_FRAME_PNG` set to a folder, the menu and the window are painted there, light and dark.

use quatrelle_engine::model::pim::talk::{ClearAfter, Predefined, StatusChange, StatusKind, TalkOwn, TalkStatus};

use super::super::super::super::list::follow_up::{Textures, frame_with_size};
use super::*;

fn size() -> egui::Vec2 {
    egui::vec2(SIZE.0 as f32, SIZE.1 as f32)
}

/// The sample's server has the user status app (it didn't, as `signed_in` made it).
fn status_app(a: &mut MailApp, on: bool) {
    let caps = NextcloudCaps { talk: true, chat: true, user_status: on, ..Default::default() };
    a.session.apply(MailEvent::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
}

fn own(a: &mut MailApp, kind: StatusKind, icon: &str, message: &str) {
    let status = TalkStatus { kind, icon: icon.into(), message: message.into(), clear_at: 0 };
    a.session.apply(talk_event(talk::Event::Own { account: "sample".into(), own: Some(TalkOwn { status, user_defined: true }) }));
}

/// The status changes the backend was handed.
fn changes(jobs: &Shared<Job>) -> Vec<StatusChange> {
    jobs.borrow()
        .iter()
        .filter_map(|j| match j {
            Job::Talk { job: talk::Job::SetStatus { account, change, .. } } if account == "sample" => Some(change.clone()),
            _ => None,
        })
        .collect()
}

fn ready(id: &str, icon: &str, message: &str, clear: ClearAfter) -> Predefined {
    Predefined { id: id.into(), icon: icon.into(), message: message.into(), clear }
}

/// A frame at `time` seconds (egui's own), with `events`.
fn frame_at(ctx: &egui::Context, a: &mut MailApp, time: f64, events: Vec<egui::Event>) {
    let input =
        egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size())), time: Some(time), events, ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
}

/// The idle jobs the backend was handed: whether each says away.
fn idles(jobs: &Shared<Job>) -> Vec<bool> {
    jobs.borrow()
        .iter()
        .filter_map(|j| match j {
            Job::Talk { job: talk::Job::Idle { account, away } } if account == "sample" => Some(*away),
            _ => None,
        })
        .collect()
}

/// The button says the status as the server has it, and its message with its icon; before the
/// server has said, it only invites to set one.
#[test]
fn the_status_button_names_the_status_and_its_message() {
    let (mut a, dir, _) = talk_app("talk-own-button");
    status_app(&mut a, true);
    rooms(&mut a, "sample", vec![room("r1", "Agenda", 300)], vec![]);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let shown = texts(&ctx, &mut a);
    assert!(rect_of(&shown, "Set your status").is_some(), "before the server said: {shown:?}");
    own(&mut a, StatusKind::Dnd, "\u{1F4C5}", "In a meeting");
    let shown = texts(&ctx, &mut a);
    let (word, message) = (rect_of(&shown, "Do not disturb"), rect_of(&shown, "\u{1F4C5} In a meeting"));
    let (word, message) = (word.unwrap_or_else(|| panic!("{shown:?}")), message.unwrap_or_else(|| panic!("{shown:?}")));
    assert!((word.center().y - message.center().y).abs() < 4.0 && message.left() >= word.right(), "one row: {word:?} {message:?}");
    assert!(word.left() < 120.0, "at the top of the list, not in the open room's pane: {word:?}");
    let named = labelled(&ctx, &mut a);
    assert!(named.iter().any(|(l, _)| l == "Do not disturb, \u{1F4C5} In a meeting"), "said to a screen reader: {named:?}");
    // A message past its time is not drawn.
    let mut stale = TalkStatus { kind: StatusKind::Away, icon: String::new(), message: "Lunch".into(), clear_at: NOW - 5 };
    a.session.apply(talk_event(talk::Event::Own { account: "sample".into(), own: Some(TalkOwn { status: stale.clone(), user_defined: true }) }));
    let shown = texts(&ctx, &mut a);
    assert!(rect_of(&shown, "Away").is_some() && rect_of(&shown, "Lunch").is_none(), "{shown:?}");
    stale.clear_at = 0;
    let _ = std::fs::remove_dir_all(dir);
}

/// Without the user status app there is no button, with it there is; and not for a server that
/// can't chat.
#[test]
fn the_button_is_hidden_without_the_app() {
    let (mut a, dir, _) = talk_app("talk-own-hidden");
    rooms(&mut a, "sample", vec![room("r1", "Agenda", 300)], vec![]);
    let ctx = egui::Context::default();
    let shown = texts(&ctx, &mut a);
    assert!(rect_of(&shown, "Set your status").is_none(), "no app: {shown:?}");
    assert!(rect_of(&shown, "New conversation").is_some() && rect_of(&shown, "Filter").is_some());
    status_app(&mut a, true);
    let shown = texts(&ctx, &mut a);
    assert!(rect_of(&shown, "Set your status").is_some(), "{shown:?}");
    status_app(&mut a, false);
    let shown = texts(&ctx, &mut a);
    assert!(rect_of(&shown, "Set your status").is_none(), "the app taken away: {shown:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// A choice in the menu runs `talk.setStatus` with the kind, for the account.
#[test]
fn a_choice_in_the_menu_runs_set_status_with_its_params() {
    let (mut a, dir, jobs) = talk_app("talk-own-menu");
    status_app(&mut a, true);
    rooms(&mut a, "sample", vec![room("r1", "Agenda", 300)], vec![]);
    own(&mut a, StatusKind::Online, "", "In a meeting");
    let ctx = egui::Context::default();
    let _ = texts(&ctx, &mut a);
    let at = text_at(&frame_shapes(&ctx, &mut a, vec![], size()), "Available").expect("the button");
    click_at(&ctx, &mut a, at, 1, size());
    let shapes = {
        for _ in 0..6 {
            frame(&ctx, &mut a, vec![]);
        }
        frame_shapes(&ctx, &mut a, vec![], size())
    };
    let shown = texts_of(&shapes);
    for wanted in ["Away", "Do not disturb", "Invisible", "Set a message…", "Clear the message"] {
        assert!(rect_of(&shown, wanted).is_some(), "{wanted:?} in the menu: {shown:?}");
    }
    assert!(rect_of(&shown, "For all my accounts").is_none(), "one account: no choice of account: {shown:?}");
    jobs.borrow_mut().clear();
    let dnd = text_at(&shapes, "Do not disturb").expect("the menu's entry");
    click_at(&ctx, &mut a, dnd, 1, size());
    frame(&ctx, &mut a, vec![]);
    assert_eq!(changes(&jobs), [StatusChange::Kind(StatusKind::Dnd)], "{:?}", jobs.borrow());
    // Clear the message runs its command.
    jobs.borrow_mut().clear();
    let at = text_at(&frame_shapes(&ctx, &mut a, vec![], size()), "Available").expect("the button");
    click_at(&ctx, &mut a, at, 1, size());
    for _ in 0..6 {
        frame(&ctx, &mut a, vec![]);
    }
    let clear = text_at(&frame_shapes(&ctx, &mut a, vec![], size()), "Clear the message").expect("in the menu");
    click_at(&ctx, &mut a, clear, 1, size());
    frame(&ctx, &mut a, vec![]);
    assert_eq!(changes(&jobs), [StatusChange::ClearMessage], "{:?}", jobs.borrow());
    let _ = std::fs::remove_dir_all(dir);
}

/// The window: a ready-made message picked fills the fields and goes by its id with its own time;
/// typed text goes as typed with the time chosen.
#[test]
fn the_message_window_sets_a_ready_made_or_a_typed_message() {
    let (mut a, dir, jobs) = talk_app("talk-own-box");
    status_app(&mut a, true);
    rooms(&mut a, "sample", vec![room("r1", "Agenda", 300)], vec![]);
    own(&mut a, StatusKind::Online, "", "");
    a.act(crate::Action::Run("talk.predefinedStatuses", json!({"account": "sample"})));
    let _ = texts(&egui::Context::default(), &mut a);
    let ask = jobs
        .borrow()
        .iter()
        .find_map(|j| match j {
            Job::Talk { job: talk::Job::Predefined { ask, .. } } => Some(*ask),
            _ => None,
        })
        .expect("the ready-made messages are asked for");
    let list =
        vec![ready("meeting", "\u{1F4C5}", "In a meeting", ClearAfter::Minutes(60)), ready("vacation", "\u{1F334}", "On holiday", ClearAfter::Week)];
    a.session.apply(talk_event(talk::Event::Predefined { account: "sample".into(), ask, list }));
    a.ui.dialog = Some(crate::dialogs::Dialog::TalkStatus(crate::panes::talk::status::StatusBox::new("sample", false)));
    let ctx = egui::Context::default();
    let shown = texts(&ctx, &mut a);
    for wanted in ["Status message", "Clear after", "Don't clear", "Save", "\u{1F4C5} In a meeting", "\u{1F334} On holiday"] {
        assert!(shown.iter().any(|(t, _)| t == wanted), "{wanted:?} in {shown:?}");
    }
    // A ready-made one: picked, then saved.
    let at = settled_text_at(&ctx, &mut a, "\u{1F4C5} In a meeting", size()).expect("its row");
    click_at(&ctx, &mut a, at, 1, size());
    let shown = texts(&ctx, &mut a);
    assert!(rect_of(&shown, "1 hour").is_some(), "its own time is chosen: {shown:?}");
    jobs.borrow_mut().clear();
    let save = settled_text_at(&ctx, &mut a, "Save", size()).expect("Save");
    click_at(&ctx, &mut a, save, 1, size());
    frame(&ctx, &mut a, vec![]);
    let asked = changes(&jobs);
    assert!(matches!(asked.as_slice(), [StatusChange::Predefined { id, clear_at }] if id == "meeting" && *clear_at == NOW + 3600), "{asked:?}");
    assert!(a.ui.dialog.is_none(), "the window closes");
    // A typed one.
    let mut b = crate::panes::talk::status::StatusBox::new("sample", false);
    b.message = "Out for lunch".into();
    b.icon = "\u{1F37D}".into();
    b.clear = "30m".into();
    a.ui.dialog = Some(crate::dialogs::Dialog::TalkStatus(b));
    jobs.borrow_mut().clear();
    let save = settled_text_at(&ctx, &mut a, "Save", size()).expect("Save");
    click_at(&ctx, &mut a, save, 1, size());
    frame(&ctx, &mut a, vec![]);
    let asked = changes(&jobs);
    assert_eq!(asked, [StatusChange::Custom { icon: "\u{1F37D}".into(), text: "Out for lunch".into(), clear_at: NOW + 1800 }]);
    let _ = std::fs::remove_dir_all(dir);
}

/// A message set elsewhere, longer than the 80 characters that can be set here, opens cut to them
/// (and without the "…" it was cut for showing with); a ready-made message is not offered for all
/// of several accounts, the server's list being one server's.
#[test]
fn the_message_window_opens_within_what_can_be_set() {
    let (mut a, dir, _) = talk_app("talk-own-long");
    status_app(&mut a, true);
    rooms(&mut a, "sample", vec![room("r1", "Agenda", 300)], vec![]);
    let long = "word ".repeat(40);
    own(&mut a, StatusKind::Online, "", &long);
    let ctx = egui::Context::default();
    let _ = texts(&ctx, &mut a);
    let at = text_at(&frame_shapes(&ctx, &mut a, vec![], size()), "Available").expect("the button");
    click_at(&ctx, &mut a, at, 1, size());
    for _ in 0..6 {
        frame(&ctx, &mut a, vec![]);
    }
    let set = text_at(&frame_shapes(&ctx, &mut a, vec![], size()), "Set a message…").expect("in the menu");
    click_at(&ctx, &mut a, set, 1, size());
    frame(&ctx, &mut a, vec![]);
    let Some(crate::dialogs::Dialog::TalkStatus(b)) = &a.ui.dialog else { panic!("the window opens") };
    let held = b.message.chars().count();
    assert!(held > 0 && held <= quatrelle_engine::model::pim::talk::SET_TEXT, "{held}: {:?}", b.message);
    assert!(!b.message.ends_with('…') && b.message.starts_with("word word"), "{:?}", b.message);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_ready_made_message_is_not_offered_for_all_of_several_accounts() {
    let (mut a, dir, jobs) = talk_app("talk-own-all");
    status_app(&mut a, true);
    let b = a.session.run("account.add", &json!({"email": "b@example.org", "local": true})).unwrap()["account"].as_str().unwrap().to_string();
    signed_in(&mut a, &b);
    let caps = NextcloudCaps { talk: true, chat: true, user_status: true, ..Default::default() };
    a.session.apply(MailEvent::NextcloudChecked { account: b.clone(), caps: Some(caps), error: None, token_user: None });
    a.act(crate::Action::Run("talk.predefinedStatuses", json!({"account": "sample"})));
    let _ = texts(&egui::Context::default(), &mut a);
    let ask = jobs
        .borrow()
        .iter()
        .find_map(|j| match j {
            Job::Talk { job: talk::Job::Predefined { ask, .. } } => Some(*ask),
            _ => None,
        })
        .expect("asked");
    a.session.apply(talk_event(talk::Event::Predefined {
        account: "sample".into(),
        ask,
        list: vec![ready("meeting", "\u{1F4C5}", "In a meeting", ClearAfter::Never)],
    }));
    let ctx = egui::Context::default();
    for (all, offered) in [(false, true), (true, false)] {
        a.ui.dialog = Some(crate::dialogs::Dialog::TalkStatus(crate::panes::talk::status::StatusBox::new("sample", all)));
        let shown = texts(&ctx, &mut a);
        assert_eq!(rect_of(&shown, "\u{1F4C5} In a meeting").is_some(), offered, "all={all}: {shown:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// A window quiet for five minutes tells the engine; a movement tells it the user is back.
#[test]
fn a_quiet_window_tells_the_engine_it_is_away() {
    let (mut a, dir, jobs) = talk_app("talk-own-idle");
    status_app(&mut a, true);
    let ctx = egui::Context::default();
    frame_at(&ctx, &mut a, 1000.0, vec![]);
    frame_at(&ctx, &mut a, 1100.0, vec![]);
    frame_at(&ctx, &mut a, 1299.0, vec![]);
    frame_at(&ctx, &mut a, 1299.5, vec![]);
    assert!(idles(&jobs).is_empty(), "five minutes aren't up: {:?}", jobs.borrow());
    frame_at(&ctx, &mut a, 1301.0, vec![]);
    frame_at(&ctx, &mut a, 1302.0, vec![]);
    frame_at(&ctx, &mut a, 1900.0, vec![]);
    assert_eq!(idles(&jobs), [true], "told once");
    frame_at(&ctx, &mut a, 1901.0, vec![egui::Event::PointerMoved(egui::pos2(40.0, 40.0))]);
    frame_at(&ctx, &mut a, 1902.0, vec![]);
    assert_eq!(idles(&jobs), [true, false], "a movement: back");
    frame_at(&ctx, &mut a, 1903.0, vec![]);
    assert_eq!(idles(&jobs), [true, false], "nothing more for a window that is active");
    // Quiet again after another five minutes.
    frame_at(&ctx, &mut a, 2250.0, vec![]);
    frame_at(&ctx, &mut a, 2251.0, vec![]);
    assert_eq!(idles(&jobs), [true, false, true]);
    let _ = std::fs::remove_dir_all(dir);
}

/// The menu and the window painted, light and dark.
#[test]
fn talk_status_menu_light_dark() {
    let (mut a, dir, _) = talk_app("talk-own-frame-menu");
    status_app(&mut a, true);
    rooms(&mut a, "sample", vec![room("r1", "Agenda", 300)], vec![]);
    own(&mut a, StatusKind::Away, "\u{1F334}", "On holiday");
    let ctx = egui::Context::default();
    let _ = texts(&ctx, &mut a);
    let at = text_at(&frame_shapes(&ctx, &mut a, vec![], size()), "Away").expect("the button");
    click_at(&ctx, &mut a, at, 1, size());
    let pictures = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
    let mut tex = Textures::default();
    for (dark, theme) in [(false, "light"), (true, "dark")] {
        a.ui.dark = Some(dark);
        for _ in 0..8 {
            frame_with_size(&ctx, &mut a, &mut tex, vec![], None, SIZE);
        }
        let png = pictures.as_ref().map(|d| d.join(format!("talk-status-menu-{theme}.png")));
        let (_, shapes) = frame_with_size(&ctx, &mut a, &mut tex, vec![], png, SIZE);
        let shown = texts_of(&shapes);
        for wanted in ["Available", "Do not disturb", "Invisible", "Set a message…", "Clear the message"] {
            assert!(rect_of(&shown, wanted).is_some(), "{theme}: {wanted:?} in {shown:?}");
        }
    }
    a.ui.dark = Some(false);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn talk_status_box_light_dark() {
    let (mut a, dir, jobs) = talk_app("talk-own-frame-box");
    status_app(&mut a, true);
    rooms(&mut a, "sample", vec![room("r1", "Agenda", 300)], vec![]);
    a.act(crate::Action::Run("talk.predefinedStatuses", json!({"account": "sample"})));
    let _ = texts(&egui::Context::default(), &mut a);
    let ask = jobs
        .borrow()
        .iter()
        .find_map(|j| match j {
            Job::Talk { job: talk::Job::Predefined { ask, .. } } => Some(*ask),
            _ => None,
        })
        .expect("asked");
    let list = (0..60).map(|i| ready(&format!("m{i}"), "\u{1F4C5}", &format!("Ready-made message {i}"), ClearAfter::Minutes(15 + i))).collect();
    a.session.apply(talk_event(talk::Event::Predefined { account: "sample".into(), ask, list }));
    let mut b = crate::panes::talk::status::StatusBox::new("sample", false);
    b.message = "Out for lunch".into();
    a.ui.dialog = Some(crate::dialogs::Dialog::TalkStatus(b));
    let ctx = egui::Context::default();
    let pictures = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
    let mut tex = Textures::default();
    for (dark, theme) in [(false, "light"), (true, "dark")] {
        a.ui.dark = Some(dark);
        for _ in 0..8 {
            frame_with_size(&ctx, &mut a, &mut tex, vec![], None, SIZE);
        }
        let png = pictures.as_ref().map(|d| d.join(format!("talk-status-box-{theme}.png")));
        let (_, shapes) = frame_with_size(&ctx, &mut a, &mut tex, vec![], png, SIZE);
        let shown = texts_of(&shapes);
        for wanted in ["Status message", "Clear after", "Save", "\u{1F4C5} Ready-made message 0"] {
            assert!(shown.iter().any(|(t, _)| t == wanted), "{theme}: {wanted:?} in {shown:?}");
        }
    }
    a.ui.dark = Some(false);
    let _ = std::fs::remove_dir_all(dir);
}
