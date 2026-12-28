// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: finding a file in the window of the user's Nextcloud. It opens on the recent files,
//! then on what was chosen last; one click opens a folder, Back comes to the same place of the
//! list; a name typed filters what is shown at once, then is looked for in every folder, once
//! the typing stops; files chosen in several places go together; the keyboard does it all; a
//! server without a search says so; and it fits a small window in every language.

use quatrelle_engine::LinkState;
use quatrelle_engine::model::cloud::{self, CloudEntry, Listing, NO_SEARCH, Place};
use quatrelle_engine::model::{NextcloudCaps, NextcloudError};

use super::cloud::{ACCOUNT, allowed, click_with, connected, file, folder_entry, named_at, right_click};
use super::*;
use crate::dialogs::CloudStep;
use crate::tests::writing::markdown::writing;

const SIZE: egui::Vec2 = egui::vec2(1280.0, 800.0);

fn drawn(ctx: &egui::Context, a: &mut MailApp) -> Vec<String> {
    texts(&frame_shapes(ctx, a, vec![], SIZE))
}

fn texts(shapes: &[egui::Shape]) -> Vec<String> {
    let text = |s: &egui::Shape| if let egui::Shape::Text(t) = s { Some(t.galley.text().to_string()) } else { None };
    shapes.iter().filter_map(text).collect()
}

fn at(ctx: &egui::Context, a: &mut MailApp, text: &str) -> egui::Pos2 {
    settled_text_at(ctx, a, text, SIZE).unwrap_or_else(|| panic!("{text:?} is drawn: {:?}", drawn(ctx, a)))
}

fn click(ctx: &egui::Context, a: &mut MailApp, text: &str) {
    let at = at(ctx, a, text);
    click_at(ctx, a, at, 1, SIZE);
}

/// Every place asked for and not answered yet, with its ask.
fn waiting(a: &MailApp) -> Vec<(u64, Place)> {
    a.session.cloud.listings.iter().filter(|(_, l)| l.listing.is_none() && l.error.is_none()).map(|(k, l)| (*k, l.of.clone())).collect()
}

fn answer(a: &mut MailApp, of: &Place, result: Result<Vec<CloudEntry>, NextcloudError>) {
    let (ask, _) = waiting(a).into_iter().rev().find(|(_, o)| o == of).unwrap_or_else(|| panic!("{of:?} is asked for: {:?}", waiting(a)));
    let path = if let Place::Folder(p) = of { p.clone() } else { "/".into() };
    let result = result.map(|entries| Listing { path, entries, more: false });
    a.session.apply(MailEvent::Cloud { event: cloud::Event::Listed { ask, account: ACCOUNT.into(), result } });
}

fn root() -> Place {
    Place::Folder("/".into())
}

fn named(text: &str) -> Place {
    Place::Named(text.into())
}

/// The window open for a message, nothing answered yet.
fn opened(name: &str) -> (MailApp, std::path::PathBuf, egui::Context) {
    let (mut a, dir, ctx) = writing(name);
    connected(&mut a, allowed());
    a.act(crate::Action::CloudBrowse);
    (a, dir, ctx)
}

/// The window open on the folders, the root holding `entries`.
fn in_root(name: &str, entries: Vec<CloudEntry>) -> (MailApp, std::path::PathBuf, egui::Context) {
    let (mut a, dir, ctx) = writing(name);
    connected(&mut a, allowed());
    a.run("cloud.view", json!({"view": "files"}));
    a.act(crate::Action::CloudBrowse);
    answer(&mut a, &root(), Ok(entries));
    (a, dir, ctx)
}

/// A second and a half of frames, sixty a second: longer than the pause a search waits for.
fn pause(ctx: &egui::Context, a: &mut MailApp) {
    for _ in 0..90 {
        frame(ctx, a, vec![]);
    }
}

/// Typed where the keyboard is (the window just open has taken it).
fn type_text(ctx: &egui::Context, a: &mut MailApp, text: &str) {
    frame(ctx, a, vec![]);
    frame(ctx, a, vec![Event::Text(text.into())]);
    frame(ctx, a, vec![]);
}

fn press(ctx: &egui::Context, a: &mut MailApp, k: Key) {
    press_with(ctx, a, k, Modifiers::NONE);
}

fn press_with(ctx: &egui::Context, a: &mut MailApp, k: Key, mods: Modifiers) {
    let event = |pressed| Event::Key { key: k, physical_key: None, pressed, repeat: false, modifiers: mods };
    frame(ctx, a, vec![event(true)]);
    frame(ctx, a, vec![event(false)]);
}

