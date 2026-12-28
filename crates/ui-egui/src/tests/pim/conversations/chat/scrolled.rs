// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the open conversation, scrolled up in, isn't read: what comes under the view isn't on screen.
//! Its end back there, it is read, once. The same in Teams, in Talk and in Webex. Left scrolled up and
//! opened again, it is where it was: nothing is read before it is drawn there.

use quatrelle_engine::model::pim::webex;

use super::talk::{self as in_talk, talk_app};
use super::webex::{BRUNO, ROOF, space, webex_app};
use super::*;

const SIZE: egui::Vec2 = egui::vec2(1280.0, 800.0);

/// The wheel turned over the messages by `by` points a notch, then the view at rest.
fn wheel(ctx: &egui::Context, a: &mut MailApp, by: f32) {
    let over = Event::PointerMoved(egui::pos2(900.0, 400.0));
    let notch = Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, by),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    };
    for _ in 0..4 {
        wake(ctx, a, vec![over.clone(), notch.clone()]);
    }
    rest(ctx, a);
}

/// A wake and its frame, the window with the focus.
fn wake(ctx: &egui::Context, a: &mut MailApp, events: Vec<Event>) {
    a.logic(ctx);
    frame_sized(ctx, a, events, SIZE);
}

fn rest(ctx: &egui::Context, a: &mut MailApp) {
    for _ in 0..16 {
        wake(ctx, a, vec![]);
    }
}

/// The marks asked for, of any service, those before forgotten.
fn marks(a: &mut MailApp, jobs: &Shared<Job>) -> usize {
    a.flush_jobs();
    let read = |j: &Job| match j {
        Job::Teams { job: teams::Job::Op { op } } => matches!(op, teams::Op::MarkRead { .. }),
        Job::Talk { job } => matches!(job, quatrelle_engine::model::pim::talk::Job::MarkRead { .. }),
        Job::WebexChat { job } => matches!(job, webex::Job::Mark { .. }),
        _ => false,
    };
    let count = jobs.borrow().iter().filter(|j| read(j)).count();
    // What started a worker is kept: what it reports is told by it.
    jobs.borrow_mut().retain(|j| matches!(j, Job::WebexChat { job: webex::Job::Start { .. } }));
    count
}

/// Scrolled up as `comes` brings one more message, it isn't read; back at the end, it is, once.
fn read_at_its_end(name: &str, (mut a, dir, jobs): (MailApp, std::path::PathBuf, Shared<Job>), comes: impl Fn(&mut MailApp, &Shared<Job>)) {
    let ctx = egui::Context::default();
    rest(&ctx, &mut a);
    marks(&mut a, &jobs);
    wheel(&ctx, &mut a, 300.0);
    comes(&mut a, &jobs);
    rest(&ctx, &mut a);
    let texts = texts_of(&frame_shapes(&ctx, &mut a, vec![], SIZE));
    let in_view = texts.iter().any(|(t, r)| t == "The last one" && r.left() > 330.0 && r.bottom() < 800.0);
    assert!(!in_view, "{name}: out of sight: {texts:?}");
    assert_eq!(marks(&mut a, &jobs), 0, "{name}: scrolled up, not read");
    wheel(&ctx, &mut a, -3000.0);
    assert_eq!(marks(&mut a, &jobs), 1, "{name}: read once its end is there");
    rest(&ctx, &mut a);
    assert_eq!(marks(&mut a, &jobs), 0, "{name}: once");
    let _ = std::fs::remove_dir_all(dir);
}

fn line(i: i64) -> String {
    format!("Line {i}")
}

