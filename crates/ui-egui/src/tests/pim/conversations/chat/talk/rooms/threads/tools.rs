// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: what is done with a thread and in it: answered from its first message, its messages edited
//! and deleted where they are shown, its bell, its new title, the poll made in it; a notification that
//! opens it; the keyboard, in its box and out of it.

use quatrelle_engine::model::pim::talk::{THREAD_NO_RENAME, THREAD_UNTITLED};
use quatrelle_engine::model::pim::teams::{NotifyLevel, OutKind, Outgoing};

use super::*;
use crate::Dialog;
use crate::panes::conversations::{Pick, menus::answer, picked, thread_draft};
use crate::panes::talk::threads::ran;

const WIDE: f32 = 1600.0;

fn at_place(place: &str, message: &str, id: ChatActionId) -> Pick {
    Pick {
        service: ChatService::Talk,
        chat: r1(),
        message: Some(message.into()),
        place: place.into(),
        id,
        params: json!({"chat": r1(), "message": message}),
    }
}

/// The controls drawn, by the name a screen reader hears, whether each is on, and where it is.
fn controls(ctx: &egui::Context, a: &mut MailApp, wide: f32) -> Vec<(String, Option<bool>, egui::Rect)> {
    seen(ctx, a, wide);
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(wide, SIZE.1 as f32))), ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    let nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
    let rect = |b: egui::accesskit::Rect| egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32));
    let on = |n: &egui::accesskit::Node| n.toggled().map(|t| t == egui::accesskit::Toggled::True);
    nodes.iter().filter_map(|(_, n)| Some((n.label().or(n.value())?.to_string(), on(n), rect(n.bounds()?)))).collect()
}

fn press(ctx: &egui::Context, a: &mut MailApp, name: &str) {
    let all = controls(ctx, a, WIDE);
    let at = all.iter().rfind(|(n, ..)| n == name).unwrap_or_else(|| panic!("{name:?} in {all:?}")).2.center();
    click_at(ctx, a, at, 1, egui::vec2(WIDE, SIZE.1 as f32));
}

fn text_of(a: &mut MailApp, key: &str) -> String {
    draft(&mut a.ui.conversations, key).text.clone()
}

fn type_in(ctx: &egui::Context, a: &mut MailApp, text: &str) {
    let size = egui::vec2(WIDE, SIZE.1 as f32);
    for events in [vec![], vec![Event::Text(text.into())], vec![]] {
        frame_shapes(ctx, a, events, size);
    }
}

