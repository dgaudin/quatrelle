// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! IMAP folders: the server's folders with their boxes, what's changed sent with OK, and the
//! window closed once the server took it.

use egui::accesskit::{Role, Toggled};
use quatrelle_engine::model::addr::subscriptions::ServerFolder;
use quatrelle_engine::model::{Folder, FolderRole, Job, SyncStatus};

use super::*;
use crate::dialogs::Dialog;

const WINDOW: egui::Vec2 = egui::vec2(1000.0, 800.0);

/// A frame; each checkbox drawn: its name, whether it's ticked, can be, and where it is.
fn frame(ctx: &egui::Context, a: &mut MailApp, events: Vec<Event>, size: egui::Vec2) -> Vec<(String, bool, bool, egui::Pos2)> {
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), events, ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    let nodes = out.platform_output.accesskit_update.expect("AccessKit is on").nodes;
    let boxes = nodes.iter().filter(|(_, n)| matches!(n.role(), Role::CheckBox | Role::Button));
    boxes
        .filter_map(|(_, n)| {
            let b = n.bounds()?;
            #[allow(clippy::cast_possible_truncation)]
            let at = egui::pos2(b.x0 as f32 + 8.0, ((b.y0 + b.y1) / 2.0) as f32);
            Some((n.label().unwrap_or_default().to_string(), n.toggled() == Some(Toggled::True), !n.is_disabled(), at))
        })
        .collect()
}

fn click(ctx: &egui::Context, a: &mut MailApp, name: &str) {
    let at = frame(ctx, a, vec![], WINDOW).into_iter().rfind(|b| b.0 == name).unwrap_or_else(|| panic!("no {name}")).3;
    let press = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    for events in [vec![Event::PointerMoved(at)], vec![press(true)], vec![press(false)], vec![]] {
        frame(ctx, a, events, WINDOW);
    }
}

type Handed = std::rc::Rc<std::cell::RefCell<Vec<Job>>>;

struct Recorder(Handed);

impl crate::Backend for Recorder {
    fn submit(&mut self, job: Job) {
        self.0.borrow_mut().push(job);
    }

    fn poll(&mut self) -> Vec<MailEvent> {
        Vec::new()
    }
}

/// What the server was asked last, by the session or handed over in a frame.
fn asked(a: &mut MailApp, handed: &Handed) -> Option<(u64, Vec<(String, bool)>)> {
    let mut jobs: Vec<Job> = handed.borrow_mut().drain(..).collect();
    jobs.extend(a.session.take_jobs());
    jobs.into_iter().rev().find_map(|j| if let Job::Subscriptions { ask, set, .. } = j { Some((ask, set)) } else { None })
}

fn imap_app(tag: &str) -> (MailApp, std::path::PathBuf, String, Handed) {
    let (mut a, dir) = app(tag);
    let added = a
        .session
        .run("account.add", &json!({"email": "me@example.org", "password": "pw", "imapHost": "imap.example.org", "smtpHost": "smtp.example.org"}));
    let id = added.expect("added")["account"].as_str().expect("its id").to_string();
    let folder =
        |path: &str, role| Folder { account: id.clone(), path: path.into(), delimiter: Some('/'), selectable: true, role, ..Default::default() };
    a.session
        .apply(MailEvent::Folders { account: id.clone(), folders: vec![folder("INBOX", FolderRole::Inbox), folder("Films", FolderRole::Other)] });
    a.session.apply(MailEvent::Status { account: id.clone(), status: SyncStatus::Online { at: 0 } });
    let handed = Handed::default();
    a.backend = Box::new(Recorder(handed.clone()));
    (a, dir, id, handed)
}

#[test]
fn the_boxes_changed_go_with_ok_and_the_window_waits_for_the_server() {
    let (mut a, dir, id, handed) = imap_app("imap-folders");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut acts = Vec::new();
    crate::dialogs::open_subscriptions(&id, &mut acts);
    acts.into_iter().for_each(|x| a.act(x));
    let (first, _) = asked(&mut a, &handed).expect("the server is asked");
    frame(&ctx, &mut a, vec![], WINDOW);
    let f = |path: &str, role, subscribed| ServerFolder { path: path.into(), delimiter: Some('/'), role, subscribed };
    let mut listed =
        vec![f("INBOX", FolderRole::Inbox, false), f("Films", FolderRole::Other, true), f("Projects/Caf&AOk-", FolderRole::Other, false)];
    // Hidden here before.
    a.session.accounts.iter_mut().for_each(|x| x.config.hidden_folders = vec!["Projects/Caf&AOk-".into()]);
    // Thousands of them cost no more: only the rows on screen are drawn.
    listed.extend((0..5000).map(|n| f(&format!("Z{n}"), FolderRole::Other, false)));
    let answer = |ask, done: Vec<(String, bool)>, error: Option<String>| MailEvent::Subscriptions {
        account: id.clone(),
        ask,
        folders: Some(listed.clone()),
        done,
        only: None,
        error,
    };
    a.session.apply(answer(first, vec![], None));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![], WINDOW);
    }
    let boxes = frame(&ctx, &mut a, vec![], WINDOW);
    let of = |name: &str| boxes.iter().rfind(|b| b.0 == name).map(|b| (b.1, b.2));
    assert_eq!(of("Films"), Some((true, true)));
    assert_eq!(of("Inbox"), Some((true, false)), "always shown");
    assert_eq!(of("Projects › Café"), Some((false, true)), "a readable name, by its place");
    assert!(boxes.iter().filter(|b| b.0.starts_with('Z')).count() < 40);

    click(&ctx, &mut a, "Films");
    click(&ctx, &mut a, "Projects › Café");
    assert!(asked(&mut a, &handed).is_none(), "nothing is sent before OK");
    click(&ctx, &mut a, "OK");
    let (second, set) = asked(&mut a, &handed).expect("sent");
    assert_eq!(set, [("Projects/Caf&AOk-".to_string(), true), ("Films".to_string(), false)]);
    assert!(matches!(a.ui.dialog, Some(Dialog::Subscriptions(_))), "still there, waiting");
    // Refused: it stays, with why and the boxes as the server has them.
    a.session.apply(answer(second, vec![], Some("not today".into())));
    frame(&ctx, &mut a, vec![], WINDOW);
    let boxes = frame(&ctx, &mut a, vec![], WINDOW);
    assert!(boxes.iter().any(|b| b.0 == "Films" && b.1));
    click(&ctx, &mut a, "Films");
    click(&ctx, &mut a, "OK");
    let (third, set) = asked(&mut a, &handed).expect("sent again");
    a.session.apply(answer(third, set, None));
    frame(&ctx, &mut a, vec![], WINDOW);
    assert!(a.ui.dialog.is_none() && a.session.subscriptions.is_none(), "taken: closed");
    let _ = std::fs::remove_dir_all(dir);
}

