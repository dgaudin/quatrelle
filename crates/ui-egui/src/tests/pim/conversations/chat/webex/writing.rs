// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: what is written in a space of Webex's. Bold and italic go as ranges, a message past Webex's
//! length stays with why, "@" offers the members then everyone, ↑ edits the last message, and what the
//! engine refuses comes back as it was written, said in the window's words. Files go with the words
//! where they can be sent. With `QUATRELLE_FRAME_PNG` set to a folder, the box is painted there, light,
//! dark and in Arabic.

use quatrelle_engine::CmdError;
use quatrelle_engine::model::pim::teams::{Attachment, OutKind, OutState, Outgoing};
use quatrelle_engine::model::pim::webex::assumed::{EVERYONE, LONGEST};

use super::*;
use crate::conversations::{ChatDraft, ChatView, TeamsAct, add_files, draft, refused};

fn command(k: Key) -> Event {
    key(k, Modifiers::COMMAND)
}

fn alone(k: Key) -> Event {
    key(k, Modifiers::NONE)
}

fn boxed(a: &mut MailApp) -> &mut ChatDraft {
    draft(&mut a.ui.conversations, ROOF)
}

/// The people offered after the "@" typed, over the box, in their order; the marks "External" left out.
fn offered(ctx: &egui::Context, a: &mut MailApp) -> Vec<String> {
    let seen = pane(ctx, a, vec![]);
    let foot = seen.texts.iter().filter(|(t, _)| t.starts_with('@')).map(|(_, r)| r.top()).fold(f32::MAX, f32::min);
    let rows = seen.texts.iter().filter(|(t, r)| r.top() < foot && r.top() > foot - 260.0 && t != "External" && !t.contains('@'));
    rows.map(|(t, _)| t.clone()).collect()
}

/// Ctrl+B and Ctrl+I: what is written goes with the ranges of its looks, in bytes.
#[test]
fn bold_and_italic_go_with_the_words() {
    let (mut a, dir, ctx) = roof("webex-bold", vec![]);
    focus(&ctx, &mut a);
    let events = vec![text("Été "), command(Key::B), text("ferme"), command(Key::B), command(Key::I), text(" !"), enter()];
    let acts = typed(&ctx, &mut a, events);
    assert_eq!(asked(&acts, "webex.send"), [json!({"chat": ROOF, "text": "Été ferme !", "bold": [[6, 11]], "italic": [[11, 13]]})]);
    assert_eq!(boxed(&mut a).text, "");
    let _ = std::fs::remove_dir_all(dir);
}

/// The longest message goes; one byte more stays in the box, which says so.
#[test]
fn a_message_past_webexs_length_stays() {
    let (mut a, dir, ctx) = roof("webex-too-long", vec![]);
    focus(&ctx, &mut a);
    typed(&ctx, &mut a, vec![text(&"a".repeat(LONGEST + 1))]);
    assert!(asked(&typed(&ctx, &mut a, vec![enter()]), "webex.send").is_empty());
    let seen = pane(&ctx, &mut a, vec![]);
    assert!(seen.has("This message is too long for Webex"), "{:?}", seen.texts);
    assert_eq!(boxed(&mut a).text.len(), LONGEST + 1);
    let sent = asked(&typed(&ctx, &mut a, vec![alone(Key::Backspace), enter()]), "webex.send");
    assert_eq!(sent[0]["text"].as_str().map(str::len), Some(LONGEST));
    let _ = std::fs::remove_dir_all(dir);
}

