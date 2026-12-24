// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: replying, reacting, editing and deleting in a Talk room. The bar over a message
//! offers only what the server's capabilities and the message allow (reply on a message that can be
//! answered, the six reactions and "more" with `reactions`, Edit and Delete on the user's own
//! recent message with `edit-messages` and `delete-messages`); a reply shows its quote above the
//! box and goes out as `replyTo`, then is forgotten, as it is on another room; a message that
//! answers shows its quote above its words, and a click on it scrolls to the message or, when
//! the window doesn't hold it, asks `talk.openAt`; "who reacted" is asked once a message. With
//! `QUATRELLE_FRAME_PNG` set to a folder, a quoted reply and the reactions are painted there,
//! light and dark.

use quatrelle_engine::model::pim::talk::TalkReactors;
use quatrelle_engine::model::pim::teams::{OutKind, OutState, Outgoing, Quote, Reaction, Unsent};

use super::super::super::super::list::follow_up::{Textures, frame_with_size};
use super::*;

type Seen = (Vec<(String, egui::Rect)>, Vec<(String, egui::Rect)>);

fn bob() -> Sender {
    Sender::User { id: "bob".into(), name: "Bob".into(), identity_type: None, tenant_id: None }
}

fn ana() -> Sender {
    Sender::User { id: "ana".into(), name: "Ana".into(), identity_type: None, tenant_id: None }
}

/// What the server lets be done, as it said at the last check.
fn capable(a: &mut MailApp, reactions: bool, edit: bool, delete: bool, context: bool) {
    let caps = NextcloudCaps {
        talk: true,
        chat: true,
        reactions,
        edit_messages: edit,
        delete_messages: delete,
        chat_context: context,
        ..Default::default()
    };
    a.session.apply(MailEvent::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
}

fn flat(s: egui::Shape, out: &mut Vec<egui::Shape>) {
    match s {
        egui::Shape::Vec(v) => v.into_iter().for_each(|s| flat(s, out)),
        s => out.push(s),
    }
}

/// A frame of the window: (the texts drawn, the controls' accessible names with where they are).
fn seen(ctx: &egui::Context, a: &mut MailApp, events: Vec<Event>) -> Seen {
    ctx.enable_accesskit();
    let size = egui::vec2(SIZE.0 as f32, SIZE.1 as f32);
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), events, ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    let mut shapes = Vec::new();
    for s in out.shapes {
        flat(s.shape, &mut shapes);
    }
    let nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
    let labels = nodes
        .iter()
        .filter_map(|(_, n)| {
            let b = n.bounds()?;
            Some((n.label()?.to_string(), egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32))))
        })
        .collect();
    (texts_of(&shapes), labels)
}

fn settle(ctx: &egui::Context, a: &mut MailApp) -> Seen {
    for _ in 0..8 {
        seen(ctx, a, vec![]);
    }
    seen(ctx, a, vec![])
}

/// The pointer on the text `text` (after it left the window), then a frame later.
fn hover(ctx: &egui::Context, a: &mut MailApp, text: &str) -> Seen {
    seen(ctx, a, vec![Event::PointerGone]);
    let at = rect_of(&settle(ctx, a).0, text).unwrap_or_else(|| panic!("{text} drawn")).center();
    seen(ctx, a, vec![Event::PointerMoved(at)]);
    seen(ctx, a, vec![])
}

fn label(s: &Seen, name: &str) -> Option<egui::Rect> {
    // The lowest: the ribbon above has a Copy and a Reply of its own.
    s.1.iter().filter(|(l, _)| l == name).map(|(_, r)| *r).max_by(|a, b| a.top().total_cmp(&b.top()))
}

fn click(ctx: &egui::Context, a: &mut MailApp, at: egui::Pos2) {
    let press = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    for events in [vec![Event::PointerMoved(at)], vec![press(true)], vec![press(false)], vec![]] {
        seen(ctx, a, events);
    }
}

