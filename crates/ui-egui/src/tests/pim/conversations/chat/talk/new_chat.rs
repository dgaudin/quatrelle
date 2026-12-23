// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: a new conversation in Talk, written in the open one's place. Ctrl+N, the head of the
//! list and the ribbon open it; people, groups, teams, e-mail addresses and people of other servers
//! are picked in the account's directory, each with its kind before its name; a group's name is
//! offered and what a pick brings is said; Enter asks for the conversation, everything staying until
//! it is made; a failure says why. Esc, or a conversation opened from anywhere, sets it aside, apart
//! from Teams'. With `QUATRELLE_FRAME_PNG` set to a folder, the pane is painted there, light, dark
//! and in Arabic (with the font `QUATRELLE_FRAME_RTL_FONT` names, if any).

use quatrelle_engine::model::pim::talk::{Left, NotStarted, TalkPick, TalkSource, pick_of};
use quatrelle_engine::{TalkFoundPeople, TalkStarted, TalkStarting};
use serde_json::Value;

use super::super::super::super::pictures::raster::Screen;
use super::*;
use crate::Action;
use crate::conversations::new_chat::{left_out, talk_ended};
use crate::conversations::people_row::Found;
use crate::conversations::{NEW, NEW_TALK, NewTalk, draft};

fn size() -> egui::Vec2 {
    egui::vec2(SIZE.0 as f32, SIZE.1 as f32)
}

fn pick(source: TalkSource, id: &str, name: &str, detail: &str) -> TalkPick {
    pick_of(source, id, name, detail).unwrap()
}

fn bruno() -> TalkPick {
    pick(TalkSource::User, "bruno", "Bruno Exemple", "bruno@studio.example")
}

fn carl() -> TalkPick {
    pick(TalkSource::User, "carl", "Carl Exemple", "carl")
}

fn roofing() -> TalkPick {
    pick(TalkSource::Group, "roofing", "Roofing", "12 people")
}

/// One of each kind the directory gives.
fn each_kind() -> Vec<TalkPick> {
    vec![
        carl(),
        roofing(),
        pick(TalkSource::Team, "t1", "Site office", ""),
        pick(TalkSource::Email, "guest@example.org", "guest@example.org", ""),
        pick(TalkSource::Federated, "remy@other.example", "Remy", "other.example"),
    ]
}

fn enter() -> Event {
    key(Key::Enter, Modifiers::NONE)
}

fn escape() -> Event {
    key(Key::Escape, Modifiers::NONE)
}

/// The new conversation's pane.
fn pane_of(a: &MailApp) -> &NewTalk {
    a.ui.conversations.new_talk.as_ref().expect("the new conversation's pane")
}

fn pane_mut(a: &mut MailApp) -> &mut NewTalk {
    a.ui.conversations.new_talk.as_mut().expect("the new conversation's pane")
}

fn in_box(a: &MailApp) -> String {
    a.ui.conversations.drafts.get(NEW_TALK).map(|d| d.text.clone()).unwrap_or_default()
}

/// The sample's rooms `Agenda` (open) and `Budget`, and the new conversation opened over them.
fn new_app(name: &str) -> (MailApp, std::path::PathBuf, Shared<Job>, egui::Context) {
    let (mut a, dir, jobs) = talk_app(name);
    rooms(&mut a, "sample", vec![room("r1", "Agenda", 300), room("r2", "Budget", 200)], vec![]);
    open(&mut a, "r1");
    let ctx = egui::Context::default();
    let _ = texts(&ctx, &mut a);
    crate::conversations::open_new_talk(&a.session, &mut a.ui.conversations);
    let _ = texts(&ctx, &mut a);
    (a, dir, jobs, ctx)
}

/// A second account signed in to its own server.
fn second(a: &mut MailApp) -> String {
    let b = a.session.run("account.add", &json!({"email": "b@example.org", "local": true})).unwrap()["account"].as_str().unwrap().to_string();
    signed_in(a, &b);
    b
}

/// A shape, its groups taken apart.
fn flat(s: egui::Shape, out: &mut Vec<egui::Shape>) {
    match s {
        egui::Shape::Vec(v) => v.into_iter().for_each(|s| flat(s, out)),
        s => out.push(s),
    }
}

/// The pane alone, given `events`: what it asked for, and what it drew.
fn pane(ctx: &egui::Context, a: &mut MailApp, events: Vec<Event>) -> (Vec<Action>, Vec<(String, egui::Rect)>) {
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size())), events, ..Default::default() };
    let mut acts = Vec::new();
    let mut out = ctx.run_ui(input, |ui| {
        egui::CentralPanel::default().show(ui, |ui| crate::panes::talk::chat(&a.session, &mut a.ui, ui, &mut acts));
    });
    out.textures_delta.clear();
    let mut shapes = Vec::new();
    out.shapes.into_iter().for_each(|s| flat(s.shape, &mut shapes));
    (acts, texts_of(&shapes))
}

/// The pane's texts once it stays put.
fn drawn(ctx: &egui::Context, a: &mut MailApp) -> Vec<(String, egui::Rect)> {
    for _ in 0..4 {
        pane(ctx, a, vec![]);
    }
    pane(ctx, a, vec![]).1
}

