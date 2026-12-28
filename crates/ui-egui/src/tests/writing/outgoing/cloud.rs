// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: files of the user's own Nextcloud attached from Attach File: the menu offers
//! Nextcloud only once an account is signed in to one; the window lists a folder and enters
//! another (how a file is found in it: `cloud_browsing.rs`); files picked go as links (one command for the selection), as copies when the server
//! allows no link, through the link's rights first when the server requires a password; a
//! hostile file name is drawn on one line, without its bidi controls.

use quatrelle_engine::model::NextcloudCaps;
use quatrelle_engine::model::cloud::{self, CloudEntry, LinkPolicy, Listing, Place};

use super::*;
use crate::dialogs::CloudStep;
use crate::tests::writing::markdown::writing;

const SERVER: &str = "https://cloud.example.org";
pub(super) const ACCOUNT: &str = quatrelle_engine::sample::SAMPLE_ACCOUNT;
const SIZE: egui::Vec2 = egui::vec2(1280.0, 800.0);

/// The sample account signed in to its Nextcloud, whose links follow `policy`.
pub(super) fn connected(a: &mut MailApp, policy: LinkPolicy) {
    a.session.run("nextcloud.settings", &json!({"account": ACCOUNT, "server": SERVER})).unwrap();
    let server = a.session.account(ACCOUNT).unwrap().config.nextcloud.clone().unwrap();
    a.session.apply(MailEvent::NextcloudSignedIn { account: ACCOUNT.into(), server, user: Some("ana".into()), error: None });
    a.session.apply(MailEvent::NextcloudChecked {
        account: ACCOUNT.into(),
        caps: Some(NextcloudCaps { links: policy, ..NextcloudCaps::default() }),
        error: None,
        token_user: None,
    });
    a.session.take_jobs();
}

pub(super) fn allowed() -> LinkPolicy {
    LinkPolicy { allowed: true, ..LinkPolicy::default() }
}

pub(super) fn file(folder: &str, name: &str, size: u64) -> CloudEntry {
    let path = if folder == "/" { format!("/{name}") } else { format!("{folder}/{name}") };
    CloudEntry { path, name: name.into(), size: Some(size), modified: Some(NOW - 86_400), shareable: true, writable: true, ..CloudEntry::default() }
}

pub(super) fn folder_entry(path: &str, name: &str) -> CloudEntry {
    CloudEntry { path: path.into(), name: name.into(), folder: true, shareable: true, writable: true, ..CloudEntry::default() }
}

/// The ask the window waits on: the newest listing of its folder.
fn waited(a: &MailApp) -> (u64, String) {
    let f = form(a);
    let ask = a.session.cloud.listings.iter().rev().find(|(_, l)| l.account == f.account && l.of == f.here.of).map(|(k, _)| *k);
    let Place::Folder(path) = &f.here.of else { panic!("on a folder: {:?}", f.here.of) };
    (ask.expect("its folder is asked for"), path.clone())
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
    a.run("cloud.view", json!({"view": "files"}));
    a.act(crate::Action::CloudBrowse);
    assert!(matches!(&a.ui.dialog, Some(Dialog::CloudFiles(_))), "the Nextcloud window opens");
    answer(&mut a, entries);
    (a, dir, ctx)
}