/// Room `r1` open with its server able to do what is said, a message of Bob's that can be
/// answered (2) and one of the user's (3), written a moment ago.
fn room_app(name: &str, caps: (bool, bool, bool, bool)) -> (MailApp, std::path::PathBuf, Shared<Job>, egui::Context) {
    let (mut a, dir, jobs) = talk_app(name);
    capable(&mut a, caps.0, caps.1, caps.2, caps.3);
    rooms(&mut a, "sample", vec![room("r1", "Agenda", 300), room("r2", "Budget", 200)], vec![]);
    open(&mut a, "r1");
    let theirs = ChatMessage { replyable: true, ..from("r1", 2, bob(), "Lunch at noon") };
    let own = ChatMessage { replyable: true, ..from("r1", 3, ana(), "Sounds good") };
    messages(&mut a, "r1", vec![theirs, own]);
    (a, dir, jobs, egui::Context::default())
}

fn offered(s: &Seen) -> Vec<&'static str> {
    ["Reply", "Edit", "Delete", "More reactions", "Copy"].into_iter().filter(|l| label(s, l).is_some()).collect()
}

fn reactions_offered(s: &Seen) -> bool {
    quatrelle_engine::model::pim::teams::QUICK_REACTIONS.iter().all(|e| rect_of(&s.0, e).is_some())
}

/// The bar offers what the server's capabilities and the message allow, and nothing more.
#[test]
fn talk_offers_only_what_its_server_can() {
    let (mut a, dir, _, ctx) = room_app("talk-offers", (true, true, true, true));
    let s = hover(&ctx, &mut a, "Lunch at noon");
    assert!(reactions_offered(&s), "six reactions: {:?}", s.0);
    assert_eq!(offered(&s), ["Reply", "More reactions", "Copy"], "another's message: no Edit nor Delete");
    let s = hover(&ctx, &mut a, "Sounds good");
    assert_eq!(offered(&s), ["Reply", "Edit", "Delete", "More reactions", "Copy"], "{:?}", s.1);
    // A server without the capabilities: Reply (every message of a room has it) and Copy only.
    capable(&mut a, false, false, false, false);
    let s = hover(&ctx, &mut a, "Sounds good");
    assert!(!reactions_offered(&s), "no reactions: {:?}", s.0);
    assert_eq!(offered(&s), ["Reply", "Copy"], "{:?}", s.1);
    // Edit only with `edit-messages`, Delete only with `delete-messages`.
    capable(&mut a, true, true, false, false);
    assert_eq!(offered(&hover(&ctx, &mut a, "Sounds good")), ["Reply", "Edit", "More reactions", "Copy"]);
    capable(&mut a, true, false, true, false);
    assert_eq!(offered(&hover(&ctx, &mut a, "Sounds good")), ["Reply", "Delete", "More reactions", "Copy"]);
    // A message that can't be answered has no Reply.
    messages(&mut a, "r1", vec![ChatMessage { replyable: false, ..from("r1", 2, bob(), "Lunch at noon") }]);
    assert_eq!(offered(&hover(&ctx, &mut a, "Lunch at noon")), ["More reactions", "Copy"]);
    let _ = std::fs::remove_dir_all(dir);
}