/// The paths of the links made for the message, once attached.
fn attached(a: &MailApp) -> Vec<String> {
    a.session.compose.as_ref().map(|c| c.links.iter().map(|l| l.path.clone()).collect()).unwrap_or_default()
}

/// The first time, the recent files, newest first, each with its folder; then the view chosen
/// last. The favorites hold folders, and a click goes into one.
#[test]
fn it_opens_on_the_recent_files_then_on_the_last_view() {
    let (mut a, dir, ctx) = opened("cloud-views");
    assert_eq!(waiting(&a).last().map(|(_, of)| of.clone()), Some(Place::Recent), "asked for as it opens");
    let new = CloudEntry { modified: Some(NOW - 60), ..file("/Clients/Studio", "New.odt", 10) };
    let old = CloudEntry { modified: Some(NOW - 9 * 86_400), ..file("/Notes", "Old.txt", 10) };
    answer(&mut a, &Place::Recent, Ok(vec![new, old]));
    let (top, below) = (at(&ctx, &mut a, "New.odt"), at(&ctx, &mut a, "Old.txt"));
    assert!(top.y < below.y, "newest first");
    assert!(settled_text_at(&ctx, &mut a, "Clients › Studio", SIZE).is_some_and(|p| p.y > top.y && p.y < below.y), "its folder under its name");
    // The favorites, folders among them.
    click(&ctx, &mut a, "Favorites");
    let star = |e: CloudEntry| CloudEntry { favorite: true, ..e };
    answer(&mut a, &Place::Favorites, Ok(vec![star(folder_entry("/Clients/Studio", "Studio")), star(file("/", "Budget.ods", 10))]));
    click(&ctx, &mut a, "Studio");
    answer(&mut a, &Place::Folder("/Clients/Studio".into()), Ok(vec![file("/Clients/Studio", "Inside.pdf", 10)]));
    at(&ctx, &mut a, "Inside.pdf");
    // Closed, it opens next time on the way in last chosen: the folders on the one last seen.
    let reopened = |ctx: &egui::Context, a: &mut MailApp| {
        press(ctx, a, Key::Escape);
        assert!(a.ui.dialog.is_none());
        a.act(crate::Action::CloudBrowse);
        waiting(a).last().map(|(_, of)| of.clone())
    };
    assert_eq!(reopened(&ctx, &mut a), Some(Place::Favorites));
    // (Not the words under a file that is in none of the folders.)
    let folders = named_at(&ctx, &mut a, "All files").expect("the way to the folders");
    click_at(&ctx, &mut a, folders, 1, SIZE);
    assert_eq!(reopened(&ctx, &mut a), Some(Place::Folder("/Clients/Studio".into())));
    click(&ctx, &mut a, "Recent");
    assert_eq!(reopened(&ctx, &mut a), Some(Place::Recent));
    let _ = std::fs::remove_dir_all(dir);
}

/// One click opens a folder, and only that one even double-clicked; Back (the arrow, Alt+Left)
/// comes back with the list scrolled where it was.
#[test]
fn one_click_opens_a_folder_and_back_keeps_the_place() {
    let entries: Vec<CloudEntry> = (0..80).map(|i| folder_entry(&format!("/F{i:02}"), &format!("F{i:02}"))).collect();
    let (mut a, dir, ctx) = in_root("cloud-back", entries.clone());
    let over = at(&ctx, &mut a, "F05");
    frame(&ctx, &mut a, vec![Event::PointerMoved(over)]);
    let turn = |y| Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, y),
        phase: egui::TouchPhase::Move,
        modifiers: Modifiers::NONE,
        source: egui::MouseWheelSource::Wheel,
    };
    for _ in 0..4 {
        frame(&ctx, &mut a, vec![turn(-240.0)]);
    }
    frame(&ctx, &mut a, vec![Event::PointerGone]);
    pause(&ctx, &mut a);
    let shown: Vec<String> = drawn(&ctx, &mut a).into_iter().filter(|t| t.len() == 3 && t.starts_with('F')).collect();
    let target = shown.get(shown.len() / 2).cloned().unwrap();
    assert!(target.as_str() > "F20", "scrolled: {shown:?}");
    let was = at(&ctx, &mut a, &target);
    click_at(&ctx, &mut a, was, 2, SIZE);
    let inside = Place::Folder(format!("/{target}"));
    assert!(waiting(&a).iter().any(|(_, of)| *of == inside), "opened by the first click");
    // Listed under the pointer before the second click of a slow double-click.
    let sub: Vec<CloudEntry> = (0..30).map(|i| folder_entry(&format!("/{target}/S{i:02}"), &format!("S{i:02}"))).collect();
    answer(&mut a, &inside, Ok(sub));
    frame(&ctx, &mut a, vec![]);
    at(&ctx, &mut a, "S01");
    assert_eq!(a.session.prefs.cloud_folders.get(ACCOUNT), Some(&format!("/{target}")), "that one, not one inside it");
    press_with(&ctx, &mut a, Key::ArrowLeft, Modifiers::ALT);
    assert!(settled_text_at(&ctx, &mut a, &target, SIZE).is_some_and(|p| (p.y - was.y).abs() < 1.0), "the same place of the list");
    // It was read again meanwhile, the list staying: then the arrow, from the next folder.
    answer(&mut a, &root(), Ok(entries));
    click(&ctx, &mut a, &target);
    answer(&mut a, &inside, Ok(vec![file(&format!("/{target}"), "only.txt", 1)]));
    at(&ctx, &mut a, "only.txt");
    let back = named_at(&ctx, &mut a, "Back").expect("the arrow is named");
    click_at(&ctx, &mut a, back, 1, SIZE);
    assert!(settled_text_at(&ctx, &mut a, &target, SIZE).is_some_and(|p| (p.y - was.y).abs() < 1.0));
    let _ = std::fs::remove_dir_all(dir);
}

