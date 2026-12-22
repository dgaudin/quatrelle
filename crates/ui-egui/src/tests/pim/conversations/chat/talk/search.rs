// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: searching Talk's conversations. The box at the top of the list asks the engine a
//! moment after the last key (at once with Enter) and never under two characters, a result is drawn
//! in place of the rooms with its conversation's name and its line and runs `talk.openHit` with its
//! row, a guest author is marked, "More results" runs `talk.searchMore`, and a server without the
//! search says so once. With `QUATRELLE_FRAME_PNG` set to a folder, the results are painted there,
//! light and dark.

use quatrelle_engine::model::pim::talk::{SEARCH_MISSING, TalkHit};

use super::super::super::super::list::follow_up::{Textures, frame_with_size};
use super::*;

fn size() -> egui::Vec2 {
    egui::vec2(SIZE.0 as f32, SIZE.1 as f32)
}

fn text(s: &str) -> Event {
    Event::Text(s.into())
}

/// The searches the backend was handed: (account, ask, term, here, cursor).
fn searched(jobs: &Shared<Job>) -> Vec<(String, u64, String, Option<String>, Option<String>)> {
    jobs.borrow()
        .iter()
        .filter_map(|j| match j {
            Job::Talk { job: talk::Job::Search { account, ask, term, here, cursor } } => {
                Some((account.clone(), *ask, term.clone(), here.clone(), cursor.clone()))
            }
            _ => None,
        })
        .collect()
}

/// Frames pass (a frame is a sixtieth of a second): the pause before a search is asked.
fn wait(ctx: &egui::Context, a: &mut MailApp) {
    for _ in 0..40 {
        frame(ctx, a, vec![]);
    }
}

fn hit(token: &str, id: i64, title: &str, line: &str, actor: Option<Sender>) -> TalkHit {
    TalkHit { token: token.into(), message: id, title: title.into(), line: line.into(), actor, at: NOW - 3600, expires: None }
}

fn found(a: &mut MailApp, account: &str, ask: u64, hits: Vec<TalkHit>, cursor: Option<&str>, error: Option<&str>) {
    a.session.apply(talk_event(talk::Event::Found {
        account: account.into(),
        ask,
        hits,
        cursor: cursor.map(str::to_string),
        error: error.map(str::to_string),
    }));
}

/// The list with `Agenda` and `Budget`, the box given the keyboard.
fn focused(name: &str) -> (MailApp, std::path::PathBuf, Shared<Job>, egui::Context) {
    let (mut a, dir, jobs) = talk_app(name);
    rooms(&mut a, "sample", vec![room("r1", "Agenda", 300), room("r2", "Budget", 200)], vec![]);
    let ctx = egui::Context::default();
    let _ = texts(&ctx, &mut a);
    let hint = settled_text_at(&ctx, &mut a, "Search messages", size()).expect("the search box");
    click_at(&ctx, &mut a, hint, 1, size());
    (a, dir, jobs, ctx)
}

/// Typed, waited for, and answered with `hits`: the app showing the results.
fn searched_for(name: &str, term: &str, hits: Vec<TalkHit>, cursor: Option<&str>) -> (MailApp, std::path::PathBuf, Shared<Job>, egui::Context) {
    let (mut a, dir, jobs, ctx) = focused(name);
    frame(&ctx, &mut a, vec![text(term)]);
    wait(&ctx, &mut a);
    let asked = searched(&jobs);
    assert_eq!(asked.len(), 1, "{asked:?}");
    found(&mut a, "sample", asked[0].1, hits, cursor, None);
    (a, dir, jobs, ctx)
}