/// A click at `at` with `mods` held.
pub(super) fn click_with(ctx: &egui::Context, a: &mut MailApp, at: egui::Pos2, mods: Modifiers) {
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

/// The paths of the files picked.
fn picks(a: &MailApp) -> Vec<&str> {
    form(a).picked.iter().map(|e| e.path.as_str()).collect()
}

/// Two files picked (the second with Ctrl, as elsewhere), then Attach.
fn pick_two_and_attach(ctx: &egui::Context, a: &mut MailApp) {
    let first = at(ctx, a, "Plan.pdf");
    click_at(ctx, a, first, 1, SIZE);
    let second = at(ctx, a, "Budget.xlsx");
    click_with(ctx, a, second, Modifiers::COMMAND);
    assert_eq!(picks(a), ["/Plan.pdf", "/Budget.xlsx"], "both picked");
    let attach = at(ctx, a, "Attach 2 files");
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
    assert_eq!((f.account.as_str(), &f.here.of), (ACCOUNT, &Place::Recent), "open on the recent files");
    assert!(a.session.cloud.listings.values().any(|l| l.of == Place::Recent && l.listing.is_none()), "they are asked for");
    // Asked from a message's own window, the window opens there.
    a.ui.dialog = None;
    let id = a.session.compose.as_ref().map(|c| c.id).unwrap();
    a.act(crate::Action::ForCompose(id, Box::new(crate::Action::CloudBrowse)));
    assert!(matches!(a.ui.dialog, Some(Dialog::CloudFiles(_))) && a.ui.dialog_for == Some(id), "for that message");
    let _ = std::fs::remove_dir_all(dir);
}

/// The window lists a folder, folders first; a double-click enters one as a click does, asks for
/// it and keeps it as the folder to open next time.
#[test]
fn the_window_lists_a_folder_and_enters_another() {
    let entries = vec![folder_entry("/Projects", "Projects"), file("/", "Plan.pdf", 212_000)];
    let (mut a, dir, ctx) = browsing("cloud-enter", allowed(), entries);
    let shapes = frame_shapes(&ctx, &mut a, vec![], SIZE);
    assert!(text_at(&shapes, "Plan.pdf").is_some(), "the file is listed");
    let projects = at(&ctx, &mut a, "Projects");
    click_at(&ctx, &mut a, projects, 2, SIZE);
    assert_eq!(form(&a).here.of, Place::Folder("/Projects".into()), "entered");
    let (_, path) = waited(&a);
    assert_eq!(path, "/Projects", "asked for");
    assert_eq!(a.session.prefs.cloud_folders.get(ACCOUNT).map(String::as_str), Some("/Projects"), "kept for next time");
    frame(&ctx, &mut a, vec![]);
    assert!(text_at(&frame_shapes(&ctx, &mut a, vec![], SIZE), "Loading…").is_some(), "loading meanwhile");
    answer(&mut a, vec![file("/Projects", "Brief.odt", 9_000)]);
    let shapes = frame_shapes(&ctx, &mut a, vec![], SIZE);
    assert!(text_at(&shapes, "Brief.odt").is_some(), "the folder entered is listed");
    assert!(text_at(&shapes, "Plan.pdf").is_none(), "not the one left");
    let (root, here) = (at(&ctx, &mut a, "All files"), at(&ctx, &mut a, "Projects"));
    assert!((root.y - here.y).abs() < 6.0 && root.x < here.x, "the way back, on the path");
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
    assert_eq!(f.rights.password.0.chars().count(), 20, "a password drawn");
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
    a.run("cloud.view", json!({"view": "files"}));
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

// Link pieces, their rights, and big files offered as links.

use quatrelle_engine::model::cloud::{LinkId, LinkRights, SharedLink};
use quatrelle_engine::{LinkAttachment, LinkState};

fn shared(id: u64, edit: bool, protected: bool, expires: Option<&str>) -> Option<SharedLink> {
    let at = LinkId { id, token: format!("tok{id}"), path: format!("/f{id}") };
    Some(SharedLink { at, rights: LinkRights { edit, expires: expires.map(str::to_string), ..LinkRights::default() }, protected })
}

fn link(local: u64, name: &str, state: LinkState, shared: Option<SharedLink>) -> LinkAttachment {
    let path = format!("/{name}");
    LinkAttachment {
        local,
        account: ACCOUNT.into(),
        path,
        name: name.into(),
        size: Some(1_000),
        writable: true,
        shared,
        state,
        ..LinkAttachment::default()
    }
}

fn texts(shapes: &[egui::Shape]) -> Vec<String> {
    shapes
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect()
}

/// A right-click at `at`.
pub(super) fn right_click(ctx: &egui::Context, a: &mut MailApp, at: egui::Pos2) {
    let press = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Secondary, pressed, modifiers: Modifiers::NONE };
    for _ in 0..20 {
        frame_sized(ctx, a, vec![], SIZE);
    }
    frame_sized(ctx, a, vec![Event::PointerMoved(at)], SIZE);
    frame_sized(ctx, a, vec![press(true)], SIZE);
    frame_sized(ctx, a, vec![press(false)], SIZE);
}

/// Each link has its piece under the attachments (though there are none), which says where it
/// is: being made, its rights (read only, can edit, its last day), or why it failed; the reason
/// a link failed and why Send waits are said in the interface's language.
#[test]
fn a_link_chip_shows_its_rights_and_state() {
    let (mut a, dir, ctx) = writing("cloud-chips");
    connected(&mut a, allowed());
    let c = a.session.compose.as_mut().unwrap();
    assert!(c.attachments.is_empty());
    c.links = vec![
        link(1, "Making.pdf", LinkState::Making, None),
        link(2, "Read.pdf", LinkState::Ready, shared(2, false, false, None)),
        link(3, "Edit.pdf", LinkState::Ready, shared(3, true, true, Some("2027-01-20"))),
        link(4, "Gone.pdf", LinkState::Failed("This link is gone".into()), None),
    ];
    for _ in 0..3 {
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    let drawn = texts(&frame_shapes(&ctx, &mut a, vec![], SIZE));
    for text in [
        "Making.pdf",
        "making the link…",
        "Read.pdf",
        "link · read only",
        "Edit.pdf",
        "link · can edit",
        "expires 20/01/2027",
        "failed: This link is gone",
    ] {
        assert!(drawn.iter().any(|d| d == text), "{text:?} drawn: {drawn:?}");
    }
    // Send waits while a link is made, and says why in the interface's language.
    assert_eq!(a.session.compose.as_ref().and_then(|c| a.session.cloud_busy(c)), Some("links are being made"));
    let _ = std::fs::remove_dir_all(dir);
}

/// The piece's menu opens the link's rights as the server keeps them (Can edit offered as the
/// user may change the file); OK changes them on the server; a refusal stays in the window.
#[test]
fn the_chip_menu_opens_the_rights_and_sends_link_rights() {
    let (mut a, dir, ctx) = writing("cloud-chip-menu");
    connected(&mut a, allowed());
    let mut l = link(7, "Plan.pdf", LinkState::Ready, shared(7, false, true, Some("2027-02-01")));
    l.writable = false;
    a.session.compose.as_mut().unwrap().links = vec![l];
    let chip = at(&ctx, &mut a, "Plan.pdf");
    right_click(&ctx, &mut a, chip);
    let shapes = frame_shapes(&ctx, &mut a, vec![], SIZE);
    for item in ["Attach a Copy Instead", "Remove"] {
        assert!(text_at(&shapes, tl!(item)).is_some(), "{item} in the menu");
    }
    assert!(text_at(&shapes, tl!("Try Again")).is_none(), "nothing to try again");
    let rights = text_at(&shapes, tl!("Link Rights…")).expect("Link Rights… in the menu");
    click_at(&ctx, &mut a, rights, 1, SIZE);
    let Some(Dialog::LinkRights(f)) = &a.ui.dialog else { panic!("the link's rights open") };
    assert_eq!(f.link, Some(7));
    assert!(!f.can_edit && !f.edit, "the user can't change the file: no Can edit");
    assert!(f.protect && f.password.0.is_empty(), "its password kept unless one is typed");
    assert_eq!(f.expires, "2027-02-01");
    // Refused at once (the link is being changed): said in the window, which stays.
    a.session.compose.as_mut().unwrap().links[0].ask = Some(99);
    let ok = at(&ctx, &mut a, "OK");
    click_at(&ctx, &mut a, ok, 1, SIZE);
    let Some(Dialog::LinkRights(f)) = &a.ui.dialog else { panic!("the window stays") };
    assert!(f.error.is_some(), "the refusal said there");
    a.session.compose.as_mut().unwrap().links[0].ask = None;
    a.session.take_jobs();
    click_at(&ctx, &mut a, ok, 1, SIZE);
    assert!(a.ui.dialog.is_none(), "closed");
    let l = &a.session.compose.as_ref().unwrap().links[0];
    assert!(l.ask.is_some(), "compose.linkRights asked of the server");
    assert_eq!(a.session.compose.as_ref().and_then(|c| a.session.cloud_busy(c)), Some("links are being made"), "Send waits for it");
    let _ = std::fs::remove_dir_all(dir);
}

/// A desktop whose file dialog answers what the test says (as `file_dialogs.rs`'s).
struct Picker(std::rc::Rc<std::cell::RefCell<Option<Vec<std::path::PathBuf>>>>);

impl crate::Services for Picker {
    fn clock(&self) -> (i64, i32) {
        (NOW, 0)
    }
    fn open_path(&mut self, _: &std::path::Path) -> Result<(), String> {
        Err("refused".into())
    }
    fn ask_file(&mut self, _: crate::FileAsk) -> bool {
        true
    }
    fn take_file_answer(&mut self) -> Option<Vec<std::path::PathBuf>> {
        self.0.borrow_mut().take()
    }
}

/// A file of `size` bytes in `dir` (sparse: nothing written).
fn big_file(dir: &std::path::Path, name: &str, size: u64) -> std::path::PathBuf {
    let path = dir.join(name);
    std::fs::File::create(&path).unwrap().set_len(size).unwrap();
    path
}

const OVER: u64 = 26 << 20;

/// Attach File: a file over 25 MB is offered as a link (the small one beside it attached as
/// ever); Upload and Share a Link puts it up, its piece says so.
#[test]
fn a_file_over_25_mb_offers_the_link() {
    let (mut a, dir, ctx) = writing("cloud-big-file");
    connected(&mut a, allowed());
    let answer = std::rc::Rc::new(std::cell::RefCell::new(None));
    a.services = Box::new(Picker(answer.clone()));
    let big = big_file(&dir, "film.mov", OVER);
    let small = dir.join("notes.txt");
    std::fs::write(&small, "notes").unwrap();
    a.act(crate::Action::AttachFiles);
    *answer.borrow_mut() = Some(vec![big.clone(), small]);
    frame_sized(&ctx, &mut a, vec![], SIZE);
    let c = a.session.compose.clone().unwrap();
    assert_eq!(c.attachments.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["notes.txt"], "the small one attached");
    let Some(Dialog::BigFile(f)) = &a.ui.dialog else { panic!("the big one offered as a link") };
    assert_eq!((&f.path, f.size), (&big, OVER));
    assert_eq!(a.ui.dialog_for, Some(c.id), "for the message");
    assert!(settled_text_at(&ctx, &mut a, "film.mov is 26.0 MB, more than the 25.0 MB a message carries.", SIZE).is_some(), "said why");
    let upload = at(&ctx, &mut a, "Upload and Share a Link");
    click_at(&ctx, &mut a, upload, 1, SIZE);
    assert!(a.ui.dialog.is_none(), "closed");
    let c = a.session.compose.clone().unwrap();
    assert!(c.links.len() == 1 && c.links[0].upload.as_deref() == big.to_str(), "put up: {:?}", c.links);
    assert!(settled_text_at(&ctx, &mut a, "uploading the file…", SIZE).is_some(), "its piece says so");
    let _ = std::fs::remove_dir_all(dir);
}

/// A big file dropped on the message is offered as a link too.
#[test]
fn a_dropped_big_file_offers_the_link_too() {
    #[derive(Debug)]
    struct LetGo(std::path::PathBuf);
    impl egui::DroppedFile for LetGo {
        fn bytes(&self) -> Result<Vec<u8>, String> {
            Err("not read here".into())
        }
        fn path(&self) -> &std::path::Path {
            &self.0
        }
    }
    let (mut a, dir, ctx) = writing("cloud-big-drop");
    connected(&mut a, allowed());
    let big = big_file(&dir, "film.mov", OVER);
    let input = RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SIZE)),
        dropped_files: vec![std::sync::Arc::new(LetGo(big.clone()))],
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    frame_sized(&ctx, &mut a, vec![], SIZE);
    let Some(Dialog::BigFile(f)) = &a.ui.dialog else { panic!("offered as a link") };
    assert_eq!(f.path, big);
    assert!(a.session.all_composes().all(|c| c.attachments.is_empty()), "nothing attached");
    let _ = std::fs::remove_dir_all(dir);
}

