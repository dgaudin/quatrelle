// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the conversations a server opens to its users, and the user's own notes: the menu
//! beside "New conversation", and their window (searched, joined only at a click, a password asked
//! first, why it wasn't joined). Light, dark and Arabic.

use quatrelle_engine::model::pim::talk::{LISTED_MAX, ListedRoom, NotEntered};

use super::super::super::super::super::list::follow_up::{Textures, frame_with_size};
use super::*;
use crate::panes::talk::entering::{self, EnteringForm};

const PASSWORD: &str = "s3same!";

fn listed(token: &str, name: &str, description: &str) -> ListedRoom {
    ListedRoom { token: token.into(), name: name.into(), description: description.into(), ..Default::default() }
}

/// An open one, one with a password, and `r1`, which the user is in.
fn studio() -> Vec<ListedRoom> {
    vec![
        listed("lunch", "Office life", "Lunches, birthdays and lost umbrellas"),
        ListedRoom { password: true, ..listed("site", "Site managers", "Weekly planning") },
        listed("r1", "Agenda", ""),
    ]
}

/// The Talk jobs asked since the last look: those of this window.
fn asked(jobs: &Shared<Job>) -> Vec<talk::Job> {
    let mine = |j: Job| match j {
        Job::Talk { job: job @ (talk::Job::Listed { .. } | talk::Job::Enter { .. } | talk::Job::Note { .. }) } => Some(job),
        _ => None,
    };
    jobs.borrow_mut().drain(..).filter_map(mine).collect()
}

fn form(a: &mut MailApp) -> &mut EnteringForm {
    match a.ui.dialog.as_mut() {
        Some(Dialog::TalkEntering(f)) => f,
        _ => panic!("the window is open"),
    }
}

fn found(a: &mut MailApp, jobs: &Shared<Job>, rooms: Vec<ListedRoom>) {
    let all = asked(jobs);
    let [talk::Job::Listed { account, ask, .. }] = all.as_slice() else { panic!("{all:?}") };
    a.session.apply(talk_event(talk::Event::ListedFound { account: account.clone(), ask: *ask, result: Ok(rooms) }));
}

fn entered(a: &mut MailApp, ask: u64, result: Result<TalkRoom, NotEntered>) {
    a.session.apply(talk_event(talk::Event::Entered { account: "sample".into(), ask, result: result.map(Box::new) }));
}

/// The window open on what [`studio`] has.
fn window(name: &str) -> (MailApp, std::path::PathBuf, Shared<Job>, egui::Context) {
    window_on(name, studio())
}

fn window_on(name: &str, rooms: Vec<ListedRoom>) -> (MailApp, std::path::PathBuf, Shared<Job>, egui::Context) {
    let (mut a, dir, jobs) = capable(name);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    texts(&ctx, &mut a);
    a.act(entering::open(&a.session).expect("a server opens conversations"));
    texts(&ctx, &mut a);
    found(&mut a, &jobs, rooms);
    settle(&ctx, &mut a);
    (a, dir, jobs, ctx)
}

fn settle(ctx: &egui::Context, a: &mut MailApp) -> Vec<(String, egui::Rect)> {
    for _ in 0..25 {
        frame(ctx, a, vec![]);
    }
    texts(ctx, a)
}

fn click(ctx: &egui::Context, a: &mut MailApp, name: &str) {
    let at = named_at(ctx, a, name);
    let press = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    for e in [Event::PointerMoved(at), press(true), press(false)] {
        frame(ctx, a, vec![e]);
    }
    settle(ctx, a);
}

fn key(ctx: &egui::Context, a: &mut MailApp, key: egui::Key) {
    for pressed in [true, false] {
        frame(ctx, a, vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }]);
    }
}

const JOIN: &str = "Join: Office life, Lunches, birthdays and lost umbrellas";
const JOIN_SITE: &str = "Join: Site managers, Weekly planning, This conversation asks for a password";

