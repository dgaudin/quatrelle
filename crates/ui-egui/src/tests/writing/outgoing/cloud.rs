// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: files of the user's own Nextcloud attached from Attach File: the menu offers
//! Nextcloud only once an account is signed in to one; the window lists a folder and enters
//! another; files picked go as links (one command for the selection), as copies when the server
//! allows no link, through the link's rights first when the server requires a password; a
//! hostile file name is drawn on one line, without its bidi controls.

use quatrelle_engine::model::NextcloudCaps;
use quatrelle_engine::model::cloud::{self, CloudEntry, LinkPolicy, Listing};

use super::*;
use crate::dialogs::CloudStep;
use crate::tests::writing::markdown::writing;

const SERVER: &str = "https://cloud.example.org";
const ACCOUNT: &str = quatrelle_engine::sample::SAMPLE_ACCOUNT;
const SIZE: egui::Vec2 = egui::vec2(1280.0, 800.0);

/// The sample account signed in to its Nextcloud, whose links follow `policy`.
fn connected(a: &mut MailApp, policy: LinkPolicy) {
    a.session.run("nextcloud.settings", &json!({"account": ACCOUNT, "server": SERVER})).unwrap();
    let server = a.session.account(ACCOUNT).unwrap().config.nextcloud.clone().unwrap();
    a.session.apply(MailEvent::NextcloudSignedIn { account: ACCOUNT.into(), server, user: Some("ana".into()), error: None });
    a.session.apply(MailEvent::NextcloudChecked {
        account: ACCOUNT.into(),
        caps: Some(NextcloudCaps { links: policy, ..NextcloudCaps::default() }),
        error: None,
    });
    a.session.take_jobs();
}

fn allowed() -> LinkPolicy {
    LinkPolicy { allowed: true, ..LinkPolicy::default() }
}

fn file(folder: &str, name: &str, size: u64) -> CloudEntry {
    let path = if folder == "/" { format!("/{name}") } else { format!("{folder}/{name}") };
    CloudEntry { path, name: name.into(), size: Some(size), modified: Some(NOW - 86_400), shareable: true, writable: true, ..CloudEntry::default() }
}

fn folder_entry(path: &str, name: &str) -> CloudEntry {
    CloudEntry { path: path.into(), name: name.into(), folder: true, shareable: true, writable: true, ..CloudEntry::default() }
}

/// The ask the window waits on: the newest listing of its folder.
fn waited(a: &MailApp) -> (u64, String) {
    let Some(Dialog::CloudFiles(f)) = &a.ui.dialog else { panic!("the Nextcloud window is open") };
    let ask = a.session.cloud.listings.iter().rev().find(|(_, l)| l.account == f.account && l.path == f.path).map(|(k, _)| *k);
    (ask.expect("its folder is asked for"), f.path.clone())
}

/// The server's answer to the window's ask: `entries` in its folder.
fn answer(a: &mut MailApp, entries: Vec<CloudEntry>) {
    let (ask, path) = waited(a);
    let listing = Listing { path, entries, more: false };
    a.session.apply(MailEvent::Cloud { event: cloud::Event::Listed { ask, account: ACCOUNT.into(), result: Ok(listing) } });
}

/// The window open over a folder holding `entries`.
fn browsing(name: &str, policy: LinkPolicy, entries: Vec<CloudEntry>) -> (MailApp, std::path::PathBuf, egui::Context) {
    let (mut a, dir, ctx) = writing(name);
    connected(&mut a, policy);
    a.act(crate::Action::CloudBrowse);
    assert!(matches!(&a.ui.dialog, Some(Dialog::CloudFiles(_))), "the Nextcloud window opens");
    answer(&mut a, entries);
    (a, dir, ctx)
}

/// A click at `at` with `mods` held.
fn click_with(ctx: &egui::Context, a: &mut MailApp, at: egui::Pos2, mods: Modifiers) {
    let press = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: mods };
    for _ in 0..20 {
        frame(ctx, a, vec![]);
    }
    frame(ctx, a, vec![Event::ModifiersChanged(mods), Event::PointerMoved(at)]);
    frame(ctx, a, vec![press(true)]);
    frame(ctx, a, vec![press(false)]);
    frame(ctx, a, vec![Event::ModifiersChanged(Modifiers::NONE)]);
}

fn at(ctx: &egui::Context, a: &mut MailApp, text: &str) -> egui::Pos2 {
    settled_text_at(ctx, a, text, SIZE).unwrap_or_else(|| panic!("{text:?} is drawn"))
}

fn form(a: &MailApp) -> &crate::dialogs::CloudForm {
    match &a.ui.dialog {
        Some(Dialog::CloudFiles(f)) => f,
        _ => panic!("the Nextcloud window is open"),
    }
}

