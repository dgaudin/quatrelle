// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: a Talk message's menu. The bar over a message ends with a "More actions" button, the
//! secondary click on a bubble opens the same menu, and every gesture of the bar is in it;
//! forwarding opens the destination with the text in its box and sends nothing; a private reply to
//! someone no conversation of two is listed with is a draft that goes (and makes the room) only on
//! Send; the band of pinned messages goes to the message; the box that takes a reminder's date
//! refuses one past a year; light and dark.

use quatrelle_engine::model::pim::talk::{self, row_id};
use quatrelle_engine::model::pim::teams::{ChatMessage, PinnedMessage, Sender};

use super::super::talk::{from, messages, talk_event};
use super::*;

fn bob() -> Sender {
    Sender::User { id: "bob".into(), name: "Bob".into(), identity_type: None, tenant_id: None }
}

fn ana() -> Sender {
    Sender::User { id: "ana".into(), name: "Ana".into(), identity_type: None, tenant_id: None }
}

fn message_caps(a: &mut MailApp) {
    let caps = quatrelle_engine::model::NextcloudCaps {
        talk: true,
        chat: true,
        reactions: true,
        edit_messages: true,
        delete_messages: true,
        chat_unread: true,
        remind_me_later: true,
        pinned_messages: true,
        private_reply: true,
        ..Default::default()
    };
    a.session.apply(MailEvent::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
}

/// The group `r1` open (the user moderates it), another room `r2`, a message of Bob's (2) and one
/// of the user's own (3).
fn room_app(name: &str) -> (MailApp, std::path::PathBuf, Shared<Job>, egui::Context) {
    let (mut a, dir, jobs) = talk_app(name);
    message_caps(&mut a);
    let moderated = TalkRoom { participant_type: 1, ..room("r1", "Agenda", 300) };
    rooms(&mut a, "sample", vec![moderated, room("r2", "Budget", 200)], vec![]);
    open(&mut a, "r1");
    let theirs = ChatMessage { replyable: true, ..from("r1", 2, bob(), "Lunch at noon") };
    let own = ChatMessage { replyable: true, ..from("r1", 3, ana(), "Sounds good") };
    messages(&mut a, "r1", vec![theirs, own]);
    (a, dir, jobs, egui::Context::default())
}

/// The jobs that send something or make a room.
fn sends(jobs: &Shared<Job>) -> usize {
    let sends = |j: &talk::Job| matches!(j, talk::Job::Send { .. } | talk::Job::SendPrivately { .. } | talk::Job::Create { .. });
    jobs.borrow().iter().filter(|j| matches!(j, Job::Talk { job } if sends(job))).count()
}

/// The reminders asked of the server.
fn reminders(jobs: &Shared<Job>) -> usize {
    let remind = |j: &talk::Job| matches!(j, talk::Job::Setting { setting: quatrelle_engine::model::pim::teams::ChatSetting::Remind { .. }, .. });
    jobs.borrow().iter().filter(|j| matches!(j, Job::Talk { job } if remind(job))).count()
}

fn private_sends(jobs: &Shared<Job>) -> usize {
    jobs.borrow().iter().filter(|j| matches!(j, Job::Talk { job: talk::Job::SendPrivately { .. } })).count()
}

/// Where the accessible control `name` is, the lowest of them (the ribbon has some of its own).
fn control(ctx: &egui::Context, a: &mut MailApp, name: &str) -> Option<egui::Rect> {
    ctx.enable_accesskit();
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size())), events: vec![], ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    let nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
    nodes
        .iter()
        .filter(|(_, n)| n.label() == Some(name))
        .filter_map(|(_, n)| n.bounds())
        .map(|b| egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32)))
        .max_by(|x, y| x.top().total_cmp(&y.top()))
}

fn enter() -> Event {
    Event::Key { key: egui::Key::Enter, physical_key: Some(egui::Key::Enter), pressed: true, repeat: false, modifiers: Modifiers::NONE }
}