/// A reaction chosen in the bar goes out as `talk.react`; Edit loads the words in the box and Enter
/// sends `talk.edit`; Delete asks first and then goes out as `talk.delete`.
#[test]
fn the_bar_reacts_edits_and_deletes() {
    let (mut a, dir, jobs, ctx) = room_app("talk-gestures", (true, true, true, true));
    let s = hover(&ctx, &mut a, "Lunch at noon");
    jobs.borrow_mut().clear();
    click(&ctx, &mut a, rect_of(&s.0, "\u{1F44D}").unwrap().center());
    let reacted = jobs
        .borrow()
        .iter()
        .any(|j| matches!(j, Job::Talk { job: talk::Job::Change { what: OutKind::React { message, .. }, .. } } if message == "2"));
    assert!(reacted, "{:?}", jobs.borrow());
    let s = hover(&ctx, &mut a, "Sounds good");
    click(&ctx, &mut a, label(&s, "Edit").unwrap().center());
    settle(&ctx, &mut a);
    assert_eq!(a.ui.conversations.drafts.get(&row_id("sample", "r1")).and_then(|d| d.editing()), Some("3"));
    assert!(rect_of(&settle(&ctx, &mut a).0, "Editing message").is_some());
    seen(&ctx, &mut a, vec![Event::Text("!".into())]);
    seen(&ctx, &mut a, vec![key(Key::Enter, Modifiers::NONE)]);
    seen(&ctx, &mut a, vec![]);
    let edited = jobs
        .borrow()
        .iter()
        .any(|j| matches!(j, Job::Talk { job: talk::Job::Change { what: OutKind::Edit { message, .. }, text, .. } } if message == "3" && text == "Sounds good!"));
    assert!(edited, "{:?}", jobs.borrow());
    // Its edit going out is drawn in its place.
    let s = hover(&ctx, &mut a, "Sounds good!");
    let before = jobs.borrow().len();
    click(&ctx, &mut a, label(&s, "Delete").unwrap().center());
    assert_eq!(jobs.borrow().len(), before, "asked first");
    let s = settle(&ctx, &mut a);
    assert!(rect_of(&s.0, "Delete this message?").is_some(), "{:?}", s.0);
    assert!(rect_of(&s.0, "This can't be undone.").is_some(), "Talk brings nothing back: {:?}", s.0);
    let at = s.0.iter().rev().find(|(t, _)| t == "Delete").map(|(_, r)| r.center()).unwrap();
    click(&ctx, &mut a, at);
    let deleted = jobs
        .borrow()
        .iter()
        .any(|j| matches!(j, Job::Talk { job: talk::Job::Change { what: OutKind::Delete { message, .. }, .. } } if message == "3"));
    assert!(deleted, "{:?}", jobs.borrow());
    let _ = std::fs::remove_dir_all(dir);
}

/// Reply puts the message's quote above the box ("Replying to Bob", its words, a cross); Enter sends
/// `replyTo` once; the quote goes, and goes too with another room.
#[test]
fn a_reply_shows_its_quote_above_the_box_and_sends_reply_to() {
    let (mut a, dir, jobs, ctx) = room_app("talk-reply", (true, true, true, true));
    let s = hover(&ctx, &mut a, "Lunch at noon");
    click(&ctx, &mut a, label(&s, "Reply").unwrap().center());
    let s = settle(&ctx, &mut a);
    let banner = rect_of(&s.0, "Replying to Bob").unwrap_or_else(|| panic!("the quote: {:?}", s.0));
    let hint = rect_of(&s.0, "Write a message").expect("the box");
    assert!(banner.bottom() <= hint.top(), "above the box: {banner:?} {hint:?}");
    assert!(label(&s, "Remove the quote").is_some(), "{:?}", s.1);
    assert_eq!(s.0.iter().filter(|(t, _)| t == "Lunch at noon").count(), 2, "the message and its quote");
    click(&ctx, &mut a, hint.center());
    seen(&ctx, &mut a, vec![Event::Text("Fine".into())]);
    jobs.borrow_mut().clear();
    seen(&ctx, &mut a, vec![key(Key::Enter, Modifiers::NONE)]);
    seen(&ctx, &mut a, vec![]);
    let sent = jobs
        .borrow()
        .iter()
        .any(|j| matches!(j, Job::Talk { job: talk::Job::Send { text, place, .. } } if text == "Fine" && place.reply_to == Some(2)));
    assert!(sent, "{:?}", jobs.borrow());
    assert!(rect_of(&settle(&ctx, &mut a).0, "Replying to Bob").is_none(), "forgotten once sent");
    // The cross takes it back; another room forgets it.
    let s = hover(&ctx, &mut a, "Lunch at noon");
    click(&ctx, &mut a, label(&s, "Reply").unwrap().center());
    let s = settle(&ctx, &mut a);
    click(&ctx, &mut a, label(&s, "Remove the quote").unwrap().center());
    assert!(rect_of(&settle(&ctx, &mut a).0, "Replying to Bob").is_none(), "removed");
    let s = hover(&ctx, &mut a, "Lunch at noon");
    click(&ctx, &mut a, label(&s, "Reply").unwrap().center());
    settle(&ctx, &mut a);
    open(&mut a, "r2");
    assert!(rect_of(&settle(&ctx, &mut a).0, "Replying to Bob").is_none(), "another room");
    open(&mut a, "r1");
    assert!(rect_of(&settle(&ctx, &mut a).0, "Replying to Bob").is_none(), "and not back");
    let _ = std::fs::remove_dir_all(dir);
}