/// Two files picked (the second with Ctrl), then Attach.
fn pick_two_and_attach(ctx: &egui::Context, a: &mut MailApp) {
    let first = at(ctx, a, "Plan.pdf");
    click_at(ctx, a, first, 1, SIZE);
    let second = at(ctx, a, "Budget.xlsx");
    click_with(ctx, a, second, Modifiers::COMMAND);
    assert_eq!(form(a).picked, ["/Plan.pdf", "/Budget.xlsx"], "both picked");
    let attach = at(ctx, a, "Attach");
    click_at(ctx, a, attach, 1, SIZE);
}

fn two_files() -> Vec<CloudEntry> {
    vec![file("/", "Budget.xlsx", 48_000), file("/", "Plan.pdf", 212_000)]
}

/// Attach File is a menu (This PC, Nextcloud) only once an account is signed in to a Nextcloud:
/// before, a click on it offers no Nextcloud.
#[test]
fn attach_file_offers_nextcloud_only_when_connected() {
    // Wide, for the ribbon to draw every group in full.
    const WIDE: egui::Vec2 = egui::vec2(2600.0, 1200.0);
    let (mut a, dir, ctx) = writing("cloud-menu");
    let drawn = |ctx: &egui::Context, a: &mut MailApp, text: &str| text_at(&frame_shapes(ctx, a, vec![], WIDE), text).is_some();
    let button = settled_text_at(&ctx, &mut a, "Attach File", WIDE).expect("Attach File");
    click_at(&ctx, &mut a, button, 1, WIDE);
    assert!(!drawn(&ctx, &mut a, "Browse Nextcloud…"), "no Nextcloud offered");
    assert!(a.ui.dialog.is_none());
    connected(&mut a, allowed());
    let button = settled_text_at(&ctx, &mut a, "Attach File", WIDE).expect("Attach File");
    click_at(&ctx, &mut a, button, 1, WIDE);
    assert!(drawn(&ctx, &mut a, "Browse This PC…"), "This PC offered");
    let nextcloud = settled_text_at(&ctx, &mut a, "Browse Nextcloud…", WIDE).expect("Nextcloud offered");
    click_at(&ctx, &mut a, nextcloud, 1, WIDE);
    let f = form(&a);
    assert_eq!((f.account.as_str(), f.path.as_str()), (ACCOUNT, "/"), "open at the root");
    assert!(a.session.cloud.listings.values().any(|l| l.path == "/" && l.listing.is_none()), "the root is asked for");
    // Asked from a message's own window, the window opens there.
    a.ui.dialog = None;
    let id = a.session.compose.as_ref().map(|c| c.id).unwrap();
    a.act(crate::Action::ForCompose(id, Box::new(crate::Action::CloudBrowse)));
    assert!(matches!(a.ui.dialog, Some(Dialog::CloudFiles(_))) && a.ui.dialog_for == Some(id), "for that message");
    let _ = std::fs::remove_dir_all(dir);
}

/// The window lists a folder, folders first; a double-click enters one, asks for it and keeps it
/// as the folder to open next time.
#[test]
fn the_window_lists_a_folder_and_enters_another() {
    let entries = vec![folder_entry("/Projects", "Projects"), file("/", "Plan.pdf", 212_000)];
    let (mut a, dir, ctx) = browsing("cloud-enter", allowed(), entries);
    let shapes = frame_shapes(&ctx, &mut a, vec![], SIZE);
    assert!(text_at(&shapes, "Plan.pdf").is_some(), "the file is listed");
    let projects = at(&ctx, &mut a, "Projects");
    click_at(&ctx, &mut a, projects, 2, SIZE);
    assert_eq!(form(&a).path, "/Projects", "entered");
    let (_, path) = waited(&a);
    assert_eq!(path, "/Projects", "asked for");
    assert_eq!(a.session.prefs.cloud_folders.get(ACCOUNT).map(String::as_str), Some("/Projects"), "kept for next time");
    frame(&ctx, &mut a, vec![]);
    assert!(text_at(&frame_shapes(&ctx, &mut a, vec![], SIZE), "Loading…").is_some(), "loading meanwhile");
    answer(&mut a, vec![file("/Projects", "Brief.odt", 9_000)]);
    let shapes = frame_shapes(&ctx, &mut a, vec![], SIZE);
    assert!(text_at(&shapes, "Brief.odt").is_some(), "the folder entered is listed");
    assert!(text_at(&shapes, "Plan.pdf").is_none(), "not the one left");
    assert!(text_at(&shapes, "Parent folder").is_some(), "the way back");
    let _ = std::fs::remove_dir_all(dir);
}

/// Two files picked, Attach, the link (offered first): one `compose.attachCloud` for both, as
/// links made together.
#[test]
fn picking_two_files_and_link_sends_one_attach_cloud() {
    let (mut a, dir, ctx) = browsing("cloud-link", allowed(), two_files());
    pick_two_and_attach(&ctx, &mut a);
    let f = form(&a);
    assert!(f.step == CloudStep::Question && f.as_link, "asked how, the link first");
    let ok = at(&ctx, &mut a, "OK");
    click_at(&ctx, &mut a, ok, 1, SIZE);
    assert!(a.ui.dialog.is_none(), "closed: {:?}", a.ui.dialog.is_some());
    let c = a.session.compose.as_ref().unwrap();
    let paths: Vec<&str> = c.links.iter().map(|l| l.path.as_str()).collect();
    assert_eq!(paths, ["/Plan.pdf", "/Budget.xlsx"], "both linked");
    assert_eq!(c.links[0].group, c.links[1].group, "made together");
    assert!(c.links.iter().all(|l| l.password.is_none()), "no password asked");
    let _ = std::fs::remove_dir_all(dir);
}

