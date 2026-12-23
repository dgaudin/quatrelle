// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: a Talk conversation's menu. A secondary click on a row opens it without opening the
//! room or marking anything read, and it shows only what the server and the room allow; leaving,
//! deleting and clearing are asked first, naming the room on one line whatever it is called, with
//! the verb on the button, and Esc lets them be; copying the link opens nothing; Shift+F10 opens
//! the open room's menu, but not while a box has the keyboard. With `QUATRELLE_FRAME_PNG` set to a
//! folder, the menu and the question are painted there, light and dark.

use egui::OutputCommand;
use quatrelle_engine::model::pim::talk::TalkRoom;

use super::super::super::list::follow_up::{Textures, frame_with_size};
use super::talk::{SERVER, SIZE, open, room, rooms, talk_app};
use super::*;

fn size() -> egui::Vec2 {
    egui::vec2(SIZE.0 as f32, SIZE.1 as f32)
}

/// A frame of the window: what it copied to the clipboard.
fn copies(ctx: &egui::Context, a: &mut MailApp, events: Vec<Event>) -> Vec<String> {
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size())), events, ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    out.platform_output
        .commands
        .into_iter()
        .filter_map(|c| match c {
            OutputCommand::CopyText(t) => Some(t),
            _ => None,
        })
        .collect()
}

fn button(at: egui::Pos2, button: egui::PointerButton, pressed: bool) -> Event {
    Event::PointerButton { pos: at, button, pressed, modifiers: Modifiers::NONE }
}

/// A click of `button` at `at`, a few frames after: what was copied meanwhile.
fn press(ctx: &egui::Context, a: &mut MailApp, at: egui::Pos2, which: egui::PointerButton) -> Vec<String> {
    let mut copied = copies(ctx, a, vec![Event::PointerMoved(at)]);
    copied.extend(copies(ctx, a, vec![button(at, which, true)]));
    copied.extend(copies(ctx, a, vec![button(at, which, false)]));
    for _ in 0..3 {
        copied.extend(copies(ctx, a, vec![]));
    }
    copied
}

fn click(ctx: &egui::Context, a: &mut MailApp, at: egui::Pos2) -> Vec<String> {
    press(ctx, a, at, egui::PointerButton::Primary)
}

/// The secondary click on the text `on`: its menu opens (waiting for `shows`).
fn right_click(ctx: &egui::Context, a: &mut MailApp, on: &str, shows: &str) {
    let at = settled_text_at(ctx, a, on, size()).unwrap_or_else(|| panic!("{on:?} drawn"));
    press(ctx, a, at, egui::PointerButton::Secondary);
    assert!(here(ctx, a, shows), "the menu shows {shows:?}");
}

/// Whether `text` is drawn in the window below the ribbon (where the menu opens: the ribbon
/// shows the same entries, greyed, and isn't what is looked at).
fn here(ctx: &egui::Context, a: &mut MailApp, text: &str) -> bool {
    let drawn = super::settled_at(ctx, a, (SIZE.0, SIZE.1));
    super::off_ribbon(a, drawn).iter().any(|(t, _)| t == text)
}