fn quoting(id: &str, line: &str, deleted: bool, who: Sender) -> Quote {
    Quote { id: id.into(), sender: who, line: line.into(), deleted, image: None, expires: None }
}

/// A click on a quote whose message the window doesn't hold asks `talk.openAt`; on one it holds,
/// it asks nothing and scrolls (the window's message is the target).
#[test]
fn a_click_on_a_quote_out_of_the_window_asks_open_at() {
    let (mut a, dir, jobs, ctx) = room_app("talk-quote-click", (true, true, true, true));
    let far = ChatMessage { quoted: Some(quoting("1", "Where do we meet?", false, bob())), ..from("r1", 9, ana(), "At the office") };
    let near = ChatMessage { quoted: Some(quoting("2", "Lunch at noon", false, bob())), ..from("r1", 10, ana(), "Same here") };
    messages(&mut a, "r1", vec![far, near]);
    let s = settle(&ctx, &mut a);
    let quote = rect_of(&s.0, "Where do we meet?").unwrap_or_else(|| panic!("the quote's line above the words: {:?}", s.0));
    let words = rect_of(&s.0, "At the office").unwrap();
    assert!(quote.bottom() <= words.top() + 1.0, "{quote:?} {words:?}");
    jobs.borrow_mut().clear();
    // On the window's own message: no request.
    let near_quote = s.0.iter().filter(|(t, _)| t == "Lunch at noon").map(|(_, r)| *r).max_by(|a, b| a.top().total_cmp(&b.top())).unwrap();
    click(&ctx, &mut a, near_quote.center());
    assert!(!jobs.borrow().iter().any(|j| matches!(j, Job::Talk { job: talk::Job::OpenAt { .. } })), "{:?}", jobs.borrow());
    click(&ctx, &mut a, quote.center());
    let asked = jobs.borrow().iter().any(|j| matches!(j, Job::Talk { job: talk::Job::OpenAt { room, message: 1, .. } } if room == "r1"));
    assert!(asked, "{:?}", jobs.borrow());
    // Without `chat-get-context` the quote is only read.
    capable(&mut a, true, true, true, false);
    jobs.borrow_mut().clear();
    let s = settle(&ctx, &mut a);
    click(&ctx, &mut a, rect_of(&s.0, "Where do we meet?").unwrap().center());
    assert!(!jobs.borrow().iter().any(|j| matches!(j, Job::Talk { job: talk::Job::OpenAt { .. } })), "{:?}", jobs.borrow());
    let _ = std::fs::remove_dir_all(dir);
}

/// A quote of a deleted message says so; a quote's name is the author's, a guest marked; a long
/// line, bidi marks and line breaks are cut to one line.
#[test]
fn a_quote_is_one_bounded_line_with_its_author() {
    let (mut a, dir, _, ctx) = room_app("talk-quote-line", (true, true, true, true));
    let guest = Sender::Guest { id: "g1".into(), name: "Gus".into() };
    let long = format!("{}\u{202E}\nsecond", "w".repeat(400));
    let one = ChatMessage { quoted: Some(quoting("1", "", true, bob())), ..from("r1", 9, ana(), "Gone") };
    let two = ChatMessage { quoted: Some(quoting("1", &long, false, guest)), ..from("r1", 10, ana(), "Long one") };
    messages(&mut a, "r1", vec![one, two]);
    let s = settle(&ctx, &mut a);
    assert!(rect_of(&s.0, "This message was deleted").is_some(), "{:?}", s.0);
    assert!(s.0.iter().all(|(t, _)| !t.contains('\u{202E}') && !t.contains("second")), "{:?}", s.0);
    assert!(s.0.iter().any(|(t, r)| t.starts_with("www") && t.chars().count() < 260 && r.width() < 700.0), "{:?}", s.0);
    assert!(rect_of(&s.0, "Gus").is_some(), "{:?}", s.0);
    let _ = std::fs::remove_dir_all(dir);
}