/// A server that requires a password: the link's rights open before the link is made, with a
/// password drawn already and that can't be unticked; OK makes the links with it.
#[test]
fn an_enforced_password_opens_the_rights_before_the_link() {
    let policy = LinkPolicy { allowed: true, password_enforced: true, expire_days: Some(7), ..LinkPolicy::default() };
    let (mut a, dir, ctx) = browsing("cloud-password", policy, two_files());
    pick_two_and_attach(&ctx, &mut a);
    let ok = at(&ctx, &mut a, "OK");
    click_at(&ctx, &mut a, ok, 1, SIZE);
    let f = form(&a);
    assert!(f.step == CloudStep::Rights, "the rights first");
    assert!(f.rights.protect && f.rights.must_protect, "protected, and it stays so");
    assert_eq!(f.rights.password.chars().count(), 20, "a password drawn");
    assert!(f.rights.expires.len() == 10 && !f.rights.must_expire, "the server's days by default");
    assert!(a.session.compose.as_ref().unwrap().links.is_empty(), "no link yet");
    assert!(text_at(&frame_shapes(&ctx, &mut a, vec![], SIZE), "Copy").is_some(), "the password can be copied");
    let ok = at(&ctx, &mut a, "OK");
    click_at(&ctx, &mut a, ok, 1, SIZE);
    assert!(a.ui.dialog.is_none(), "closed");
    let c = a.session.compose.as_ref().unwrap();
    assert_eq!(c.links.len(), 2);
    assert!(c.links.iter().all(|l| l.password.as_ref().is_some_and(|p| p.0.chars().count() == 20)), "made with the password");
    let _ = std::fs::remove_dir_all(dir);
}

/// A server that allows no link: Attach asks nothing, the files are fetched as copies.
#[test]
fn without_links_allowed_files_come_as_copies() {
    let (mut a, dir, ctx) = browsing("cloud-copies", LinkPolicy::default(), two_files());
    pick_two_and_attach(&ctx, &mut a);
    assert!(a.ui.dialog.is_none(), "no question: closed");
    let c = a.session.compose.clone().unwrap();
    assert!(c.links.is_empty(), "no link");
    assert_eq!(a.session.cloud_busy(&c), Some("files from Nextcloud are being attached"), "copies fetched");
    let _ = std::fs::remove_dir_all(dir);
}

/// A name a server gives, with a right-to-left override and 300 characters: drawn on one line,
/// cut, without the override.
#[test]
fn a_hostile_name_is_drawn_on_one_line() {
    let name = format!("\u{202E}{}fdp.exe", "x".repeat(300));
    let (mut a, dir, ctx) = browsing("cloud-hostile", allowed(), vec![file("/", &name, 1_000)]);
    frame(&ctx, &mut a, vec![]);
    let shapes = frame_shapes(&ctx, &mut a, vec![], SIZE);
    let texts: Vec<&egui::Galley> = shapes
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) => Some(&*t.galley),
            _ => None,
        })
        .collect();
    assert!(texts.iter().all(|g| !g.text().contains('\u{202E}')), "no override drawn");
    let row = texts.iter().find(|g| g.text().starts_with("xxxxxxxxxx")).expect("the name is drawn");
    assert_eq!(row.rows.len(), 1, "on one line");
    assert!(row.text().ends_with('…') && row.size().x < 700.0, "cut to its column");
    let _ = std::fs::remove_dir_all(dir);
}

/// A folder the server refused is said in words, with a way to try again; asked again, it waits.
#[test]
fn a_folder_refused_is_said_in_words() {
    let (mut a, dir, ctx) = writing("cloud-refused");
    connected(&mut a, allowed());
    a.act(crate::Action::CloudBrowse);
    let (ask, _) = waited(&a);
    let refused = Err(quatrelle_engine::model::NextcloudError::SignIn);
    a.session.apply(MailEvent::Cloud { event: cloud::Event::Listed { ask, account: ACCOUNT.into(), result: refused } });
    assert!(settled_text_at(&ctx, &mut a, "Sign in to Nextcloud again, in the account's settings", SIZE).is_some(), "said");
    let again = at(&ctx, &mut a, "Try again");
    click_at(&ctx, &mut a, again, 1, SIZE);
    let (newer, _) = waited(&a);
    assert!(newer > ask, "asked again");
    assert!(text_at(&frame_shapes(&ctx, &mut a, vec![], SIZE), "Loading…").is_some(), "waiting");
    let _ = std::fs::remove_dir_all(dir);
}
