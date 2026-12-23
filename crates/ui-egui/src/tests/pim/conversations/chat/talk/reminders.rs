// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: a Talk message's reminder in the Reminders window. Its line and its desktop
//! notification say whose message it is and in which conversation (a guest marked as one), it is
//! told once on the desktop and never as an ordinary Talk notification too, and Open Item goes to
//! the message, the conversation opened if it wasn't. Light and dark.

use quatrelle_engine::model::pim::talk::{NoteActor, NoteKind, Noticed, TalkNote, TalkNotice};
use quatrelle_engine::model::pim::teams::SetReminder;

use super::*;

/// What the fake desktop was told.
#[derive(Default, Debug)]
struct Told {
    /// (key, title) of each reminder's notification.
    reminders: Vec<(String, String)>,
    /// The titles of the conversations' notifications.
    chats: Vec<String>,
}

struct Desk(Rc<RefCell<Told>>);

impl crate::Services for Desk {
    fn clock(&self) -> (i64, i32) {
        (NOW, 0)
    }
    fn open_path(&mut self, _: &std::path::Path) -> Result<(), String> {
        Err("refused".into())
    }
    fn notify_reminder(&mut self, key: &str, title: &str, _body: &str, _snooze: &str, _dismiss: &str, _sound: bool) {
        self.0.borrow_mut().reminders.push((key.into(), title.into()));
    }
    fn notify_chat(&mut self, title: &str, _body: &str, _: &crate::ChatSpot, _: Option<&crate::ChatButtons>, _sound: bool) {
        self.0.borrow_mut().chats.push(title.into());
    }
}

/// The notification Talk sends when a reminder comes due, as the worker reads it.
fn noticed(id: i64, token: &str, message: i64, from: &str, guest: bool) -> TalkNotice {
    TalkNotice {
        note: TalkNote {
            id,
            token: token.into(),
            kind: NoteKind::Reminder { message },
            at: NOW - 60,
            actor: Some(NoteActor { id: from.to_lowercase(), name: from.into(), guest, federated: None }),
            should_notify: true,
            room_name: String::new(),
        },
        what: Noticed::Reminder { message: message.to_string() },
        fresh: true,
    }
}

#[test]
fn a_chat_reminder_renders_with_sender_and_conversation() {
    let (mut a, dir, jobs) = talk_app("talk-reminder-window");
    rooms(&mut a, "sample", vec![room("r1", "Agenda", 300), room("r2", "Budget", 200)], vec![]);
    let told = Rc::new(RefCell::new(Told::default()));
    a.services = Box::new(Desk(told.clone()));
    a.session.module = quatrelle_engine::Module::Mail;
    let notices = vec![noticed(9, "r1", 17, "Carl Diaz", false), noticed(10, "r2", 40, "Visitor", true)];
    let due = vec![
        SetReminder { room: "r1".into(), message: "17".into(), at: NOW - 60 },
        SetReminder { room: "r2".into(), message: "40".into(), at: NOW - 30 },
    ];
    a.session.apply(talk_event(talk::Event::Notices { account: "sample".into(), notices, first: false }));
    a.session.apply(talk_event(talk::Event::Reminders { account: "sample".into(), set_here: vec![], due }));
    let ctx = egui::Context::default();
    let carl = "Reminder: message from Carl Diaz — Agenda";
    let visitor = "Reminder: message from Visitor (guest) — Budget";
    for dark in [false, true] {
        a.ui.dark = Some(dark);
        let drawn = texts(&ctx, &mut a);
        for wanted in [carl, visitor] {
            assert!(drawn.iter().any(|(t, _)| t.starts_with(wanted)), "{wanted:?} in {drawn:?} (dark: {dark})");
        }
        assert!(drawn.iter().any(|(t, _)| t == "2 Reminders"), "the window's title");
    }
    a.ui.dark = Some(false);
    // Told once each on the desktop, with the same words; never as a conversation's news too.
    let titles: Vec<String> = told.borrow().reminders.iter().map(|(_, t)| t.clone()).collect();
    assert_eq!(titles, [carl, visitor]);
    assert!(told.borrow().chats.is_empty(), "{:?}", told.borrow().chats);
    // Open Item, the first picked: Talk shows, the conversation opens at the message.
    let size = egui::vec2(SIZE.0 as f32, SIZE.1 as f32);
    let at = settled_text_at(&ctx, &mut a, "Open Item", size).expect("Open Item drawn");
    jobs.borrow_mut().clear();
    click_at(&ctx, &mut a, at, 1, size);
    assert_eq!(a.session.module, quatrelle_engine::Module::Talk);
    assert_eq!(a.session.talk_chats.open.as_deref(), Some(row_id("sample", "r1").as_str()));
    let asked: Vec<i64> = jobs
        .borrow()
        .iter()
        .filter_map(|j| match j {
            Job::Talk { job: talk::Job::OpenAt { room, message, .. } } if room == "r1" => Some(*message),
            _ => None,
        })
        .collect();
    assert_eq!(asked, [17]);
    let _ = std::fs::remove_dir_all(dir);
}