/// The second click of a double-click never falls on what the first one opened, already known.
#[test]
fn a_double_click_opens_one_folder() {
    let (mut a, dir, ctx) = in_root("cloud-double", vec![folder_entry("/A", "A folder")]);
    click(&ctx, &mut a, "A folder");
    let inside = Place::Folder("/A".into());
    answer(&mut a, &inside, Ok(vec![folder_entry("/A/B", "B folder")]));
    at(&ctx, &mut a, "B folder");
    press_with(&ctx, &mut a, Key::ArrowLeft, Modifiers::ALT);
    answer(&mut a, &root(), Ok(vec![folder_entry("/A", "A folder")]));
    // Its list is known: it shows at once, under the pointer.
    let folder = at(&ctx, &mut a, "A folder");
    click_at(&ctx, &mut a, folder, 2, SIZE);
    at(&ctx, &mut a, "B folder");
    assert_eq!(a.session.prefs.cloud_folders.get(ACCOUNT).map(String::as_str), Some("/A"));
    let _ = std::fs::remove_dir_all(dir);
}

/// What is typed filters what is shown at once (neither case nor accents count), then every
/// folder is looked in: what is found elsewhere comes under, each with its folder; one click
/// goes to it.
#[test]
fn a_name_typed_is_found_wherever_it_is() {
    let entries = vec![file("/", "Été.pdf", 10), file("/", "Contrat été.odt", 10), file("/", "Budget.ods", 10)];
    let (mut a, dir, ctx) = in_root("cloud-find", entries);
    at(&ctx, &mut a, "Budget.ods");
    // The keyboard is in the search as the window opens.
    type_text(&ctx, &mut a, "ete");
    let now = drawn(&ctx, &mut a);
    assert!(!now.contains(&"Budget.ods".to_string()), "filtered at once: {now:?}");
    assert!(now.contains(&"Été.pdf".to_string()) && now.contains(&"Contrat été.odt".to_string()), "{now:?}");
    assert!(waiting(&a).is_empty(), "nothing asked while typing");
    pause(&ctx, &mut a);
    assert_eq!(waiting(&a).iter().map(|(_, of)| of.clone()).collect::<Vec<_>>(), [named("ete")]);
    assert!(drawn(&ctx, &mut a).iter().any(|t| t.starts_with("Searching")), "said while it is on its way");
    let deep = file("/Clients/Studio/2026", "Plan d'été.pdf", 10);
    answer(&mut a, &named("ete"), Ok(vec![file("/", "Été.pdf", 10), deep, folder_entry("/Archives/Été 2025", "Été 2025")]));
    let elsewhere = at(&ctx, &mut a, "Elsewhere on Nextcloud");
    let (here, there) = (at(&ctx, &mut a, "Été.pdf"), at(&ctx, &mut a, "Plan d'été.pdf"));
    assert!(here.y < elsewhere.y && elsewhere.y < there.y, "what's here first");
    assert_eq!(drawn(&ctx, &mut a).iter().filter(|t| *t == "Été.pdf").count(), 1, "once");
    let folder = at(&ctx, &mut a, "Clients › Studio › 2026");
    assert!(folder.y > there.y && folder.y < there.y + 30.0, "its folder under its name");
    // The letters found stand out.
    let shapes = frame_shapes(&ctx, &mut a, vec![], SIZE);
    let bold = shapes.iter().any(|s| matches!(s, egui::Shape::Text(t) if t.galley.text() == "Plan d'été.pdf" && t.galley.job.sections.len() > 1));
    assert!(bold, "the letters found are in bold");
    // Its folder, on the file.
    right_click(&ctx, &mut a, there);
    click(&ctx, &mut a, "Show its folder");
    let inside = Place::Folder("/Clients/Studio/2026".into());
    answer(&mut a, &inside, Ok(vec![file("/Clients/Studio/2026", "Plan d'été.pdf", 10), file("/Clients/Studio/2026", "Autre.pdf", 10)]));
    at(&ctx, &mut a, "Autre.pdf");
    // Back: the search as it was.
    press_with(&ctx, &mut a, Key::ArrowLeft, Modifiers::ALT);
    at(&ctx, &mut a, "Elsewhere on Nextcloud");
    at(&ctx, &mut a, "Plan d'été.pdf");
    // Escape empties the search, then closes the window.
    press(&ctx, &mut a, Key::Escape);
    assert!(a.ui.dialog.is_some(), "still open");
    at(&ctx, &mut a, "Budget.ods");
    press(&ctx, &mut a, Key::Escape);
    assert!(a.ui.dialog.is_none(), "closed");
    let _ = std::fs::remove_dir_all(dir);
}

