// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: a Talk call that rings. The ring reaches the desktop's services (the notification
//! with Join and Ignore), Join runs `talk.joinRinging` and the address it gives is opened, a
//! second call is told without sound, a notification clicked brings the conversation, a button
//! pressed for a call that stopped ringing does nothing, and the bar over the window says who calls
//! (a guest marked), light and dark. With `QUATRELLE_FRAME_PNG` set to a folder, the window is
//! painted there.

use quatrelle_engine::model::pim::talk::{NoteActor, NoteKind, Noticed, TalkNote, TalkNotice};

use super::super::super::super::list::follow_up::{Textures, frame_with_size};
use super::*;
use crate::{ChatNoteAction, ChatSpot, RingAction};

/// What the fake desktop was told, and what it answers.
#[derive(Default, Debug)]
struct Heard {
    /// (chat, title, body, join, ignore, sound).
    rings: Vec<(String, String, String, String, String, bool)>,
    stops: Vec<String>,
    /// (title, body, chat, sound).
    told: Vec<(String, String, String, bool)>,
    opened: Vec<String>,
    /// What the notifications' buttons answer at the next frame.
    actions: Vec<(String, RingAction)>,
    /// What the notification clicked was about, and what was done on it.
    answered: Vec<(ChatSpot, ChatNoteAction)>,
}

/// A conversation of Talk, at no message.
fn spot(chat: &str) -> ChatSpot {
    ChatSpot { service: quatrelle_engine::ChatService::Talk, chat: chat.into(), message: String::new(), thread: None }
}

struct Desk(Rc<RefCell<Heard>>);

impl crate::Services for Desk {
    fn clock(&self) -> (i64, i32) {
        (NOW, 0)
    }
    fn open_path(&mut self, _: &std::path::Path) -> Result<(), String> {
        Err("refused".into())
    }
    fn open_url(&mut self, url: &str) -> Result<(), String> {
        self.0.borrow_mut().opened.push(url.to_string());
        Ok(())
    }
    fn ring(&mut self, chat: &str, title: &str, body: &str, join: &str, ignore: &str, sound: bool) {
        self.0.borrow_mut().rings.push((chat.into(), title.into(), body.into(), join.into(), ignore.into(), sound));
    }
    fn stop_ring(&mut self, chat: &str) {
        self.0.borrow_mut().stops.push(chat.into());
    }
    fn take_ring_actions(&mut self) -> Vec<(String, RingAction)> {
        std::mem::take(&mut self.0.borrow_mut().actions)
    }
    fn notify_chat(&mut self, title: &str, body: &str, about: &ChatSpot, _: Option<&crate::ChatButtons>, sound: bool) {
        self.0.borrow_mut().told.push((title.into(), body.into(), about.chat.clone(), sound));
    }
    fn take_chat_answers(&mut self) -> Vec<(ChatSpot, ChatNoteAction)> {
        std::mem::take(&mut self.0.borrow_mut().answered)
    }
}

/// The app in Talk with rooms Agenda (r1) and Budget (r2), and the fake desktop.
fn ringing_app(name: &str) -> (MailApp, std::path::PathBuf, Rc<RefCell<Heard>>) {
    let (mut a, dir, _) = talk_app(name);
    rooms(&mut a, "sample", vec![TalkRoom { call: true, ..room("r1", "Agenda", 300) }, TalkRoom { call: true, ..room("r2", "Budget", 200) }], vec![]);
    let heard = Rc::new(RefCell::new(Heard::default()));
    a.services = Box::new(Desk(heard.clone()));
    (a, dir, heard)
}

fn calling(id: i64, token: &str, guest: bool) -> TalkNotice {
    TalkNotice {
        note: TalkNote {
            id,
            token: token.into(),
            kind: NoteKind::Call,
            at: NOW,
            actor: Some(NoteActor { id: "bob".into(), name: "Bob".into(), guest, federated: None }),
            should_notify: true,
            room_name: String::new(),
        },
        what: Noticed::Ringing,
        fresh: true,
    }
}