#[test]
fn a_teams_chat_scrolled_up_isnt_read() {
    let of = |i: i64, text: &str| said(&format!("m{i:03}"), user("u-ana", "Ana Exemple"), NOW - 7200 + i * 30, para(vec![words(text)]));
    let app = chat_app("scrolled-teams", group_row(), TEAMS_LINK, (0..80).map(|i| of(i, &line(i))).collect());
    read_at_its_end("Teams", app, |a, _| {
        a.session.teams_apply(teams::Event::Messages { chat: CHAT.into(), messages: vec![of(80, "The last one")], fresh: true, older: false });
        a.session.teams_apply(teams::Event::Chats { rows: vec![ChatRow { unread: 1, ..group_row() }] });
        let news = teams::News {
            chat: CHAT.into(),
            message: "m080".into(),
            sender: "Ana Exemple".into(),
            external: false,
            app: false,
            mentions_me: false,
            chat_name: Some("Support team".into()),
            direct: false,
            hidden: false,
            text: "The last one".into(),
            at: NOW * 1_000,
            ..Default::default()
        };
        a.session.teams_apply(teams::Event::News { news: vec![news] });
    });
}

#[test]
fn a_talk_conversation_scrolled_up_isnt_read() {
    let (mut a, dir, jobs) = talk_app("scrolled-talk");
    let agenda = |last: i64, unread: u32| {
        let room = in_talk::room("r1", "Agenda", NOW - 60 + last);
        vec![quatrelle_engine::model::pim::talk::TalkRoom { unread, ..room }]
    };
    in_talk::rooms(&mut a, "sample", agenda(80, 0), vec![]);
    in_talk::open(&mut a, "r1");
    in_talk::messages(&mut a, "r1", (1..=80).map(|i| in_talk::from("r1", i, user("bob", "Bob"), &line(i))).collect());
    read_at_its_end("Talk", (a, dir, jobs), |a, _| {
        in_talk::messages(a, "r1", vec![in_talk::from("r1", 81, user("bob", "Bob"), "The last one")]);
        in_talk::rooms(a, "sample", agenda(81, 1), vec![]);
    });
}

#[test]
fn a_webex_space_scrolled_up_isnt_read() {
    let (mut a, dir, jobs) = webex_app("scrolled-webex");
    let of = |i: i64, text: &str| super::webex::from(&format!("TT{i:03}"), BRUNO, "Bruno Lemaire", i, text);
    let says = super::webex::list::says;
    says(&mut a, &jobs, webex::Event::Chats { rows: vec![space(ROOF, "Roof", 0)], whole: true });
    a.run("webex.open", json!({"chat": ROOF}));
    let messages = (0..80).map(|i| of(i, &line(i))).collect();
    says(&mut a, &jobs, webex::Event::Messages { chat: ROOF.into(), messages, fresh: true, older: false });
    read_at_its_end("Webex", (a, dir, jobs), |a, jobs| {
        says(a, jobs, webex::Event::Messages { chat: ROOF.into(), messages: vec![of(80, "The last one")], fresh: true, older: true });
        says(a, jobs, webex::Event::Chats { rows: vec![space(ROOF, "Roof", 1)], whole: false });
    });
}

#[test]
fn a_conversation_opened_again_where_it_was_scrolled_up_isnt_read() {
    let (mut a, dir, jobs) = webex_app("scrolled-again");
    let ctx = egui::Context::default();
    let of = |i: i64, text: &str| super::webex::from(&format!("TT{i:03}"), BRUNO, "Bruno Lemaire", i, text);
    let says = super::webex::list::says;
    let rows = |unread: u32| vec![space(ROOF, "Roof", unread), space("TTother", "Garden", 0)];
    let messages = |count: i64| (0..count).map(|i| of(i, &line(i))).collect::<Vec<_>>();
    says(&mut a, &jobs, webex::Event::Chats { rows: rows(0), whole: true });
    a.run("webex.open", json!({"chat": ROOF}));
    says(&mut a, &jobs, webex::Event::Messages { chat: ROOF.into(), messages: messages(80), fresh: true, older: false });
    rest(&ctx, &mut a);
    wheel(&ctx, &mut a, 300.0);
    a.run("webex.open", json!({"chat": "TTother"}));
    rest(&ctx, &mut a);
    says(&mut a, &jobs, webex::Event::Chats { rows: rows(1), whole: true });
    marks(&mut a, &jobs);
    a.run("webex.open", json!({"chat": ROOF}));
    says(&mut a, &jobs, webex::Event::Messages { chat: ROOF.into(), messages: messages(81), fresh: true, older: false });
    rest(&ctx, &mut a);
    assert_eq!(marks(&mut a, &jobs), 0, "its end was never on screen");
    wheel(&ctx, &mut a, -3000.0);
    assert_eq!(marks(&mut a, &jobs), 1, "read once it is");
    let _ = std::fs::remove_dir_all(dir);
}