/// "contrat" typed a letter at a time asks once, twice when the typing stopped on the way; an
/// answer to what isn't typed any more never shows.
#[test]
fn typing_a_letter_at_a_time_asks_once() {
    let (mut a, dir, ctx) = in_root("cloud-letters", vec![file("/", "x.txt", 1)]);
    let mut asked: std::collections::BTreeSet<u64> = Default::default();
    let mut note = |a: &MailApp| asked.extend(waiting(a).into_iter().map(|(k, _)| k));
    for (i, letter) in ["c", "o", "n", "t", "r", "a", "t"].into_iter().enumerate() {
        type_text(&ctx, &mut a, letter);
        for _ in 0..8 {
            frame(&ctx, &mut a, vec![]);
            note(&a);
        }
        // The hand stops after "con".
        if i == 2 {
            pause(&ctx, &mut a);
            note(&a);
            assert_eq!(waiting(&a).last().map(|(_, of)| of.clone()), Some(named("con")));
        }
    }
    pause(&ctx, &mut a);
    note(&a);
    assert_eq!(waiting(&a).iter().map(|(_, of)| of.clone()).collect::<Vec<_>>(), [named("con"), named("contrat")], "the last one waits its turn");
    answer(&mut a, &named("contrat"), Ok(vec![file("/a", "Contrat.pdf", 1)]));
    // The first answers after it.
    answer(&mut a, &named("con"), Ok(vec![file("/b", "Conseil.pdf", 1), file("/b", "Contrat.old", 1)]));
    pause(&ctx, &mut a);
    note(&a);
    let now = drawn(&ctx, &mut a);
    assert!(
        now.contains(&"Contrat.pdf".to_string()) && !now.contains(&"Conseil.pdf".to_string()) && !now.contains(&"Contrat.old".to_string()),
        "{now:?}"
    );
    assert_eq!(asked.len(), 2, "two searches, not seven");
    let _ = std::fs::remove_dir_all(dir);
}

/// Files chosen in two folders stay chosen as the folder changes, are listed under the list, and
/// go together; one can be taken back.
#[test]
fn files_chosen_in_two_folders_go_together() {
    let (mut a, dir, ctx) = in_root("cloud-two", vec![folder_entry("/A", "A folder"), file("/", "one.pdf", 1_000), file("/", "two.pdf", 2_000)]);
    click(&ctx, &mut a, "one.pdf");
    click(&ctx, &mut a, "two.pdf");
    at(&ctx, &mut a, "Attach 2 files");
    click(&ctx, &mut a, "A folder");
    answer(&mut a, &Place::Folder("/A".into()), Ok(vec![file("/A", "three.pdf", 4_000)]));
    click(&ctx, &mut a, "three.pdf");
    at(&ctx, &mut a, "Attach 3 files");
    let now = drawn(&ctx, &mut a);
    assert!(now.iter().any(|t| t.starts_with("3 files")), "how many, how big: {now:?}");
    assert!(now.contains(&"one.pdf".to_string()) && now.contains(&"two.pdf".to_string()), "still named: {now:?}");
    let x = named_at(&ctx, &mut a, "Remove two.pdf").expect("each has its cross");
    click_at(&ctx, &mut a, x, 1, SIZE);
    click(&ctx, &mut a, "Attach 2 files");
    click(&ctx, &mut a, "OK");
    assert!(a.ui.dialog.is_none(), "closed");
    assert_eq!(attached(&a), ["/one.pdf", "/A/three.pdf"]);
    let links = &a.session.compose.as_ref().unwrap().links;
    assert_eq!(links.iter().map(|l| l.size).collect::<Vec<_>>(), [Some(1_000), Some(4_000)]);
    assert!(links.iter().all(|l| l.state == LinkState::Making));
    let _ = std::fs::remove_dir_all(dir);
}

