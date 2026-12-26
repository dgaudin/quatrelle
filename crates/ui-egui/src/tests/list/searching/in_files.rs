// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: a message found by what a file attached says shows it where its preview is, and
//! Options › Search turns that on and off.

use quatrelle_engine::FILES_AFTER_IDLE;

use crate::backstage::Page;
use crate::tests::open_at;

use super::*;

const SIZE: egui::Vec2 = egui::vec2(1280.0, 800.0);

/// Services whose lanes do their work at once; without the files' one, when told so.
struct AtOnce(bool);

impl crate::Services for AtOnce {
    fn clock(&self) -> (i64, i32) {
        (NOW, 0)
    }
    fn open_path(&mut self, _: &std::path::Path) -> Result<(), String> {
        Ok(())
    }
    fn background(&mut self, lane: crate::Lane, work: crate::Work) -> Result<(), crate::Work> {
        if matches!(lane, crate::Lane::Inside) && !self.0 {
            return Err(work);
        }
        (work.run)();
        Ok(())
    }
    fn has_background(&self) -> bool {
        true
    }
}

/// An Inbox of one message, "Papers", with `lease.txt` in it.
fn lease_app(name: &str, lane: bool) -> (MailApp, std::path::PathBuf) {
    let (mut a, dir) = heavy_app(name, 1);
    let store = a.session.store.clone().unwrap();
    let key = MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid: 1 };
    let raw = "From: ann@studio.example\r\nSubject: Papers\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nAs agreed.\r\n--b\r\n\
               Content-Type: text/plain; name=\"lease.txt\"\r\nContent-Disposition: attachment; filename=\"lease.txt\"\r\n\r\nThe tenant pays the deposit\r\n--b--\r\n";
    store.write_body(&key, raw.as_bytes()).unwrap();
    let from = EmailAddress::new("Ann Person", "ann@studio.example");
    let m = Summary { key, subject: "Papers".into(), from, date: NOW - 60, has_attachments: true, ..Default::default() };
    store.save_folder("a1", "INBOX", &FolderState { validity: 1, messages: vec![m], ..Default::default() }).unwrap();
    a = MailApp::new(Session::open(Some(store), Clock::new(NOW, 0)), Box::new(NullBackend), Box::new(AtOnce(lane)));
    a.defer_index_reading();
    a.session.prefs.search_in_files = true;
    (a, dir)
}

/// Nobody was at the window for a while.
fn away(a: &mut MailApp) {
    a.ui.quiet = FILES_AFTER_IDLE;
    a.send_files_work();
    a.ui.quiet = 0;
    a.send_files_work();
}

fn drawn(ctx: &egui::Context, a: &mut MailApp) -> Vec<String> {
    for _ in 0..4 {
        frame(ctx, a, vec![]);
    }
    let shapes = frame_shapes(ctx, a, vec![], SIZE);
    shapes.iter().filter_map(|s| if let egui::Shape::Text(t) = s { Some(t.galley.text().to_string()) } else { None }).collect()
}

#[test]
fn a_message_found_in_a_file_says_which_and_shows_the_words() {
    let (mut a, dir) = lease_app("in-files", true);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    away(&mut a);
    a.act(Action::Run("search.run", json!({"query": "deposit"})));
    settle(&ctx, &mut a);
    assert_eq!(a.session.list.len(), 1);
    let t = drawn(&ctx, &mut a);
    assert!(t.iter().any(|t| t.contains("In lease.txt: The tenant pays the deposit")), "{t:?}");
    // Found by its own words, it keeps its own preview.
    a.act(Action::Run("search.run", json!({"query": "papers"})));
    settle(&ctx, &mut a);
    let t = drawn(&ctx, &mut a);
    assert!(t.iter().any(|t| t == "Papers") && !t.iter().any(|t| t.contains("lease.txt:")), "{t:?}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_options_say_what_it_takes_and_turn_it_off() {
    let (mut a, dir) = lease_app("in-files-off", true);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    away(&mut a);
    open_at(&mut a, Page::Options, "search");
    let t = drawn(&ctx, &mut a);
    assert!(t.iter().any(|t| t == "Room it takes on this computer") && !t.iter().any(|t| t == "…"), "{t:?}");
    assert!(a.session.files_kept_size().unwrap() > 0);
    let on = a.session.prefs.search_in_files;
    a.act(Action::Run("search.files", json!({"on": false})));
    assert!(on && !a.session.prefs.search_in_files);
    drawn(&ctx, &mut a);
    assert_eq!(a.session.files_kept_size(), Some(0));
    let _ = std::fs::remove_dir_all(dir);
}

/// No thread could be started for the files: the search itself keeps its lane, nothing is read on
/// the window's thread, and the options offer nothing.
#[test]
fn without_its_lane_nothing_is_read() {
    let (mut a, dir) = lease_app("in-files-no-lane", false);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    away(&mut a);
    assert!(a.session.index_reading_deferred() && !a.session.files_lane() && !a.session.files_being_read());
    open_at(&mut a, Page::Options, "search");
    let t = drawn(&ctx, &mut a);
    assert!(!t.iter().any(|t| t == "Search inside attachments"), "{t:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// `infile:` typed while the files aren't searched: the list says so and offers it; once on, that
/// the files are still to be read, until they are.
#[test]
fn infile_offers_to_turn_it_on() {
    let (mut a, dir) = lease_app("in-files-offer", true);
    a.session.prefs.search_in_files = false;
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    let has = |t: &[String], words: &str| t.iter().any(|t| t.contains(words));
    let off = "The text of attachments isn't searched.";
    a.act(Action::Run("search.run", json!({"query": "deposit"})));
    settle(&ctx, &mut a);
    assert!(!has(&drawn(&ctx, &mut a), off), "nothing asked of the files");
    a.act(Action::Run("search.run", json!({"query": "infile:deposit"})));
    settle(&ctx, &mut a);
    let t = drawn(&ctx, &mut a);
    assert!(has(&t, off) && has(&t, "Search inside attachments"), "{t:?}");
    a.act(Action::Run("search.files", json!({"on": true})));
    let t = drawn(&ctx, &mut a);
    assert!(!has(&t, off) && has(&t, "Those not read yet aren't found."), "{t:?}");
    away(&mut a);
    settle(&ctx, &mut a);
    let t = drawn(&ctx, &mut a);
    assert!(!has(&t, "Those not read yet") && has(&t, "In lease.txt: The tenant pays the deposit"), "{t:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Off at first: the options say what it does and takes, before it's turned on.
#[test]
fn the_options_say_what_it_does_before_its_on() {
    let (mut a, dir) = lease_app("in-files-first", true);
    a.session.prefs.search_in_files = false;
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    open_at(&mut a, Page::Options, "search");
    let t = drawn(&ctx, &mut a).join(" ");
    for said in ["never in Junk Email", "about 5 MB for 1,000 files", "infile:"] {
        assert!(t.contains(said), "{said}: {t}");
    }
    let _ = std::fs::remove_dir_all(dir);
}