/// The params of what was asked of `command`.
fn asked(acts: &[Action], command: &str) -> Vec<Value> {
    acts.iter()
        .filter_map(|x| match x {
            Action::Run(id, p) if *id == command => Some(p.clone()),
            _ => None,
        })
        .collect()
}

/// Frames of the pane until it asks its directory: what it asked, once.
fn looked_up(ctx: &egui::Context, a: &mut MailApp) -> Value {
    for _ in 0..600 {
        if let Some(p) = asked(&pane(ctx, a, vec![]).0, "talk.people").pop() {
            return p;
        }
    }
    panic!("the directory was never asked");
}

/// What `account`'s directory answered to `query`.
fn answered(a: &mut MailApp, account: &str, query: &str, people: Vec<TalkPick>) {
    a.session.talk_chats.groups.found =
        Some(TalkFoundPeople { account: account.into(), ask: 1, query: query.into(), people, ..TalkFoundPeople::default() });
}

/// `people` picked one after the other, each typed, found and picked with Enter.
fn picking(ctx: &egui::Context, a: &mut MailApp, people: Vec<TalkPick>) {
    for p in people {
        pane_mut(a).focus = true;
        pane(ctx, a, vec![]);
        pane(ctx, a, vec![Event::Text("x".into())]);
        let account = pane_of(a).account.clone();
        assert_eq!(looked_up(ctx, a), json!({"account": account, "query": "x"}));
        answered(a, &account, "x", vec![p.clone()]);
        pane(ctx, a, vec![]);
        pane(ctx, a, vec![enter()]);
        assert_eq!(pane_of(a).picked.last(), Some(&p));
        // Then the pane has what was found forgotten.
        a.session.talk_chats.groups.found = None;
    }
}

/// `text` written in the box, then Enter: what the pane asked for.
fn written(ctx: &egui::Context, a: &mut MailApp, text: &str) -> Vec<Value> {
    let at = rect_of(&drawn(ctx, a), "Write a message").expect("the box").center();
    let press = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    for events in [vec![Event::PointerMoved(at)], vec![press(true)], vec![press(false)], vec![], vec![Event::Text(text.into())], vec![]] {
        pane(ctx, a, events);
    }
    let mut acts = pane(ctx, a, vec![enter()]).0;
    acts.extend(pane(ctx, a, vec![]).0);
    asked(&acts, "talk.startWith")
}

fn is_aside(a: &MailApp) -> bool {
    a.ui.conversations.new_talk.is_none() && a.ui.conversations.new_talk_aside.is_some()
}