/// Without a Nextcloud that allows links, a big file is refused as it always was.
#[test]
fn without_nextcloud_a_big_file_is_refused_as_before() {
    let (mut a, dir, _ctx) = writing("cloud-big-refused");
    let big = big_file(&dir, "film.mov", OVER);
    a.act(crate::Action::AttachPaths(vec![big.clone()]));
    assert!(a.ui.dialog.is_none(), "no offer");
    assert!(a.session.compose.as_ref().unwrap().attachments.is_empty());
    assert!(a.ui.compose_alert.take().is_some_and(|m| m.contains("25 MB")), "refused as before");
    // A server that allows no link is the same.
    connected(&mut a, LinkPolicy::default());
    a.act(crate::Action::AttachPaths(vec![big]));
    assert!(a.ui.dialog.is_none(), "no offer");
    assert!(a.ui.compose_alert.is_some(), "refused");
    let _ = std::fs::remove_dir_all(dir);
}

// The passwords of links to send apart, once the message is sent.

use quatrelle_engine::PasswordReminder;
use quatrelle_engine::model::job::Secret;

/// A password the bar must never draw.
const PASSWORD: &str = "Bright-Stone-77";

/// A frame's clicks at `at` and what they copied.
fn click_copies(ctx: &egui::Context, a: &mut MailApp, at: egui::Pos2) -> Vec<String> {
    let press = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    for _ in 0..20 {
        frame_sized(ctx, a, vec![], SIZE);
    }
    let mut copied = Vec::new();
    for events in [vec![Event::PointerMoved(at)], vec![press(true)], vec![press(false)], vec![]] {
        let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SIZE)), events, ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| a.ui(ui));
        out.textures_delta.clear();
        copied.extend(out.platform_output.commands.into_iter().filter_map(|c| match c {
            egui::OutputCommand::CopyText(t) => Some(t),
            _ => None,
        }));
    }
    copied
}

