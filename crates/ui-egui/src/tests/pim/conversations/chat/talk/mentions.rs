// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: an "@" typed in a Talk room's box. The server's suggestions are asked for after the
//! last key and one request at a time, shown above the box as they are written (everyone, a guest
//! after the name, a user of another server with that server), an answer to an older search is not
//! shown, none when the server says nothing, and picking one makes a mention that goes out as
//! `talk.send` with its byte range and id. With `QUATRELLE_FRAME_PNG` set to a folder, the box
//! offering is painted there, light and dark.

use quatrelle_engine::model::pim::talk::TalkSuggestion;

use super::super::super::super::list::follow_up::{Textures, frame_with_size};
use super::*;

fn person(id: &str, name: &str, source: &str) -> TalkSuggestion {
    TalkSuggestion { id: id.into(), name: name.into(), source: source.into() }
}

fn text(s: &str) -> Event {
    Event::Text(s.into())
}

/// The searches asked of the worker so far: (ask, search).
fn searched(jobs: &Shared<Job>) -> Vec<(u64, String)> {
    jobs.borrow()
        .iter()
        .filter_map(|j| match j {
            Job::Talk { job: talk::Job::Mentions { ask, search, .. } } => Some((*ask, search.clone())),
            _ => None,
        })
        .collect()
}

/// Frames pass (a frame is a sixtieth of a second): the half second a key waits.
fn wait(ctx: &egui::Context, a: &mut MailApp) {
    for _ in 0..40 {
        frame(ctx, a, vec![]);
    }
}

fn answer(a: &mut MailApp, ask: u64, list: Vec<TalkSuggestion>) {
    a.session.apply(talk_event(talk::Event::Mentions { account: "sample".into(), ask, list }));
}

/// The open room's box given the keyboard.
fn focused(name: &str) -> (MailApp, std::path::PathBuf, Shared<Job>, egui::Context) {
    let (mut a, dir, jobs) = talk_app(name);
    rooms(&mut a, "sample", vec![room("r1", "Agenda", 300)], vec![]);
    open(&mut a, "r1");
    let ctx = egui::Context::default();
    let size = egui::vec2(SIZE.0 as f32, SIZE.1 as f32);
    let _ = texts(&ctx, &mut a);
    let hint = settled_text_at(&ctx, &mut a, "Write a message", size).expect("the box");
    click_at(&ctx, &mut a, hint, 1, size);
    (a, dir, jobs, ctx)
}

fn sent_texts(jobs: &Shared<Job>) -> Vec<String> {
    jobs.borrow().iter().filter_map(|j| if let Job::Talk { job: talk::Job::Send { text, .. } } = j { Some(text.clone()) } else { None }).collect()
}

/// "@a" asks the server once the typing stops (not at each key, one at a time); what it suggests
/// is drawn above the box with the marks, light and dark; Enter picks, and the send carries the
/// mention.
#[test]
fn at_offers_what_the_server_suggests_and_enter_picks() {
    let (mut a, dir, jobs, ctx) = focused("talk-at");
    jobs.borrow_mut().clear();
    frame(&ctx, &mut a, vec![text("@")]);
    frame(&ctx, &mut a, vec![text("a")]);
    assert!(searched(&jobs).is_empty(), "nothing before the typing stops");
    wait(&ctx, &mut a);
    let asked = searched(&jobs);
    assert_eq!(asked.len(), 1, "one request for the two keys: {asked:?}");
    assert_eq!(asked[0].1, "a");
    wait(&ctx, &mut a);
    assert_eq!(searched(&jobs).len(), 1, "nothing more while it is the same search");
    // The answer: a user, everyone, a guest, a user of another server.
    answer(
        &mut a,
        asked[0].0,
        vec![
            person("alice", "Alice Martin", "users"),
            person("all", "all", "calls"),
            person("guest/ab12", "Gus Gray", "guests"),
            person("federated_user/amy@far.example", "Amy Farr", "federated_users"),
        ],
    );
    let pictures_dir = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
    let mut tex = Textures::default();
    for (dark, theme) in [(false, "light"), (true, "dark")] {
        a.ui.dark = Some(dark);
        for _ in 0..6 {
            frame_with_size(&ctx, &mut a, &mut tex, vec![], None, SIZE);
        }
        let png = pictures_dir.as_ref().map(|d| d.join(format!("talk-box-offer-{theme}.png")));
        let (_, shapes) = frame_with_size(&ctx, &mut a, &mut tex, vec![], png, SIZE);
        let shown = texts_of(&shapes);
        let written = rect_of(&shown, "@a").expect("the box's text");
        let alice = rect_of(&shown, "Alice Martin").expect("a user offered");
        assert!(alice.bottom() <= written.top(), "{theme}: above the box: {alice:?} {written:?}");
        let everyone = rect_of(&shown, "everyone").expect("everyone, not the server's word");
        assert!(rect_of(&shown, "all").is_none() && alice.bottom() <= everyone.top(), "{theme}: {shown:?}");
        let gus = rect_of(&shown, "Gus Gray").expect("the guest");
        let mark = rect_of(&shown, "(guest)").expect("a guest is marked");
        assert!(mark.left() > gus.right() && (mark.center().y - gus.center().y).abs() < 4.0, "{theme}: after the name: {mark:?} {gus:?}");
        let amy = rect_of(&shown, "Amy Farr").expect("the other server's user");
        let server = rect_of(&shown, "far.example").expect("with their server");
        assert!(server.left() > amy.right(), "{theme}: {server:?} {amy:?}");
    }
    a.ui.dark = Some(false);
    frame(&ctx, &mut a, vec![key(Key::Enter, Modifiers::NONE)]);
    frame(&ctx, &mut a, vec![]);
    let d = a.ui.conversations.drafts.get(&row_id("sample", "r1")).expect("the draft");
    assert_eq!(d.text, "Alice Martin ");
    assert_eq!(d.mentions.iter().map(|m| (m.chars.clone(), m.user.as_str())).collect::<Vec<_>>(), [(0..12, "alice")]);
    jobs.borrow_mut().clear();
    frame(&ctx, &mut a, vec![key(Key::Enter, Modifiers::NONE)]);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(sent_texts(&jobs), ["@\"alice\" "], "the server's form");
    let _ = std::fs::remove_dir_all(dir);
}

