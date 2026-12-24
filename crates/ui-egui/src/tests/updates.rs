// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
//! A newer Quatrelle on its way: the bar and the notification when it's ready, and what closing
//! says about it.

use std::cell::RefCell;
use std::rc::Rc;

use super::*;
use crate::{Action, UpdateOutcome, UpdateState};

/// What the fake updater was asked.
#[derive(Default)]
struct Asked {
    state: UpdateState,
    notified: Vec<String>,
    later: bool,
    restart: bool,
    /// This copy can update itself in place: `update_now` says so.
    can: bool,
    /// How many times File › About's Download asked the updater.
    asked_now: usize,
    /// Why the update asked for couldn't be had, until the window takes it.
    failed: Option<String>,
    /// How the last install ended, until the window takes it.
    outcome: Option<UpdateOutcome>,
    /// The pages opened.
    opened: Vec<String>,
}

struct Updating(Rc<RefCell<Asked>>);

impl crate::Services for Updating {
    fn clock(&self) -> (i64, i32) {
        (NOW, 0)
    }
    fn open_path(&mut self, _: &std::path::Path) -> Result<(), String> {
        Err("refused".into())
    }
    fn update_state(&mut self) -> UpdateState {
        self.0.borrow().state.clone()
    }
    fn restart_to_update(&mut self) -> bool {
        let mut a = self.0.borrow_mut();
        a.restart = a.state.ready().is_some();
        a.restart
    }
    fn keep_update_for_later(&mut self) {
        self.0.borrow_mut().later = true;
    }
    fn updates_itself(&self) -> bool {
        self.0.borrow().can
    }
    fn update_now(&mut self) -> bool {
        let mut a = self.0.borrow_mut();
        a.asked_now += 1;
        a.can
    }
    fn take_update_outcome(&mut self) -> Option<UpdateOutcome> {
        self.0.borrow_mut().outcome.take()
    }
    fn update_failed(&mut self) -> Option<String> {
        self.0.borrow_mut().failed.take()
    }
    fn open_url(&mut self, url: &str) -> Result<(), String> {
        self.0.borrow_mut().opened.push(url.to_string());
        Ok(())
    }
    fn notify(&mut self, title: &str, _body: &str) {
        self.0.borrow_mut().notified.push(title.to_string());
    }
}

fn updating(a: &mut MailApp) -> Rc<RefCell<Asked>> {
    let asked = Rc::new(RefCell::new(Asked::default()));
    a.services = Box::new(Updating(asked.clone()));
    asked
}

fn ready(admin: bool) -> UpdateState {
    UpdateState::Ready { version: "0.25.0-test.22".into(), admin }
}

/// The window asked to close, as its close button does.
fn close(ctx: &egui::Context, a: &mut MailApp) {
    let input = RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))),
        viewports: std::iter::once((egui::ViewportId::ROOT, egui::ViewportInfo { events: vec![egui::ViewportEvent::Close], ..Default::default() }))
            .collect(),
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
}

/// The frames with the update in each state, for the tour (light and dark, every language).
pub(crate) fn tour(a: &mut MailApp, ctx: &egui::Context) {
    let asked = updating(a);
    for state in [UpdateState::Downloading { version: "0.25.0".into(), done: 3 << 20, total: 30 << 20 }, ready(true), ready(false)] {
        asked.borrow_mut().state = state.clone();
        frame(ctx, a, vec![]);
        a.ui.dialog = Some(Dialog::UpdateOnClose(state));
        frame(ctx, a, vec![]);
        a.ui.dialog = None;
        a.act(Action::Backstage(crate::backstage::Page::About));
        frame(ctx, a, vec![]);
        a.ui.backstage = None;
    }
    a.services = Box::new(NullServices(NOW));
    a.ui.update_told = None;
    frame(ctx, a, vec![]);
}