/// Where a screen reader is told the control named `label` is.
pub(super) fn named_at(ctx: &egui::Context, a: &mut MailApp, label: &str) -> Option<egui::Pos2> {
    ctx.enable_accesskit();
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SIZE)), ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    out.platform_output.accesskit_update.and_then(|tree| {
        tree.nodes.iter().find_map(|(_, n)| {
            let b = n.bounds().filter(|_| n.label().is_some_and(|l| l == label))?;
            Some(egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32))
        })
    })
}

/// The sample app with a reminder of the links to `names`.
fn reminded(name: &str, names: &[&str]) -> (MailApp, std::path::PathBuf, egui::Context) {
    let (mut a, dir) = app(name);
    let ctx = egui::Context::default();
    let names = names.iter().map(|n| n.to_string()).collect();
    a.session.cloud.reminders.push(PasswordReminder { names, password: Secret::from(PASSWORD) });
    for _ in 0..3 {
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    (a, dir, ctx)
}

/// Once sent, a bar says the links' password is to be sent apart: Copy puts it on the
/// clipboard, the × forgets the reminder and the bar goes.
#[test]
fn the_password_bar_copies_and_goes() {
    let (mut a, dir, ctx) = reminded("cloud-password-bar", &["Plan.pdf", "Budget.xlsx"]);
    let said = tf!("The link to {names} is protected by a password. Send it separately.", names = "Plan.pdf, Budget.xlsx");
    let line = at(&ctx, &mut a, &said);
    assert!(a.passwords_on());
    let copy = at(&ctx, &mut a, tl!("Copy"));
    assert!(copy.y > line.y - 20.0 && copy.y < line.y + 20.0, "Copy beside the words");
    let copied = click_copies(&ctx, &mut a, copy);
    assert!(copied.len() == 1 && copied[0] == PASSWORD, "the password copied ({} copies)", copied.len());
    assert_eq!(a.session.cloud.reminders.len(), 1, "still there once copied");
    let x = named_at(&ctx, &mut a, tl!("Forget this reminder")).expect("the × is named");
    click_at(&ctx, &mut a, x, 1, SIZE);
    assert!(a.session.cloud.reminders.is_empty(), "dismissed");
    assert!(!a.passwords_on());
    let drawn = texts(&frame_shapes(&ctx, &mut a, vec![], SIZE));
    assert!(!drawn.iter().any(|d| d.contains("Plan.pdf")), "the bar gone");
    let _ = std::fs::remove_dir_all(dir);
}

/// The bar never draws the password; a hostile name is drawn on one line; past a few
/// reminders, the others are counted.
#[test]
fn the_bar_never_draws_the_password() {
    let (mut a, dir, ctx) = reminded("cloud-password-hidden", &["a\u{202E}fdp.exe\nb"]);
    for i in 0..5 {
        a.session.cloud.reminders.push(PasswordReminder { names: vec![format!("f{i}.pdf")], password: Secret::from(PASSWORD) });
    }
    // The bar takes its new height.
    for _ in 0..3 {
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    let drawn = texts(&frame_shapes(&ctx, &mut a, vec![], SIZE));
    assert!(!drawn.iter().any(|d| d.contains(PASSWORD)), "never drawn");
    assert!(drawn.iter().any(|d| d.contains("afdp.exe b") && !d.contains('\u{202E}')), "one line, no bidi control");
    assert!(drawn.iter().any(|d| d.contains("f1.pdf")) && !drawn.iter().any(|d| d.contains("f2.pdf")), "the first three");
    assert!(drawn.iter().any(|d| *d == tf!("{count} more passwords to send separately", count = 3)), "the others counted");
    let _ = std::fs::remove_dir_all(dir);
}

/// The folders asked for (by `cloud.list`) after the ask `before`: the window's backend takes the
/// jobs, but the engine keeps each listing asked.
fn listed_again(a: &MailApp, before: &mut u64) -> Vec<Place> {
    let after = before.saturating_add(1);
    let new: Vec<(u64, Place)> = a.session.cloud.listings.range(after..).map(|(k, l)| (*k, l.of.clone())).collect();
    *before = new.last().map_or(*before, |(k, _)| *k);
    new.into_iter().map(|(_, of)| of).collect()
}

/// The server says files changed: the folder shown is read again, once, with what is picked kept;
/// changes said while that is waited for make one more reading when it is here, no more.
#[test]
fn cloud_dialog_lists_again_on_files_changed_keeping_picks() {
    let (mut a, dir, ctx) = browsing("cloud-changes", allowed(), two_files());
    // Talk runs for the account, so that its worker's word is obeyed.
    let caps = NextcloudCaps { talk: true, chat: true, links: allowed(), ..NextcloudCaps::default() };
    a.session.apply(MailEvent::NextcloudChecked { account: ACCOUNT.into(), caps: Some(caps), error: None, token_user: None });
    frame(&ctx, &mut a, vec![]);
    let first = at(&ctx, &mut a, "Plan.pdf");
    click_at(&ctx, &mut a, first, 1, SIZE);
    assert_eq!(picks(&a), ["/Plan.pdf"]);
    let mut seen = a.session.cloud.listings.keys().next_back().copied().unwrap_or_default();
    let changed = |a: &mut MailApp| {
        a.session.apply(MailEvent::Talk { event: quatrelle_engine::model::pim::talk::Event::FilesChanged { account: ACCOUNT.into() } })
    };
    changed(&mut a);
    assert_eq!(a.session.cloud_changes(ACCOUNT), 1);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(listed_again(&a, &mut seen), [Place::Folder("/".into())], "one reading");
    assert_eq!(picks(&a), ["/Plan.pdf"], "the pick stays");
    // Changes said while it is waited for: nothing more, however many frames.
    changed(&mut a);
    changed(&mut a);
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    assert!(listed_again(&a, &mut seen).is_empty(), "waiting for the answer");
    // The list shown stays meanwhile.
    let _ = at(&ctx, &mut a, "Plan.pdf");
    answer(&mut a, two_files());
    frame(&ctx, &mut a, vec![]);
    assert_eq!(listed_again(&a, &mut seen), [Place::Folder("/".into())], "one more for what was said meanwhile");
    assert_eq!(picks(&a), ["/Plan.pdf"], "the pick stays");
    answer(&mut a, two_files());
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    assert!(listed_again(&a, &mut seen).is_empty(), "nothing left to read");
    let _ = std::fs::remove_dir_all(dir);
}