fn thumb(count: u32, mine: bool) -> Reaction {
    Reaction { emoji: "\u{1F44D}".into(), users: vec![], count, mine }
}

/// Chips under a message: the count, the user's own in the accent; a click sets or takes back the
/// reaction (`talk.react`); hovering a chip asks who reacted once, and then names them (a guest
/// marked), the user's among them.
#[test]
fn chips_count_react_and_name_who_reacted_once() {
    let (mut a, dir, jobs, ctx) = room_app("talk-chips", (true, true, true, true));
    let m = ChatMessage {
        reactions: vec![thumb(2, false), Reaction { emoji: "\u{2764}\u{FE0F}".into(), count: 1, ..Default::default() }],
        ..from("r1", 2, bob(), "Lunch at noon")
    };
    messages(&mut a, "r1", vec![m]);
    let s = settle(&ctx, &mut a);
    let chip = rect_of(&s.0, "\u{1F44D} 2").unwrap_or_else(|| panic!("a chip: {:?}", s.0));
    jobs.borrow_mut().clear();
    let asked = |jobs: &Shared<Job>| jobs.borrow().iter().filter(|j| matches!(j, Job::Talk { job: talk::Job::Reactors { .. } })).count();
    seen(&ctx, &mut a, vec![Event::PointerMoved(chip.center())]);
    for _ in 0..4 {
        seen(&ctx, &mut a, vec![]);
    }
    assert_eq!(asked(&jobs), 1, "once a message: {:?}", jobs.borrow());
    let ask = jobs.borrow().iter().find_map(|j| match j {
        Job::Talk { job: talk::Job::Reactors { ask, .. } } => Some(*ask),
        _ => None,
    });
    let people = vec![ana_sender(), Sender::Guest { id: "g1".into(), name: "Gus".into() }];
    a.session.apply(talk_event(talk::Event::Reactors {
        account: "sample".into(),
        ask: ask.unwrap(),
        room: "r1".into(),
        message: "2".into(),
        list: vec![TalkReactors { emoji: "\u{1F44D}".into(), people, mine: true, count: 2 }],
    }));
    for _ in 0..4 {
        seen(&ctx, &mut a, vec![]);
    }
    assert_eq!(asked(&jobs), 1, "not again: {:?}", jobs.borrow());
    assert!(a.session.talk_chats.reactors.is_some(), "kept");
    // A click on the chip is the user's reaction.
    jobs.borrow_mut().clear();
    click(&ctx, &mut a, chip.center());
    let reacted = jobs
        .borrow()
        .iter()
        .any(|j| matches!(j, Job::Talk { job: talk::Job::Change { what: OutKind::React { message, .. }, .. } } if message == "2"));
    assert!(reacted, "{:?}", jobs.borrow());
    let _ = std::fs::remove_dir_all(dir);
}

fn ana_sender() -> Sender {
    ana()
}

/// The room's note ("older than the page loaded") is said in the interface's words, in the bar.
#[test]
fn a_note_of_the_room_is_said_in_the_bar() {
    let (mut a, dir, _, ctx) = room_app("talk-note", (true, true, true, true));
    a.session.talk_chats.note = Some("This message is older than the page loaded".into());
    let s = settle(&ctx, &mut a);
    assert!(rect_of(&s.0, "This message is older than the page loaded").is_some(), "{:?}", s.0);
    a.session.talk_chats.note = Some("<script>evil</script>".into());
    assert!(!settle(&ctx, &mut a).0.iter().any(|(t, _)| t.contains("evil")));
    let _ = std::fs::remove_dir_all(dir);
}

