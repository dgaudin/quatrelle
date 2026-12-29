// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the sample's Talk, Teams and Webex in the window. Each conversation is drawn whole, light
//! and dark, its pictures and polls with it; nothing of them reaches the network, nothing keeps waiting,
//! and what only a server could do has no button. With `QUATRELLE_FRAME_PNG` set to a folder, the
//! three modules are painted there.

use std::cell::RefCell;
use std::rc::Rc;

use quatrelle_engine::model::Job;

use super::super::list::follow_up::{Textures, frame_with_size};
use super::*;

const SIZE: (usize, usize) = (1320, 820);

/// A backend that keeps the jobs it is given.
struct Network(Rc<RefCell<Vec<Job>>>);

impl crate::Backend for Network {
    fn submit(&mut self, job: Job) {
        self.0.borrow_mut().push(job);
    }
    fn poll(&mut self) -> Vec<quatrelle_engine::model::Event> {
        Vec::new()
    }
}

/// The sample mailbox with its chats, as the app opens it, and what it asks of the network.
pub(in crate::tests) fn with_chats(name: &str) -> (MailApp, std::path::PathBuf, Rc<RefCell<Vec<Job>>>) {
    let (mut a, dir) = app(name);
    quatrelle_engine::sample::give_chats(&mut a.session);
    let asked = Rc::new(RefCell::new(Vec::new()));
    a.backend = Box::new(Network(asked.clone()));
    a.restore_state(&serde_json::Value::Null);
    (a, dir, asked)
}

/// Whether `j` is of a chat, or of Webex's sign-in and meetings.
fn of_the_chats(j: &Job) -> bool {
    let webex = matches!(
        j,
        Job::WebexChat { .. }
            | Job::WebexSignIn { .. }
            | Job::WebexSignOut
            | Job::SetWebexSecret { .. }
            | Job::WebexCreate { .. }
            | Job::WebexUpdate { .. }
            | Job::WebexDelete { .. }
    );
    webex || matches!(j, Job::Talk { .. } | Job::Teams { .. })
}

/// The window drawn until nothing asks for another frame but its own clock (it looks every fifteen
/// seconds): what it shows then. A frame is a quarter of a second to it.
fn settled(ctx: &egui::Context, a: &mut MailApp, tex: &mut Textures) -> Vec<String> {
    for _ in 0..400 {
        let input = RawInput {
            time: Some(ctx.input(|i| i.time) + 0.25),
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(SIZE.0 as f32, SIZE.1 as f32))),
            ..Default::default()
        };
        // As eframe runs both: in the same pass.
        let mut out = ctx.run_ui(input, |ui| {
            a.logic(ui.ctx());
            a.ui(ui);
        });
        tex.take(&out.textures_delta);
        out.textures_delta.clear();
        let next = out.viewport_output.get(&egui::ViewportId::ROOT).map_or(std::time::Duration::MAX, |v| v.repaint_delay);
        if next >= std::time::Duration::from_secs(10) && !a.ui.teams_queue.pictures.busy() {
            let pictures = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
            let theme = if a.ui.dark == Some(true) { "dark" } else { "light" };
            let png = pictures.map(|d| d.join(format!("sample-{:?}-{theme}.png", a.session.module)));
            let (_, shapes) = frame_with_size(ctx, a, tex, vec![], png, SIZE);
            return shapes.iter().filter_map(|s| if let egui::Shape::Text(t) = s { Some(t.galley.text().to_string()) } else { None }).collect();
        }
        // The pictures' thread is at it.
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("the window never settles: something keeps waiting");
}

fn has(shown: &[String], part: &str) -> bool {
    shown.iter().any(|t| t.contains(part))
}

/// No placeholder in what `chat` shows, nothing on its way, and what only a server could do (`never`)
/// in the ribbon alone, where it is greyed.
fn nothing_missing(shown: &[String], chat: &str, never: &[&str]) {
    let times = |label: &str| shown.iter().filter(|t| *t == label).count();
    for label in ["Loading…", "Downloading…", "Picture", "Picture not available", "Open in browser", "Not checked", "Title unavailable"] {
        assert_eq!(times(label), 0, "{label:?} in {chat}: {shown:?}");
    }
    // Webex's alone say who is from outside.
    let outside = chat.starts_with("sample-");
    assert!(outside || times("External") == 0, "{chat}: {shown:?}");
    for label in never {
        assert!(times(label) <= 1, "{label:?} in {chat}: {shown:?}");
    }
}