/// A click chooses a file and another lets it go; Shift takes those between, never a folder; a
/// double-click attaches.
#[test]
fn a_click_chooses_and_a_double_click_attaches() {
    let entries = vec![folder_entry("/D", "Drawings"), file("/", "a.pdf", 1), file("/", "b.pdf", 1), file("/", "c.pdf", 1)];
    let (mut a, dir, ctx) = in_root("cloud-choose", entries);
    click(&ctx, &mut a, "a.pdf");
    at(&ctx, &mut a, "Attach 1 file");
    let row = at(&ctx, &mut a, "a.pdf");
    let list = egui::pos2(at(&ctx, &mut a, "c.pdf").x, row.y.min(at(&ctx, &mut a, "b.pdf").y - 20.0));
    click_at(&ctx, &mut a, list, 1, SIZE);
    assert!(!drawn(&ctx, &mut a).contains(&"Attach 1 file".to_string()), "let go");
    click_at(&ctx, &mut a, list, 1, SIZE);
    let last = at(&ctx, &mut a, "c.pdf");
    click_with(&ctx, &mut a, last, Modifiers::SHIFT);
    at(&ctx, &mut a, "Attach 3 files");
    let middle = named_at(&ctx, &mut a, "Remove b.pdf").unwrap();
    click_at(&ctx, &mut a, middle, 1, SIZE);
    let last = named_at(&ctx, &mut a, "Remove c.pdf").unwrap();
    click_at(&ctx, &mut a, last, 1, SIZE);
    let file = at(&ctx, &mut a, "b.pdf");
    click_at(&ctx, &mut a, file, 2, SIZE);
    click(&ctx, &mut a, "OK");
    assert_eq!(attached(&a), ["/a.pdf", "/b.pdf"], "with what was chosen");
    let _ = std::fs::remove_dir_all(dir);
}

/// The recent files are read again when files change, but not at every change: each looks
/// through all of the user's files.
#[test]
fn the_recent_files_rest_between_two_readings() {
    let (mut a, dir, ctx) = opened("cloud-rest");
    let caps = NextcloudCaps { talk: true, chat: true, links: allowed(), ..NextcloudCaps::default() };
    a.session.apply(MailEvent::NextcloudChecked { account: ACCOUNT.into(), caps: Some(caps), error: None, token_user: None });
    answer(&mut a, &Place::Recent, Ok(vec![file("/", "one.txt", 1)]));
    frame(&ctx, &mut a, vec![]);
    let event = quatrelle_engine::model::pim::talk::Event::FilesChanged { account: ACCOUNT.into() };
    a.session.apply(MailEvent::Talk { event });
    assert_eq!(a.session.cloud_changes(ACCOUNT), 1);
    pause(&ctx, &mut a);
    assert!(waiting(&a).is_empty(), "not at once");
    let Some(Dialog::CloudFiles(f)) = &mut a.ui.dialog else { panic!("open") };
    f.read_at -= 60;
    pause(&ctx, &mut a);
    assert_eq!(waiting(&a).len(), 1, "a while after");
    let _ = std::fs::remove_dir_all(dir);
}

/// A server that can't look for files: said, the recent files aren't offered, and what is typed
/// still filters the folder.
#[test]
fn without_a_search_the_folders_still_filter() {
    let (mut a, dir, ctx) = opened("cloud-no-search");
    answer(&mut a, &Place::Recent, Err(NextcloudError::Failed(NO_SEARCH.into())));
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![]);
    answer(&mut a, &root(), Ok(vec![file("/", "Contrat.pdf", 1), file("/", "Budget.ods", 1)]));
    at(&ctx, &mut a, "Budget.ods");
    type_text(&ctx, &mut a, "contrat");
    pause(&ctx, &mut a);
    let now = drawn(&ctx, &mut a);
    assert!(now.contains(&"Contrat.pdf".to_string()) && !now.contains(&"Budget.ods".to_string()), "{now:?}");
    let said = "This Nextcloud server doesn't offer a search: only the files shown here are filtered.";
    assert!(now.iter().any(|t| t == said), "{now:?}");
    assert!(waiting(&a).is_empty(), "never asked again");
    click(&ctx, &mut a, "Recent");
    assert!(waiting(&a).is_empty(), "greyed");
    let _ = std::fs::remove_dir_all(dir);
}