/// In a narrow window and from right to left, it's drawn whole.
#[test]
fn the_window_fits_a_narrow_one() {
    let (mut a, dir, id, handed) = imap_app("imap-folders-narrow");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut acts = Vec::new();
    crate::dialogs::open_subscriptions(&id, &mut acts);
    acts.into_iter().for_each(|x| a.act(x));
    let (ask, _) = asked(&mut a, &handed).expect("asked");
    let long = ServerFolder { path: "A very long name ".repeat(12), delimiter: None, role: FolderRole::Other, subscribed: true };
    a.session.apply(MailEvent::Subscriptions { account: id, ask, folders: Some(vec![long]), done: vec![], only: None, error: None });
    let size = egui::vec2(420.0, 600.0);
    for _ in 0..4 {
        frame(&ctx, &mut a, vec![], size);
    }
    let ok = frame(&ctx, &mut a, vec![], size).into_iter().rfind(|b| b.0 == "OK").expect("OK").3;
    assert!(ok.x > 0.0 && ok.x < size.x && ok.y < size.y, "{ok:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// On a server that subscribes to nothing by itself, every folder is shown: every box says so, one
/// can be unticked to hide it, and the box for the subscribed ones alone says how many it hides.
#[test]
fn a_box_says_whether_its_folder_is_shown_here() {
    let (mut a, dir, id, handed) = imap_app("imap-folders-shown");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut acts = Vec::new();
    crate::dialogs::open_subscriptions(&id, &mut acts);
    acts.into_iter().for_each(|x| a.act(x));
    let (ask, _) = asked(&mut a, &handed).expect("asked");
    let f = |path: &str| ServerFolder { path: path.into(), delimiter: Some('/'), role: FolderRole::Other, subscribed: false };
    let folders = vec![f("Films"), f("Music"), f("Plans")];
    a.session.apply(MailEvent::Subscriptions { account: id, ask, folders: Some(folders), done: vec![], only: None, error: None });
    let ticked = |a: &mut MailApp| {
        frame(&ctx, a, vec![], WINDOW);
        let boxes = frame(&ctx, a, vec![], WINDOW);
        ["Films", "Music", "Plans"].map(|n| boxes.iter().rfind(|b| b.0 == n).is_some_and(|b| b.1))
    };
    let says = |a: &mut MailApp, what: &str| {
        frame_shapes(&ctx, a, vec![], WINDOW).iter().any(|s| matches!(s, egui::Shape::Text(t) if t.galley.text().contains(what)))
    };
    assert_eq!(ticked(&mut a), [true; 3], "shown, though not subscribed to");
    assert!(says(&mut a, "this hides none"), "under the box, before it's ticked");
    click(&ctx, &mut a, "Show only the subscribed folders");
    assert_eq!(ticked(&mut a), [true; 3], "and it doesn't");
    // One of them subscribed to: the others would go, and their boxes say so.
    click(&ctx, &mut a, "Show only the subscribed folders");
    click(&ctx, &mut a, "Films");
    assert_eq!(ticked(&mut a), [false, true, true], "hidden with OK");
    click(&ctx, &mut a, "Films");
    assert_eq!(ticked(&mut a), [true; 3]);
    if let Some(Dialog::Subscriptions(f)) = &mut a.ui.dialog {
        assert!(f.changed.is_empty(), "as before: nothing to send");
    }
    click(&ctx, &mut a, "Films");
    // Its folders aren't listed anew at each frame.
    let before = crate::dialogs::LISTED.with(std::cell::Cell::get);
    (0..20).for_each(|_| drop(frame(&ctx, &mut a, vec![], WINDOW)));
    assert_eq!(crate::dialogs::LISTED.with(std::cell::Cell::get), before);
    click(&ctx, &mut a, "OK");
    let (ask, set) = asked(&mut a, &handed).expect("sent");
    assert_eq!(set, [("Films".to_string(), false)]);
    // The server says Music is subscribed to: the box hides the last one.
    let mut folders = vec![f("Films"), f("Music"), f("Plans")];
    folders[1].subscribed = true;
    let account = a.session.subscriptions.as_ref().expect("open").account.clone();
    let refused = Some("not today".to_string());
    a.session.apply(MailEvent::Subscriptions { account, ask, folders: Some(folders), done: set, only: None, error: refused });
    assert_eq!(ticked(&mut a), [false, true, true]);
    assert!(says(&mut a, "on this computer: 1"));
    click(&ctx, &mut a, "Show only the subscribed folders");
    assert_eq!(ticked(&mut a), [false, true, false]);
    let _ = std::fs::remove_dir_all(dir);
}