/// What an older search answers late is not shown, and a server that says nothing offers nothing:
/// the text stays as it was typed.
#[test]
fn an_old_answer_is_not_shown_and_no_answer_is_no_list() {
    let (mut a, dir, jobs, ctx) = focused("talk-at-old");
    jobs.borrow_mut().clear();
    frame(&ctx, &mut a, vec![text("@a")]);
    wait(&ctx, &mut a);
    let first = searched(&jobs)[0].0;
    // Typed on before the answer: the next request waits for it.
    frame(&ctx, &mut a, vec![text("l")]);
    wait(&ctx, &mut a);
    assert_eq!(searched(&jobs).len(), 1, "one in flight");
    answer(&mut a, first, vec![person("alice", "Alice Martin", "users")]);
    wait(&ctx, &mut a);
    let asked = searched(&jobs);
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert_eq!(asked[1].1, "al");
    // The first search's answer again (late): nothing comes of it, the second says nobody.
    answer(&mut a, first, vec![person("bob", "Bob Bell", "users")]);
    answer(&mut a, asked[1].0, vec![]);
    wait(&ctx, &mut a);
    let shown = texts(&ctx, &mut a);
    assert!(rect_of(&shown, "Bob Bell").is_none() && rect_of(&shown, "Alice Martin").is_none(), "{shown:?}");
    assert!(rect_of(&shown, "@al").is_some(), "the text as typed: {shown:?}");
    let d = a.ui.conversations.drafts.get(&row_id("sample", "r1")).expect("the draft");
    assert!(d.text == "@al" && d.mentions.is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

/// A click on a suggestion picks it: its name in the box as a mention of its id, the keyboard kept;
/// a guest's and everyone's go out as the server's own ids.
#[test]
fn picking_a_talk_suggestion_makes_a_mention() {
    let (mut a, dir, jobs, ctx) = focused("talk-at-pick");
    jobs.borrow_mut().clear();
    frame(&ctx, &mut a, vec![text("@")]);
    wait(&ctx, &mut a);
    let ask = searched(&jobs)[0].0;
    answer(&mut a, ask, vec![person("alice", "Alice Martin", "users"), person("guest/ab12", "Gus Gray", "guests"), person("all", "all", "calls")]);
    let shown = texts(&ctx, &mut a);
    let gus = rect_of(&shown, "Gus Gray").expect("the guest offered");
    let size = egui::vec2(SIZE.0 as f32, SIZE.1 as f32);
    click_at(&ctx, &mut a, gus.center(), 1, size);
    frame(&ctx, &mut a, vec![text("and "), text("@")]);
    wait(&ctx, &mut a);
    let ask = searched(&jobs).last().expect("asked again").0;
    answer(&mut a, ask, vec![person("all", "all", "calls")]);
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![key(Key::Enter, Modifiers::NONE)]);
    frame(&ctx, &mut a, vec![]);
    let d = a.ui.conversations.drafts.get(&row_id("sample", "r1")).expect("the draft");
    assert_eq!(d.text, "Gus Gray and everyone ");
    jobs.borrow_mut().clear();
    frame(&ctx, &mut a, vec![key(Key::Enter, Modifiers::NONE)]);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(sent_texts(&jobs), ["@\"guest/ab12\" and @\"all\" "]);
    let _ = std::fs::remove_dir_all(dir);
}