/// "Reply" on the first message of a thread goes in the thread; on another, it quotes it where it is
/// shown. An edit, a deletion's question and another reaction too are the place's they were picked in.
#[test]
fn what_is_done_to_a_message_is_done_where_it_is_shown() {
    let (mut a, dir, _) = threaded("talk-threads-places", true, true);
    let (own, there) = ("", "thread 5");
    let (s, c) = (&a.session, &mut a.ui.conversations);
    let open = answer(s, c, own, ChatService::Talk, &r1(), "5");
    assert!(matches!(open, Some(Action::Run("talk.openThread", p)) if p == json!({"chat": r1(), "thread": "5"})));
    assert!(c.reading.replying.is_none(), "it isn't quoted");
    assert!(answer(s, c, own, ChatService::Talk, &r1(), "4").is_none());
    assert_eq!(c.reading.replying.take(), Some((r1(), "4".into())));
    beside(&mut a);
    let ctx = egui::Context::default();
    panes(&ctx, &mut a, WIDE);
    // In the thread, a reply is quoted over its box; its first message is what every one answers.
    let (s, c) = (&mut a.session, &mut a.ui.conversations);
    assert!(picked(c, s, at_place(there, "6", ChatActionId::Reply)).is_none());
    assert_eq!((c.reading.replying.clone(), c.threads.reading.replying.take()), (None, Some((r1(), "6".into()))));
    assert!(picked(c, s, at_place(there, "5", ChatActionId::Reply)).is_none(), "open already: its box has the keyboard");
    assert!(c.reading.replying.is_none() && c.threads.reading.replying.is_none());
    type_in(&ctx, &mut a, "at nine");
    let key = thread_draft(&r1(), "5");
    assert_eq!((text_of(&mut a, &r1()), text_of(&mut a, &key)), (String::new(), "at nine".into()));
    // Another place than the two is nobody's.
    let (s, c) = (&mut a.session, &mut a.ui.conversations);
    assert!(picked(c, s, at_place("thread 9", "6", ChatActionId::Reply)).is_none() && c.threads.reading.replying.is_none());
    // What "Mark unread from here" is of: a message of the conversation.
    let offers = |s: &quatrelle_engine::Session, m: &str| {
        s.message_actions(ChatService::Talk, &r1(), m).into_iter().any(|e| e.id == ChatActionId::UnreadFrom && e.possible)
    };
    let caps = NextcloudCaps {
        talk: true,
        chat: true,
        threads: true,
        chat_unread: true,
        edit_messages: true,
        delete_messages: true,
        reactions: true,
        ..Default::default()
    };
    s.apply(MailEvent::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    assert!(offers(s, "4") && offers(s, "5") && !offers(s, "6"));
    // One's own first message, edited and deleted from the thread where it is over the replies.
    let mine = |text: &str| ChatMessage {
        sender: Sender::User { id: "ana".into(), name: "Ana".into(), identity_type: None, tenant_id: None },
        ..in_thread(5, text)
    };
    a.session.talk_chats.thread.as_mut().unwrap().head = Some(mine(HEAD));
    a.session.talk_chats.window.iter_mut().filter(|m| m.id == "5").for_each(|m| m.sender = mine(HEAD).sender);
    let (s, c) = (&mut a.session, &mut a.ui.conversations);
    draft(c, &key).text.clear();
    assert!(picked(c, s, at_place(there, "5", ChatActionId::React)).is_none());
    assert!(c.threads.reading.reacting.take().is_some() && c.reading.reacting.is_none());
    for id in [ChatActionId::Edit, ChatActionId::Delete] {
        assert!(picked(c, s, at_place(there, "5", id)).is_none());
    }
    assert!(c.reading.edit_asked.is_none() && c.reading.deleting.is_none());
    let shown = panes(&ctx, &mut a, WIDE);
    assert_eq!((where_is(&shown, "Editing message").len(), where_is(&shown, "Delete this message?").len()), (1, 1), "{shown:?}");
    assert_eq!((text_of(&mut a, &r1()), text_of(&mut a, &key)), (String::new(), HEAD.into()));
    let _ = std::fs::remove_dir_all(dir);
}

/// "Copy the text" of a reply whose edit is on its way copies the new words, as the bar over it does.
#[test]
fn a_replys_text_is_copied_as_it_is_edited() {
    let (mut a, dir, _) = threaded("talk-threads-copy", true, true);
    beside(&mut a);
    let copied = |a: &mut MailApp, place: &str, message: &str| {
        let (s, c) = (&mut a.session, &mut a.ui.conversations);
        assert!(picked(c, s, at_place(place, message, ChatActionId::CopyText)).is_none());
        c.to_copy.take()
    };
    assert_eq!(copied(&mut a, "thread 5", "7").as_deref(), Some("Thanks"));
    let edit = |message: &str, new: &str, thread: Option<String>| Outgoing {
        seq: 1,
        local: format!("edit-{message}"),
        chat: r1(),
        what: OutKind::Edit { message: message.into(), created: 0 },
        body: para(vec![words(new)]),
        thread,
        ..Outgoing::default()
    };
    let outgoing = vec![edit("7", "Thanks a lot", Some("5".into())), edit("4", "Good evening", None)];
    a.session.apply(talk_event(talk::Event::Outbox { account: "sample".into(), outgoing }));
    assert_eq!(copied(&mut a, "thread 5", "7").as_deref(), Some("Thanks a lot"));
    assert_eq!(copied(&mut a, "", "4").as_deref(), Some("Good evening"), "a message of the conversation, as before");
    assert_eq!(copied(&mut a, "thread 5", "6").as_deref(), Some("It left yesterday"), "nor one that isn't edited");
    let _ = std::fs::remove_dir_all(dir);
}

/// The bell has every reply told of, then leaves it to the conversation again; the arrow has the levels.
/// A change on its way is waited for, and why one wasn't made is said in Quatrelle's words.
#[test]
fn a_thread_has_its_bell_and_its_title() {
    let (mut a, dir, _) = threaded("talk-threads-bell", true, true);
    beside(&mut a);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let bell = |ctx: &egui::Context, a: &mut MailApp| controls(ctx, a, WIDE).into_iter().find(|(n, ..)| n == "Follow this thread").and_then(|b| b.1);
    assert_eq!(bell(&ctx, &mut a), Some(false));
    a.session.talk_chats.thread.as_mut().unwrap().summary.level = NotifyLevel::All;
    assert_eq!(bell(&ctx, &mut a), Some(true));
    press(&ctx, &mut a, "Thread notifications");
    let levels = panes(&ctx, &mut a, WIDE);
    for wanted in ["Same as the conversation", "All messages", "Mentions only", "Nothing"] {
        assert_eq!(where_is(&levels, wanted).len(), 1, "{wanted:?} in {levels:?}");
    }
    frame_shapes(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)], egui::vec2(WIDE, SIZE.1 as f32));
    assert!(a.session.talk_chats.thread.is_some(), "Esc was the menu's");
    // Nobody but its author, or who moderates, is offered another title.
    let renames = |ctx: &egui::Context, a: &mut MailApp| {
        press(ctx, a, "More actions");
        let shown = panes(ctx, a, WIDE);
        let there = where_is(&shown, "Rename the thread…").len();
        assert_eq!(where_is(&shown, "Copy the link").len(), 1, "{shown:?}");
        frame_shapes(ctx, a, vec![key(Key::Escape, Modifiers::NONE)], egui::vec2(WIDE, SIZE.1 as f32));
        there
    };
    assert_eq!(renames(&ctx, &mut a), 0);
    a.session.talk_chats.thread.as_mut().unwrap().summary.own = true;
    assert_eq!(renames(&ctx, &mut a), 1);
    press(&ctx, &mut a, "More actions");
    let at = where_is(&panes(&ctx, &mut a, WIDE), "Rename the thread…")[0].center();
    click_at(&ctx, &mut a, at, 1, egui::vec2(WIDE, SIZE.1 as f32));
    let form = |a: &mut MailApp, title: &str| {
        let Some(Dialog::TalkThread(f)) = &mut a.ui.dialog else { panic!("its window") };
        assert_eq!((f.chat.as_str(), f.thread.as_str()), (r1().as_str(), "5"));
        f.title = title.into();
    };
    form(&mut a, " \u{202E}");
    assert_eq!(where_is(&panes(&ctx, &mut a, WIDE), THREAD_UNTITLED).len(), 1);
    form(&mut a, "March delivery");
    press(&ctx, &mut a, "Rename");
    let going = a.session.talk_chats.threads.going.clone().expect("asked");
    assert_eq!((going.1.as_str(), going.2), (r1().as_str(), 5));
    assert!(where_is(&panes(&ctx, &mut a, WIDE), "Sending…").len() == 1);
    let done = |ask, error: Option<&str>| talk::Event::ThreadDone { account: "sample".into(), room: "r1".into(), ask, error: error.map(Into::into) };
    a.session.apply(talk_event(done(going.0, Some(THREAD_NO_RENAME))));
    let shown = panes(&ctx, &mut a, WIDE);
    assert_eq!(where_is(&shown, THREAD_NO_RENAME).len(), 2, "in the window, which stays with what was typed, and in the thread: {shown:?}");
    let Some(Dialog::TalkThread(f)) = &a.ui.dialog else { panic!("it stays") };
    assert_eq!((f.title.as_str(), f.asked), ("March delivery", false));
    // Asked again and taken, the window closes.
    press(&ctx, &mut a, "Rename");
    let ask = a.session.talk_chats.threads.going.as_ref().expect("again").0;
    a.session.apply(talk_event(done(ask, None)));
    panes(&ctx, &mut a, WIDE);
    assert!(a.ui.dialog.is_none());
    let _ = std::fs::remove_dir_all(dir);
}