/// A message still going out offers Edit (its words wait) and Delete, and no reaction.
#[test]
fn a_message_going_out_offers_edit_and_delete() {
    let (mut a, dir, jobs, ctx) = room_app("talk-going", (true, true, true, true));
    jobs.borrow_mut().clear();
    let going = Outgoing {
        seq: 5,
        local: "l5".into(),
        chat: row_id("sample", "r1"),
        body: para(vec![words("On its way")]),
        mentions: Vec::new(),
        what: OutKind::Send,
        state: OutState::Waiting,
        parts: Vec::new(),
        thread: None,
        title: None,
        ..Default::default()
    };
    a.session.apply(talk_event(talk::Event::Outbox { account: "sample".into(), outgoing: vec![going] }));
    let s = settle(&ctx, &mut a);
    assert!(rect_of(&s.0, "On its way").is_some(), "{:?}", s.0);
    assert!(s.0.iter().all(|(t, _)| t != "\u{1F44D}"), "no reaction on it");
    // Its own Edit is under it, and Delete (it goes back to the outbox: `talk.discard`).
    let under = rect_of(&s.0, "On its way").unwrap().bottom();
    let edit = s.1.iter().find(|(l, r)| l == "Edit" && r.top() > under).map(|(_, r)| r.center());
    assert!(s.1.iter().any(|(l, r)| l == "Delete" && r.top() > under), "{:?}", s.1);
    click(&ctx, &mut a, edit.unwrap_or_else(|| panic!("Edit under it: {:?}", s.1)));
    settle(&ctx, &mut a);
    assert_eq!(a.ui.conversations.drafts.get(&row_id("sample", "r1")).and_then(|d| d.editing()), Some("local:l5"));
    seen(&ctx, &mut a, vec![Event::Text("!".into())]);
    jobs.borrow_mut().clear();
    seen(&ctx, &mut a, vec![key(Key::Enter, Modifiers::NONE)]);
    seen(&ctx, &mut a, vec![]);
    let revised =
        jobs.borrow().iter().any(|j| matches!(j, Job::Talk { job: talk::Job::Revise { local, text, .. } } if local == "l5" && text == "On its way!"));
    assert!(revised, "its words wait for the change: {:?}", jobs.borrow());
    let _ = std::fs::remove_dir_all(dir);
}

/// A quoted reply and the reactions, painted light and dark.
#[test]
fn talk_quoted_reply_light_dark() {
    let (mut a, dir, _, ctx) = room_app("talk-frame-quote", (true, true, true, true));
    let quoted = ChatMessage { quoted: Some(quoting("2", "Lunch at noon", false, bob())), ..from("r1", 4, ana(), "I'll be there") };
    messages(&mut a, "r1", vec![quoted]);
    let pictures_dir = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
    let mut tex = Textures::default();
    let s = hover(&ctx, &mut a, "Lunch at noon");
    click(&ctx, &mut a, label(&s, "Reply").unwrap().center());
    for (dark, theme) in [(false, "light"), (true, "dark")] {
        a.ui.dark = Some(dark);
        for _ in 0..8 {
            frame_with_size(&ctx, &mut a, &mut tex, vec![], None, SIZE);
        }
        let png = pictures_dir.as_ref().map(|d| d.join(format!("talk-quoted-reply-{theme}.png")));
        let (_, shapes) = frame_with_size(&ctx, &mut a, &mut tex, vec![], png, SIZE);
        let texts = texts_of(&shapes);
        assert!(rect_of(&texts, "Replying to Bob").is_some(), "{theme}: {texts:?}");
        assert!(texts.iter().filter(|(t, _)| t == "Lunch at noon").count() >= 2, "{theme}: {texts:?}");
        assert!(rect_of(&texts, "I'll be there").is_some(), "{theme}");
    }
    a.ui.dark = Some(false);
    let _ = std::fs::remove_dir_all(dir);
}