/// Nothing by that name, a search that failed, one letter only, and more than is shown: said.
#[test]
fn what_a_search_came_to_is_said() {
    let (mut a, dir, ctx) = in_root("cloud-said", vec![file("/", "x.txt", 1)]);
    type_text(&ctx, &mut a, "z");
    pause(&ctx, &mut a);
    assert!(waiting(&a).is_empty(), "one letter is in nearly every name");
    at(&ctx, &mut a, "Type one more letter to look in every folder.");
    type_text(&ctx, &mut a, "z");
    pause(&ctx, &mut a);
    answer(&mut a, &named("zz"), Ok(vec![]));
    at(&ctx, &mut a, "No file has this name on Nextcloud.");
    type_text(&ctx, &mut a, "y");
    pause(&ctx, &mut a);
    answer(&mut a, &named("zzy"), Err(NextcloudError::Network("cut".into())));
    click(&ctx, &mut a, "Try again");
    let (ask, _) = waiting(&a).last().cloned().unwrap();
    let entries = (0..200).map(|i| file("/a", &format!("zzy{i}.txt"), 1)).collect();
    let result = Ok(Listing { path: "/".into(), entries, more: true });
    a.session.apply(MailEvent::Cloud { event: cloud::Event::Listed { ask, account: ACCOUNT.into(), result } });
    let said = "Only the first 200 files found are shown: type more of the name.";
    at(&ctx, &mut a, said);
    let _ = std::fs::remove_dir_all(dir);
}

/// The keyboard alone: typed, gone down to, chosen with Space, attached with Enter; Backspace
/// goes up when nothing is typed, Ctrl+F comes back to the search.
#[test]
fn the_keyboard_alone_finds_and_attaches() {
    let (mut a, dir, ctx) = opened("cloud-keys");
    answer(&mut a, &Place::Recent, Ok(vec![]));
    pause(&ctx, &mut a);
    type_text(&ctx, &mut a, "plan");
    // Enter doesn't wait for the pause.
    press(&ctx, &mut a, Key::Enter);
    frame(&ctx, &mut a, vec![]);
    let found = vec![folder_entry("/Plans", "Plans"), file("/Plans", "Plan A.pdf", 1), file("/Plans", "Plan B.pdf", 1)];
    answer(&mut a, &named("plan"), Ok(found));
    at(&ctx, &mut a, "Plan B.pdf");
    assert!(attached(&a).is_empty() && a.ui.dialog.is_some());
    press(&ctx, &mut a, Key::ArrowDown);
    press(&ctx, &mut a, Key::ArrowDown);
    press(&ctx, &mut a, Key::Space);
    at(&ctx, &mut a, "Attach 1 file");
    // Enter on a folder goes in, with what was chosen kept.
    press(&ctx, &mut a, Key::ArrowUp);
    press(&ctx, &mut a, Key::Enter);
    let plans = Place::Folder("/Plans".into());
    answer(&mut a, &plans, Ok(vec![file("/Plans", "Plan C.pdf", 1)]));
    at(&ctx, &mut a, "Plan C.pdf");
    press(&ctx, &mut a, Key::Backspace);
    answer(&mut a, &root(), Ok(vec![folder_entry("/Plans", "Plans"), file("/", "Zebra.pdf", 1)]));
    at(&ctx, &mut a, "Zebra.pdf");
    press_with(&ctx, &mut a, Key::F, Modifiers::COMMAND);
    type_text(&ctx, &mut a, "zeb");
    let now = drawn(&ctx, &mut a);
    assert!(now.contains(&"Zebra.pdf".to_string()) && !now.contains(&"Plans".to_string()), "typed in the search: {now:?}");
    press(&ctx, &mut a, Key::ArrowDown);
    press(&ctx, &mut a, Key::Space);
    press(&ctx, &mut a, Key::Enter);
    click(&ctx, &mut a, "OK");
    assert_eq!(attached(&a), ["/Plans/Plan A.pdf", "/Zebra.pdf"]);
    let _ = std::fs::remove_dir_all(dir);
}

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