/// The keyboard goes to the box of the thread the user opens, and back to the conversation's once it is
/// closed: what is typed for one place is never in the other. Esc in a box that holds something leaves
/// the box alone.
#[test]
fn the_keyboard_follows_the_thread() {
    let (mut a, dir, _) = threaded("talk-threads-keyboard", true, true);
    let ctx = egui::Context::default();
    let (size, there) = (egui::vec2(WIDE, SIZE.1 as f32), thread_draft(&r1(), "5"));
    panes(&ctx, &mut a, WIDE);
    let opens = json!({"chat": r1(), "thread": "5"});
    // Opened by something else than the user: what they type stays where it was.
    crate::panes::conversations::keyboard_to(&mut a.ui.conversations, &r1());
    type_in(&ctx, &mut a, "for everyone");
    beside(&mut a);
    type_in(&ctx, &mut a, " here");
    assert_eq!((text_of(&mut a, &r1()), text_of(&mut a, &there)), ("for everyone here".into(), String::new()));
    // At a message of it, it is read.
    let at_message = json!({"chat": r1(), "thread": "5", "message": "7"});
    ran(&a.session, &mut a.ui.conversations, "talk.openThread", &at_message);
    type_in(&ctx, &mut a, ".");
    assert_eq!(text_of(&mut a, &there), "");
    ran(&a.session, &mut a.ui.conversations, "talk.openThread", &opens);
    type_in(&ctx, &mut a, "in it");
    assert_eq!((text_of(&mut a, &r1()), text_of(&mut a, &there)), ("for everyone here.".into(), "in it".into()));
    // Esc: the box first, then the column.
    let esc = |a: &mut MailApp| {
        frame_shapes(&ctx, a, vec![key(Key::Escape, Modifiers::NONE)], size);
        frame_shapes(&ctx, a, vec![], size);
    };
    esc(&mut a);
    assert!(a.session.talk_chats.thread.is_some() && text_of(&mut a, &there) == "in it");
    type_in(&ctx, &mut a, "nowhere");
    assert_eq!((text_of(&mut a, &r1()), text_of(&mut a, &there)), ("for everyone here.".into(), "in it".into()));
    esc(&mut a);
    assert!(a.session.talk_chats.thread.is_none());
    type_in(&ctx, &mut a, " Bye");
    assert_eq!((text_of(&mut a, &r1()), text_of(&mut a, &there)), ("for everyone here. Bye".into(), "in it".into()));
    let _ = std::fs::remove_dir_all(dir);
}