/// The chips and the bar over a message, painted light and dark.
#[test]
fn talk_reactions_light_dark() {
    let (mut a, dir, _, ctx) = room_app("talk-frame-chips", (true, true, true, true));
    let m = ChatMessage {
        reactions: vec![thumb(3, true), Reaction { emoji: "\u{2764}\u{FE0F}".into(), count: 1, ..Default::default() }],
        ..from("r1", 2, bob(), "Lunch at noon")
    };
    messages(&mut a, "r1", vec![m]);
    let pictures_dir = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
    let mut tex = Textures::default();
    let at = settled_text_at(&ctx, &mut a, "Lunch at noon", egui::vec2(SIZE.0 as f32, SIZE.1 as f32)).expect("the message");
    for (dark, theme) in [(false, "light"), (true, "dark")] {
        a.ui.dark = Some(dark);
        frame_with_size(&ctx, &mut a, &mut tex, vec![Event::PointerMoved(at)], None, SIZE);
        for _ in 0..6 {
            frame_with_size(&ctx, &mut a, &mut tex, vec![], None, SIZE);
        }
        let png = pictures_dir.as_ref().map(|d| d.join(format!("talk-reactions-{theme}.png")));
        let (_, shapes) = frame_with_size(&ctx, &mut a, &mut tex, vec![], png, SIZE);
        let texts = texts_of(&shapes);
        for w in ["\u{1F44D} 3", "\u{2764}\u{FE0F} 1"] {
            assert!(rect_of(&texts, w).is_some(), "{theme}: {w}: {texts:?}");
        }
        assert!(reactions_offered(&(texts, vec![])), "{theme}: the bar");
    }
    a.ui.dark = Some(false);
    let _ = std::fs::remove_dir_all(dir);
}

/// Nothing done in a conversation is undone by Ctrl+Z, which takes back, there, nothing of the mail
/// either: it did, unseen. In Mail it does.
#[test]
fn ctrl_z_in_a_conversation_leaves_the_mail_alone() {
    let (mut a, dir, _, ctx) = room_app("talk-undo", (true, true, true, true));
    let inbox = |a: &mut MailApp| a.session.folder_state("sample", "INBOX").messages.len();
    a.session.module = quatrelle_engine::Module::Mail;
    let first = a.session.list[0].key.to_id();
    a.session.run("list.select", &json!({"key": first})).unwrap();
    let all = inbox(&mut a);
    a.session.run("mail.delete", &json!({})).unwrap();
    assert_eq!(inbox(&mut a), all - 1);
    for module in [quatrelle_engine::Module::Talk, quatrelle_engine::Module::Conversations] {
        a.session.module = module;
        settle(&ctx, &mut a);
        // Out of the box one writes in, where Ctrl+Z is the text's.
        ctx.memory_mut(|m| m.focused().inspect(|id| m.surrender_focus(*id)));
        seen(&ctx, &mut a, vec![key(Key::Z, Modifiers::COMMAND)]);
        seen(&ctx, &mut a, vec![]);
        assert_eq!((inbox(&mut a), a.session.undo.len()), (all - 1, 1), "{module:?}");
    }
    a.session.module = quatrelle_engine::Module::Mail;
    settle(&ctx, &mut a);
    seen(&ctx, &mut a, vec![key(Key::Z, Modifiers::COMMAND)]);
    assert_eq!(inbox(&mut a), all, "it was still to be undone, in Mail");
    let _ = std::fs::remove_dir_all(dir);
}

/// A change Talk refused is said to be Talk's doing.
#[test]
fn a_change_refused_is_said_of_talk() {
    let (mut a, dir, _) = talk_app("talk-change-refused");
    rooms(&mut a, "sample", vec![room("r1", "Agenda", 300)], vec![]);
    open(&mut a, "r1");
    let mine = Sender::User { id: "ana".into(), name: "Ana".into(), identity_type: None, tenant_id: None };
    messages(&mut a, "r1", vec![from("r1", 3, mine, "See you at nine")]);
    let ctx = egui::Context::default();
    for what in [OutKind::Edit { message: "3".into(), created: 0 }, OutKind::Delete { message: "3".into(), created: 0 }] {
        let state = OutState::NotSent { reason: Unsent::Refused, code: Some("HTTP 403".into()) };
        let refused = Outgoing { seq: 1, local: "l1".into(), chat: row_id("sample", "r1"), what: what.clone(), state, ..Outgoing::default() };
        a.session.apply(talk_event(talk::Event::Outbox { account: "sample".into(), outgoing: vec![refused] }));
        let seen = texts(&ctx, &mut a);
        assert!(seen.iter().any(|(t, _)| t == "Talk refused this change (HTTP 403)"), "{what:?}: {seen:?}");
        assert!(!seen.iter().any(|(t, _)| t.contains("Teams")), "{what:?}: {seen:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}