/// "@" in a group: its members, whoever they work for ("External" before those of another organisation),
/// never the user, then everyone; the one picked goes with their id. Everyone keeps its place when the
/// offer is full, and is found by the beginning of its name.
#[test]
fn at_offers_the_members_then_everyone() {
    let (mut a, dir, ctx) = roof("webex-at", vec![]);
    focus(&ctx, &mut a);
    typed(&ctx, &mut a, vec![text("@")]);
    assert_eq!(offered(&ctx, &mut a), ["Bruno Lemaire", "Karim Exemple", "Everyone"]);
    let seen = pane(&ctx, &mut a, vec![]);
    let karim = seen.text("Karim Exemple");
    let mark = seen.texts.iter().find(|(t, r)| t == "External" && (r.center().y - karim.center().y).abs() < 6.0).expect("External").1;
    assert!(mark.right() <= karim.left());
    let acts = typed(&ctx, &mut a, vec![text("ka"), enter(), text("look"), enter()]);
    let sent = &asked(&acts, "webex.send")[0];
    assert_eq!((&sent["text"], &sent["mentions"]), (&json!("Karim Exemple look"), &json!([[0, 13, KARIM]])));
    let acts = typed(&ctx, &mut a, vec![text("@every"), enter(), text("look"), enter()]);
    let sent = &asked(&acts, "webex.send")[0];
    assert_eq!((&sent["text"], &sent["mentions"]), (&json!("Everyone look"), &json!([[0, 8, EVERYONE]])));
    let many = (0..30).map(|i| member(&format!("UEVPUExFL{i:02}"), &format!("Person {i:02}"), None));
    a.session.webex_chats.members = many.collect();
    typed(&ctx, &mut a, vec![text("@")]);
    let all = offered(&ctx, &mut a);
    assert_eq!((all.len(), all.last().map(String::as_str)), (8, Some("Everyone")), "{all:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// With one other person, "@" offers no one: Enter sends what was typed.
#[test]
fn at_offers_no_one_in_a_conversation_of_two() {
    let (mut a, dir, ctx) = with_karim("webex-at-two", vec![]);
    focus(&ctx, &mut a);
    typed(&ctx, &mut a, vec![text("@")]);
    assert_eq!(offered(&ctx, &mut a), [""; 0]);
    let sent = asked(&typed(&ctx, &mut a, vec![text("karim"), enter()]), "webex.send");
    assert_eq!(sent, [json!({"chat": ROOF, "text": "@karim", "bold": [], "italic": []})]);
    let _ = std::fs::remove_dir_all(dir);
}

/// ↑ in an empty box takes the user's last message, and Enter sends its new words. While one of theirs
/// goes out, or when newer ones aren't there, it takes none; one with a file can't be edited, and that is
/// said.
#[test]
fn up_edits_the_last_message() {
    let last = vec![from("TTE", &me().id, "Ana Exemple", 1, "Thirty percent"), from("TTI", KARIM, "Karim Exemple", 2, "Here is the plan")];
    let (mut a, dir, ctx) = roof("webex-up", last);
    focus(&ctx, &mut a);
    let going = Outgoing {
        seq: 3,
        local: "w-1".into(),
        chat: ROOF.into(),
        body: para(vec![words("On my way")]),
        mentions: vec![],
        what: OutKind::Send,
        state: OutState::Sending,
        parts: vec![],
        thread: None,
        title: None,
        ..Default::default()
    };
    a.session.webex_chats.outgoing = vec![going];
    typed(&ctx, &mut a, vec![alone(Key::ArrowUp)]);
    assert_eq!(boxed(&mut a).editing(), None, "one of theirs is going out");
    (a.session.webex_chats.outgoing, a.session.webex_chats.newer_left_out) = (vec![], true);
    typed(&ctx, &mut a, vec![alone(Key::ArrowUp)]);
    assert_eq!(boxed(&mut a).editing(), None, "newer ones aren't there");
    a.session.webex_chats.newer_left_out = false;
    typed(&ctx, &mut a, vec![alone(Key::ArrowUp)]);
    assert_eq!((boxed(&mut a).editing().map(str::to_string), boxed(&mut a).text.clone()), (Some("TTE".into()), "Thirty percent".into()));
    let acts = typed(&ctx, &mut a, vec![text(" at most"), enter()]);
    let edit = json!({"chat": ROOF, "message": "TTE", "text": "Thirty percent at most", "bold": [], "italic": [], "mentions": []});
    assert_eq!(asked(&acts, "webex.edit"), [edit]);
    // Sent as it was, nothing goes.
    let acts = typed(&ctx, &mut a, vec![alone(Key::ArrowUp), enter()]);
    assert!(asked(&acts, "webex.edit").is_empty() && boxed(&mut a).editing().is_none());
    let file = Attachment::Hosted { id: "h".into() };
    if let Some(m) = a.session.webex_chats.window.front_mut() {
        m.attachments = vec![file];
    }
    typed(&ctx, &mut a, vec![alone(Key::ArrowUp)]);
    assert_eq!(boxed(&mut a).said(), Some("Your last message can't be edited here"));
    let _ = std::fs::remove_dir_all(dir);
}

/// What the engine refuses comes back in the box with its looks, its mentions and the message it
/// answered, before what was typed since; an edit comes back as an edit.
#[test]
fn a_refused_message_comes_back_as_it_was_written() {
    let (mut a, dir, ctx) = roof("webex-refused", vec![from("TTE", &me().id, "Ana Exemple", 1, "Thirty percent")]);
    let params = json!({
        "chat": ROOF, "text": "Karim Exemple look", "bold": [[14, 18]], "italic": [], "mentions": [[0, 13, KARIM]], "replyTo": "TTE",
    });
    boxed(&mut a).text = "since".into();
    let gone = CmdError::Failed("whatever the engine says".into());
    refused(&mut a.ui.conversations, Some(ROOF), "webex.send", &params, &gone);
    pane(&ctx, &mut a, vec![]);
    let seen = pane(&ctx, &mut a, vec![]);
    assert!(seen.has("Replying to Ana Exemple") && seen.has("This message couldn't be sent"), "{:?}", seen.texts);
    assert!(!seen.texts.iter().any(|(t, _)| t.contains("whatever")), "never the engine's own words");
    let d = boxed(&mut a);
    assert_eq!(d.text, "Karim Exemple look\nsince");
    d.text.truncate("Karim Exemple look".len());
    let sent = asked(&typed(&ctx, &mut a, vec![enter()]), "webex.send");
    assert_eq!(sent, [params]);
    let edit = json!({"chat": ROOF, "message": "TTE", "text": "Forty", "bold": [], "italic": [], "mentions": []});
    refused(&mut a.ui.conversations, Some(ROOF), "webex.edit", &edit, &CmdError::Failed("Webex takes at most ten edits of a message".into()));
    let d = boxed(&mut a);
    assert_eq!((d.editing(), d.text.as_str(), d.said()), (Some("TTE"), "Forty", Some("Webex takes at most ten edits of a message")));
    let _ = std::fs::remove_dir_all(dir);
}

/// The window gives back to its box what it asked and the engine refused: a message to a space that is
/// no longer listed isn't lost, nor said in a notice over the window.
#[test]
fn the_window_puts_back_what_the_engine_refused() {
    let (mut a, dir, _) = roof("webex-given-back", vec![]);
    a.act(Action::Run("webex.send", json!({"chat": "R09ORQ", "text": "Still here", "bold": [], "italic": []})));
    let d = draft(&mut a.ui.conversations, "R09ORQ");
    assert_eq!((d.text.as_str(), d.said()), ("Still here", Some("This message couldn't be sent")));
    let _ = std::fs::remove_dir_all(dir);
}

/// Each refusal has words of the window's own, and none speaks of another service.
#[test]
fn a_refusal_is_said_of_webex() {
    let (mut a, dir, _) = roof("webex-refusals", vec![]);
    let message = json!({"chat": ROOF, "message": "TTE", "text": "x"});
    let mut said = |id: &str, why: &str| {
        a.ui.conversations.drafts.clear();
        a.ui.conversations.new_webex = Some(Default::default());
        refused(&mut a.ui.conversations, Some(ROOF), id, &message, &CmdError::Failed(why.into()));
        let key = if id == "webex.startWith" { crate::conversations::NEW_WEBEX } else { ROOF };
        draft(&mut a.ui.conversations, key).said()
    };
    let all = [
        ("webex.send", quatrelle_engine::TEAMS_TOO_MANY, Some("Too many messages are waiting")),
        ("webex.send", "This message is too long for Webex", Some("This message is too long for Webex")),
        ("webex.send", "Only moderators write here", Some("Only moderators write here")),
        ("webex.send", quatrelle_engine::TEAMS_LEFT, Some("You're no longer in this conversation")),
        ("webex.send", "x", Some("This message couldn't be sent")),
        ("webex.edit", quatrelle_engine::TEAMS_NOTHING_LEFT, Some("To remove a message, delete it")),
        ("webex.edit", "x", Some("This message couldn't be edited")),
        ("webex.startWith", "x", Some("Webex didn't create the conversation")),
        (
            "webex.startWith",
            "Webex can't be reached: a conversation is created online",
            Some("Webex can't be reached: a conversation is created online"),
        ),
        ("webex.discard", "Not confirmed: it may be in Webex", Some("Not confirmed: it may be in Webex")),
        ("webex.retry", "x", None),
    ];
    for (id, why, words) in all {
        let now = said(id, why);
        assert_eq!(now, words, "{id}: {why}");
        assert!(now.is_none_or(|w| !w.contains("Teams") && !w.contains("Talk")), "{id}: {why}: {now:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Where files can be sent (`Abilities::attach`), the paperclip is there, and they go with the words, by
/// their paths; refused, they come back. A picture is drawn as one by its name.
#[test]
fn files_go_with_the_words() {
    let (mut a, dir, ctx) = roof("webex-with-files", vec![]);
    let draw = |attach: bool| {
        move |s: &quatrelle_engine::Session, u: &mut crate::UiState, ui: &mut egui::Ui, acts: &mut Vec<Action>| {
            let mut view = ChatView::of_webex(s);
            view.can.attach = attach;
            let row = s.webex_chats.row(ROOF).expect("listed");
            let me = &s.prefs.webex_chat.me;
            let reader = crate::conversations::Reader { me: &me.id, tenant: &me.org, members: &s.webex_chats.members, teams_link: None };
            crate::conversations::show_chat(s, u, ui, view, row, &reader, |_, _, _| {}, acts);
        }
    };
    let clip = |a: &mut MailApp, attach| pane_with(&ctx, a, vec![], draw(attach)).control("Attach a file").is_some();
    clip(&mut a, true);
    assert!(clip(&mut a, true));
    clip(&mut a, false);
    assert!(!clip(&mut a, false));
    let (plan, photo) = (dir.join("plan.pdf"), dir.join("roof.png"));
    for file in [&plan, &photo] {
        std::fs::write(file, b"some bytes").unwrap();
    }
    add_files(boxed(&mut a), vec![plan.clone(), photo.clone()]);
    // They are looked at on a thread: waited for, however long it takes.
    let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while boxed(&mut a).parts.len() < 2 && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(5));
        crate::conversations::writing::looking::settle(&mut a.ui.conversations, Some(ROOF));
    }
    boxed(&mut a).text = "The plan".into();
    // Drawn over the box, which gives them their room at the next frames.
    for _ in 0..3 {
        pane_with(&ctx, &mut a, vec![], draw(true));
    }
    let chips = pane_with(&ctx, &mut a, vec![], draw(true));
    assert!(chips.has("plan.pdf") && chips.has("roof.png"), "{:?}", chips.texts);
    let at = chips.text("The plan").center();
    let press = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    let mut acts = Vec::new();
    for e in [vec![Event::PointerMoved(at)], vec![press(true)], vec![press(false)], vec![], vec![enter()], vec![]] {
        acts.extend(pane_with(&ctx, &mut a, e, draw(true)).acts);
    }
    let sent = asked(&acts, "webex.send");
    let files = [&plan, &photo].map(|p| p.to_string_lossy().into_owned());
    assert_eq!(sent, [json!({"chat": ROOF, "text": "The plan", "bold": [], "italic": [], "files": files})]);
    assert!(boxed(&mut a).parts.is_empty());
    // Pasted: the window looks at the clipboard for files before the text goes in.
    let pasted = |acts: Vec<Action>| acts.iter().any(|x| matches!(x, Action::Teams(TeamsAct::Clipboard { chat }) if chat == ROOF));
    assert!(pasted(pane_with(&ctx, &mut a, vec![Event::Paste("plan.pdf".into())], draw(true)).acts));
    pane_with(&ctx, &mut a, vec![], draw(true));
    assert!(!pasted(pane_with(&ctx, &mut a, vec![Event::Paste("plan.pdf".into())], draw(false)).acts), "words, where no file can go");
    let _ = std::fs::remove_dir_all(dir);
}

/// The box, its offer open, with an edit under way and a message too long, light, dark and in Arabic.
#[test]
fn the_box_in_light_dark_and_arabic() {
    let mine = from("TTI", &me().id, "Ana Exemple", 2, "Thirty-five percent");
    let (mut a, dir, ctx) = roof("webex-box-frames", vec![from("TTE", KARIM, "Karim Exemple", 1, "Here is the plan"), mine]);
    let mut looks = Looks::default();
    looks.paint(&ctx, &mut a, "box-empty");
    let at = settled_text_at(&ctx, &mut a, "Write a message", size()).expect("the box");
    click_at(&ctx, &mut a, at, 1, size());
    for e in [text("Bring the "), command(Key::B), text("slates"), command(Key::B), text(", @")] {
        frame_sized(&ctx, &mut a, vec![e], size());
    }
    let offers = |seen: &[(String, egui::Rect)]| assert!(shown(seen, "Everyone") && shown(seen, "Bruno Lemaire"), "{seen:?}");
    looks.all(&ctx, &mut a, "box-offer", offers);
    boxed(&mut a).text.clear();
    a.ui.conversations.reading.edit_asked = Some("TTI".into());
    looks.all(&ctx, &mut a, "box-editing", |seen| assert!(shown(seen, "Editing message"), "{seen:?}"));
    let _ = std::fs::remove_dir_all(dir);
}