/// A poll asked for from the thread is made in it; with another thread open since, it isn't made at all.
#[test]
fn a_poll_is_made_in_the_thread_it_was_asked_from() {
    let (mut a, dir, jobs) = threaded("talk-threads-poll", true, true);
    let caps = NextcloudCaps { talk: true, chat: true, threads: true, polls: true, ..Default::default() };
    a.session.apply(MailEvent::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    beside(&mut a);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let made = |jobs: &Shared<Job>| {
        let of = |j: &Job| if let Job::Talk { job: talk::Job::MakePoll { place, .. } } = j { Some(place.thread) } else { None };
        jobs.borrow().iter().filter_map(of).collect::<Vec<_>>()
    };
    let ask = |ctx: &egui::Context, a: &mut MailApp, in_it: bool| {
        // The paperclip of each box: the thread's is the one at the right.
        let mut clips: Vec<_> = controls(ctx, a, WIDE).into_iter().filter(|(n, ..)| n == "Attach a file").map(|c| c.2).collect();
        clips.sort_by(|x, y| x.left().total_cmp(&y.left()));
        assert_eq!(clips.len(), 2);
        let at = if in_it { clips[1] } else { clips[0] }.center();
        click_at(ctx, a, at, 1, egui::vec2(WIDE, SIZE.1 as f32));
        let menu = seen(ctx, a, WIDE);
        assert_eq!(where_is(&menu, "Start a thread…").len(), usize::from(!in_it), "no thread in a thread: {menu:?}");
        let at = where_is(&menu, "Create a poll…")[0].center();
        click_at(ctx, a, at, 1, egui::vec2(WIDE, SIZE.1 as f32));
        let Some(Dialog::TalkPoll(f)) = &mut a.ui.dialog else { panic!("its window") };
        assert_eq!(f.thread.as_deref(), in_it.then_some("5"));
        f.poll.question = "When?".into();
        f.poll.options = vec!["Monday".into(), "Friday".into()];
    };
    ask(&ctx, &mut a, true);
    press(&ctx, &mut a, "Create");
    assert_eq!(made(&jobs), [Some(5)]);
    a.ui.dialog = None;
    a.session.talk_chats.polls = Default::default();
    ask(&ctx, &mut a, false);
    press(&ctx, &mut a, "Create");
    assert_eq!(made(&jobs), [Some(5), None], "from the conversation, in it, a thread open or not");
    a.ui.dialog = None;
    a.session.talk_chats.polls = Default::default();
    ask(&ctx, &mut a, true);
    a.session.talk_chats.thread.as_mut().unwrap().root = 9;
    let shown = panes(&ctx, &mut a, WIDE);
    assert_eq!(where_is(&shown, "The thread this poll is for is no longer open").len(), 1, "{shown:?}");
    press(&ctx, &mut a, "Create");
    assert_eq!(made(&jobs).len(), 2, "neither there nor in the conversation");
    let _ = std::fs::remove_dir_all(dir);
}

/// A thread is begun from the paperclip, and from their list when there is none yet: its title is asked
/// for over the conversation's box, with the keyboard, and the list makes way for it.
#[test]
fn a_thread_is_begun_from_the_box_or_from_the_list() {
    let (mut a, dir, _) = threaded("talk-threads-begin", true, true);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let size = egui::vec2(WIDE, SIZE.1 as f32);
    for from_list in [false, true] {
        if from_list {
            a.session.apply(talk_event(talk::Event::Threads { account: "sample".into(), room: "r1".into(), threads: vec![], up_to: 7 }));
            a.ui.conversations.threads.listed = Some(r1());
        } else {
            press(&ctx, &mut a, "Attach a file");
        }
        let at = where_is(&panes(&ctx, &mut a, WIDE), "Start a thread…")[0].center();
        click_at(&ctx, &mut a, at, 1, size);
        type_in(&ctx, &mut a, "Roof");
        let c = &mut a.ui.conversations;
        assert!(c.threads.listed.is_none());
        let d = draft(c, &r1());
        assert_eq!((d.title.take().as_deref(), d.text.as_str()), (Some("Roof"), ""), "from the list: {from_list}");
        type_in(&ctx, &mut a, "");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Files let go of over the window go with the box that has the keyboard: the thread's or the
/// conversation's, never both, nor the other one.
#[test]
fn files_dropped_are_for_the_box_being_written_in() {
    #[derive(Debug)]
    struct LetGo(std::path::PathBuf);
    impl egui::DroppedFile for LetGo {
        fn bytes(&self) -> Result<Vec<u8>, String> {
            std::fs::read(&self.0).map_err(|e| e.to_string())
        }
        fn path(&self) -> &std::path::Path {
            &self.0
        }
    }
    let (mut a, dir, _) = threaded("talk-threads-drop", true, true);
    beside(&mut a);
    let ctx = egui::Context::default();
    let there = thread_draft(&r1(), "5");
    let drop = |a: &mut MailApp, name: &str, wide: f32| {
        seen(&ctx, a, wide);
        a.logic(&ctx);
        let path = dir.join(name);
        std::fs::write(&path, b"plan").unwrap();
        let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(wide, SIZE.1 as f32)));
        let mut out =
            ctx.run_ui(RawInput { screen_rect, dropped_files: vec![std::sync::Arc::new(LetGo(path))], ..Default::default() }, |ui| a.ui(ui));
        out.textures_delta.clear();
        seen(&ctx, a, wide);
        let names = |a: &mut MailApp, key: &str| draft(&mut a.ui.conversations, key).parts.iter().map(|p| p.name.clone()).collect::<Vec<_>>();
        (names(a, &r1()), names(a, &there))
    };
    assert_eq!(drop(&mut a, "a.txt", WIDE), (vec!["a.txt".to_string()], vec![]), "in neither: the conversation's");
    crate::panes::conversations::keyboard_to(&mut a.ui.conversations, &thread_draft(&r1(), "5"));
    assert_eq!(drop(&mut a, "b.txt", WIDE), (vec!["a.txt".into()], vec!["b.txt".into()]));
    crate::panes::conversations::keyboard_to(&mut a.ui.conversations, &r1());
    assert_eq!(drop(&mut a, "c.txt", WIDE), (vec!["a.txt".into(), "c.txt".into()], vec!["b.txt".into()]));
    // Alone on screen, the thread's.
    assert_eq!(drop(&mut a, "d.txt", 900.0).1, ["b.txt", "d.txt"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// What the keyboard opened has it: their list at its way out, from which Tab goes on. A click leaves
/// the keyboard where it was.
#[test]
fn the_list_opened_from_the_keyboard_has_it() {
    let (mut a, dir, _) = threaded("talk-threads-list-keys", true, true);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let size = egui::vec2(WIDE, SIZE.1 as f32);
    let focused = |ctx: &egui::Context, a: &mut MailApp| {
        let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| a.ui(ui));
        out.textures_delta.clear();
        let tree = out.platform_output.accesskit_update.expect("said");
        tree.nodes.iter().find(|(id, _)| *id == tree.focus).and_then(|(_, n)| n.label().map(str::to_string))
    };
    let name = "Threads, New replies";
    press(&ctx, &mut a, name);
    assert!(a.ui.conversations.threads.listed.is_some() && focused(&ctx, &mut a).as_deref() != Some("Close"));
    press(&ctx, &mut a, name);
    assert!(a.ui.conversations.threads.listed.is_none(), "the same button puts it away");
    // Tab to it, as many times as it takes.
    let tabs = (0..200).take_while(|_| {
        frame_shapes(&ctx, &mut a, vec![key(Key::Tab, Modifiers::NONE)], size);
        focused(&ctx, &mut a).as_deref() != Some(name)
    });
    assert!(tabs.count() < 200);
    frame_shapes(&ctx, &mut a, vec![key(Key::Enter, Modifiers::NONE)], size);
    frame_shapes(&ctx, &mut a, vec![], size);
    assert_eq!(focused(&ctx, &mut a).as_deref(), Some("Close"));
    frame_shapes(&ctx, &mut a, vec![key(Key::Enter, Modifiers::NONE)], size);
    assert!(a.ui.conversations.threads.listed.is_none());
    let _ = std::fs::remove_dir_all(dir);
}

/// "Threads" gives the place of the one open to their list; one opened from the list and closed by its
/// cross gives it back. What was asked of its messages goes with it, or Esc would wait for it for ever.
#[test]
fn the_list_and_the_thread_take_each_others_place() {
    let (mut a, dir, _) = threaded("talk-threads-list-back", true, true);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    // One open gives its place to their list; closed by its cross, the list it was opened from comes back.
    beside(&mut a);
    panes(&ctx, &mut a, WIDE);
    a.ui.conversations.threads.reading.deleting = Some("6".into());
    let open = |a: &mut MailApp| !where_is(&panes(&ctx, a, WIDE), "in Agenda").is_empty();
    assert!(open(&mut a));
    let there = crate::panes::talk::threads::toggle(&a.session, &mut a.ui.conversations, &r1()).expect("to be done");
    a.act(there);
    assert!(a.session.talk_chats.thread.is_none() && !open(&mut a) && a.ui.conversations.threads.listed.is_some());
    assert!(a.ui.conversations.threads.reading.deleting.is_none());
    // The row at the right of the window: the message has its own line.
    let row =
        controls(&ctx, &mut a, WIDE).into_iter().filter(|(n, ..)| n.starts_with("Thread: Delivery")).max_by(|x, y| x.2.left().total_cmp(&y.2.left()));
    let at = row.expect("its row").2.center();
    click_at(&ctx, &mut a, at, 1, egui::vec2(WIDE, SIZE.1 as f32));
    assert_eq!(a.session.talk_chats.thread.as_ref().map(|t| t.root), Some(5));
    press(&ctx, &mut a, "Close the thread");
    assert!(a.session.talk_chats.thread.is_none() && a.ui.conversations.threads.listed.is_some());
    press(&ctx, &mut a, "Close");
    assert!(a.ui.conversations.threads.listed.is_none());
    let _ = std::fs::remove_dir_all(dir);
}

/// A private reply is written in the conversation's box: a thread that has the conversation's place
/// makes way for it.
#[test]
fn a_private_reply_from_a_thread_is_seen() {
    let (mut a, dir, _) = threaded("talk-threads-private", true, true);
    beside(&mut a);
    let ctx = egui::Context::default();
    seen(&ctx, &mut a, 900.0);
    a.session.run("talk.replyPrivately", &json!({"chat": r1(), "message": "6"})).expect("Bob isn't written to yet");
    assert!(a.session.talk_chats.private_reply.is_some());
    a.logic(&ctx);
    assert!(a.session.talk_chats.thread.is_none());
    let shown = panes(&ctx, &mut a, 900.0);
    assert_eq!(where_is(&shown, "Private reply to Bob").len(), 1, "{shown:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// What couldn't go comes back in the box it was written in; that of a thread closed since is out of
/// sight, so a notice names it, after its conversation. Nothing is said while the box is there to say it.
#[test]
fn what_comes_back_to_a_closed_thread_is_said_with_its_name() {
    let (mut a, dir, _) = threaded("talk-threads-back", true, true);
    let caps = NextcloudCaps { talk: true, chat: true, threads: true, captions: true, later: true, ..Default::default() };
    a.session.apply(MailEvent::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    let ctx = egui::Context::default();
    let there = thread_draft(&r1(), "5");
    let path = dir.join("plan.pdf");
    std::fs::write(&path, b"plan").unwrap();
    let path = path.to_string_lossy().into_owned();
    let said = |a: &mut MailApp| std::mem::take(&mut a.session.notices).into_iter().map(|n| n.text).collect::<Vec<_>>();
    let files = |a: &mut MailApp| {
        let p = json!({"chat": r1(), "paths": [path], "thread": "5"});
        let ask = a.session.run("talk.sendFiles", &p).expect("they go")["ask"].as_u64().unwrap();
        let left = vec![talk::ParcelLeft { file: 0, why: "no room".into() }];
        talk::Event::ParcelDone { account: "sample".into(), ask, left, caption_left: false }
    };
    let later = |a: &mut MailApp| {
        let p = json!({"chat": r1(), "text": "At nine", "at": NOW + 3600, "thread": "5"});
        let ask = a.session.run("talk.schedule", &p).expect("it goes")["ask"].as_u64().unwrap();
        talk::Event::LaterDone { account: "sample".into(), room: "r1".into(), ask, error: Some(talk::LaterError::Refused { status: 403 }) }
    };
    for closed in [false, true] {
        beside(&mut a);
        seen(&ctx, &mut a, WIDE);
        let (parcel, scheduled) = (files(&mut a), later(&mut a));
        if closed {
            a.act(Action::Run("talk.closeThread", json!({"chat": r1()})));
        }
        said(&mut a);
        a.session.apply(talk_event(parcel));
        a.session.apply(talk_event(scheduled));
        a.logic(&ctx);
        let why = ["Agenda › Delivery: This message couldn't be scheduled", "Agenda › Delivery: These files couldn't be shared"];
        assert_eq!(said(&mut a), if closed { why.to_vec() } else { vec![] });
        // Enter as the thread closes.
        if closed {
            a.act(Action::Run("talk.send", json!({"chat": r1(), "text": "I go", "thread": "5"})));
            assert_eq!(said(&mut a), ["Agenda › Delivery: This message couldn't be sent"]);
        }
        seen(&ctx, &mut a, WIDE);
        let d = draft(&mut a.ui.conversations, &there);
        assert_eq!((d.parts.len(), d.text.as_str()), (1, if closed { "I go\nAt nine" } else { "At nine" }), "all of it is there");
        *d = Default::default();
        assert!(text_of(&mut a, &r1()).is_empty());
    }
    let _ = std::fs::remove_dir_all(dir);
}