fn notices(a: &mut MailApp, list: Vec<TalkNotice>) {
    a.session.apply(talk_event(talk::Event::Notices { account: "sample".into(), notices: list, first: false }));
}

/// A call rings: the desktop is told once, with the buttons' words and the sound on; Join runs the
/// command, the call's address (built from the token and the account's server) is opened, and the
/// ring is told to stop; a button pressed after that does nothing.
#[test]
fn a_ring_reaches_the_services_and_join_runs_the_command() {
    let (mut a, dir, heard) = ringing_app("talk-ring-join");
    let ctx = egui::Context::default();
    let row = row_id("sample", "r1");
    notices(&mut a, vec![calling(7, "r1", false)]);
    a.logic(&ctx);
    a.logic(&ctx);
    let told = heard.borrow().rings.clone();
    assert_eq!(told, [(row.clone(), "Bob is calling you".into(), "Agenda".into(), "Join".into(), "Ignore".into(), true)]);
    heard.borrow_mut().actions.push((row.clone(), RingAction::Join));
    a.logic(&ctx);
    a.logic(&ctx);
    assert_eq!(heard.borrow().opened, ["https://cloud.example/call/r1"]);
    assert_eq!(heard.borrow().stops, std::slice::from_ref(&row));
    // The ring is over: a late press does nothing (no notice, no second opening).
    heard.borrow_mut().actions.push((row.clone(), RingAction::Join));
    heard.borrow_mut().actions.push((row, RingAction::Ignore));
    a.logic(&ctx);
    a.logic(&ctx);
    assert_eq!((heard.borrow().opened.len(), heard.borrow().stops.len()), (1, 1));
    assert!(a.session.talk_ringing().is_none());
    let _ = std::fs::remove_dir_all(dir);
}

/// Ignore stops the ring and opens nothing.
#[test]
fn ignore_stops_the_ring_and_opens_nothing() {
    let (mut a, dir, heard) = ringing_app("talk-ring-ignore");
    let ctx = egui::Context::default();
    let row = row_id("sample", "r1");
    notices(&mut a, vec![calling(7, "r1", false)]);
    a.logic(&ctx);
    heard.borrow_mut().actions.push((row.clone(), RingAction::Ignore));
    a.logic(&ctx);
    a.logic(&ctx);
    assert_eq!((heard.borrow().stops.clone(), heard.borrow().opened.len()), (vec![row], 0));
    let _ = std::fs::remove_dir_all(dir);
}

/// A second call while one rings is told on the desktop without sound; its bar waits.
#[test]
fn a_second_call_is_told_without_sound() {
    let (mut a, dir, heard) = ringing_app("talk-ring-second");
    let ctx = egui::Context::default();
    notices(&mut a, vec![calling(1, "r1", false), calling(2, "r2", true)]);
    a.logic(&ctx);
    let h = heard.borrow();
    assert_eq!(h.rings.len(), 1, "{:?}", h.rings);
    assert_eq!(h.told, [("Bob (guest) is calling you".to_string(), "Budget".to_string(), row_id("sample", "r2"), false)]);
    drop(h);
    assert_eq!(a.session.talk_ringing().map(|r| r.note), Some(1));
    let _ = std::fs::remove_dir_all(dir);
}

/// A call the server says not to tell (do not disturb), or with Talk's notifications off, shows
/// only in the window's bar: nothing goes to the desktop, ringing or waiting.
#[test]
fn a_call_under_do_not_disturb_is_not_told_on_the_desktop() {
    let (mut a, dir, heard) = ringing_app("talk-ring-dnd");
    let ctx = egui::Context::default();
    let (mut first, mut second) = (calling(1, "r1", false), calling(2, "r2", false));
    first.note.should_notify = false;
    second.note.should_notify = false;
    notices(&mut a, vec![first, second]);
    a.logic(&ctx);
    a.logic(&ctx);
    assert!(heard.borrow().rings.is_empty() && heard.borrow().told.is_empty(), "{:?}", heard.borrow());
    assert_eq!(a.session.talk_ringing().map(|r| r.note), Some(1), "the bar is there");
    let _ = std::fs::remove_dir_all(dir);
}