/// The pointer on the text `on`, a few frames for the bar to come.
fn hover(ctx: &egui::Context, a: &mut MailApp, on: &str) {
    copies(ctx, a, vec![Event::PointerGone]);
    let at = settled_text_at(ctx, a, on, size()).unwrap_or_else(|| panic!("{on:?} drawn"));
    copies(ctx, a, vec![Event::PointerMoved(at)]);
    copies(ctx, a, vec![]);
}

/// The bar over a message ends with "More actions"; its menu, like the secondary click on the
/// bubble, has every gesture of the bar (reply, react, copy, edit, delete) and the others, only
/// those the message allows.
#[test]
fn the_hover_bar_has_more_and_the_menu_has_every_gesture() {
    let (mut a, dir, _, ctx) = room_app("msg-menu-gestures");
    hover(&ctx, &mut a, "Lunch at noon");
    let more = control(&ctx, &mut a, "More actions").expect("the bar's More button");
    let before = a.session.talk_chats.window.len();
    click(&ctx, &mut a, more.center());
    assert!(here(&ctx, &mut a, "Copy the message link"), "the button opens the message's menu");
    for wanted in
        ["Reply", "Reply privately", "React", "Copy the text", "Copy the message link", "Forward…", "Pin", "Remind me", "Mark unread from here"]
    {
        assert!(here(&ctx, &mut a, wanted), "{wanted:?} in the menu of another's message");
    }
    for absent in ["Edit", "Delete…"] {
        assert!(!here(&ctx, &mut a, absent), "{absent:?} isn't for another's message");
    }
    assert_eq!(a.session.talk_chats.window.len(), before);
    // The secondary click on the user's own bubble: Edit and Delete are there, a private reply isn't.
    egui::Popup::close_all(&ctx);
    copies(&ctx, &mut a, vec![Event::PointerGone]);
    right_click(&ctx, &mut a, "Sounds good", "Copy the message link");
    for wanted in ["Reply", "React", "Copy the text", "Edit", "Delete…"] {
        assert!(here(&ctx, &mut a, wanted), "{wanted:?} in the menu of the user's own message");
    }
    assert!(!here(&ctx, &mut a, "Reply privately") && !here(&ctx, &mut a, "Mark unread from here"));
    let _ = std::fs::remove_dir_all(dir);
}

