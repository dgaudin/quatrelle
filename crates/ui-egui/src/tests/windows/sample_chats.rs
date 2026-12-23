// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the sample's Talk and Teams in the window. Each conversation is drawn whole, light and
//! dark, its pictures and polls with it; nothing of them reaches the network, nothing keeps waiting,
//! and what only a server could do has no button. With `QUATRELLE_FRAME_PNG` set to a folder, the
//! two modules are painted there.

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
fn with_chats(name: &str) -> (MailApp, std::path::PathBuf, Rc<RefCell<Vec<Job>>>) {
    let (mut a, dir) = app(name);
    quatrelle_engine::sample::give_chats(&mut a.session);
    let asked = Rc::new(RefCell::new(Vec::new()));
    a.backend = Box::new(Network(asked.clone()));
    a.restore_state(&serde_json::Value::Null);
    (a, dir, asked)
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
    for label in ["Loading…", "Downloading…", "Picture", "Picture not available", "Open in browser", "External"] {
        assert_eq!(times(label), 0, "{label:?} in {chat}: {shown:?}");
    }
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
    assert!(has(&shown, "Teams") && has(&shown, "NC Talk"), "both in the rail: {shown:?}");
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
        for part in ["rooftop-at-dusk.png", "Read by everyone", "The ending, for Thursday", "Which ending do we show", "80%", "You, Zoe Park"] {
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
    }
    let asked = asked.borrow();
    assert!(!asked.iter().any(|j| matches!(j, Job::Talk { .. } | Job::Teams { .. })), "{asked:?}");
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
    a.restore_state(&kept);
    let shown = settled(&ctx, &mut a, &mut tex);
    assert!(has(&shown, "Teams") && has(&shown, "NC Talk") && a.session.sample_teams());
    assert!(!a.session.teams.rows.is_empty() && !a.session.talk_chats.rows.is_empty());
    let _ = std::fs::remove_dir_all(dir);
}