/// A notification clicked, or the call's own notification pressed, brings the conversation; a
/// conversation that isn't listed is left be.
#[test]
fn a_notification_clicked_opens_the_conversation() {
    let (mut a, dir, heard) = ringing_app("talk-ring-click");
    let ctx = egui::Context::default();
    heard.borrow_mut().answered = vec![(spot(&row_id("sample", "r2")), ChatNoteAction::Open)];
    a.logic(&ctx);
    assert_eq!(a.session.talk_chats.open, Some(row_id("sample", "r2")));
    heard.borrow_mut().actions.push((row_id("sample", "r1"), RingAction::Open));
    a.logic(&ctx);
    assert_eq!(a.session.talk_chats.open, Some(row_id("sample", "r1")));
    heard.borrow_mut().answered = vec![(spot("sample:gone"), ChatNoteAction::Open)];
    a.logic(&ctx);
    assert_eq!(a.session.talk_chats.open, Some(row_id("sample", "r1")));
    let _ = std::fs::remove_dir_all(dir);
}

/// The bar over the window, whichever module is shown: the headline with the guest marked, the
/// conversation, and the two buttons, inside the window, light and dark.
#[test]
fn the_call_bar_says_who_calls_light_and_dark() {
    let (mut a, dir, _) = ringing_app("talk-ring-bar");
    notices(&mut a, vec![calling(7, "r1", true)]);
    let (ctx, mut tex) = (egui::Context::default(), Textures::default());
    let pictures = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
    for module in [quatrelle_engine::Module::Mail, quatrelle_engine::Module::Talk] {
        a.session.module = module;
        for (dark, theme) in [(false, "light"), (true, "dark")] {
            a.ui.dark = Some(dark);
            for _ in 0..8 {
                frame_with_size(&ctx, &mut a, &mut tex, vec![], None, (1280, 500));
            }
            let png = pictures.as_ref().map(|d| d.join(format!("talk-call-bar-{module:?}-{theme}.png")));
            let (_, shapes) = frame_with_size(&ctx, &mut a, &mut tex, vec![], png, (1280, 500));
            let drawn = texts_of(&shapes);
            for wanted in ["Bob (guest) is calling you", "Agenda", "Join", "Ignore"] {
                // The rightmost: the ribbon in Mail has an Ignore of its own.
                let r = drawn.iter().filter(|(t, _)| t == wanted).map(|(_, r)| *r).max_by(|a, b| a.left().total_cmp(&b.left()));
                let r = r.unwrap_or_else(|| panic!("{wanted:?} in {drawn:?} ({module:?}, {theme})"));
                assert!(r.left() >= 0.0 && r.right() <= 1280.0 && r.top() < 260.0, "{wanted:?} at {r:?}");
            }
            let at = |w: &str| drawn.iter().filter(|(t, _)| t == w).map(|(_, r)| *r).max_by(|a, b| a.left().total_cmp(&b.left()));
            let (join, ignore) = (at("Join"), at("Ignore"));
            assert!(join.zip(ignore).is_some_and(|(j, i)| j.right() <= i.left() && i.right() > 1200.0), "Join, Ignore: {join:?} {ignore:?}");
        }
    }
    // Once the ring is over the bar goes.
    a.session.apply(talk_event(talk::Event::Notices { account: "sample".into(), notices: vec![], first: false }));
    a.session.take_talk_ring_changes();
    for _ in 0..6 {
        frame_with_size(&ctx, &mut a, &mut tex, vec![], None, (1280, 500));
    }
    let (_, shapes) = frame_with_size(&ctx, &mut a, &mut tex, vec![], None, (1280, 500));
    assert!(!texts_of(&shapes).iter().any(|(t, r)| t == "Ignore" && r.right() > 1200.0), "the bar is gone");
    a.ui.dark = Some(false);
    let _ = std::fs::remove_dir_all(dir);
}
