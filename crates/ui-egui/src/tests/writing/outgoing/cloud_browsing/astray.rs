// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What goes astray in the window of the user's Nextcloud, and what it must not come to: a key kept
//! down, a click too many, a Cancel, a letter typed wrong, an answer that comes late or never.

use super::*;
use crate::dialogs::CloudStep;

/// A key pressed and kept down: once, then again as the system repeats it, a frame each. Let go
/// at the end.
fn hold(ctx: &egui::Context, a: &mut MailApp, k: Key, times: usize) {
    let event = |pressed| Event::Key { key: k, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
    for _ in 0..times {
        frame(ctx, a, vec![event(true)]);
        frame(ctx, a, vec![]);
    }
    frame(ctx, a, vec![event(false)]);
}

/// Enter kept down in the search looks for what is typed and goes to the list, no more: no file
/// is picked, nothing is attached. On a folder it opens that one alone; on a file it asks how,
/// and answers neither that nor the link's rights: each takes an Enter of its own.
#[test]
fn enter_kept_down_attaches_nothing_nobody_chose() {
    let (mut a, dir, ctx) = opened("cloud-held");
    // A server that asks for a password: the rights come after the question.
    connected(&mut a, cloud::LinkPolicy { allowed: true, password_asked: true, ..Default::default() });
    answer(&mut a, &Place::Recent, Ok(vec![file("/Pay", "Salaries 2026.ods", 10), file("/", "x.txt", 1)]));
    at(&ctx, &mut a, "Salaries 2026.ods");
    type_text(&ctx, &mut a, "sal");
    hold(&ctx, &mut a, Key::Enter, 8);
    let form = |a: &MailApp| match &a.ui.dialog {
        Some(Dialog::CloudFiles(f)) => (f.step, f.picked.len()),
        _ => panic!("still open"),
    };
    assert_eq!(form(&a), (CloudStep::Browse, 0), "nothing picked");
    assert!(attached(&a).is_empty());
    // Space kept down picks it, and doesn't let it go in turn.
    hold(&ctx, &mut a, Key::Space, 2);
    assert_eq!(form(&a), (CloudStep::Browse, 1));
    hold(&ctx, &mut a, Key::Enter, 8);
    assert_eq!(form(&a).0, CloudStep::Question, "asked how, and not answered");
    hold(&ctx, &mut a, Key::Enter, 8);
    assert_eq!(form(&a).0, CloudStep::Rights, "the rights shown, and not agreed to");
    assert!(attached(&a).is_empty(), "no link yet");
    hold(&ctx, &mut a, Key::Enter, 8);
    assert!(a.ui.dialog.is_none(), "an Enter of its own");
    assert_eq!(attached(&a), ["/Pay/Salaries 2026.ods"]);
    let _ = std::fs::remove_dir_all(dir);
}

/// Enter in a link's note starts a new line there: the link isn't made.
#[test]
fn enter_in_a_links_note_is_a_new_line() {
    let (mut a, dir, ctx) = in_root("cloud-note", vec![file("/", "Plan.pdf", 1)]);
    connected(&mut a, cloud::LinkPolicy { allowed: true, password_asked: true, ..Default::default() });
    click(&ctx, &mut a, "Plan.pdf");
    click(&ctx, &mut a, "Attach 1 file");
    click(&ctx, &mut a, "OK");
    click(&ctx, &mut a, "For those who open the link");
    type_text(&ctx, &mut a, "Page 3");
    press(&ctx, &mut a, Key::Enter);
    let Some(Dialog::CloudFiles(f)) = &a.ui.dialog else { panic!("still open") };
    assert_eq!(f.rights.note, "Page 3\n");
    assert!(attached(&a).is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

/// Cancel and Escape, once asked how the files go or what rights their links have, come back to the
/// files, all those picked still there; only the files' own Cancel, or Escape, closes the window.
/// Past twenty, the window says while they are picked that they go as copies.
#[test]
fn cancelling_how_they_go_keeps_the_files_picked() {
    let entries: Vec<CloudEntry> = (0..21).map(|i| file("/", &format!("f{i:02}.txt"), 1_000)).collect();
    let (mut a, dir, ctx) = in_root("cloud-cancel", entries);
    connected(&mut a, cloud::LinkPolicy { allowed: true, password_asked: true, ..Default::default() });
    let state = |a: &MailApp| match &a.ui.dialog {
        Some(Dialog::CloudFiles(f)) => (f.step, f.picked.len(), f.rights.password.0.is_empty()),
        _ => panic!("still open"),
    };
    let copies = |ctx: &egui::Context, a: &mut MailApp| drawn(ctx, a).into_iter().find(|t| t.contains("as copies only"));
    click(&ctx, &mut a, "f00.txt");
    press(&ctx, &mut a, Key::End);
    press(&ctx, &mut a, Key::ArrowUp);
    let before_last = at(&ctx, &mut a, "f19.txt");
    click_with(&ctx, &mut a, before_last, Modifiers::SHIFT);
    at(&ctx, &mut a, "Attach 20 files");
    assert_eq!(copies(&ctx, &mut a), None);
    click(&ctx, &mut a, "Attach 20 files");
    click(&ctx, &mut a, "OK");
    assert_eq!(state(&a), (CloudStep::Rights, 20, false));
    press(&ctx, &mut a, Key::Escape);
    assert_eq!(state(&a), (CloudStep::Browse, 20, true), "back, the password drawn forgotten");
    // Under the files picked, which take a second row by now.
    press(&ctx, &mut a, Key::End);
    click(&ctx, &mut a, "f20.txt");
    let size = crate::widgets::size_text(21_000);
    assert_eq!(copies(&ctx, &mut a), Some(format!("21 files, {size}, as copies only: a message holds at most 20 links")));
    for back in ["Cancel", "Escape"] {
        click(&ctx, &mut a, "Attach 21 files");
        assert_eq!(state(&a).0, CloudStep::Question);
        at(&ctx, &mut a, "A message holds at most 20 links.");
        if back == "Cancel" {
            click(&ctx, &mut a, "Cancel")
        } else {
            press(&ctx, &mut a, Key::Escape)
        }
        assert_eq!(state(&a), (CloudStep::Browse, 21, true), "{back}");
        at(&ctx, &mut a, "f20.txt");
    }
    press(&ctx, &mut a, Key::Escape);
    assert!(a.ui.dialog.is_none(), "closed");
    assert!(attached(&a).is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

/// Backspace on the list takes off the last letter typed and goes to the search; it goes up only
/// once nothing is typed.
#[test]
fn backspace_on_the_list_corrects_what_is_typed() {
    let (mut a, dir, ctx) = in_root("cloud-backspace", vec![folder_entry("/A", "A folder")]);
    click(&ctx, &mut a, "A folder");
    let inside = Place::Folder("/A".into());
    answer(&mut a, &inside, Ok(vec![file("/A", "Plan.pdf", 1), file("/A", "Plot.pdf", 1)]));
    at(&ctx, &mut a, "Plot.pdf");
    type_text(&ctx, &mut a, "pla");
    press(&ctx, &mut a, Key::ArrowDown);
    hold(&ctx, &mut a, Key::Backspace, 1);
    at(&ctx, &mut a, "Plot.pdf");
    let shown = |a: &MailApp| match &a.ui.dialog {
        Some(Dialog::CloudFiles(f)) => (f.here.of.clone(), f.here.query.clone()),
        _ => panic!("open"),
    };
    assert_eq!(shown(&a), (inside.clone(), "pl".into()));
    type_text(&ctx, &mut a, "o");
    assert_eq!(shown(&a), (inside.clone(), "plo".into()), "the keyboard is in the search");
    // Kept down, it empties the search and stops there.
    press(&ctx, &mut a, Key::ArrowDown);
    hold(&ctx, &mut a, Key::Backspace, 8);
    assert_eq!(shown(&a), (inside, String::new()));
    press(&ctx, &mut a, Key::Backspace);
    assert_eq!(shown(&a).0, root(), "then up");
    let _ = std::fs::remove_dir_all(dir);
}

/// The third click of a fast hand on a file is still for that file: the question its second one
/// opened isn't answered, though its OK is drawn under the pointer.
#[test]
fn a_triple_click_answers_nothing() {
    let entries: Vec<CloudEntry> = (0..30).map(|i| file("/", &format!("f{i:02}.txt"), 1)).collect();
    let (mut a, dir, ctx) = in_root("cloud-triple", entries);
    let first = at(&ctx, &mut a, "f02.txt");
    click_at(&ctx, &mut a, first, 2, SIZE);
    let ok = at(&ctx, &mut a, "OK");
    press(&ctx, &mut a, Key::Escape);
    let cross = named_at(&ctx, &mut a, "Remove f02.txt").unwrap();
    click_at(&ctx, &mut a, cross, 1, SIZE);
    at(&ctx, &mut a, "f05.txt");
    click_at(&ctx, &mut a, ok, 3, SIZE);
    match &a.ui.dialog {
        Some(Dialog::CloudFiles(f)) => assert_eq!((f.step, f.picked.len()), (CloudStep::Question, 1), "asked, not answered"),
        _ => panic!("still open: {:?}", attached(&a)),
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// The window closed before its answers come, then opened again while a search is still on its
/// way: what came is known, and the search is asked for again once that one is answered.
#[test]
fn a_window_closed_early_leaves_nothing_astray() {
    let (mut a, dir, ctx) = in_root("cloud-closed", vec![file("/", "x.txt", 1)]);
    type_text(&ctx, &mut a, "contrat");
    pause(&ctx, &mut a);
    a.ui.dialog = None;
    frame(&ctx, &mut a, vec![]);
    a.act(crate::Action::CloudBrowse);
    type_text(&ctx, &mut a, "plan");
    pause(&ctx, &mut a);
    answer(&mut a, &named("contrat"), Ok(vec![file("/a", "Contrat.pdf", 1)]));
    pause(&ctx, &mut a);
    assert!(!drawn(&ctx, &mut a).contains(&"Contrat.pdf".to_string()), "not what is typed");
    answer(&mut a, &named("plan"), Ok(vec![file("/a", "Plan.pdf", 1)]));
    at(&ctx, &mut a, "Plan.pdf");
    a.ui.dialog = None;
    a.act(crate::Action::CloudBrowse);
    answer(&mut a, &root(), Ok(vec![]));
    frame(&ctx, &mut a, vec![]);
    assert!(attached(&a).is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

/// An answer that never comes: past three minutes what is shown is asked for again, the place as
/// the search.
#[test]
fn an_answer_lost_is_asked_for_again() {
    let (mut a, dir, ctx) = in_root("cloud-lost", vec![file("/", "x.txt", 1)]);
    type_text(&ctx, &mut a, "contrat");
    pause(&ctx, &mut a);
    let (first, _) = waiting(&a).pop().unwrap();
    // The clock is the system's, asked at each frame.
    a.services = Box::new(NullServices(NOW + 200));
    pause(&ctx, &mut a);
    let all = waiting(&a);
    assert!(matches!(&all[..], [(again, of)] if *again > first && *of == named("contrat")), "{all:?}");
    answer(&mut a, &named("contrat"), Ok(vec![file("/a", "Contrat.pdf", 1)]));
    at(&ctx, &mut a, "Contrat.pdf");
    let _ = std::fs::remove_dir_all(dir);
}

/// A server without the list of favorites isn't asked for it at each change it tells of.
#[test]
fn favorites_refused_are_not_asked_for_at_each_change() {
    let (mut a, dir, ctx) = opened("cloud-no-favorites");
    let caps = NextcloudCaps { talk: true, chat: true, links: allowed(), ..NextcloudCaps::default() };
    a.session.apply(MailEvent::NextcloudChecked { account: ACCOUNT.into(), caps: Some(caps), error: None, token_user: None });
    answer(&mut a, &Place::Recent, Ok(vec![]));
    click(&ctx, &mut a, "Favorites");
    answer(&mut a, &Place::Favorites, Err(NextcloudError::Failed(cloud::NO_FAVORITES.into())));
    at(&ctx, &mut a, "This Nextcloud server doesn't offer its list of favorites.");
    let event = quatrelle_engine::model::pim::talk::Event::FilesChanged { account: ACCOUNT.into() };
    a.session.apply(MailEvent::Talk { event });
    let Some(Dialog::CloudFiles(f)) = &mut a.ui.dialog else { panic!("open") };
    f.read_at -= 60;
    pause(&ctx, &mut a);
    assert!(waiting(&a).is_empty());
    click(&ctx, &mut a, "Try again");
    assert_eq!(waiting(&a).len(), 1, "the user's say");
    let _ = std::fs::remove_dir_all(dir);
}

/// Back on a search whose answer is on its way, the list goes where it was only if the user
/// hasn't scrolled it since.
#[test]
fn a_list_scrolled_meanwhile_stays_where_it_was_put() {
    let here: Vec<CloudEntry> = (0..60).map(|i| file("/", &format!("plan {i:02}.txt"), 1)).collect();
    let (mut a, dir, ctx) = in_root("cloud-scrolled", here);
    type_text(&ctx, &mut a, "plan");
    pause(&ctx, &mut a);
    let found: Vec<CloudEntry> = (0..60).map(|i| file("/z", &format!("plan z{i:02}.txt"), 1)).collect();
    answer(&mut a, &named("plan"), Ok(found.clone()));
    let turn = |ctx: &egui::Context, a: &mut MailApp, y: f32| {
        let over = at(ctx, a, "Size") + egui::vec2(-60.0, 120.0);
        frame(ctx, a, vec![Event::PointerMoved(over)]);
        let wheel = Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, y),
            phase: egui::TouchPhase::Move,
            modifiers: Modifiers::NONE,
            source: egui::MouseWheelSource::Wheel,
        };
        frame(ctx, a, vec![wheel]);
        frame(ctx, a, vec![Event::PointerGone]);
        pause(ctx, a);
    };
    turn(&ctx, &mut a, -900.0);
    let scroll = |a: &MailApp| match &a.ui.dialog {
        Some(Dialog::CloudFiles(f)) => f.here.scroll,
        _ => panic!("open"),
    };
    let left = scroll(&a);
    assert!(left > 300.0, "{left}");
    // Another search takes the place of that one's answer; then back.
    let folders = named_at(&ctx, &mut a, "Recent").unwrap();
    click_at(&ctx, &mut a, folders, 1, SIZE);
    answer(&mut a, &Place::Recent, Ok(vec![]));
    type_text(&ctx, &mut a, "other");
    pause(&ctx, &mut a);
    answer(&mut a, &named("other"), Ok(vec![]));
    press_with(&ctx, &mut a, Key::ArrowLeft, Modifiers::ALT);
    pause(&ctx, &mut a);
    turn(&ctx, &mut a, -100.0);
    let put = scroll(&a);
    assert!((put - left).abs() > 40.0, "moved while it is still on its way: {put}, {left}");
    answer(&mut a, &named("plan"), Ok(found));
    pause(&ctx, &mut a);
    assert_eq!(scroll(&a), put, "not taken back");
    let _ = std::fs::remove_dir_all(dir);
}