/// Ctrl+N in Talk opens the pane in the open conversation's place, the keyboard in "To:"; Esc
/// empties "To:", then sets the pane aside; the head of the list and the ribbon open it too.
#[test]
fn ctrl_n_the_list_and_the_ribbon_open_it() {
    let (mut a, dir, _) = talk_app("talk-new-open");
    rooms(&mut a, "sample", vec![room("r1", "Agenda", 300)], vec![]);
    open(&mut a, "r1");
    a.ui.tab = crate::RibbonTab::Home;
    let ctx = egui::Context::default();
    let _ = texts(&ctx, &mut a);
    frame(&ctx, &mut a, vec![key(Key::N, Modifiers::COMMAND)]);
    let shown = texts(&ctx, &mut a);
    for wanted in ["Cancel", "To:", "A name or an address", "Write a message"] {
        assert!(rect_of(&shown, wanted).is_some(), "{wanted}: {shown:?}");
    }
    assert!(rect_of(&shown, "With the account").is_none(), "one account: it isn't asked: {shown:?}");
    frame(&ctx, &mut a, vec![Event::Text("bru".into())]);
    assert_eq!(pane_of(&a).to, "bru", "the keyboard in To:");
    frame(&ctx, &mut a, vec![escape()]);
    assert_eq!(pane_of(&a).to, "", "Esc empties To: first");
    frame(&ctx, &mut a, vec![escape()]);
    assert!(is_aside(&a), "then sets the pane aside");
    // Twice drawn: the ribbon's, then the list's under it.
    let shown = texts(&ctx, &mut a);
    let mut buttons: Vec<egui::Rect> = shown.iter().filter(|(t, _)| t == "New conversation").map(|(_, r)| *r).collect();
    buttons.sort_by(|x, y| x.top().total_cmp(&y.top()));
    assert_eq!(buttons.len(), 2, "{shown:?}");
    for at in buttons {
        click_at(&ctx, &mut a, at.center(), 1, size());
        assert!(a.ui.conversations.new_talk.is_some(), "opened by the button at {at:?}");
        let _ = texts(&ctx, &mut a);
        frame(&ctx, &mut a, vec![escape()]);
        assert!(is_aside(&a));
        let _ = texts(&ctx, &mut a);
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// The conversation under the pane isn't looked at: what comes in it is announced, not read.
#[test]
fn the_conversation_under_the_pane_is_not_looked_at() {
    let (mut a, dir, jobs, ctx) = new_app("talk-new-away");
    // What the worker was last told of the open conversation.
    let looked_at = || {
        let told = |j: &Job| match j {
            Job::Talk { job: talk::Job::Open { focused, .. } } => Some(*focused),
            _ => None,
        };
        jobs.borrow().iter().rev().find_map(told)
    };
    assert_eq!(looked_at(), Some(false), "hidden by the pane");
    frame(&ctx, &mut a, vec![escape()]);
    let _ = texts(&ctx, &mut a);
    assert_eq!(looked_at(), Some(true), "on screen again");
    let _ = std::fs::remove_dir_all(dir);
}

/// Each kind the directory gives is picked, its kind drawn whole before the name in the list and on
/// the chip; the conversation is asked for by kind and id, never by name, with the words alone.
#[test]
fn one_of_each_kind_is_picked_and_asked_for() {
    let (mut a, dir, _, ctx) = new_app("talk-new-kinds");
    pane_mut(&mut a).to = "x".into();
    answered(&mut a, "sample", "x", each_kind());
    // On the line of "To:" while there is room.
    let shown = drawn(&ctx, &mut a);
    let (to, typed) = (rect_of(&shown, "To:").expect("To:"), rect_of(&shown, "x").expect("what is typed"));
    assert!((to.center().y - typed.center().y).abs() < 2.0, "{to:?} {typed:?}");
    let tags = [("Group", "Roofing"), ("Team", "Site office"), ("E-mail", "guest@example.org"), ("Other server", "Remy")];
    let tagged = |shown: &[(String, egui::Rect)]| {
        for (tag, name) in tags {
            let (tag_at, name_at) = (rect_of(shown, tag).unwrap_or_else(|| panic!("{tag}: {shown:?}")), rect_of(shown, name).expect(name));
            assert!(tag_at.right() <= name_at.left() && (tag_at.center().y - name_at.center().y).abs() < 6.0, "{tag} before {name}");
        }
    };
    tagged(&drawn(&ctx, &mut a));
    pane_mut(&mut a).to.clear();
    a.session.talk_chats.groups.found = None;
    picking(&ctx, &mut a, each_kind());
    tagged(&drawn(&ctx, &mut a));
    let shown = drawn(&ctx, &mut a);
    for said in [
        "Everyone in the group or team joins; people added to it later may join too",
        "The server sends them an invitation; guests may then join with the link",
    ] {
        assert!(rect_of(&shown, said).is_some(), "{said}: {shown:?}");
    }
    let people = json!([
        {"source": "user", "id": "carl"}, {"source": "group", "id": "roofing"}, {"source": "team", "id": "t1"},
        {"source": "email", "id": "guest@example.org"}, {"source": "federated", "id": "remy@other.example"},
    ]);
    assert_eq!(written(&ctx, &mut a, "Hello"), [json!({"account": "sample", "people": people, "text": "Hello"})]);
    assert_eq!((in_box(&a).as_str(), pane_of(&a).picked.len()), ("Hello", 5), "kept until it is made");
    let _ = std::fs::remove_dir_all(dir);
}

/// One person: no name is asked, nor sent if one was typed before. A group alone, or two people: the
/// name it will have is shown, another can be typed.
#[test]
fn a_group_shows_the_name_it_will_have() {
    let (mut a, dir, _, ctx) = new_app("talk-new-name");
    picking(&ctx, &mut a, vec![bruno()]);
    pane_mut(&mut a).name = "Roof quote".into();
    assert!(rect_of(&drawn(&ctx, &mut a), "Group name (optional)").is_none());
    let one = written(&ctx, &mut a, "Hello");
    assert_eq!(one, [json!({"account": "sample", "people": [{"source": "user", "id": "bruno"}], "text": "Hello"})]);
    pane_mut(&mut a).name.clear();
    picking(&ctx, &mut a, vec![carl()]);
    let shown = drawn(&ctx, &mut a);
    assert!(rect_of(&shown, "Group name (optional)").is_some() && rect_of(&shown, "Bruno Exemple, Carl Exemple").is_some(), "{shown:?}");
    assert!(!shown.iter().any(|(t, _)| t.starts_with("Everyone in the group")), "no group picked: {shown:?}");
    pane_mut(&mut a).picked = vec![roofing()];
    pane_mut(&mut a).name = " Roof quote ".into();
    assert!(rect_of(&drawn(&ctx, &mut a), "Group name (optional)").is_some(), "a group alone");
    pane_mut(&mut a).focus = false;
    draft(&mut a.ui.conversations, NEW_TALK).text.clear();
    let group = written(&ctx, &mut a, "Hi");
    assert_eq!(group, [json!({"account": "sample", "people": [{"source": "group", "id": "roofing"}], "name": "Roof quote", "text": "Hi"})]);
    let _ = std::fs::remove_dir_all(dir);
}

/// Enter with no one picked asks for nothing, and the box says why.
#[test]
fn nothing_is_asked_with_no_one_picked() {
    let (mut a, dir, _, ctx) = new_app("talk-new-no-one");
    assert!(written(&ctx, &mut a, "Hello").is_empty());
    assert!(rect_of(&drawn(&ctx, &mut a), "Choose who to write to first").is_some());
    assert_eq!(in_box(&a), "Hello");
    let _ = std::fs::remove_dir_all(dir);
}

/// With several accounts the pane says whose server it is, the open conversation's first; another
/// chosen, the people picked go, and what is typed is looked up in the other directory.
#[test]
fn another_account_empties_the_people_picked() {
    let (mut a, dir, _) = talk_app("talk-new-accounts");
    let me = a.session.account("sample").unwrap().config.email.clone();
    let b = second(&mut a);
    rooms(&mut a, "sample", vec![room("r1", "Agenda", 300)], vec![]);
    rooms(&mut a, &b, vec![room("r9", "Budget", 400)], vec![]);
    a.session.run("talk.open", &json!({"chat": row_id(&b, "r9")})).unwrap();
    let ctx = egui::Context::default();
    let _ = texts(&ctx, &mut a);
    crate::conversations::open_new_talk(&a.session, &mut a.ui.conversations);
    assert_eq!(pane_of(&a).account, b, "the open conversation's");
    picking(&ctx, &mut a, vec![bruno()]);
    pane_mut(&mut a).to = "carl".into();
    answered(&mut a, &b, "carl", vec![carl()]);
    let shown = drawn(&ctx, &mut a);
    assert!(rect_of(&shown, "With the account").is_some() && rect_of(&shown, "Carl Exemple").is_some(), "{shown:?}");
    // Chosen in the list of accounts.
    let press = |at, pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    let mut acts = Vec::new();
    for wanted in ["b@example.org", me.as_str()] {
        let at = rect_of(&drawn(&ctx, &mut a), wanted).unwrap_or_else(|| panic!("{wanted} drawn")).center();
        for events in [vec![Event::PointerMoved(at)], vec![press(at, true)], vec![press(at, false)], vec![]] {
            acts.extend(pane(&ctx, &mut a, events).0);
        }
    }
    assert_eq!(pane_of(&a).account, "sample");
    assert!(pane_of(&a).picked.is_empty(), "they are the other server's");
    assert_eq!(asked(&acts, "talk.people"), [json!({"account": "sample", "query": "carl"})], "asked again, of this one");
    let shown = drawn(&ctx, &mut a);
    assert!(rect_of(&shown, "Carl Exemple").is_none(), "the other server's Carl isn't offered: {shown:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// What another window looked for (someone to add to a conversation) isn't offered here.
#[test]
fn an_answer_for_another_window_is_not_offered() {
    let (mut a, dir, _, ctx) = new_app("talk-new-other-window");
    pane_mut(&mut a).to = "carl".into();
    answered(&mut a, "sample", "carl", vec![carl()]);
    assert!(rect_of(&drawn(&ctx, &mut a), "Carl Exemple").is_some());
    a.session.talk_chats.groups.found.as_mut().unwrap().chat = Some(row_id("sample", "r1"));
    assert!(rect_of(&drawn(&ctx, &mut a), "Carl Exemple").is_none());
    // Set aside and back: looked up again, not waited for without end.
    frame(&ctx, &mut a, vec![]);
    crate::conversations::new_chat::leave_talk(&mut a.ui.conversations);
    crate::conversations::open_new_talk(&a.session, &mut a.ui.conversations);
    assert_eq!(looked_up(&ctx, &mut a), json!({"account": "sample", "query": "carl"}));
    let _ = std::fs::remove_dir_all(dir);
}

/// A server that makes no groups: said as soon as a second person, or a group, is picked.
#[test]
fn a_server_without_groups_says_so() {
    let (mut a, dir, _, ctx) = new_app("talk-new-one-only");
    let caps = NextcloudCaps { talk: true, chat: true, create_groups: false, ..Default::default() };
    a.session.apply(MailEvent::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    let only = "This server only lets you write to one person at a time";
    pane_mut(&mut a).picked = vec![bruno()];
    assert!(rect_of(&drawn(&ctx, &mut a), only).is_none());
    pane_mut(&mut a).picked.push(carl());
    let shown = drawn(&ctx, &mut a);
    assert!(rect_of(&shown, only).is_some() && rect_of(&shown, "Group name (optional)").is_none(), "{shown:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// While it is created everything waits: no second Enter, no Cancel. A failure says why and keeps the
/// people, the name and the text; a lost answer is never said to be a failure.
#[test]
fn a_failure_keeps_everything_and_says_why() {
    let (mut a, dir, _, ctx) = new_app("talk-new-failed");
    picking(&ctx, &mut a, vec![bruno(), carl()]);
    pane_mut(&mut a).name = "Roof quote".into();
    assert_eq!(written(&ctx, &mut a, "Hello").len(), 1);
    a.session.talk_chats.groups.starting = Some(TalkStarting::Waiting { ask: 1, account: "sample".into() });
    let shown = drawn(&ctx, &mut a);
    assert!(rect_of(&shown, "Creating the conversation…").is_some(), "{shown:?}");
    assert!(asked(&pane(&ctx, &mut a, vec![enter()]).0, "talk.startWith").is_empty(), "asked once");
    let cancel = rect_of(&texts(&ctx, &mut a), "Cancel").expect("Cancel").center();
    click_at(&ctx, &mut a, cancel, 1, size());
    assert!(a.ui.conversations.new_talk.is_some(), "Cancel waits");
    let failed = "Talk didn't create the conversation";
    let may = "The conversation may have been created: look at the list before trying again";
    for (why, said, unsaid) in [
        (NotStarted::Offline, "Talk can't be reached: a conversation is created online", may),
        (NotStarted::OnlyOne, "This server only lets you write to one person at a time", may),
        (NotStarted::Refused { status: 403 }, "Nextcloud answered with an error (403)", may),
        (NotStarted::MayExist, may, failed),
    ] {
        a.session.talk_chats.groups.starting = Some(TalkStarting::Failed { why });
        let shown = drawn(&ctx, &mut a);
        assert!(rect_of(&shown, said).is_some() && rect_of(&shown, unsaid).is_none(), "{why:?}: {shown:?}");
        assert_eq!(rect_of(&shown, failed).is_some(), why != NotStarted::MayExist, "{why:?}: {shown:?}");
    }
    frame(&ctx, &mut a, vec![]);
    let n = pane_of(&a);
    assert_eq!((n.picked.len(), n.name.as_str(), in_box(&a).as_str()), (2, "Roof quote", "Hello"));
    // Left from before the pane opened, it says nothing of it.
    pane_mut(&mut a).asked = false;
    assert!(rect_of(&drawn(&ctx, &mut a), may).is_none());
    // Answered, Cancel lets it go.
    a.session.talk_chats.groups.starting = None;
    let cancel = rect_of(&texts(&ctx, &mut a), "Cancel").expect("Cancel").center();
    click_at(&ctx, &mut a, cancel, 1, size());
    assert!(a.ui.conversations.new_talk.is_none() && !is_aside(&a) && in_box(&a).is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

/// The conversation made takes the pane's place, what was written with it; who isn't in it is named,
/// with why, and that nothing was sent when no one is.
#[test]
fn the_conversation_made_takes_the_panes_place() {
    let (mut a, dir, _, ctx) = new_app("talk-new-made");
    let started = |left, sent| TalkStarted { chat: row_id("sample", "r1"), left, sent };
    let last = |a: &MailApp| a.session.notices.last().map(|n| n.text.clone()).unwrap_or_default();
    picking(&ctx, &mut a, vec![bruno(), carl()]);
    assert_eq!(written(&ctx, &mut a, "Hello").len(), 1);
    let before = a.session.notices.len();
    talk_ended(&mut a.session, &mut a.ui.conversations, &started(vec![], true));
    assert!(a.ui.conversations.new_talk.is_none() && a.ui.conversations.new_talk_aside.is_none() && in_box(&a).is_empty());
    assert_eq!(a.session.notices.len(), before, "nothing to say");
    assert!(rect_of(&texts(&ctx, &mut a), "To:").is_none(), "the conversation");
    let left = vec![(carl(), Left::Banned), (roofing(), Left::Refused { status: 400 })];
    talk_ended(&mut a.session, &mut a.ui.conversations, &started(left.clone(), true));
    assert_eq!(last(&a), "Not added: Carl Exemple (banned from this conversation), Roofing (refused (400))");
    talk_ended(&mut a.session, &mut a.ui.conversations, &started(left, false));
    assert!(last(&a).starts_with("No one could be added: your message wasn't sent"), "{}", last(&a));
    let _ = std::fs::remove_dir_all(dir);
}

/// A conversation begun by something else (an agent) while the user writes theirs: theirs is set
/// aside, nothing of it lost; so is one whose request failed before.
#[test]
fn a_conversation_someone_else_began_loses_nothing() {
    let (mut a, dir, _, ctx) = new_app("talk-new-not-mine");
    picking(&ctx, &mut a, vec![bruno()]);
    assert_eq!(written(&ctx, &mut a, "Not sent yet").len(), 1);
    a.session.talk_chats.groups.starting = Some(TalkStarting::Failed { why: NotStarted::Offline });
    frame(&ctx, &mut a, vec![]);
    talk_ended(&mut a.session, &mut a.ui.conversations, &TalkStarted { chat: row_id("sample", "r2"), left: vec![], sent: true });
    assert!(is_aside(&a));
    crate::conversations::open_new_talk(&a.session, &mut a.ui.conversations);
    assert_eq!((pane_of(&a).picked.len(), in_box(&a).as_str()), (1, "Not sent yet"));
    let _ = std::fs::remove_dir_all(dir);
}

/// A conversation opened from behind the pane takes its place, the one it hid too: a row, a search's
/// result, a notification; "New conversation" brings the pane back as it was. Cancel lets it go.
#[test]
fn a_conversation_opened_sets_it_aside() {
    let (mut a, dir, _, ctx) = new_app("talk-new-aside");
    pane_mut(&mut a).picked = vec![bruno()];
    draft(&mut a.ui.conversations, NEW_TALK).text = "Half written".into();
    let shown = texts(&ctx, &mut a);
    let row = rect_of(&shown, "Agenda").expect("the row").center();
    click_at(&ctx, &mut a, row, 1, size());
    assert!(is_aside(&a), "the row of the conversation it hid");
    for (command, params) in [("talk.open", json!({})), ("talk.openAt", json!({"message": "5"})), ("talk.openHit", json!({"message": "5"}))] {
        crate::conversations::open_new_talk(&a.session, &mut a.ui.conversations);
        let mut params = params;
        params["chat"] = json!(row_id("sample", "r1"));
        a.act(Action::Run(command, params));
        assert!(is_aside(&a), "{command}");
    }
    crate::conversations::open_new_talk(&a.session, &mut a.ui.conversations);
    assert_eq!((pane_of(&a).picked.len(), in_box(&a).as_str()), (1, "Half written"));
    click_text(&ctx, &mut a, "Cancel");
    assert!(a.ui.conversations.new_talk.is_none() && a.ui.conversations.new_talk_aside.is_none() && in_box(&a).is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

/// Teams' new conversation and Talk's are aside at the same time, neither the people nor the texts
/// mixed.
#[test]
fn the_two_services_keep_theirs_apart() {
    let (mut a, dir, _, ctx) = new_app("talk-new-two");
    let t = &mut a.session.prefs.teams;
    (t.on, t.signed_in) = (true, true);
    pane_mut(&mut a).picked = vec![bruno()];
    draft(&mut a.ui.conversations, NEW_TALK).text = "For Talk".into();
    frame(&ctx, &mut a, vec![escape()]);
    a.session.module = quatrelle_engine::Module::Conversations;
    frame(&ctx, &mut a, vec![key(Key::N, Modifiers::COMMAND)]);
    let c = &mut a.ui.conversations;
    assert!(c.new_chat.as_ref().is_some_and(|n| n.picked.is_empty()) && c.new_talk.is_none(), "Teams' own, empty");
    draft(c, NEW).text = "For Teams".into();
    let _ = texts(&ctx, &mut a);
    frame(&ctx, &mut a, vec![escape()]);
    assert!(a.ui.conversations.new_chat_aside.is_some() && a.ui.conversations.new_talk_aside.is_some(), "both aside");
    a.session.module = quatrelle_engine::Module::Talk;
    frame(&ctx, &mut a, vec![key(Key::N, Modifiers::COMMAND)]);
    assert_eq!((pane_of(&a).picked.len(), in_box(&a).as_str()), (1, "For Talk"));
    assert!(a.ui.conversations.new_chat.is_none());
    assert_eq!(a.ui.conversations.drafts.get(NEW).map(|d| d.text.as_str()), Some("For Teams"));
    let _ = std::fs::remove_dir_all(dir);
}

/// Names as a hostile directory gives them: 255 characters, a line break, a bidi override. Drawn on
/// one line inside the pane, their kind whole; the same in what is said of who wasn't added.
#[test]
fn a_hostile_name_stays_on_its_line() {
    let (mut a, dir, _, ctx) = new_app("talk-new-hostile");
    let raw = |source, id: &str, name: String| TalkPick { source, id: id.into(), name, detail: "x\u{202E}y".into() };
    let trap = raw(TalkSource::Group, "g", "Bruno\n\u{202E}Exemple".into());
    let long = raw(TalkSource::Team, "t", "Wide".repeat(63));
    pane_mut(&mut a).to = "x".into();
    answered(&mut a, "sample", "x", vec![trap.clone(), long.clone()]);
    let check = |shown: &[(String, egui::Rect)]| {
        assert!(!shown.iter().any(|(t, _)| t.contains('\u{202E}')), "{shown:?}");
        let name = rect_of(shown, "Bruno Exemple").unwrap_or_else(|| panic!("{shown:?}"));
        assert!(name.height() < 24.0, "{name:?}");
        assert!(rect_of(shown, "Group").is_some_and(|g| g.right() <= name.left()) && rect_of(shown, "Team").is_some(), "{shown:?}");
        assert!(shown.iter().filter(|(t, _)| t.starts_with("Wide")).all(|(_, r)| r.right() <= size().x), "{shown:?}");
    };
    check(&drawn(&ctx, &mut a));
    let n = pane_mut(&mut a);
    n.to.clear();
    n.picked = vec![trap.clone(), long.clone()];
    check(&drawn(&ctx, &mut a));
    let said = left_out(&[(trap, Left::NotFound), (long, Left::NoAnswer)]);
    assert!(said.starts_with("Bruno Exemple (not found), Wide") && said.ends_with("… (no answer)") && said.chars().count() < 140, "{said}");
    let many: Vec<_> = (0..20).map(|i| (raw(TalkSource::User, &format!("u{i}"), "Wide".repeat(63)), Left::NotFound)).collect();
    assert!(left_out(&many).chars().count() <= 400);
    let _ = std::fs::remove_dir_all(dir);
}

/// The pane with people picked and found, then failed, light, dark and in Arabic.
#[test]
fn the_new_conversation_in_light_dark_and_arabic() {
    let (mut a, dir, _, ctx) = new_app("talk-new-frames");
    let b = second(&mut a);
    rooms(&mut a, &b, vec![room("r9", "Site visit", 400)], vec![]);
    a.ui.tab = crate::RibbonTab::Home;
    let pictures = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
    if let Some(font) = std::env::var_os("QUATRELLE_FRAME_RTL_FONT").and_then(|p| std::fs::read(p).ok()) {
        let mut defs = egui::FontDefinitions::default();
        defs.font_data.insert("rtl".into(), std::sync::Arc::new(egui::FontData::from_owned(font)));
        defs.families.values_mut().for_each(|f| f.push("rtl".into()));
        let bold = defs.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default();
        defs.families.insert(egui::FontFamily::Name("bold".into()), bold);
        ctx.set_fonts(defs);
    }
    let mut screen = Screen::new(size(), 2.0);
    let mut paint = |a: &mut MailApp, name: &str| {
        for _ in 0..8 {
            screen.frame(&ctx, |ui| a.ui(ui));
        }
        let out = screen.frame(&ctx, |ui| a.ui(ui));
        let mut shapes = Vec::new();
        out.shapes.iter().for_each(|s| flat(s.shape.clone(), &mut shapes));
        if let Some(d) = &pictures {
            let whole = egui::Rect::from_min_size(egui::Pos2::ZERO, size());
            screen.pixels(&ctx, out, whole).save(d.join(format!("talk-new-{name}.png"))).unwrap();
        }
        texts_of(&shapes)
    };
    for (dark, theme) in [(false, "light"), (true, "dark")] {
        a.ui.dark = Some(dark);
        let n = pane_mut(&mut a);
        (n.picked, n.to) = (vec![], "ex".into());
        answered(&mut a, "sample", "ex", each_kind());
        a.session.talk_chats.groups.starting = None;
        let shown = paint(&mut a, &format!("found-{theme}"));
        assert!(rect_of(&shown, "Site office").is_some(), "{shown:?}");
        pane_mut(&mut a).picked = vec![bruno(), roofing(), pick(TalkSource::Email, "guest@example.org", "guest@example.org", "")];
        let shown = paint(&mut a, &format!("picked-{theme}"));
        assert!(rect_of(&shown, "Group name (optional)").is_some(), "{shown:?}");
        pane_mut(&mut a).asked = true;
        a.session.talk_chats.groups.starting = Some(TalkStarting::Failed { why: NotStarted::Refused { status: 403 } });
        let shown = paint(&mut a, &format!("failed-{theme}"));
        assert!(rect_of(&shown, "Talk didn't create the conversation").is_some(), "{shown:?}");
    }
    a.ui.dark = Some(false);
    a.session.talk_chats.groups.starting = None;
    a.ui.language = "ar".into();
    let shown = paint(&mut a, "arabic");
    crate::i18n::set_current(crate::i18n::Lang::EN);
    // The window is mirrored: the pane on the left of the list.
    let (to, row) = (rect_of(&shown, "إلى:").expect("To:"), rect_of(&shown, "Agenda").expect("the list"));
    assert!(to.right() < row.left(), "{to:?} {row:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// An entry of the directory shows what it is before its name, and is known by its kind and its
/// id: a group named as a colleague is another.
#[test]
fn a_group_is_never_taken_for_a_person_of_its_name() {
    let of = |source| Found::from(&pick_of(source, "studio", "Studio", "12 people").unwrap());
    let (person, group) = (of(TalkSource::User), of(TalkSource::Group));
    assert_eq!((person.tag, group.tag), (None, Some("Group")));
    assert_ne!(person.key, group.key);
    let tags: Vec<_> = [TalkSource::Team, TalkSource::Email, TalkSource::Federated].map(|s| of(s).tag).into_iter().flatten().collect();
    assert_eq!(tags, ["Team", "E-mail", "Other server"]);
}

/// Two whose names read the same, one with a letter of another alphabet, or one of a name too long
/// for the row: each has its id beside it, and the one picked in its chip's tip.
#[test]
fn an_id_is_always_beside_a_name() {
    let (mut a, dir, _, ctx) = new_app("talk-new-ids");
    let twin = pick(TalkSource::User, "br-mallory", "Brun\u{43E} Exemple", "");
    let long = pick(TalkSource::User, "wide", &"Bruno Exemple ".repeat(18), "");
    pane(&ctx, &mut a, vec![Event::Text("bru".into())]);
    looked_up(&ctx, &mut a);
    answered(&mut a, "sample", "bru", vec![bruno(), twin.clone(), long, pick(TalkSource::Email, "gus@example.org", "gus@example.org", "")]);
    let seen = drawn(&ctx, &mut a);
    for id in ["bruno · bruno@studio.example", "br-mallory", "wide"] {
        assert!(rect_of(&seen, id).is_some_and(|r| r.right() < 620.0), "{id:?} in {seen:?}");
    }
    assert_eq!(seen.iter().filter(|(t, _)| t == "gus@example.org").count(), 1, "an address once: {seen:?}");
    a.session.talk_chats.groups.found = None;
    pane_mut(&mut a).to.clear();
    pane_mut(&mut a).picked = vec![twin];
    let at = rect_of(&drawn(&ctx, &mut a), "Brun\u{43E} Exemple").expect("the chip").center();
    pane(&ctx, &mut a, vec![Event::PointerMoved(at)]);
    let tip = (0..600).any(|_| rect_of(&pane(&ctx, &mut a, vec![]).1, "Brun\u{43E} Exemple, br-mallory").is_some());
    assert!(tip, "its tip");
    let _ = std::fs::remove_dir_all(dir);
}

/// A conversation the engine refused is said in the box of Talk's pane, in the window's words; the
/// box of Teams' is left as it was.
#[test]
fn a_refused_conversation_is_said_in_talks_own_box() {
    let (mut a, dir, jobs) = talk_app("talk-new-refused");
    let mut pane = NewTalk::default();
    (pane.account, pane.name) = ("sample".into(), "Roof quote".into());
    a.ui.conversations.new_talk = Some(pane);
    jobs.borrow_mut().clear();
    let people = json!([{"source": "user", "id": "nobody-gave-them"}]);
    a.act(Action::Run("talk.startWith", json!({"account": "sample", "people": people, "text": "Hello"})));
    let said = |key: &str| a.ui.conversations.drafts.get(key).and_then(|d| d.said());
    assert_eq!((said(NEW_TALK), said(NEW)), (Some("Search for these people again"), None));
    assert!(!jobs.borrow().iter().any(|j| matches!(j, Job::Talk { job: talk::Job::StartRoom { .. } })), "nothing asked");
    assert_eq!(a.ui.conversations.new_talk.as_ref().map(|n| n.name.as_str()), Some("Roof quote"), "what was typed stays");
    let _ = std::fs::remove_dir_all(dir);
}

/// The whole way through the engine: "To:" asks the directory, its answer is picked from, Enter asks
/// the worker once; made, the conversation takes the pane's place, else everything stays.
#[test]
fn a_group_is_begun_through_the_engine() {
    use quatrelle_engine::model::pim::talk::StartedRoom;
    for fail in [false, true] {
        let (mut a, dir, jobs, ctx) = new_app(if fail { "talk-e2e-f" } else { "talk-e2e" });
        for p in [bruno(), carl()] {
            pane_mut(&mut a).focus = true;
            frame(&ctx, &mut a, vec![]);
            frame(&ctx, &mut a, vec![Event::Text("exe".into())]);
            let mut tries = 0;
            let ask = loop {
                frame(&ctx, &mut a, vec![]);
                if let Some(f) = a.session.talk_chats.groups.found.as_ref().filter(|f| f.query == "exe" && f.waiting) {
                    break f.ask;
                }
                tries += 1;
                assert!(tries < 600, "never asked");
            };
            a.session.apply(talk_event(talk::Event::FoundPeople { account: "sample".into(), ask, people: vec![bruno(), carl()], failed: false }));
            frame(&ctx, &mut a, vec![]);
            frame(&ctx, &mut a, vec![enter()]);
            assert_eq!(pane_of(&a).picked.last(), Some(&p));
        }
        let at = rect_of(&texts(&ctx, &mut a), "Write a message").expect("the box").center();
        click_at(&ctx, &mut a, at, 1, size());
        frame(&ctx, &mut a, vec![Event::Text("Hello both".into())]);
        jobs.borrow_mut().clear();
        frame(&ctx, &mut a, vec![enter()]);
        for _ in 0..3 {
            frame(&ctx, &mut a, vec![]);
        }
        let started: Vec<_> = jobs
            .borrow()
            .iter()
            .filter_map(|j| match j {
                Job::Talk { job: talk::Job::StartRoom { ask, room, text, .. } } => Some((*ask, room.clone(), text.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(started.len(), 1, "{:?}", jobs.borrow());
        assert_eq!((started[0].1.people.len(), started[0].2.as_str()), (2, "Hello both"));
        assert!(rect_of(&texts(&ctx, &mut a), "Creating the conversation…").is_some());
        let result = if fail {
            Err(NotStarted::Offline)
        } else {
            Ok(StartedRoom { room: room("r9", "Bruno Exemple, Carl Exemple", 400), left: vec![(carl(), Left::Banned)], sent: true })
        };
        a.session.apply(talk_event(talk::Event::RoomStarted { account: "sample".into(), ask: started[0].0, result: result.map(Box::new) }));
        let shown = texts(&ctx, &mut a);
        if fail {
            assert!(rect_of(&shown, "Talk didn't create the conversation").is_some());
            assert_eq!((pane_of(&a).picked.len(), in_box(&a).as_str()), (2, "Hello both"));
        } else {
            assert!(a.ui.conversations.new_talk.is_none() && in_box(&a).is_empty());
            assert_eq!(a.session.talk_chats.open.as_deref(), Some(row_id("sample", "r9").as_str()));
            assert_eq!(a.session.notices.last().unwrap().text, "Not added: Carl Exemple (banned from this conversation)");
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