/// Ready: a bar to restart into it (put away with Later), and the system told once, only when
/// Quatrelle isn't in front.
#[test]
fn a_ready_update_is_said_once() {
    let (mut a, dir) = app("update-ready");
    let asked = updating(&mut a);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    assert!(!a.update_bar_wanted());
    asked.borrow_mut().state = UpdateState::Downloading { version: "0.25.0".into(), done: 1, total: 4 };
    frame(&ctx, &mut a, vec![]);
    assert!(!a.update_bar_wanted(), "downloading is said in the status bar only");
    asked.borrow_mut().state = ready(false);
    // Quatrelle in the background: the system's notification.
    let behind =
        RawInput { focused: false, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
    let mut out = ctx.run_ui(behind, |ui| a.ui(ui));
    out.textures_delta.clear();
    frame(&ctx, &mut a, vec![]);
    assert_eq!(asked.borrow().notified, ["Quatrelle 0.25.0-test.22 is ready"], "told once");
    assert!(a.update_bar_wanted());
    a.ui.update_later = Some("0.25.0-test.22".into());
    frame(&ctx, &mut a, vec![]);
    assert!(!a.update_bar_wanted(), "Later puts it away");
    // A newer one ready: said again.
    asked.borrow_mut().state = UpdateState::Ready { version: "0.25.0-test.23".into(), admin: false };
    frame(&ctx, &mut a, vec![]);
    assert!(a.update_bar_wanted());
    assert_eq!(asked.borrow().notified.len(), 1, "in front: the bar says it");
    // Restart now: closing asks nothing more, and the restart holds once the window closes.
    a.act(Action::RestartToUpdate);
    assert!(a.ui.close_now && a.ui.update_answered && !asked.borrow().restart, "not before the close goes ahead");
    frame(&ctx, &mut a, vec![]);
    close(&ctx, &mut a);
    assert!(a.ui.dialog.is_none() && asked.borrow().restart);
    let _ = std::fs::remove_dir_all(dir);
}

/// Restart now with a message being written: the save question comes first, and Cancel there
/// leaves Quatrelle as it was (no restart, and the next close asks about the update again).
#[test]
fn restart_now_can_still_be_called_off() {
    let (mut a, dir) = app("update-restart-cancel");
    let asked = updating(&mut a);
    asked.borrow_mut().state = ready(false);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    a.run("mail.new", json!({}));
    a.run("compose.update", json!({"subject": "Half done"}));
    a.act(Action::RestartToUpdate);
    frame(&ctx, &mut a, vec![]);
    close(&ctx, &mut a);
    assert!(matches!(a.ui.dialog, Some(Dialog::SaveOnClose(1))), "{:?}", a.ui.dialog);
    // Cancel.
    a.ui.dialog = None;
    frame(&ctx, &mut a, vec![]);
    assert!(!a.ui.restart_wanted && !a.ui.update_answered && !asked.borrow().restart);
    // Close again, and Save there (as its button does): the update is asked about again, and
    // nothing restarts.
    close(&ctx, &mut a);
    assert!(matches!(a.ui.dialog, Some(Dialog::SaveOnClose(1))), "{:?}", a.ui.dialog);
    a.ui.dialog = None;
    a.act(Action::Run("compose.keepAll", json!({})));
    a.act(Action::CloseAnyway);
    assert!(matches!(a.ui.dialog, Some(Dialog::UpdateOnClose(_))), "{:?}", a.ui.dialog);
    a.act(Action::UpdateOnClose(true));
    frame(&ctx, &mut a, vec![]);
    close(&ctx, &mut a);
    assert!(!asked.borrow().restart, "installed as it closes, not reopened");
    let _ = std::fs::remove_dir_all(dir);
}

/// Closing with an update ready asks what becomes of it; Close without updating keeps it for
/// next time. Closing while it downloads says the download carries on next time, and the question
/// follows the download if it finishes meanwhile.
#[test]
fn closing_says_what_becomes_of_the_update() {
    let (mut a, dir) = app("update-close");
    let asked = updating(&mut a);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    close(&ctx, &mut a);
    assert!(a.ui.dialog.is_none(), "nothing on its way: nothing asked");

    asked.borrow_mut().state = ready(true);
    a.ui.closing_anyway = false;
    close(&ctx, &mut a);
    assert!(matches!(&a.ui.dialog, Some(Dialog::UpdateOnClose(s)) if s.ready().is_some()), "asked");
    a.ui.dialog = None;
    a.act(Action::UpdateOnClose(false));
    assert!(asked.borrow().later && a.ui.close_now, "kept for later, and closing");

    let (mut a, dir2) = app("update-close-downloading");
    let asked = updating(&mut a);
    asked.borrow_mut().state = UpdateState::Downloading { version: "0.25.0".into(), done: 1 << 20, total: 4 << 20 };
    frame(&ctx, &mut a, vec![]);
    close(&ctx, &mut a);
    assert!(matches!(&a.ui.dialog, Some(Dialog::UpdateOnClose(UpdateState::Downloading { .. }))), "{:?}", a.ui.dialog);
    asked.borrow_mut().state = ready(false);
    frame(&ctx, &mut a, vec![]);
    assert!(matches!(&a.ui.dialog, Some(Dialog::UpdateOnClose(s)) if s.ready().is_some()), "the question follows the download");
    a.ui.dialog = None;

    // Close anyway (online-only accounts' warning) still says what becomes of the update.
    a.act(Action::CloseAnyway);
    assert!(matches!(&a.ui.dialog, Some(Dialog::UpdateOnClose(_))) && !a.ui.close_now);
    // Cancel there: the next close asks everything again (online-only mail isn't dropped).
    a.ui.dialog = None;
    assert!(!a.ui.closing_anyway, "cancelled, nothing is closing");
    close(&ctx, &mut a);
    assert!(matches!(&a.ui.dialog, Some(Dialog::UpdateOnClose(_))), "asked again");
    a.act(Action::UpdateOnClose(true));
    assert!(!asked.borrow().later && a.ui.close_now && a.ui.update_answered);
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(dir2);
}

/// Emptying Deleted Items as Quatrelle quits is asked last, after what becomes of an update: put
/// away at either question, nothing is deleted, and what was answered of the update is asked again.
#[test]
fn deleted_items_are_emptied_only_once_nothing_can_stop_the_close() {
    let (mut a, dir) = app("update-close-empty");
    let asked = updating(&mut a);
    let two: Vec<String> = a.session.list.iter().take(2).map(|m| m.key.to_id()).collect();
    a.run("mail.delete", json!({"keys": two}));
    a.run("options.emptyDeletedOnQuit", json!({"on": true}));
    let deleted = |a: &mut MailApp| a.session.folder_state("sample", "Trash").messages.len();
    asked.borrow_mut().state = ready(false);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    close(&ctx, &mut a);
    assert!(matches!(&a.ui.dialog, Some(Dialog::UpdateOnClose(_))), "the update first: {:?}", a.ui.dialog);
    a.ui.dialog = None;
    frame(&ctx, &mut a, vec![]);
    assert!(deleted(&mut a) == 2 && !a.ui.close_now, "cancelled at the first");
    close(&ctx, &mut a);
    a.ui.dialog = None;
    a.act(Action::UpdateOnClose(false));
    let Some(Dialog::EmptyOnClose(_)) = a.ui.dialog.take() else { panic!("then what's deleted: {:?}", a.ui.dialog) };
    frame(&ctx, &mut a, vec![]);
    assert!(deleted(&mut a) == 2 && !a.ui.close_now, "cancelled at the last");
    assert!(!asked.borrow().later, "nor is the update put off: it's asked again");
    close(&ctx, &mut a);
    a.ui.dialog = None;
    a.act(Action::UpdateOnClose(true));
    let Some(Dialog::EmptyOnClose(what)) = a.ui.dialog.take() else { panic!("asked again: {:?}", a.ui.dialog) };
    a.act(Action::DeletedOnClose(what));
    assert!(deleted(&mut a) == 0 && a.ui.close_now && a.ui.dialog.is_none() && !asked.borrow().later);
    let _ = std::fs::remove_dir_all(dir);

    // An update that came while the question was on screen: said before anything is deleted.
    let (mut a, dir) = app("update-close-empty-late");
    let asked = updating(&mut a);
    a.run("mail.delete", json!({"keys": [a.session.list[0].key.to_id()]}));
    a.run("options.emptyDeletedOnQuit", json!({"on": true}));
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    close(&ctx, &mut a);
    asked.borrow_mut().state = ready(false);
    frame(&ctx, &mut a, vec![]);
    let Some(Dialog::EmptyOnClose(what)) = a.ui.dialog.take() else { panic!("{:?}", a.ui.dialog) };
    a.act(Action::DeletedOnClose(what));
    assert!(matches!(&a.ui.dialog, Some(Dialog::UpdateOnClose(_))) && deleted(&mut a) == 1);
    a.ui.dialog = None;
    a.act(Action::UpdateOnClose(true));
    assert!(matches!(&a.ui.dialog, Some(Dialog::EmptyOnClose(_))) && deleted(&mut a) == 1);
    let _ = std::fs::remove_dir_all(dir);
}

/// Issue #304: a message shown in the reading pane is marked read after the wait chosen (File ›
/// Options › Mail), at its time: the window wakes for it. It waited for the window's next look,
/// up to 20 seconds on with nothing else going on.
#[test]
fn the_window_wakes_when_a_message_shown_is_due_to_be_read() {
    let (mut a, dir) = app("read-wait");
    let ctx = egui::Context::default();
    // How soon the frame asks to be drawn again.
    let wakes_in = |ctx: &egui::Context, a: &mut MailApp| -> std::time::Duration {
        let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| a.ui(ui));
        out.textures_delta.clear();
        out.viewport_output.get(&egui::ViewportId::ROOT).map(|v| v.repaint_delay).expect("the main window's output")
    };
    for _ in 0..3 {
        wakes_in(&ctx, &mut a);
    }
    let key = a.session.list.first().map(|m| m.key.clone()).unwrap();
    a.session.selection = vec![key.clone()];
    a.run("mail.markUnread", json!({}));
    a.run("view.readingOptions", json!({"markRead": true, "when": "shown", "after": 2}));
    // Until nothing animates any more.
    let settled = |ctx: &egui::Context, a: &mut MailApp| {
        (0..200).map(|_| wakes_in(ctx, a)).find(|d| *d > std::time::Duration::from_millis(500)).unwrap_or_default()
    };
    let idle = settled(&ctx, &mut a);
    a.session.open_message(&key);
    let waiting = settled(&ctx, &mut a);
    assert!(!a.session.summary(&key).is_some_and(|m| m.flags.seen), "not read yet");
    assert!(waiting <= std::time::Duration::from_millis(2100), "woken within its 2 seconds: {waiting:?} (idle: {idle:?})");
    assert!(idle > std::time::Duration::from_millis(2100), "nothing waiting, it isn't woken that soon: {idle:?}");
    let _ = std::fs::remove_dir_all(dir);
}