/// The columns sort, folders first; the path shows both its ends however deep, each part a way.
#[test]
fn columns_sort_and_the_path_keeps_its_ends() {
    let day = |n: i64, e: CloudEntry| CloudEntry { modified: Some(NOW - n * 86_400), ..e };
    let entries = vec![day(1, file("/", "b.txt", 10)), day(2, file("/", "a.txt", 30)), day(3, file("/", "c.txt", 20)), folder_entry("/Z", "Zoo")];
    let (mut a, dir, ctx) = in_root("cloud-sort", entries);
    let order = |ctx: &egui::Context, a: &mut MailApp| {
        let mut rows: Vec<(f32, &str)> = ["Zoo", "a.txt", "b.txt", "c.txt"].into_iter().map(|n| (at(ctx, a, n).y, n)).collect();
        rows.sort_by(|x, y| x.0.total_cmp(&y.0));
        rows.into_iter().map(|(_, n)| n).collect::<Vec<_>>()
    };
    assert_eq!(order(&ctx, &mut a), ["Zoo", "a.txt", "b.txt", "c.txt"]);
    click(&ctx, &mut a, "Name");
    assert_eq!(order(&ctx, &mut a), ["Zoo", "c.txt", "b.txt", "a.txt"], "the other way");
    click(&ctx, &mut a, "Modified");
    assert_eq!(order(&ctx, &mut a), ["Zoo", "b.txt", "a.txt", "c.txt"], "newest first");
    click(&ctx, &mut a, "Size");
    assert_eq!(order(&ctx, &mut a), ["Zoo", "a.txt", "c.txt", "b.txt"], "biggest first");
    // Eight folders with long names.
    let names: Vec<String> = (1..=8).map(|i| format!("{i} A folder with quite a long name")).collect();
    let deep = format!("/{}", names.join("/"));
    a.run("cloud.folder", json!({"account": ACCOUNT, "path": deep}));
    a.ui.dialog = None;
    a.act(crate::Action::CloudBrowse);
    answer(&mut a, &Place::Folder(deep), Ok(vec![]));
    let y = at(&ctx, &mut a, "…").y;
    let on_path: Vec<String> = {
        let shapes = frame_shapes(&ctx, &mut a, vec![], SIZE);
        let on = |t: &egui::epaint::TextShape| (t.pos.y + t.galley.rect.center().y - y).abs() < 6.0;
        shapes.iter().filter_map(|s| if let egui::Shape::Text(t) = s { on(t).then(|| t.galley.text().to_string()) } else { None }).collect()
    };
    assert!(on_path.contains(&"All files".to_string()) && on_path.contains(&names[7]), "both ends: {on_path:?}");
    assert!(!on_path.contains(&names[2]), "cut in the middle: {on_path:?}");
    click(&ctx, &mut a, &names[6]);
    assert_eq!(waiting(&a).last().map(|(_, of)| of.clone()), Some(Place::Folder(format!("/{}", names[..7].join("/")))));
    // What is left out is in the menu.
    click(&ctx, &mut a, "…");
    click(&ctx, &mut a, &names[2]);
    assert_eq!(waiting(&a).last().map(|(_, of)| of.clone()), Some(Place::Folder(format!("/{}", names[..3].join("/")))));
    // A path as long as one can be: the end of it in sight, and nothing but it measured.
    let endless = format!("/{}", vec!["d"; 2_000].join("/"));
    a.run("cloud.folder", json!({"account": ACCOUNT, "path": endless}));
    a.ui.dialog = None;
    a.act(crate::Action::CloudBrowse);
    answer(&mut a, &Place::Folder(endless.clone()), Ok(vec![file(&endless, "deep.txt", 1)]));
    at(&ctx, &mut a, "deep.txt");
    let parts = drawn(&ctx, &mut a).iter().filter(|t| *t == "d").count();
    assert!((4..=16).contains(&parts), "{parts} parts");
    let _ = std::fs::remove_dir_all(dir);
}