/// Opened at a message far above by a notification, a space isn't read before it was drawn there.
#[test]
fn a_space_opened_at_an_older_message_isnt_read() {
    let (mut a, dir, jobs) = webex_app("scrolled-to-message");
    let ctx = egui::Context::default();
    let of = |i: i64, text: &str| super::webex::from(&format!("TT{i:03}"), BRUNO, "Bruno Lemaire", i, text);
    let says = super::webex::list::says;
    says(&mut a, &jobs, webex::Event::Chats { rows: vec![space(ROOF, "Roof", 1), space("TTother", "Garden", 0)], whole: true });
    a.run("webex.open", json!({"chat": "TTother"}));
    rest(&ctx, &mut a);
    marks(&mut a, &jobs);
    a.run("webex.open", json!({"chat": ROOF}));
    crate::panes::webex::go_to(&mut a.ui.conversations, ROOF, "TT003");
    let messages = (0..80).map(|i| of(i, &line(i))).collect();
    says(&mut a, &jobs, webex::Event::Messages { chat: ROOF.into(), messages, fresh: true, older: false });
    rest(&ctx, &mut a);
    let texts = texts_of(&frame_shapes(&ctx, &mut a, vec![], SIZE));
    assert!(texts.iter().any(|(t, _)| t == "Line 3") && !texts.iter().any(|(t, r)| t == "Line 79" && r.bottom() < 800.0 && r.left() > 330.0));
    assert_eq!(marks(&mut a, &jobs), 0, "its end was never on screen");
    wheel(&ctx, &mut a, -6000.0);
    assert_eq!(marks(&mut a, &jobs), 1, "read once it is");
    let _ = std::fs::remove_dir_all(dir);
}

/// Read higher up with the window full, a conversation stays where it is as new messages come in at
/// its end and the oldest go above; back at its end, it follows them.
#[test]
fn a_full_window_read_higher_up_stays_there_as_new_messages_come() {
    let line = |i: i64| {
        let from = user(if i % 2 == 0 { "u-ana" } else { ME }, "Ana Exemple");
        said(&format!("m{i:03}"), from, NOW - 30_000 + i * 30, para(vec![words(&format!("Line {i}"))]))
    };
    let held = WINDOW_MAX as i64;
    let (mut a, dir, _) = chat_app("teams-chat-full-up", group_row(), TEAMS_LINK, (0..held).map(line).collect());
    let ctx = egui::Context::default();
    settled_at(&ctx, &mut a, (1280, 800));
    let comes = |a: &mut MailApp, i: i64| {
        a.session.teams_apply(teams::Event::Messages { chat: CHAT.into(), messages: vec![line(i)], fresh: true, older: false });
        rest(&ctx, a);
        texts_of(&frame_shapes(&ctx, a, vec![], SIZE))
    };
    wheel(&ctx, &mut a, 900.0);
    let texts = texts_of(&frame_shapes(&ctx, &mut a, vec![], SIZE));
    let (read, was) = texts.iter().find(|(t, r)| t.starts_with("Line ") && r.top() > 250.0 && r.bottom() < 600.0).cloned().expect("a line in view");
    for i in held..held + 5 {
        let now = rect_of(&comes(&mut a, i), |t| t == read).unwrap_or_else(|| panic!("{read} gone at message {i}"));
        assert!((now.top() - was.top()).abs() < 4.0, "message {i}: {read} moved: {was:?} → {now:?}");
    }
    assert_eq!(a.session.teams.window.len(), WINDOW_MAX);
    wheel(&ctx, &mut a, -9_000.0);
    let texts = comes(&mut a, held + 5);
    let newest = rect_of(&texts, |t| *t == format!("Line {}", held + 5)).expect("the newest drawn");
    assert!(newest.bottom() < 800.0, "at the end, it follows: {newest:?}");
    let _ = std::fs::remove_dir_all(dir);
}