const INSTALLER: &str = "https://example.com/releases/quatrelle-9.9.9-linux-x86_64.AppImage";

/// File › About with a newer version found by Check for updates.
fn about_with_a_newer_version(a: &mut MailApp) {
    a.session.update = quatrelle_engine::UpdateCheck::Available(quatrelle_engine::model::job::Release {
        tag: "v9.9.9".into(),
        version: "9.9.9".into(),
        page: "https://example.com/releases/v9.9.9".into(),
        download: INSTALLER.into(),
        ..Default::default()
    });
    a.act(Action::Backstage(crate::backstage::Page::About));
}

/// "Report a problem…" opens the form for one, in the browser, and nothing else.
#[test]
fn a_problem_is_reported_on_the_projects_own_form() {
    let (mut a, dir) = app("report-problem");
    let asked = updating(&mut a);
    let ctx = egui::Context::default();
    a.act(Action::Backstage(crate::backstage::Page::About));
    let size = egui::vec2(1280.0, 800.0);
    let at = settled_text_at(&ctx, &mut a, "Report a problem…", size).expect("the button");
    click_at(&ctx, &mut a, at, 1, size);
    let opened = asked.borrow().opened.clone();
    assert_eq!(opened.len(), 1, "{opened:?}");
    assert!(opened[0].starts_with("https://github.com/dgaudin/quatrelle/issues/new?template=bug.yml&version="), "{opened:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// A copy that can update itself: Download asks the updater, whatever the setting says, and
/// opens no page.
#[test]
fn download_updates_in_place_when_the_copy_can() {
    let (mut a, dir) = app("update-download-in-place");
    let asked = updating(&mut a);
    asked.borrow_mut().can = true;
    a.session.prefs.update_automatically = false;
    let ctx = egui::Context::default();
    about_with_a_newer_version(&mut a);
    let size = egui::vec2(1280.0, 800.0);
    let at = settled_text_at(&ctx, &mut a, "Download", size).expect("the Download button");
    click_at(&ctx, &mut a, at, 1, size);
    assert_eq!(asked.borrow().asked_now, 1, "the updater was asked");
    assert!(asked.borrow().opened.is_empty(), "no page opened: {:?}", asked.borrow().opened);
    let _ = std::fs::remove_dir_all(dir);
}

/// Hover over File › About's Download for a while, and the text drawn.
fn hover_download(ctx: &egui::Context, a: &mut MailApp, from: f64) -> Vec<egui::Shape> {
    let size = egui::vec2(1280.0, 800.0);
    let at = settled_text_at(ctx, a, "Download", size).expect("the Download button");
    let mut shown = Vec::new();
    for i in 0..30 {
        let input = RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            time: Some(from + f64::from(i) * 0.1),
            events: if i == 0 { vec![Event::PointerMoved(at)] } else { Vec::new() },
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| a.ui(ui));
        out.textures_delta.clear();
        shown.clear();
        fn flat(s: egui::Shape, out: &mut Vec<egui::Shape>) {
            match s {
                egui::Shape::Vec(v) => v.into_iter().for_each(|s| flat(s, out)),
                s => out.push(s),
            }
        }
        for s in out.shapes {
            flat(s.shape, &mut shown);
        }
    }
    shown
}

/// Where Download updates in place, it shows no address; where it opens the page, the address
/// is its tooltip.
#[test]
fn download_shows_its_address_only_when_it_opens_it() {
    let (mut a, dir) = app("update-download-tooltip");
    let asked = updating(&mut a);
    let ctx = egui::Context::default();
    about_with_a_newer_version(&mut a);
    let shown = hover_download(&ctx, &mut a, 100.0);
    assert!(text_at(&shown, INSTALLER).is_some(), "the address is the tooltip when the button opens it");
    asked.borrow_mut().can = true;
    let shown = hover_download(&ctx, &mut a, 200.0);
    assert!(text_at(&shown, INSTALLER).is_none(), "no address when the copy updates itself");
    let _ = std::fs::remove_dir_all(dir);
}

/// A copy that can't (a developer's build, a .deb): the file opens, as before.
#[test]
fn download_opens_the_page_when_it_cannot() {
    let (mut a, dir) = app("update-download-page");
    let asked = updating(&mut a);
    let ctx = egui::Context::default();
    about_with_a_newer_version(&mut a);
    let size = egui::vec2(1280.0, 800.0);
    let at = settled_text_at(&ctx, &mut a, "Download", size).expect("the Download button");
    click_at(&ctx, &mut a, at, 1, size);
    assert_eq!(asked.borrow().asked_now, 1, "asked, and refused");
    assert_eq!(asked.borrow().opened, [INSTALLER], "the file opens");
    let _ = std::fs::remove_dir_all(dir);
}

/// No network, or GitHub's quota used up: the reason is said under the card and Download stays;
/// while the download is on its way, or ready, the button goes.
#[test]
fn a_failed_download_says_why_and_offers_download_again() {
    let (mut a, dir) = app("update-download-failed");
    let asked = updating(&mut a);
    asked.borrow_mut().can = true;
    let ctx = egui::Context::default();
    about_with_a_newer_version(&mut a);
    let size = egui::vec2(1280.0, 800.0);
    assert!(settled_text_at(&ctx, &mut a, "Download", size).is_some());
    assert!(text_at(&frame_shapes(&ctx, &mut a, vec![], size), "Couldn't download the update: GitHub's limit is used up").is_none());
    asked.borrow_mut().failed = Some("GitHub's limit is used up".into());
    frame(&ctx, &mut a, vec![]);
    let shown = frame_shapes(&ctx, &mut a, vec![], size);
    assert!(text_at(&shown, "Couldn't download the update: GitHub's limit is used up").is_some(), "the reason is said");
    assert!(text_at(&shown, "Download").is_some(), "Download stays, to try again");
    // Asked again: the reason goes.
    a.act(Action::UpdateNow(INSTALLER.into()));
    let shown = frame_shapes(&ctx, &mut a, vec![], size);
    assert!(text_at(&shown, "Couldn't download the update: GitHub's limit is used up").is_none(), "forgotten once asked again");
    // On its way: no button.
    asked.borrow_mut().state = UpdateState::Downloading { version: "9.9.9".into(), done: 1, total: 4 };
    frame(&ctx, &mut a, vec![]);
    let shown = frame_shapes(&ctx, &mut a, vec![], size);
    assert!(text_at(&shown, "Download").is_none(), "no Download while it downloads");
    asked.borrow_mut().state = ready(false);
    frame(&ctx, &mut a, vec![]);
    let shown = frame_shapes(&ctx, &mut a, vec![], size);
    assert!(text_at(&shown, "Download").is_none(), "none once ready");
    let _ = std::fs::remove_dir_all(dir);
}

/// The first start after an update: a bar says it went in, or why it didn't; Dismiss puts it away,
/// and nothing says it again.
#[test]
fn the_start_after_an_update_says_how_it_ended() {
    let size = egui::vec2(1280.0, 800.0);
    for (outcome, text) in [
        (UpdateOutcome::Installed { version: "1.10.0".into() }, "Quatrelle was updated to 1.10.0."),
        (
            UpdateOutcome::NotInstalled { version: "1.10.0".into(), why: "the installation was cancelled".into() },
            "Quatrelle 1.10.0 wasn't installed: the installation was cancelled",
        ),
    ] {
        let (mut a, dir) = app("update-outcome");
        let asked = updating(&mut a);
        let ctx = egui::Context::default();
        frame(&ctx, &mut a, vec![]);
        assert!(!a.update_bar_wanted());
        asked.borrow_mut().outcome = Some(outcome);
        frame(&ctx, &mut a, vec![]);
        assert!(a.update_bar_wanted(), "the bar has something to say");
        assert!(settled_text_at(&ctx, &mut a, text, size).is_some(), "{text}");
        let at = settled_text_at(&ctx, &mut a, "Dismiss", size).expect("Dismiss");
        click_at(&ctx, &mut a, at, 1, size);
        frame(&ctx, &mut a, vec![]);
        assert!(!a.update_bar_wanted(), "put away");
        assert!(asked.borrow().outcome.is_none(), "taken once");
        frame(&ctx, &mut a, vec![]);
        assert!(!a.update_bar_wanted(), "not said again");
        let _ = std::fs::remove_dir_all(dir);
    }
}