#[test]
fn the_sample_s_chats_are_drawn_whole_and_ask_nothing_of_the_network() {
    let (mut a, dir, asked) = with_chats("sample-chats");
    let (ctx, mut tex) = (egui::Context::default(), Textures::default());
    a.ui.dark = Some(false);
    let shown = settled(&ctx, &mut a, &mut tex);
    assert!(has(&shown, "Teams") && has(&shown, "NC Talk") && has(&shown, "Webex"), "all three in the rail: {shown:?}");
    let film = "shortfilm@sample";
    for dark in [false, true] {
        a.ui.dark = Some(dark);
        a.run("view.module", json!({"name": "talk"}));
        for room in a.session.talk_chats.rows.iter().map(|r| r.id.clone()).filter(|r| r != film).chain([film.to_string()]).collect::<Vec<_>>() {
            a.run("talk.open", json!({"chat": room}));
            let shown = settled(&ctx, &mut a, &mut tex);
            nothing_missing(&shown, &room, &["Join the call", "Copy the link", "Send the link by mail"]);
        }
        // Its thread beside it, with the poll read.
        let thread = a.session.talk_chats.threads_of(film).first().map(|t| t.root.clone()).unwrap();
        a.run("talk.openThread", json!({"chat": film, "thread": thread}));
        let shown = settled(&ctx, &mut a, &mut tex);
        nothing_missing(&shown, "the thread", &[]);
        // The picture shared stands in its card's place: its name is written only when it can't be shown.
        assert!(!has(&shown, "rooftop-at-dusk.png"), "{shown:?}");
        for part in ["Read by everyone", "The ending, for Thursday", "Which ending do we show", "80%", "You, Zoe Park"] {
            assert!(has(&shown, part), "{part:?} in {shown:?}");
        }
        a.run("view.module", json!({"name": "conversations"}));
        for chat in a.session.teams.rows.iter().map(|r| r.id.clone()).rev().collect::<Vec<_>>() {
            a.run("teams.open", json!({"chat": chat}));
            let shown = settled(&ctx, &mut a, &mut tex);
            nothing_missing(&shown, &chat, &["Open in Teams"]);
        }
        let shown = settled(&ctx, &mut a, &mut tex);
        assert!(has(&shown, "Festival submission") && has(&shown, "square poster") && has(&shown, "Members: 4"), "{shown:?}");
        a.run("view.module", json!({"name": "webex"}));
        for chat in a.session.webex_chats.rows.iter().map(|r| r.id.clone()).rev().collect::<Vec<_>>() {
            a.run("webex.open", json!({"chat": chat}));
            let shown = settled(&ctx, &mut a, &mut tex);
            nothing_missing(&shown, &chat, &["Open in Webex", "Call in Webex"]);
            if chat == "sample-booth" {
                assert!(has(&shown, "1.8 seconds") && shown.iter().filter(|t| *t == "External").count() > 1, "{shown:?}");
            }
        }
        let shown = settled(&ctx, &mut a, &mut tex);
        for part in ["Old bakery", "room-schedule.csv", "It slides", "(edited)", "Members: 4", "Save as…"] {
            assert!(has(&shown, part), "{part:?} in {shown:?}");
        }
        assert!(a.session.webex_badge().is_none(), "each was opened, and is read");
    }
    let asked = asked.borrow();
    assert!(!asked.iter().any(of_the_chats), "{asked:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The settings kept on closing say nothing of the made-up sign-in; read again, the chats are there.
#[test]
fn closed_and_opened_again_the_sample_has_its_chats() {
    let (mut a, dir, _) = with_chats("sample-chats-again");
    let (ctx, mut tex) = (egui::Context::default(), Textures::default());
    settled(&ctx, &mut a, &mut tex);
    let kept = a.saved_state();
    assert!(!kept["prefs"]["teams"].to_string().contains("riley@studio.example"), "{}", kept["prefs"]["teams"]);
    for (setting, kept) in kept["prefs"].as_object().unwrap().iter().filter(|(setting, _)| setting.starts_with("webex")) {
        assert!(!kept.to_string().contains("studio.example") && !kept.to_string().contains("sample"), "{setting}: {kept}");
    }
    a.restore_state(&kept);
    let shown = settled(&ctx, &mut a, &mut tex);
    assert!(has(&shown, "Teams") && has(&shown, "NC Talk") && has(&shown, "Webex") && a.session.sample_teams() && a.session.sample_webex());
    assert!(!a.session.teams.rows.is_empty() && !a.session.talk_chats.rows.is_empty() && !a.session.webex_chats.rows.is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

/// Someone of another organisation is in the sample's Teams, marked so, and can be written to; an address nobody
/// there has is said to need a server, what was typed stays, and nothing offers to open Teams or to call.
#[test]
fn someone_outside_is_written_to_in_the_sample_and_nothing_goes_out() {
    const NINA: &str = "nina@closed.example";
    let (mut a, dir, asked) = with_chats("sample-chats-outside");
    let (ctx, mut tex) = (egui::Context::default(), Textures::default());
    a.session.module = quatrelle_engine::Module::Conversations;
    let picked = |a: &mut MailApp, query: &str| {
        a.run("teams.people", json!({"query": query}));
        a.flush_jobs();
        let found = a.session.teams.people.clone().expect("asked").people;
        assert_eq!(found.len(), 1, "{query}: {found:?}");
        crate::conversations::open_new_chat(&a.session, &mut a.ui.conversations);
        a.ui.conversations.new_chat.as_mut().expect("open").picked = found.clone();
        found[0].id.clone()
    };
    // "To:" has the keyboard, its caret blinking: a few frames, not until the window rests.
    let mut shown = |a: &mut MailApp| {
        a.flush_jobs();
        let drawn = (0..8).map(|_| frame_with_size(&ctx, a, &mut tex, vec![], None, SIZE).1).last().unwrap_or_default();
        drawn.iter().filter_map(|s| if let egui::Shape::Text(t) = s { Some(t.galley.text().to_string()) } else { None }).collect::<Vec<_>>()
    };
    assert_eq!(picked(&mut a, NINA), "", "known by the address alone");
    a.act(crate::Action::Run("teams.create", json!({"people": [NINA], "text": "Hello"})));
    let texts = shown(&mut a);
    assert!(has(&texts, "Not available: the sample mailbox has no server.") && has(&texts, NINA), "{texts:?}");
    // The ribbon's own, greyed.
    let ribbons = |texts: &[String]| texts.iter().filter(|t| *t == "Open in Teams").count();
    assert_eq!(ribbons(&texts), 1, "{texts:?}");
    assert!(a.session.run("teams.newInTeams", &json!({"people": [NINA]})).is_err());

    // Nor where Teams alone would do.
    let pane = a.ui.conversations.new_chat.as_mut().expect("open");
    (pane.picked, pane.to) = (Vec::new(), "pia@gmail.com".into());
    let texts = shown(&mut a);
    assert!(has(&texts, "A personal address can be reached from Teams only") && has(&texts, "Write an e-mail instead"), "{texts:?}");
    assert_eq!(ribbons(&texts), 1, "{texts:?}");

    let ana = picked(&mut a, "exemple");
    a.act(crate::Action::Run("teams.create", json!({"people": [ana], "text": "Hello Ana"})));
    let texts = shown(&mut a);
    for t in ["Ana Exemple", "External", "They may have to accept in Teams before they can answer", "Hello Ana"] {
        assert!(has(&texts, t), "{t}: {texts:?}");
    }
    // The ribbon's again, its button and its group's name.
    assert_eq!((ribbons(&texts), texts.iter().filter(|t| *t == "Call").count()), (1, 2), "{texts:?}");
    assert!(a.session.open_urls.is_empty() && a.session.take_teams_page().is_none());
    assert!(!asked.borrow().iter().any(of_the_chats), "{:?}", asked.borrow());
    let _ = std::fs::remove_dir_all(dir);
}

/// File › Options › Webex says who is signed in, and shows no integration to fill in: there is none. An
/// appointment's Webex meeting says that there is no server.
#[test]
fn the_sample_s_webex_has_no_integration_to_register() {
    let (mut a, dir, asked) = with_chats("sample-chats-options");
    let (ctx, mut tex) = (egui::Context::default(), Textures::default());
    a.act(crate::Action::WebexOptions);
    let shown = settled(&ctx, &mut a, &mut tex);
    assert!(has(&shown, "Use Webex messaging") && has(&shown, "Signed in as riley@studio.example"), "{shown:?}");
    for label in ["Client ID", "Client secret", "Redirect URI", "Site"] {
        assert!(!shown.iter().any(|t| t == label), "{label:?} in {shown:?}");
    }
    // Signed out of, the user's own can be typed.
    a.run("webex.signOut", json!({}));
    let shown = settled(&ctx, &mut a, &mut tex);
    assert!(has(&shown, "Client secret") && !has(&shown, "Signed in as") && !a.session.sample_webex(), "{shown:?}");
    assert!(!asked.borrow().iter().any(of_the_chats));
    let _ = std::fs::remove_dir_all(dir);
}