#[test]
fn typing_asks_after_a_pause_and_never_below_two_characters() {
    let (mut a, dir, jobs, ctx) = focused("talk-search-typing");
    frame(&ctx, &mut a, vec![text("a")]);
    wait(&ctx, &mut a);
    assert!(searched(&jobs).is_empty(), "one character isn't searched for: {:?}", jobs.borrow());
    frame(&ctx, &mut a, vec![text("b")]);
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    assert!(searched(&jobs).is_empty(), "nothing before the typing stops");
    wait(&ctx, &mut a);
    let asked = searched(&jobs);
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!((asked[0].0.as_str(), asked[0].2.as_str(), asked[0].3.is_none(), asked[0].4.is_none()), ("sample", "ab", true, true));
    wait(&ctx, &mut a);
    assert_eq!(searched(&jobs).len(), 1, "nothing more for the same search");
    assert!(a.session.talk_chats.search.is_some());
    // The server answers (an account has one search in flight at a time).
    found(&mut a, "sample", asked[0].1, vec![], None, None);
    // Back under two characters: the search is closed, nothing is asked.
    frame(&ctx, &mut a, vec![key(Key::Backspace, Modifiers::NONE)]);
    wait(&ctx, &mut a);
    assert!(a.session.talk_chats.search.is_none(), "closed");
    assert_eq!(searched(&jobs).len(), 1);
    // Enter asks at once.
    frame(&ctx, &mut a, vec![text("cd")]);
    frame(&ctx, &mut a, vec![key(Key::Enter, Modifiers::NONE)]);
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let asked = searched(&jobs);
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert_eq!(asked[1].2, "acd");
    // Emptied (Enter left the box: back into it first): closed.
    let at = settled_text_at(&ctx, &mut a, "acd", size()).expect("what was typed");
    click_at(&ctx, &mut a, at, 1, size());
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![key(Key::Backspace, Modifiers::NONE)]);
    }
    wait(&ctx, &mut a);
    assert!(a.session.talk_chats.search.is_none());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_result_replaces_the_rooms_and_a_click_runs_open_hit_with_its_row() {
    let hits = vec![
        hit("r2", 77, "Budget", "Lunch at noon?", Some(Sender::User { id: "bob".into(), name: String::new(), identity_type: None, tenant_id: None })),
        hit("zz9", 5, "Elsewhere", "Lunch menu", None),
    ];
    let (mut a, dir, jobs, ctx) = searched_for("talk-search-click", "lunch", hits, None);
    let shown = texts(&ctx, &mut a);
    assert!(rect_of(&shown, "Lunch at noon?").is_some(), "the line: {shown:?}");
    assert!(rect_of(&shown, "Elsewhere").is_some(), "a room not listed: the server's title: {shown:?}");
    assert!(rect_of(&shown, "Agenda").is_none(), "the results take the place of the rooms: {shown:?}");
    assert!(rect_of(&shown, "Searching…").is_none() && rect_of(&shown, "No messages found").is_none(), "{shown:?}");
    // A result whose conversation isn't in the list says so, and a click on it does nothing.
    assert!(rect_of(&shown, "Not in your list").is_some(), "{shown:?}");
    assert_eq!(shown.iter().filter(|(t, _)| t == "Not in your list").count(), 1, "only the one not listed: {shown:?}");
    let elsewhere = rect_of(&shown, "Elsewhere").expect("its title");
    jobs.borrow_mut().clear();
    click_at(&ctx, &mut a, elsewhere.center(), 1, size());
    frame(&ctx, &mut a, vec![]);
    assert!(jobs.borrow().is_empty() && a.session.talk_chats.open.is_none(), "nothing was asked: {:?}", jobs.borrow());
    let name = rect_of(&shown, "Budget").expect("the list's name for the room");
    jobs.borrow_mut().clear();
    click_at(&ctx, &mut a, name.center(), 1, size());
    frame(&ctx, &mut a, vec![]);
    let sent: Vec<talk::Job> = jobs
        .borrow()
        .iter()
        .filter_map(|j| match j {
            Job::Talk { job } => Some(job.clone()),
            _ => None,
        })
        .collect();
    assert!(
        matches!(&sent[..], [talk::Job::Open { room: Some(open), .. }, talk::Job::OpenAt { room, message: 77, .. }] if open == "r2" && room == "r2"),
        "{sent:?}"
    );
    assert!(a.session.talk_chats.search.is_some(), "the search stays");
    assert_eq!(a.session.talk_chats.open.as_deref(), Some(row_id("sample", "r2").as_str()));
    // With a conversation open, "In this conversation" is offered; ticked, it asks only there.
    let shown = texts(&ctx, &mut a);
    let case = rect_of(&shown, "In this conversation").expect("offered while a conversation is open");
    jobs.borrow_mut().clear();
    click_at(&ctx, &mut a, case.center(), 1, size());
    wait(&ctx, &mut a);
    let asked = searched(&jobs);
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!((asked[0].2.as_str(), asked[0].3.as_deref()), ("lunch", Some("r2")));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn in_this_conversation_is_offered_only_with_one_open() {
    let (mut a, dir, _, ctx) = focused("talk-search-here");
    let shown = texts(&ctx, &mut a);
    assert!(rect_of(&shown, "In this conversation").is_none(), "none open: {shown:?}");
    open(&mut a, "r1");
    let shown = texts(&ctx, &mut a);
    assert!(rect_of(&shown, "In this conversation").is_some(), "{shown:?}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_guest_author_is_marked() {
    let guest = Some(Sender::Guest { id: "g1".into(), name: String::new() });
    let far = Some(Sender::Federated { id: "amy@far.example".into(), name: String::new(), server: "far.example".into() });
    let (mut a, dir, _, ctx) = searched_for(
        "talk-search-guest",
        "lunch",
        vec![hit("r1", 1, "Agenda", "From a visitor", guest), hit("r2", 2, "Budget", "From afar", far), hit("r1", 3, "Agenda", "From us", None)],
        None,
    );
    let shown = texts(&ctx, &mut a);
    let (visitor, mark) = (rect_of(&shown, "From a visitor").expect("line"), rect_of(&shown, "Guest").expect("a guest is marked"));
    assert!(mark.right() <= visitor.left() && (mark.center().y - visitor.center().y).abs() < 6.0, "before the line: {mark:?} {visitor:?}");
    assert!(rect_of(&shown, "From another server").is_some(), "{shown:?}");
    assert_eq!(shown.iter().filter(|(t, _)| t == "Guest").count(), 1, "only the guest's: {shown:?}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn more_results_runs_search_more() {
    let (mut a, dir, jobs, ctx) = searched_for("talk-search-more", "lunch", vec![hit("r1", 1, "Agenda", "One", None)], Some("20"));
    let shown = texts(&ctx, &mut a);
    let more = rect_of(&shown, "More results").expect("the button");
    jobs.borrow_mut().clear();
    click_at(&ctx, &mut a, more.center(), 1, size());
    frame(&ctx, &mut a, vec![]);
    let asked = searched(&jobs);
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!((asked[0].2.as_str(), asked[0].4.as_deref()), ("lunch", Some("20")));
    // Answered without a cursor: no button.
    found(&mut a, "sample", asked[0].1, vec![hit("r1", 2, "Agenda", "Two", None)], None, None);
    let shown = texts(&ctx, &mut a);
    assert!(rect_of(&shown, "More results").is_none() && rect_of(&shown, "Two").is_some(), "{shown:?}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_unavailable_search_says_so_once() {
    let (mut a, dir, jobs, ctx) = focused("talk-search-missing");
    let b = a.session.run("account.add", &json!({"email": "b@example.org", "local": true})).unwrap()["account"].as_str().unwrap().to_string();
    signed_in(&mut a, &b);
    rooms(&mut a, &b, vec![room("b1", "Budget B", 100)], vec![]);
    frame(&ctx, &mut a, vec![text("lunch")]);
    wait(&ctx, &mut a);
    let asked = searched(&jobs);
    assert_eq!(asked.len(), 2, "{asked:?}");
    let shown = texts(&ctx, &mut a);
    assert!(rect_of(&shown, "Searching…").is_some(), "{shown:?}");
    for (account, ask, ..) in &asked {
        found(&mut a, account, *ask, vec![], None, Some(SEARCH_MISSING));
    }
    let shown = texts(&ctx, &mut a);
    assert_eq!(shown.iter().filter(|(t, _)| t == "Search isn't available on this server").count(), 1, "once for both: {shown:?}");
    assert!(rect_of(&shown, "No messages found").is_none() && rect_of(&shown, "Searching…").is_none(), "{shown:?}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_server_refusal_is_said_by_its_known_words_only() {
    let (mut a, dir, jobs, ctx) = focused("talk-search-refused");
    frame(&ctx, &mut a, vec![text("lunch")]);
    wait(&ctx, &mut a);
    let ask = searched(&jobs)[0].1;
    found(&mut a, "sample", ask, vec![], None, Some("Nextcloud answered 503: secret words of the server"));
    let shown = texts(&ctx, &mut a);
    assert!(rect_of(&shown, "Nextcloud answered with an error (503)").is_some(), "{shown:?}");
    assert!(!shown.iter().any(|(t, _)| t.contains("secret")), "{shown:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The results painted, light and dark: found, nothing found, not available.
#[test]
fn talk_search_light_dark() {
    let hits = vec![
        hit("r2", 77, "Budget", "Lunch at noon? Bring the figures and the printed budget for the whole quarter", None),
        hit("r1", 4, "Agenda", "Lunch is on me", Some(Sender::Guest { id: "g1".into(), name: String::new() })),
    ];
    let (mut a, dir, jobs, ctx) = searched_for("talk-search-frames", "lunch", hits, Some("20"));
    let pictures = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
    let mut tex = Textures::default();
    let mut paint = |a: &mut MailApp, dark: bool, theme: &str, what: &str, wanted: &[&str]| {
        a.ui.dark = Some(dark);
        for _ in 0..4 {
            frame_with_size(&ctx, a, &mut tex, vec![], None, SIZE);
        }
        let png = pictures.as_ref().map(|d| d.join(format!("talk-search-{what}-{theme}.png")));
        let (_, shapes) = frame_with_size(&ctx, a, &mut tex, vec![], png, SIZE);
        let shown = texts_of(&shapes);
        for w in wanted {
            assert!(rect_of(&shown, w).is_some(), "{theme} {what}: {w:?} in {shown:?}");
        }
    };
    for (dark, theme) in [(false, "light"), (true, "dark")] {
        paint(&mut a, dark, theme, "found", &["Budget", "Agenda", "Guest", "Lunch is on me", "More results"]);
    }
    // Nothing found: a new search answered with nothing.
    jobs.borrow_mut().clear();
    a.act(crate::Action::Run("talk.search", json!({"query": "zzz"})));
    let _ = texts(&ctx, &mut a);
    let ask = searched(&jobs).last().expect("asked").1;
    found(&mut a, "sample", ask, vec![], None, None);
    for (dark, theme) in [(false, "light"), (true, "dark")] {
        paint(&mut a, dark, theme, "none", &["No messages found"]);
    }
    a.act(crate::Action::Run("talk.search", json!({"query": "yyy"})));
    let _ = texts(&ctx, &mut a);
    let ask = searched(&jobs).last().expect("asked").1;
    found(&mut a, "sample", ask, vec![], None, Some(SEARCH_MISSING));
    for (dark, theme) in [(false, "light"), (true, "dark")] {
        paint(&mut a, dark, theme, "missing", &["Search isn't available on this server"]);
    }
    a.ui.dark = Some(false);
    let _ = std::fs::remove_dir_all(dir);
}

/// "In this conversation" asks again when another conversation is opened: the results are its.
#[test]
fn the_search_here_follows_the_open_conversation() {
    let (mut a, dir, jobs, ctx) = focused("talk-search-follow");
    open(&mut a, "r2");
    let shown = texts(&ctx, &mut a);
    let case = rect_of(&shown, "In this conversation").expect("offered while a conversation is open");
    click_at(&ctx, &mut a, case.center(), 1, size());
    let at = settled_text_at(&ctx, &mut a, "Search messages", size()).expect("the search box");
    click_at(&ctx, &mut a, at, 1, size());
    frame(&ctx, &mut a, vec![text("lunch")]);
    wait(&ctx, &mut a);
    let asked = searched(&jobs);
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(asked[0].3.as_deref(), Some("r2"));
    found(&mut a, "sample", asked[0].1, vec![], None, None);
    // Another conversation opens: the same term is asked again, there.
    open(&mut a, "r1");
    wait(&ctx, &mut a);
    let asked = searched(&jobs);
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert_eq!((asked[1].2.as_str(), asked[1].3.as_deref()), ("lunch", Some("r1")));
    // Nothing more while it stays open.
    found(&mut a, "sample", asked[1].1, vec![], None, None);
    wait(&ctx, &mut a);
    assert_eq!(searched(&jobs).len(), 2);
    let _ = std::fs::remove_dir_all(dir);
}

/// A search the server never answers ends in words, not in "Searching…".
#[test]
fn a_search_nobody_answers_says_so() {
    let (mut a, dir, jobs, ctx) = focused("talk-search-silent");
    frame(&ctx, &mut a, vec![text("lunch")]);
    wait(&ctx, &mut a);
    assert_eq!(searched(&jobs).len(), 1);
    let shown = texts(&ctx, &mut a);
    assert!(rect_of(&shown, "Searching…").is_some(), "{shown:?}");
    a.session.set_clock(NOW + 200, 0);
    a.session.tick();
    let shown = texts(&ctx, &mut a);
    assert!(rect_of(&shown, "Searching…").is_none(), "{shown:?}");
    assert!(rect_of(&shown, "The server didn't answer the search").is_some(), "{shown:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// In Talk the title bar has no search box (it would search the mail): the one over the list is
/// the only one, and Ctrl+E puts the keyboard in it.
#[test]
fn the_title_bar_has_no_mail_search_in_talk_and_ctrl_e_goes_to_the_talk_box() {
    let (mut a, dir, _) = talk_app("talk-search-bar");
    rooms(&mut a, "sample", vec![room("r1", "Agenda", 300)], vec![]);
    let ctx = egui::Context::default();
    let shown = texts(&ctx, &mut a);
    assert!(rect_of(&shown, "Search messages").is_some(), "{shown:?}");
    assert!(shown.iter().all(|(t, _)| !t.starts_with("Search mail")), "no mail search over the conversations: {shown:?}");
    let ctrl_e = Event::Key { key: egui::Key::E, physical_key: Some(egui::Key::E), pressed: true, repeat: false, modifiers: Modifiers::COMMAND };
    frame(&ctx, &mut a, vec![ctrl_e]);
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![text("zz")]);
    assert_eq!(a.ui.talk_search.text, "zz");
    let _ = std::fs::remove_dir_all(dir);
}