fn full_caps(a: &mut MailApp) {
    let caps = quatrelle_engine::model::NextcloudCaps {
        talk: true,
        chat: true,
        favorites: true,
        notification_levels: true,
        notification_calls: true,
        archived: true,
        chat_unread: true,
        room_description: true,
        clear_history: true,
        ..Default::default()
    };
    a.session.apply(MailEvent::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
}

/// The requests to Talk the window has sent.
fn talk_jobs(jobs: &Shared<Job>) -> usize {
    jobs.borrow().iter().filter(|j| matches!(j, Job::Talk { .. })).count()
}

fn leavable(token: &str, name: &str, at: i64) -> TalkRoom {
    TalkRoom { can_leave: true, unread: 2, participant_type: 1, ..room(token, name, at) }
}

/// A secondary click on a row opens its menu where it is: the room isn't opened, nothing is read
/// and no request goes out.
#[test]
fn a_right_click_opens_the_menu_and_marks_nothing_read() {
    let (mut a, dir, jobs) = talk_app("menus-right-click");
    full_caps(&mut a);
    rooms(&mut a, "sample", vec![leavable("r1", "Agenda", 300), room("r2", "Budget", 200)], vec![]);
    let ctx = egui::Context::default();
    // The first frames ask what the window needs; the click adds nothing.
    assert!(here(&ctx, &mut a, "Agenda"));
    let before = talk_jobs(&jobs);
    right_click(&ctx, &mut a, "Agenda", "Add to Favorites");
    for wanted in ["Mark as read", "Notifications", "Archive", "Copy the link", "Leave the conversation…"] {
        assert!(here(&ctx, &mut a, wanted), "{wanted:?} in the menu");
    }
    let open = a.session.talk_chats.open.clone();
    assert_eq!(open, None, "the room isn't opened");
    assert_eq!(a.session.talk_chats.row(&quatrelle_engine::model::pim::talk::row_id("sample", "r1")).map(|r| r.unread), Some(2), "nothing was read");
    assert_eq!(talk_jobs(&jobs), before, "no request went out");
    let _ = std::fs::remove_dir_all(dir);
}

/// An old server (no favourites, levels or archive) and a room one can't delete: the menu has
/// only what can be done.
#[test]
fn the_menu_shows_only_what_is_possible() {
    let (mut a, dir, _) = talk_app("menus-possible");
    rooms(&mut a, "sample", vec![TalkRoom { participant_type: 3, ..leavable("r1", "Agenda", 300) }], vec![]);
    let ctx = egui::Context::default();
    right_click(&ctx, &mut a, "Agenda", "Copy the link");
    for wanted in ["Mark as read", "Leave the conversation…"] {
        assert!(here(&ctx, &mut a, wanted), "{wanted:?} is possible");
    }
    for absent in
        ["Add to Favorites", "Notifications", "Archive", "Rename…", "Edit the description…", "Delete the conversation…", "Clear the history…"]
    {
        assert!(!here(&ctx, &mut a, absent), "{absent:?} isn't offered by this server");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Leaving is asked first: the room named between quotes on one line (a line break and a
/// direction mark in its name never get through), the verb on the button, nothing done before.
#[test]
fn the_confirmation_quotes_a_hostile_name_on_one_line() {
    let (mut a, dir, jobs) = talk_app("menus-hostile-name");
    full_caps(&mut a);
    rooms(&mut a, "sample", vec![leavable("r1", "Team Ops", 300)], vec![]);
    // Whatever the name was when it was taken in, the question reads it as one line.
    let id = quatrelle_engine::model::pim::talk::row_id("sample", "r1");
    a.session.talk_chats.rows.iter_mut().filter(|r| r.id == id).for_each(|r| r.name = "Team\nOps\u{202E}evil".into());
    let ctx = egui::Context::default();
    right_click(&ctx, &mut a, "Team Opsevil", "Leave the conversation…");
    let at = settled_text_at(&ctx, &mut a, "Leave the conversation…", size()).expect("the entry");
    let before = talk_jobs(&jobs);
    click(&ctx, &mut a, at);
    let Some(crate::panes::conversations::menus::Ask::Confirm { name, .. }) = a.ui.conversations.asking.clone() else { panic!("a question") };
    assert_eq!(name, "Team Opsevil");
    assert!(here(&ctx, &mut a, "Leave “Team Opsevil”?"), "the name in quotes, on one line");
    assert!(here(&ctx, &mut a, "Leave") && here(&ctx, &mut a, "Cancel") && !here(&ctx, &mut a, "OK"), "the verb on the button");
    assert_eq!(talk_jobs(&jobs), before, "nothing is done before the answer");
    let at = settled_text_at(&ctx, &mut a, "Leave", size()).expect("the button");
    click(&ctx, &mut a, at);
    assert!(a.ui.conversations.asking.is_none());
    assert!(talk_jobs(&jobs) > before, "the answer sends the request");
    let _ = std::fs::remove_dir_all(dir);
}

/// Esc lets a question be: nothing goes out.
#[test]
fn escape_cancels_a_confirmation() {
    let (mut a, dir, jobs) = talk_app("menus-escape");
    full_caps(&mut a);
    rooms(&mut a, "sample", vec![leavable("r1", "Agenda", 300)], vec![]);
    let ctx = egui::Context::default();
    right_click(&ctx, &mut a, "Agenda", "Leave the conversation…");
    let at = settled_text_at(&ctx, &mut a, "Leave the conversation…", size()).expect("the entry");
    click(&ctx, &mut a, at);
    assert!(a.ui.conversations.asking.is_some() && here(&ctx, &mut a, "Cancel"), "the question is asked");
    let before = talk_jobs(&jobs);
    let esc =
        |pressed| Event::Key { key: egui::Key::Escape, physical_key: Some(egui::Key::Escape), pressed, repeat: false, modifiers: Modifiers::NONE };
    copies(&ctx, &mut a, vec![esc(true)]);
    copies(&ctx, &mut a, vec![esc(false)]);
    for _ in 0..3 {
        copies(&ctx, &mut a, vec![]);
    }
    assert!(a.ui.conversations.asking.is_none(), "the question is gone");
    assert_eq!(talk_jobs(&jobs), before, "nothing was done");
    let _ = std::fs::remove_dir_all(dir);
}

/// Copying the link only copies it: the clipboard has the room's address, nothing is opened.
#[test]
fn copying_a_link_opens_nothing() {
    let (mut a, dir, _) = talk_app("menus-copy-link");
    rooms(&mut a, "sample", vec![room("r1", "Agenda", 300)], vec![]);
    let ctx = egui::Context::default();
    right_click(&ctx, &mut a, "Agenda", "Copy the link");
    let at = settled_text_at(&ctx, &mut a, "Copy the link", size()).expect("the entry");
    let copied = click(&ctx, &mut a, at);
    assert_eq!(copied, [format!("{SERVER}/call/r1")], "the link is on the clipboard");
    assert!(a.session.open_urls.is_empty(), "nothing is opened: {:?}", a.session.open_urls);
    let _ = std::fs::remove_dir_all(dir);
}

/// A key press of Shift+F10.
fn shift_f10() -> Vec<Event> {
    let key = |pressed| Event::Key { key: egui::Key::F10, physical_key: Some(egui::Key::F10), pressed, repeat: false, modifiers: Modifiers::SHIFT };
    vec![key(true), key(false)]
}

/// Shift+F10 opens the open room's menu at its row; not while the search box has the keyboard.
#[test]
fn shift_f10_opens_the_open_room_s_menu_but_not_while_typing() {
    let (mut a, dir, _) = talk_app("menus-shift-f10");
    full_caps(&mut a);
    rooms(&mut a, "sample", vec![leavable("r1", "Agenda", 300), room("r2", "Budget", 200)], vec![]);
    open(&mut a, "r1");
    let ctx = egui::Context::default();
    // The search box has the keyboard: the key types, no menu.
    a.ui.talk_search.focus = true;
    copies(&ctx, &mut a, vec![]);
    copies(&ctx, &mut a, vec![]);
    copies(&ctx, &mut a, shift_f10());
    assert!(!here(&ctx, &mut a, "Add to Favorites"), "no menu while typing");
    assert!(!a.ui.conversations.menu_on_open);
    // The keyboard let go (a click on the room's title), the key opens it.
    egui::Popup::close_all(&ctx);
    ctx.memory_mut(|m| m.surrender_focus(m.focused().unwrap_or(egui::Id::NULL)));
    copies(&ctx, &mut a, vec![]);
    copies(&ctx, &mut a, shift_f10());
    assert!(here(&ctx, &mut a, "Add to Favorites"), "the open room's menu");
    let _ = std::fs::remove_dir_all(dir);
}

/// The menu and the questions, painted light and dark.
#[test]
fn talk_room_menu_renders() {
    let (mut a, dir, _) = talk_app("menus-render");
    full_caps(&mut a);
    rooms(&mut a, "sample", vec![TalkRoom { favorite: true, ..leavable("r1", "Agenda", 300) }, room("r2", "Budget", 200)], vec![]);
    let (ctx, mut tex) = (egui::Context::default(), Textures::default());
    let pictures = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
    for (dark, theme) in [(false, "light"), (true, "dark")] {
        a.ui.dark = Some(dark);
        egui::Popup::close_all(&ctx);
        right_click(&ctx, &mut a, "Agenda", "Remove from Favorites");
        let png = pictures.as_ref().map(|d| d.join(format!("talk-room-menu-{theme}.png")));
        let (_, shapes) = frame_with_size(&ctx, &mut a, &mut tex, vec![], png, SIZE);
        let drawn = texts_of(&shapes);
        for wanted in ["Remove from Favorites", "Mark as read", "Archive", "Copy the link", "Leave the conversation…"] {
            assert!(drawn.iter().any(|(t, _)| t == wanted), "{wanted:?} in the {theme} menu: {drawn:?}");
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// The three questions and the two boxes, painted light and dark.
#[test]
fn talk_confirmations_render() {
    let (mut a, dir, _) = talk_app("menus-render-asks");
    full_caps(&mut a);
    let moderated = |token: &str, name: &str, kind| TalkRoom { can_delete: true, kind, ..leavable(token, name, 300) };
    rooms(&mut a, "sample", vec![moderated("r1", "Agenda", quatrelle_engine::model::pim::teams::ChatKind::Public)], vec![]);
    let chat = quatrelle_engine::model::pim::talk::row_id("sample", "r1");
    let (ctx, mut tex) = (egui::Context::default(), Textures::default());
    let pictures = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
    let asks = [
        (quatrelle_engine::ChatActionId::Leave, "leave", vec!["Leave “Agenda”?", "or use its link", "Leave", "Cancel"]),
        (quatrelle_engine::ChatActionId::DeleteConversation, "delete", vec!["Delete “Agenda”?", "lost for everyone", "Delete", "Cancel"]),
        (
            quatrelle_engine::ChatActionId::ClearHistory,
            "clear",
            vec!["Clear the history of “Agenda”?", "for all its participants", "Clear", "Cancel"],
        ),
        (quatrelle_engine::ChatActionId::Rename, "rename", vec!["Rename the conversation", "Characters: 6 of 255", "Save", "Cancel"]),
        (quatrelle_engine::ChatActionId::Describe, "describe", vec!["Edit the description", "Characters: 0 of 2000", "Save", "Cancel"]),
    ];
    for (id, word, wanted) in asks {
        for (dark, theme) in [(false, "light"), (true, "dark")] {
            a.ui.dark = Some(dark);
            let pick = crate::panes::conversations::Pick {
                service: quatrelle_engine::ChatService::Talk,
                chat: chat.clone(),
                message: None,
                place: String::new(),
                id,
                params: json!({"chat": chat}),
            };
            assert!(crate::panes::conversations::picked(&mut a.ui.conversations, &mut a.session, pick).is_none());
            for _ in 0..8 {
                frame_with_size(&ctx, &mut a, &mut tex, vec![], None, SIZE);
            }
            let png = pictures.as_ref().map(|d| d.join(format!("talk-ask-{word}-{theme}.png")));
            let (_, shapes) = frame_with_size(&ctx, &mut a, &mut tex, vec![], png, SIZE);
            let drawn = texts_of(&shapes);
            for w in &wanted {
                assert!(drawn.iter().any(|(t, _)| t.contains(w)), "{w:?} in the {word} question, {theme}: {drawn:?}");
            }
            a.ui.conversations.asking = None;
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

mod messages;

mod local;

mod teams;