/// The menu of a message's ⋯ stays while the pointer goes to it and down its entries, whichever
/// message it is; over another message meanwhile, the bar stays where the menu is. Esc closes both.
#[test]
fn the_more_menu_stays_while_the_pointer_goes_to_it() {
    let (mut a, dir, _, ctx) = room_app("msg-menu-stays");
    for (on, other) in [("Lunch at noon", "Sounds good"), ("Sounds good", "Lunch at noon")] {
        hover(&ctx, &mut a, on);
        let more = control(&ctx, &mut a, "More actions").expect("the bar's More button");
        click(&ctx, &mut a, more.center());
        for entry in ["Copy the text", "Remind me"] {
            let at = settled_text_at(&ctx, &mut a, entry, size()).unwrap_or_else(|| panic!("{entry:?} in the menu of {on:?}"));
            for _ in 0..4 {
                copies(&ctx, &mut a, vec![Event::PointerMoved(at)]);
            }
            assert!(here(&ctx, &mut a, "Copy the message link"), "the pointer on {entry:?}, the menu of {on:?} is still there");
        }
        let away = settled_text_at(&ctx, &mut a, other, size()).expect("the other message");
        for _ in 0..4 {
            copies(&ctx, &mut a, vec![Event::PointerMoved(away)]);
        }
        let bar = control(&ctx, &mut a, "More actions").expect("the bar");
        assert_eq!(bar, more, "the bar stays on {on:?} while its menu is open");
        copies(
            &ctx,
            &mut a,
            vec![Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }],
        );
        copies(&ctx, &mut a, vec![Event::PointerGone]);
        assert!(!here(&ctx, &mut a, "Copy the message link"), "Esc closes the menu of {on:?}");
        assert_eq!(control(&ctx, &mut a, "More actions"), None, "and its bar goes with the pointer");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Forwarding opens the destination room with the quote in its box, and sends nothing.
#[test]
fn forward_opens_the_destination_with_text_and_sends_nothing() {
    let (mut a, dir, jobs, ctx) = room_app("msg-menu-forward");
    right_click(&ctx, &mut a, "Lunch at noon", "Forward…");
    let at = settled_text_at(&ctx, &mut a, "Forward…", size()).expect("the entry");
    press(&ctx, &mut a, at, egui::PointerButton::Primary);
    assert!(here(&ctx, &mut a, "Budget"), "the destinations are offered");
    let before = sends(&jobs);
    // The topmost "Budget" is the menu's, over the list's.
    let at = settled_text_at(&ctx, &mut a, "Budget", size()).expect("the destination");
    click(&ctx, &mut a, at);
    let budget = row_id("sample", "r2");
    assert_eq!(a.session.talk_chats.open.as_deref(), Some(budget.as_str()), "the destination is open");
    let boxed = a.ui.conversations.drafts.get(&budget).map(|d| d.text.clone()).unwrap_or_default();
    assert!(boxed.contains("Lunch at noon"), "the quote is in its box: {boxed:?}");
    assert_eq!(sends(&jobs), before, "nothing was sent");
    let _ = std::fs::remove_dir_all(dir);
}

/// A private reply to Bob, with whom no conversation of two is listed, is a draft: no room is
/// made, nothing goes, until Send.
#[test]
fn a_private_draft_sends_only_on_send() {
    let (mut a, dir, jobs, ctx) = room_app("msg-menu-private");
    right_click(&ctx, &mut a, "Lunch at noon", "Reply privately");
    let at = settled_text_at(&ctx, &mut a, "Reply privately", size()).expect("the entry");
    click(&ctx, &mut a, at);
    let draft = a.ui.conversations.reading.private_draft.clone().expect("a draft");
    assert_eq!((draft.name.as_str(), draft.user.as_str()), ("Bob", "bob"));
    assert_eq!(draft.origin, (row_id("sample", "r1"), "2".to_string()));
    assert!(here(&ctx, &mut a, "Private reply to Bob"), "the box says whom it is for");
    assert_eq!(sends(&jobs), 0, "nothing went, no room was made");
    assert_eq!(a.session.talk_chats.open.as_deref(), Some(row_id("sample", "r1").as_str()), "the room stays open");
    // Send.
    copies(&ctx, &mut a, vec![enter()]);
    copies(&ctx, &mut a, vec![]);
    assert_eq!(private_sends(&jobs), 1, "one private send, on Enter");
    let sent = jobs
        .borrow()
        .iter()
        .any(|j| matches!(j, Job::Talk { job: talk::Job::SendPrivately { user, text, .. } } if user == "bob" && text.contains("Lunch at noon")));
    assert!(sent, "{:?}", jobs.borrow());
    let _ = std::fs::remove_dir_all(dir);
}

/// The band over the messages names the latest pinned one and how many there are; a click goes
/// to the message.
#[test]
fn the_pinned_band_goes_to_the_message() {
    let (mut a, dir, jobs, ctx) = room_app("msg-menu-pinned");
    let pinned = |id: &str, excerpt: &str| PinnedMessage { id: id.into(), author: "Bob".into(), excerpt: excerpt.into(), at: 1, expires: None };
    a.session.apply(talk_event(talk::Event::Pinned {
        account: "sample".into(),
        room: "r1".into(),
        messages: vec![pinned("2", "Lunch at noon"), pinned("1", "Welcome")],
    }));
    assert!(here(&ctx, &mut a, "Bob: Lunch at noon"), "the latest pinned message");
    assert!(here(&ctx, &mut a, "Pinned: 2"), "and how many");
    jobs.borrow_mut().clear();
    let at = settled_text_at(&ctx, &mut a, "Bob: Lunch at noon", size()).expect("the band");
    click(&ctx, &mut a, at);
    let went = jobs.borrow().iter().any(|j| matches!(j, Job::Talk { job: talk::Job::OpenAt { room, message: 2, .. } } if room == "r1"));
    assert!(went, "a click asks for the message: {:?}", jobs.borrow());
    let _ = std::fs::remove_dir_all(dir);
}

/// The box for a reminder's date and time takes none past a year, nor one gone: it says so and
/// asks nothing; a good one is asked.
#[test]
fn a_reminder_date_past_a_year_is_refused_in_the_box() {
    use crate::panes::conversations::{Pick, menus::Ask, picked};
    let (mut a, dir, jobs, ctx) = room_app("msg-menu-remind-box");
    let chat = row_id("sample", "r1");
    let pick = Pick {
        service: quatrelle_engine::ChatService::Talk,
        chat: chat.clone(),
        message: Some("2".into()),
        place: String::new(),
        id: quatrelle_engine::ChatActionId::Remind,
        params: json!({"chat": chat, "message": "2"}),
    };
    assert!(picked(&mut a.ui.conversations, &mut a.session, pick).is_none());
    assert!(matches!(a.ui.conversations.asking, Some(Ask::When { .. })), "the box is asked");
    let today = quatrelle_engine::model::dates::today(&a.session.clock);
    let day = |n: i64| quatrelle_engine::model::dates::day_string(today + n);
    let try_at = |a: &mut MailApp, ctx: &egui::Context, text: String| {
        if let Some(Ask::When { text: t, .. }) = a.ui.conversations.asking.as_mut() {
            *t = text;
        }
        let at = settled_text_at(ctx, a, "Save", size()).expect("Save");
        click(ctx, a, at);
    };
    let before = reminders(&jobs);
    try_at(&mut a, &ctx, format!("{} 09:00", day(800)));
    assert!(a.ui.conversations.asking.is_some(), "the box stays");
    assert!(here(&ctx, &mut a, "That time is more than a year away"), "and says why");
    try_at(&mut a, &ctx, format!("{} 09:00", day(-3)));
    assert!(here(&ctx, &mut a, "That time has passed"));
    try_at(&mut a, &ctx, "tomorrow".into());
    assert!(here(&ctx, &mut a, "Write the date and time as 2026-12-31 09:00"));
    assert_eq!(reminders(&jobs), before, "nothing was asked");
    try_at(&mut a, &ctx, format!("{} 09:00", day(3)));
    assert!(a.ui.conversations.asking.is_none(), "a good time is taken");
    assert!(reminders(&jobs) > before, "and asked");
    let _ = std::fs::remove_dir_all(dir);
}

/// The menu, the band and the box of a reminder's time, painted light and dark.
#[test]
fn message_menu_and_pinned_band_render() {
    let (mut a, dir, _, ctx) = room_app("msg-menu-render");
    let pinned = PinnedMessage { id: "2".into(), author: "Bob".into(), excerpt: "Lunch at noon".into(), at: 1, expires: None };
    a.session.apply(talk_event(talk::Event::Pinned { account: "sample".into(), room: "r1".into(), messages: vec![pinned] }));
    let mut tex = Textures::default();
    let pictures = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
    for (dark, theme) in [(false, "light"), (true, "dark")] {
        a.ui.dark = Some(dark);
        egui::Popup::close_all(&ctx);
        right_click(&ctx, &mut a, "Lunch at noon", "Copy the message link");
        let png = pictures.as_ref().map(|d| d.join(format!("talk-message-menu-{theme}.png")));
        let (_, shapes) = frame_with_size(&ctx, &mut a, &mut tex, vec![], png, SIZE);
        let drawn = texts_of(&shapes);
        for wanted in ["Reply", "React", "Forward…", "Unpin", "Remind me", "Bob: Lunch at noon", "Pinned: 1"] {
            assert!(drawn.iter().any(|(t, _)| t == wanted), "{wanted:?} in the {theme} frame: {drawn:?}");
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}