/// Another account's Nextcloud: the files chosen on the first aren't let go without a word.
#[test]
fn another_account_asks_before_the_files_chosen_go() {
    let (mut a, dir, ctx) = in_root("cloud-accounts", vec![file("/", "one.pdf", 1)]);
    let second =
        a.session.run("account.add", &json!({"email": "second@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    a.session.run("nextcloud.settings", &json!({"account": second, "server": "https://cloud.studio.example"})).unwrap();
    let server = a.session.account(&second).unwrap().config.nextcloud.clone().unwrap();
    a.session.apply(MailEvent::NextcloudSignedIn { account: second.clone(), server, user: Some("ben".into()), error: None });
    let caps = Some(NextcloudCaps { links: allowed(), ..NextcloudCaps::default() });
    a.session.apply(MailEvent::NextcloudChecked { account: second.clone(), caps, error: None, token_user: None });
    a.ui.dialog = None;
    a.act(crate::Action::CloudBrowse);
    answer(&mut a, &root(), Ok(vec![file("/", "one.pdf", 1)]));
    click(&ctx, &mut a, "one.pdf");
    let mail = a.session.account(ACCOUNT).unwrap().config.email.clone();
    click(&ctx, &mut a, &mail);
    click(&ctx, &mut a, "second@studio.example");
    at(&ctx, &mut a, "Attach 1 file");
    click(&ctx, &mut a, "Change account");
    assert!(!drawn(&ctx, &mut a).contains(&"Attach 1 file".to_string()), "let go, once said");
    assert!(a.session.cloud.listings.values().any(|l| l.account == second), "the other account's files asked for");
    let _ = std::fs::remove_dir_all(dir);
}

/// A name and a folder a server gives are drawn on one line, without direction controls, among
/// what is found as elsewhere.
#[test]
fn what_is_found_is_drawn_safely() {
    let (mut a, dir, ctx) = in_root("cloud-hostile-find", vec![]);
    type_text(&ctx, &mut a, "exe");
    pause(&ctx, &mut a);
    let evil = "a\u{202E}fdp.exe".to_string();
    let path = format!("/in\u{202E}voice\u{2066}s/{evil}");
    let long = file("/", &format!("{}.exe", "x".repeat(240)), 1);
    answer(&mut a, &named("exe"), Ok(vec![CloudEntry { path, name: evil, ..long.clone() }, long]));
    let shapes = frame_shapes(&ctx, &mut a, vec![], SIZE);
    let all = texts(&shapes);
    assert!(!all.iter().any(|t| t.contains(['\u{202E}', '\u{2066}'])), "{all:?}");
    assert!(all.contains(&"afdp.exe".to_string()) && all.contains(&"invoices".to_string()), "{all:?}");
    for s in &shapes {
        if let egui::Shape::Text(t) = s
            && t.galley.text().starts_with("xxxx")
        {
            assert!(t.galley.rows.len() == 1 && t.galley.size().x < 700.0, "one line, cut to its column");
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// The window in a small one, in every language: nothing past its edges, nothing over another.
#[test]
fn it_fits_a_small_window_in_every_language() {
    let (mut a, dir, ctx) = in_root("cloud-fits", vec![folder_entry("/A", "A folder"), file("/", "Contrat.pdf", 12_345_678)]);
    click(&ctx, &mut a, "Contrat.pdf");
    type_text(&ctx, &mut a, "contrat");
    pause(&ctx, &mut a);
    answer(&mut a, &named("contrat"), Ok(vec![file("/Clients/Studio", "Contrat de location.pdf", 12_345_678)]));
    // Nothing under the pointer says more of itself over the rest.
    frame(&ctx, &mut a, vec![Event::PointerGone]);
    for lang in crate::i18n::Lang::all() {
        a.ui.language = lang.code().into();
        for size in [egui::vec2(1024.0, 700.0), egui::vec2(720.0, 560.0), egui::vec2(520.0, 480.0)] {
            for _ in 0..4 {
                frame_sized(&ctx, &mut a, vec![], size);
            }
            let shapes = frame_shapes(&ctx, &mut a, vec![], size);
            // The dialog is drawn last: what follows its title.
            let title = shapes.iter().rposition(|s| matches!(s, egui::Shape::Text(t) if t.galley.text() == tl!("Attach from Nextcloud")));
            let window = egui::Rect::from_min_size(egui::Pos2::ZERO, size).shrink(8.0);
            let mut placed: Vec<(egui::Rect, String)> = Vec::new();
            for s in shapes.iter().skip(title.unwrap_or_else(|| panic!("{}: drawn", lang.code()))) {
                let egui::Shape::Text(t) = s else { continue };
                let (r, text) = (t.galley.rect.translate(t.pos.to_vec2()), t.galley.text().to_string());
                if text.trim().is_empty() {
                    continue;
                }
                assert!(window.contains_rect(r), "{} at {size:?}: {text:?} at {r:?} is past the edge", lang.code());
                let over = placed.iter().find(|(o, _)| o.shrink(2.0).intersects(r.shrink(2.0)));
                assert!(over.is_none(), "{} at {size:?}: {text:?} is drawn over {over:?}", lang.code());
                placed.push((r, text));
            }
        }
    }
    crate::i18n::set_current(crate::i18n::Lang::EN);
    let _ = std::fs::remove_dir_all(dir);
}