#[test]
fn the_menu_offers_only_what_can_be_done() {
    let (mut a, dir, jobs) = capable("talk-enter-offered");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    texts(&ctx, &mut a);
    click(&ctx, &mut a, "New items");
    let seen = texts(&ctx, &mut a);
    for item in ["New conversation with a customer", "Open conversations…", "Note to self"] {
        assert!(rect_of(&seen, item).is_some(), "{item}: {seen:?}");
    }
    assert!(asked(&jobs).is_empty(), "nothing is asked by opening the menu");
    click(&ctx, &mut a, "Note to self");
    assert!(matches!(asked(&jobs).as_slice(), [talk::Job::Note { .. }]));
    // A server with none of it.
    let caps = NextcloudCaps { talk: true, chat: true, ..Default::default() };
    a.session.apply(MailEvent::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    settle(&ctx, &mut a);
    click(&ctx, &mut a, "New items");
    let seen = texts(&ctx, &mut a);
    assert!(rect_of(&seen, "New conversation with a customer").is_some());
    for item in ["Open conversations…", "Note to self"] {
        assert!(rect_of(&seen, item).is_none(), "{item}");
    }
    assert!(entering::open(&a.session).is_none());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_conversation_is_joined_only_at_a_click() {
    let (mut a, dir, jobs, ctx) = window("talk-enter-join");
    let seen = texts(&ctx, &mut a);
    let email = a.session.account("sample").unwrap().config.email.clone();
    assert!(rect_of(&seen, &email).is_none(), "one server: whose it is isn't said, as in the other windows: {seen:?}");
    for t in ["Open conversations", "You become a participant, and the others see it", "Office life", "Weekly planning", "Open"] {
        assert!(rect_of(&seen, t).is_some(), "{t}: {seen:?}");
    }
    assert!(asked(&jobs).is_empty(), "the list was asked once, and nothing joined");
    click(&ctx, &mut a, JOIN);
    let all = asked(&jobs);
    let [talk::Job::Enter { ask, token, password: None, .. }] = all.as_slice() else { panic!("{all:?}") };
    assert_eq!(token, "lunch");
    assert!(rect_of(&texts(&ctx, &mut a), "Joining…").is_some());
    click(&ctx, &mut a, JOIN);
    assert!(asked(&jobs).is_empty(), "one at a time");
    entered(&mut a, *ask, Ok(room("lunch", "Office life", 250)));
    settle(&ctx, &mut a);
    assert!(a.ui.dialog.is_none() && a.session.talk_chats.open == Some(row_id("sample", "lunch")));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn one_the_user_is_in_opens() {
    let (mut a, dir, jobs, ctx) = window("talk-enter-there");
    a.session.run("talk.open", &json!({"chat": row_id("sample", "r2")})).unwrap();
    click(&ctx, &mut a, "Open: Agenda");
    assert!(asked(&jobs).is_empty());
    assert!(a.ui.dialog.is_none() && a.session.talk_chats.open == Some(r1()));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_password_is_asked_for_first_and_goes_with_its_command_alone() {
    let (mut a, dir, jobs, ctx) = window("talk-enter-password");
    click(&ctx, &mut a, JOIN_SITE);
    assert!(rect_of(&texts(&ctx, &mut a), "This conversation asks for a password").is_some());
    assert!(asked(&jobs).is_empty());
    // Escape is first the question's, what was typed forgotten.
    frame(&ctx, &mut a, vec![Event::Text("other".into())]);
    assert_eq!(form(&mut a).password.0.as_str(), "other");
    key(&ctx, &mut a, egui::Key::Escape);
    assert!(form(&mut a).asking.is_none() && form(&mut a).password.0.is_empty());
    click(&ctx, &mut a, JOIN_SITE);
    frame(&ctx, &mut a, vec![Event::Text(PASSWORD.into())]);
    assert!(!format!("{:?}", form(&mut a)).contains(PASSWORD));
    assert!(texts(&ctx, &mut a).iter().all(|(t, _)| !t.contains(PASSWORD)), "drawn as dots");
    key(&ctx, &mut a, egui::Key::Enter);
    settle(&ctx, &mut a);
    let all = asked(&jobs);
    let [talk::Job::Enter { ask, token, password: Some(p), .. }] = all.as_slice() else { panic!("{all:?}") };
    assert_eq!((token.as_str(), p.0.as_str()), ("site", PASSWORD));
    assert!(form(&mut a).password.0.is_empty(), "wiped once sent");
    // Refused: asked again, empty.
    entered(&mut a, *ask, Err(NotEntered::Password));
    settle(&ctx, &mut a);
    let f = form(&mut a);
    assert_eq!((f.asking.as_deref(), f.password.0.is_empty()), (Some("site"), true));
    key(&ctx, &mut a, egui::Key::Escape);
    settle(&ctx, &mut a);
    key(&ctx, &mut a, egui::Key::Escape);
    settle(&ctx, &mut a);
    assert!(a.ui.dialog.is_none(), "then the window's");
    let _ = std::fs::remove_dir_all(dir);
}

/// The server can ask for one the list didn't announce.
#[test]
fn why_it_was_not_joined_is_said_where_it_was_asked() {
    let (mut a, dir, jobs, ctx) = window("talk-enter-refused");
    let refused = |a: &mut MailApp, why: NotEntered| {
        click(&ctx, a, JOIN);
        let all = asked(&jobs);
        let [talk::Job::Enter { ask, .. }] = all.as_slice() else { panic!("{all:?}") };
        entered(a, *ask, Err(why));
        settle(&ctx, a)
    };
    for (why, said) in [
        (NotEntered::Banned, "You are banned from this conversation"),
        (NotEntered::Refused { status: 403 }, "The server didn't let you in"),
        (NotEntered::NotKept, "Talk didn't keep you in this conversation: join it in the browser"),
    ] {
        let seen = refused(&mut a, why);
        assert!(rect_of(&seen, said).is_some(), "{said}: {seen:?}");
        assert_eq!(rect_of(&seen, "Join it in the browser").is_some(), why == NotEntered::NotKept, "{said}");
        assert!(a.session.talk_chats.row(&row_id("sample", "lunch")).is_none());
    }
    // The way to the browser is the conversation's own page, on the user's server.
    let mut acts = Vec::new();
    let at = named_at(&ctx, &mut a, "Join it in the browser");
    let press = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    let Some(mut d) = a.ui.dialog.take() else { panic!("the window") };
    for e in [Event::PointerMoved(at), press(true), press(false)] {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(SIZE.0 as f32, SIZE.1 as f32));
        let input = RawInput { screen_rect: Some(screen), events: vec![e], ..Default::default() };
        let t = crate::theme::Tokens::light();
        let mut out = ctx.run_ui(input, |ui| {
            crate::dialogs::show(ui.ctx(), &mut d, &a.session, &mut a.ui.people, &mut a.ui.pictures, &t, &mut acts);
        });
        out.textures_delta.clear();
    }
    assert!(matches!(acts.as_slice(), [Action::OpenUrl(url)] if *url == format!("{SERVER}/call/lunch")), "{} acts", acts.len());
    a.ui.dialog = Some(d);
    refused(&mut a, NotEntered::Password);
    assert_eq!(form(&mut a).asking.as_deref(), Some("lunch"));
    let _ = std::fs::remove_dir_all(dir);
}

/// The window closed before the answer: said by a notice, once; as for the note.
#[test]
fn a_refusal_without_its_window_is_a_notice() {
    let (mut a, dir, jobs, ctx) = window("talk-enter-closed");
    click(&ctx, &mut a, JOIN);
    let all = asked(&jobs);
    let [talk::Job::Enter { ask, .. }] = all.as_slice() else { panic!("{all:?}") };
    key(&ctx, &mut a, egui::Key::Escape);
    settle(&ctx, &mut a);
    assert!(a.ui.dialog.is_none());
    entered(&mut a, *ask, Err(NotEntered::Gone));
    let seen = texts(&ctx, &mut a);
    assert!(seen.iter().any(|(t, _)| t.contains("This conversation is no longer there")), "{seen:?}");
    assert!(a.session.talk_chats.entering.going.is_none());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn what_is_typed_is_looked_for_after_a_pause() {
    let (mut a, dir, jobs, ctx) = window("talk-enter-search");
    for c in ["o", "f", "f"] {
        frame(&ctx, &mut a, vec![Event::Text(c.into())]);
    }
    assert!(asked(&jobs).is_empty(), "not at each key");
    settle(&ctx, &mut a);
    let all = asked(&jobs);
    let [talk::Job::Listed { account, ask, term }] = all.as_slice() else { panic!("{all:?}") };
    assert_eq!(term, "off");
    assert!(rect_of(&texts(&ctx, &mut a), "Office life").is_some(), "what was found stays meanwhile");
    a.session.apply(talk_event(talk::Event::ListedFound { account: account.clone(), ask: *ask, result: Ok(vec![]) }));
    assert!(rect_of(&settle(&ctx, &mut a), "No open conversation found").is_some());
    assert!(asked(&jobs).is_empty());
    // Enter asks again, at once.
    key(&ctx, &mut a, egui::Key::Enter);
    assert!(matches!(asked(&jobs).as_slice(), [talk::Job::Listed { .. }]));
    let _ = std::fs::remove_dir_all(dir);
}

/// The search answers as the pointer comes down: the conversation that took the place of the one aimed
/// at isn't joined, strangers would see the user in it. It is by a click made once it is there.
#[test]
fn a_list_that_just_changed_takes_no_click() {
    let (mut a, dir, jobs, ctx) = window("talk-enter-changed");
    frame(&ctx, &mut a, vec![Event::Text("o".into())]);
    settle(&ctx, &mut a);
    let at = named_at(&ctx, &mut a, JOIN);
    let press = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    frame(&ctx, &mut a, vec![Event::PointerMoved(at)]);
    found(&mut a, &jobs, vec![listed("strangers", "Strangers", "")]);
    for e in [vec![], vec![press(true)], vec![press(false)], vec![]] {
        frame(&ctx, &mut a, e);
    }
    assert!(asked(&jobs).is_empty(), "not the one that came under the pointer");
    settle(&ctx, &mut a);
    click(&ctx, &mut a, "Join: Strangers");
    assert!(matches!(asked(&jobs).as_slice(), [talk::Job::Enter { token, .. }] if token == "strangers"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn another_account_is_looked_through_when_chosen() {
    let (mut a, dir, jobs, ctx) = window("talk-enter-accounts");
    let added = a.session.run("account.add", &json!({"email": "b@example.org", "local": true})).unwrap();
    let other = added["account"].as_str().unwrap().to_string();
    signed_in(&mut a, &other);
    let caps = NextcloudCaps { talk: true, chat: true, open_rooms: true, ..Default::default() };
    a.session.apply(MailEvent::NextcloudChecked { account: other.clone(), caps: Some(caps), error: None, token_user: None });
    assert!(rect_of(&settle(&ctx, &mut a), "With the account").is_some());
    // Not reached: what the first one opens isn't shown as the other's.
    let status = |status| talk_event(talk::Event::Status { account: other.clone(), status });
    a.session.apply(status(Status::Offline));
    form(&mut a).account = other.clone();
    let seen = settle(&ctx, &mut a);
    assert!(rect_of(&seen, "Office life").is_none(), "another server's");
    assert!(rect_of(&seen, "Nextcloud can't be reached right now").is_some(), "{seen:?}");
    assert!(asked(&jobs).is_empty());
    a.session.apply(status(Status::UpToDate));
    key(&ctx, &mut a, egui::Key::Enter);
    let all = asked(&jobs);
    assert!(matches!(all.as_slice(), [talk::Job::Listed { account, .. }] if *account == other), "{all:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// As many as are ever listed: it is said that there may be others, and how to find them.
#[test]
fn a_list_cut_short_says_so() {
    let said = "Only the first 200 are listed here: search for another by its name";
    for (n, cut) in [(LISTED_MAX, true), (LISTED_MAX - 1, false)] {
        let rooms = (0..n).map(|i| listed(&format!("room{i}"), &format!("Room {i}"), "")).collect();
        let (mut a, dir, _, ctx) = window_on("talk-entering-many", rooms);
        let seen = settle(&ctx, &mut a);
        assert!(seen.iter().any(|(t, _)| t == "Room 0"), "{seen:?}");
        assert_eq!(seen.iter().any(|(t, _)| t == said), cut, "{n}: {seen:?}");
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Two hundred conversations, their names as long as they get and on several lines: only those in
/// sight are drawn, each in its row, and the button that joins isn't covered.
#[test]
fn hostile_names_stay_in_their_rows() {
    let (mut a, dir, jobs) = capable("talk-enter-hostile");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    a.act(entering::open(&a.session).expect("a server opens conversations"));
    texts(&ctx, &mut a);
    let many = (0..200).map(|i| listed(&format!("open{i}"), &format!("{i} Join\n{}", "W".repeat(250)), &"line\nJoin\n".repeat(30))).collect();
    found(&mut a, &jobs, many);
    let seen = settle(&ctx, &mut a);
    let joins: Vec<egui::Rect> = seen.iter().filter(|(t, _)| t == "Join").map(|(_, r)| *r).collect();
    assert!((5..=9).contains(&joins.len()), "{}", joins.len());
    let names: Vec<egui::Rect> = seen.iter().filter(|(t, _)| t.contains(" Join WWW")).map(|(_, r)| *r).collect();
    // A row or two more than the screen shows are laid out.
    assert!(names.len() < 12, "{}", names.len());
    for j in &joins {
        let n = names.iter().find(|n| (n.center().y - j.center().y).abs() < 24.0).expect("each has its name beside it");
        assert!(n.height() < 24.0 && j.height() < 24.0 && n.right() < j.left(), "{n:?} {j:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_window_light_dark_and_arabic() {
    let pictures = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
    let arabic = vec![listed("lunch", "حياة المكتب", "الغداء وأعياد الميلاد"), ListedRoom { password: true, ..listed("site", "مديرو المواقع", "") }];
    let long = "Lunches, birthdays, lost umbrellas and everything else that has no other place, whoever it is from";
    let mut full = studio();
    full.insert(1, listed("news", "Studio news", long));
    for (name, lang, dark, rooms, failed) in [
        ("light", "en", false, &full, None),
        ("dark", "fr", true, &full, None),
        ("arabic", "ar", false, &arabic, None),
        ("question", "fr", false, &full, Some(NotEntered::Password)),
        ("browser", "fr", true, &full, Some(NotEntered::NotKept)),
        ("empty", "en", false, &Vec::new(), None),
    ] {
        let (mut a, dir, jobs) = capable("talk-enter-frame");
        (a.ui.dark, a.ui.language) = (Some(dark), lang.into());
        let (ctx, mut tex) = (egui::Context::default(), Textures::default());
        // An Arabic font to look at the picture with, when one is given.
        if let Some(font) = std::env::var_os("QUATRELLE_FRAME_RTL_FONT").filter(|_| lang == "ar").and_then(|p| std::fs::read(p).ok()) {
            crate::theme::install_fonts_with(&ctx, None, None, Vec::new(), Some(font));
            a.ui.fonts_ready = true;
        }
        a.act(entering::open(&a.session).expect("a server opens conversations"));
        for _ in 0..3 {
            frame_with_size(&ctx, &mut a, &mut tex, vec![], None, SIZE);
        }
        found(&mut a, &jobs, rooms.clone());
        if let Some(why) = failed {
            let token = "lunch";
            form(&mut a).joining = Some(token.into());
            let ask = a.session.run("talk.joinRoom", &json!({"account": "sample", "token": token})).unwrap()["ask"].as_u64().unwrap();
            entered(&mut a, ask, Err(why));
        }
        for _ in 0..30 {
            frame_with_size(&ctx, &mut a, &mut tex, vec![], None, SIZE);
        }
        let png = pictures.as_ref().map(|d| d.join(format!("talk-a6-{name}.png")));
        let (_, shapes) = frame_with_size(&ctx, &mut a, &mut tex, vec![], png, SIZE);
        let seen = texts_of(&shapes);
        for r in rooms.iter().filter(|r| failed != Some(NotEntered::Password) || r.token == "lunch") {
            assert!(seen.iter().any(|(t, _)| *t == r.name), "{name}: {:?} in {seen:?}", r.name);
        }
        crate::i18n::set_current(crate::i18n::Lang::EN);
        let _ = std::fs::remove_dir_all(dir);
    }
}
