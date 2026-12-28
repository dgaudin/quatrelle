// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Headless UI tests: real egui frames over the sample mailbox, in every pane layout and dialog,
//! with keyboard shortcuts sent as input events.

use egui::{Event, Key, Modifiers, RawInput};

use quatrelle_engine::model::dates::Clock;

use quatrelle_engine::model::{Event as MailEvent, MessageKey, Summary, SyncStatus};

use quatrelle_engine::store::{FolderState, Store};

use quatrelle_engine::{ReadingPane, Session, sample};

use serde_json::json;

use crate::{Dialog, MailApp, NullBackend, NullServices};

const NOW: i64 = 1_791_979_200;

/// What `wipe_strings` wiped on this thread (each test runs on its own): the params a command
/// was given are seen wiped once it has read them.
pub(crate) mod wiped {
    use std::cell::RefCell;

    thread_local! {
        static SEEN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    /// A string about to be wiped.
    pub(crate) fn note(s: &str) {
        SEEN.with(|seen| seen.borrow_mut().push(s.to_string()));
    }

    /// Whether `s` was wiped since the last call, then forgotten.
    pub(crate) fn was(s: &str) -> bool {
        SEEN.with(|seen| {
            let mut seen = seen.borrow_mut();
            let found = seen.iter().any(|x| x == s);
            seen.clear();
            found
        })
    }
}

/// A folder no other test of this run has, for a mailbox: two tests may give the same name, and each removes its
/// own when it ends.
fn new_folder(name: &str) -> std::path::PathBuf {
    static MADE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let nth = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("quatrelle-ui-{name}-{}-{nth}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// Two tests that name their mailbox alike: the one that ends first leaves the other's.
#[test]
fn mailboxes_named_alike_have_a_folder_each() {
    let ((_a, first), (_b, second)) = (app("alike"), app("alike"));
    assert_ne!(first, second);
    std::fs::remove_dir_all(&first).unwrap();
    assert!(second.join("sample").is_dir());
    let _ = std::fs::remove_dir_all(second);
}

fn app(name: &str) -> (MailApp, std::path::PathBuf) {
    let dir = new_folder(name);
    let store = Store::open(&dir).unwrap();
    sample::seed_if_empty(&store, NOW).unwrap();
    let s = Session::open(Some(store), Clock::new(NOW, 0));
    (MailApp::new(s, Box::new(NullBackend), Box::new(NullServices(NOW))), dir)
}

/// The app over a big mailbox (`sample::seed_big_mailbox`): `folders` folders of `per_folder`
/// messages, each from someone else.
fn app_big(name: &str, folders: usize, per_folder: u32) -> (MailApp, std::path::PathBuf) {
    let dir = new_folder(name);
    let store = Store::open(&dir).unwrap();
    sample::seed_big_mailbox(&store, folders, per_folder, NOW).unwrap();
    let s = Session::open(Some(store), Clock::new(NOW, 0));
    (MailApp::new(s, Box::new(NullBackend), Box::new(NullServices(NOW))), dir)
}

/// The app over the sample mailbox with one more message in its Inbox: an HTML one, as a
/// sender's program would write it.
fn app_with_html(name: &str, subject: &str, html: &str) -> (MailApp, std::path::PathBuf) {
    let dir = new_folder(name);
    let store = Store::open(&dir).unwrap();
    sample::seed_if_empty(&store, NOW).unwrap();
    let raw = format!(
        "From: Studio Shop <shop@studio.example>\r\nTo: Riley Moreno <riley@studio.example>\r\nSubject: {subject}\r\n\
         Date: Wed, 22 Oct 2026 10:00:00 +0200\r\nMessage-ID: <html-{name}@studio.example>\r\nMIME-Version: 1.0\r\n\
         Content-Type: text/html; charset=utf-8\r\n\r\n{html}"
    );
    let account = quatrelle_engine::sample::SAMPLE_ACCOUNT;
    let mut fs = store.load_folder(account, "INBOX").unwrap();
    let uid = fs.uid_next.max(1);
    let key = MessageKey { account: account.into(), folder: "INBOX".into(), validity: fs.validity.max(1), uid };
    store.write_body(&key, raw.as_bytes()).unwrap();
    let flags = quatrelle_engine::model::Flags { seen: true, ..Default::default() };
    fs.messages.push(quatrelle_engine::mime::summary_from_full(raw.as_bytes(), key, flags, raw.len() as u32, NOW));
    fs.uid_next = uid + 1;
    store.save_folder(account, "INBOX", &fs).unwrap();
    let s = Session::open(Some(store), Clock::new(NOW, 0));
    (MailApp::new(s, Box::new(NullBackend), Box::new(NullServices(NOW))), dir)
}

fn frame(ctx: &egui::Context, app: &mut MailApp, events: Vec<Event>) {
    frame_sized(ctx, app, events, egui::vec2(1280.0, 800.0));
}

/// A frame in a window of `size`.
fn frame_sized(ctx: &egui::Context, app: &mut MailApp, events: Vec<Event>, size: egui::Vec2) {
    frame_shapes(ctx, app, events, size);
}

/// A frame in a window of `size`, and what it drew, every grouped shape taken apart.
fn frame_shapes(ctx: &egui::Context, app: &mut MailApp, events: Vec<Event>, size: egui::Vec2) -> Vec<egui::Shape> {
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), events, ..Default::default() };
    access::audit::before(ctx);
    let mut out = ctx.run_ui(input, |ui| app.ui(ui));
    // No renderer here: drop the texture uploads deliberately.
    out.textures_delta.clear();
    access::audit::after(app, &out);
    fn flat(s: egui::Shape, out: &mut Vec<egui::Shape>) {
        match s {
            egui::Shape::Vec(v) => v.into_iter().for_each(|s| flat(s, out)),
            s => out.push(s),
        }
    }
    let mut shapes = Vec::new();
    for s in out.shapes {
        flat(s.shape, &mut shapes);
    }
    shapes
}

/// Where the text `text` was last drawn (the one on top), in the middle of it.
fn text_at(shapes: &[egui::Shape], text: &str) -> Option<egui::Pos2> {
    shapes.iter().rev().find_map(|s| match s {
        egui::Shape::Text(t) if t.galley.text() == text => Some(t.pos + t.galley.rect.center().to_vec2()),
        _ => None,
    })
}

/// Where the text `text` is drawn on top once it stays put (a window or dialog fading in moves
/// a little while it does).
fn settled_text_at(ctx: &egui::Context, a: &mut MailApp, text: &str, size: egui::Vec2) -> Option<egui::Pos2> {
    let mut at = None;
    for _ in 0..40 {
        let now = text_at(&frame_shapes(ctx, a, vec![], size), text);
        if now.is_some() && now == at {
            return now;
        }
        at = now;
    }
    None
}

/// Clicks at `at` (`times` in a row: two make a double-click), a frame after. A moment passes
/// first, so a click just before doesn't make them a double- or triple-click.
fn click_at(ctx: &egui::Context, a: &mut MailApp, at: egui::Pos2, times: usize, size: egui::Vec2) {
    let press = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    for _ in 0..20 {
        frame_sized(ctx, a, vec![], size);
    }
    frame_sized(ctx, a, vec![Event::PointerMoved(at)], size);
    for _ in 0..times {
        frame_sized(ctx, a, vec![press(true)], size);
        frame_sized(ctx, a, vec![press(false)], size);
    }
    frame_sized(ctx, a, vec![], size);
}

/// The Home ribbon fits the window: at a width that hasn't room for every group's large
/// buttons (1320 px, since Quick Steps came in, and 1100), the last groups are drawn compact —
/// small buttons stacked — as many as it takes, and every group ends within the window; given
/// the room again, they're large again.
#[test]
fn the_ribbon_fits_the_window_by_drawing_its_last_groups_compact() {
    let (mut a, dir) = app("ribbon-fit");
    let ctx = egui::Context::default();
    let fit = |a: &MailApp| crate::RibbonGroups::of(&a.ui, quatrelle_engine::Module::Mail, crate::RibbonTab::Home).cloned().unwrap_or_default();
    let mut compact_at = Vec::new();
    for width in [1320.0, 1100.0] {
        // The first frame measures; the next draws the fit; one more proves it steady.
        for _ in 0..3 {
            frame_sized(&ctx, &mut a, vec![], egui::vec2(width, 800.0));
        }
        let f = fit(&a);
        assert!(f.overflow <= 0.5, "{width} px: the ribbon reaches {} px past the window", f.overflow);
        assert!(f.compact_from >= 1, "New mail stays large");
        compact_at.push(f.compact_from.min(f.columns.len()));
        let again = fit(&a);
        frame_sized(&ctx, &mut a, vec![], egui::vec2(width, 800.0));
        assert_eq!(fit(&a).compact_from, again.compact_from, "{width} px: steady from one frame to the next");
    }
    let f = fit(&a);
    assert!(f.compact_from < f.columns.len(), "1100 px: some groups are compact ({f:?})");
    assert!(compact_at[1] <= compact_at[0], "narrower: at least as many compact groups");
    for _ in 0..3 {
        frame_sized(&ctx, &mut a, vec![], egui::vec2(2200.0, 800.0));
    }
    let f = fit(&a);
    assert_eq!(f.compact_from, f.columns.len(), "room for all: every group large again ({f:?})");
    assert!(f.overflow <= 0.5);
    let _ = std::fs::remove_dir_all(dir);
}

fn key(k: Key, modifiers: Modifiers) -> Event {
    Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers }
}

/// `k` pressed and let go in one frame: never let go, it would be kept down, and its next press a
/// repeat.
fn tap(k: Key, modifiers: Modifiers) -> Vec<Event> {
    vec![key(k, modifiers), Event::Key { key: k, physical_key: None, pressed: false, repeat: false, modifiers }]
}

/// The browser's services: a popped-out message goes to a browser window of its own.
struct PageServices(std::rc::Rc<std::cell::RefCell<Vec<String>>>);

impl crate::Services for PageServices {
    fn clock(&self) -> (i64, i32) {
        (NOW, 0)
    }
    fn open_path(&mut self, _: &std::path::Path) -> Result<(), String> {
        Err("refused".into())
    }
    fn open_message_window(&mut self, key: &str) -> bool {
        self.0.borrow_mut().push(key.to_string());
        true
    }
    fn close_page(&mut self) {
        self.0.borrow_mut().push("closed".into());
    }
}

struct Recorder(std::sync::Arc<std::sync::Mutex<Vec<(String, String)>>>);

impl crate::Services for Recorder {
    fn clock(&self) -> (i64, i32) {
        (NOW, 0)
    }
    fn open_path(&mut self, _: &std::path::Path) -> Result<(), String> {
        Ok(())
    }
    fn notify(&mut self, title: &str, body: &str) {
        self.0.lock().unwrap().push((title.into(), body.into()));
    }
    fn withdraw_mail(&mut self) {
        self.0.lock().unwrap().push(("(withdrawn)".into(), String::new()));
    }
    fn clipboard_picture(&mut self) -> Option<Vec<u8>> {
        Some(quatrelle_engine::sample::sample_png())
    }
    fn can_drag_out(&self) -> bool {
        true
    }
}

/// The browser's services: no files, so downloads and a picker that answers later.
#[derive(Default)]
struct WebLike {
    downloads: std::rc::Rc<std::cell::RefCell<Vec<(String, usize)>>>,
    csv_downloads: std::rc::Rc<std::cell::RefCell<Vec<(String, Vec<u8>)>>>,
    picked: Vec<(String, String, Vec<u8>)>,
    csv_picked: Vec<u8>,
    asked: std::rc::Rc<std::cell::RefCell<Vec<String>>>,
}

impl crate::Services for WebLike {
    fn clock(&self) -> (i64, i32) {
        (NOW, 0)
    }
    fn ask_file(&mut self, ask: crate::FileAsk) -> bool {
        match ask {
            crate::FileAsk::Attach | crate::FileAsk::Pictures => panic!("the browser picks files its own way"),
            crate::FileAsk::Save(_) => panic!("the browser has no paths"),
            _ => false,
        }
    }
    fn open_path(&mut self, _: &std::path::Path) -> Result<(), String> {
        panic!("the browser has no paths")
    }
    fn downloads(&self) -> bool {
        true
    }
    fn download(&mut self, name: &str, bytes: &[u8]) {
        self.downloads.borrow_mut().push((name.to_string(), bytes.len()));
        if name.ends_with(".csv") || name.ends_with(".vcf") {
            self.csv_downloads.borrow_mut().push((name.to_string(), bytes.to_vec()));
        }
    }
    fn pick_later(&mut self, purpose: &str) -> bool {
        self.asked.borrow_mut().push(purpose.to_string());
        if purpose == "contacts" {
            self.picked.push((purpose.to_string(), "contacts.csv".into(), self.csv_picked.clone()));
        } else {
            self.picked.push((purpose.to_string(), "notes.txt".into(), b"remember".to_vec()));
        }
        true
    }
    fn take_picked(&mut self) -> Vec<(String, String, Vec<u8>)> {
        std::mem::take(&mut self.picked)
    }
}

/// Services whose clock the test moves, remembering the notifications shown (reminders with
/// their key and buttons; taken back: `("withdrawn", key)`), and handing back what the test
/// "pressed" on them.
struct Ticking(
    std::sync::Arc<std::sync::Mutex<i64>>,
    std::sync::Arc<std::sync::Mutex<Vec<(String, String)>>>,
    std::sync::Arc<std::sync::Mutex<Vec<(String, crate::ReminderAction)>>>,
);

impl crate::Services for Ticking {
    fn clock(&self) -> (i64, i32) {
        (*self.0.lock().unwrap(), 0)
    }
    fn open_path(&mut self, _: &std::path::Path) -> Result<(), String> {
        Ok(())
    }
    fn notify(&mut self, title: &str, body: &str) {
        self.1.lock().unwrap().push((title.into(), body.into()));
    }
    fn notify_reminder(&mut self, key: &str, title: &str, body: &str, snooze: &str, dismiss: &str, _sound: bool) {
        self.1.lock().unwrap().push((title.into(), format!("{body} [{key}] {snooze}/{dismiss}")));
    }
    fn take_reminder_actions(&mut self) -> Vec<(String, crate::ReminderAction)> {
        std::mem::take(&mut *self.2.lock().unwrap())
    }
    fn withdraw_reminder(&mut self, key: &str) {
        self.1.lock().unwrap().push(("withdrawn".into(), key.into()));
    }
}

mod access;
mod accounts;
mod list;
mod meetings;
mod organize;
mod pictures;
mod pim;
mod reading;
mod rtl;
mod scheduling;
mod soak;
mod tour;
mod tray;
mod updates;
mod windows;
mod writing;

pub(crate) use tour::{backstage_tour, open_at, pim_tour, tour};
use tour::{graph_form, jmap_form, pop_form};

/// The card the calendar shows when the pointer rests on an appointment, as Outlook's: when,
/// where, and the calendar it's in.
#[test]
fn the_calendar_card_says_when_and_where_an_appointment_is() {
    use crate::icons::Icon;
    let (a, dir) = app("calendar-card");
    let now = a.session.clock.now;
    let items = a.session.agenda(now - 86_400, now + 2 * 86_400);
    let lunch = items.iter().find(|i| i.summary == "Lunch with Jun").expect("the sample's lunch");
    let rows = crate::calendar::card_rows(&a.session, lunch);
    assert_eq!(rows.len(), 3);
    assert!(matches!(rows[0].0, Icon::Clock));
    assert!(rows[0].1.contains("12:30 – 13:30"), "{}", rows[0].1);
    assert_eq!(rows[1].1, "Café on the corner");
    assert_eq!(rows[2].1, "Calendar");
    // With a reminder, the card says when it sounds, as Outlook's does.
    let review = items.iter().find(|i| i.summary == "Storyboard review").expect("the sample's review");
    let rows = crate::calendar::card_rows(&a.session, review);
    assert!(rows.iter().any(|(icon, text)| matches!(icon, Icon::Reminder) && text == "15 minutes before"), "{rows:?}");
    assert_eq!(crate::calendar::reminder_text(1440), "1 day before", "days and hours say so, rather than 1440 minutes");
    assert_eq!(crate::calendar::reminder_text(0), "When it starts");
    // An all-day event with no place says the day, and has no place line.
    let poster = items.iter().find(|i| i.summary == "Poster to the print shop").expect("the sample's all-day event");
    let rows = crate::calendar::card_rows(&a.session, poster);
    assert_eq!(rows.len(), 2);
    assert!(rows[0].1.ends_with("All day"), "{}", rows[0].1);
    assert!(matches!(rows[1].0, Icon::Calendar));
    let _ = std::fs::remove_dir_all(dir);
}

/// The spelling dialog shows the word the dictionaries don't know, with what could replace it,
/// and Change is the command that puts the suggestion in its place.
#[test]
fn the_spelling_dialog_offers_a_correction() {
    let (mut a, dir) = app("spelling");
    assert!(crate::spellcheck::load_for_test(), "the dictionaries read");
    a.run("mail.new", json!({}));
    a.run("compose.update", json!({"to": "ann@x.example", "subject": "Plan", "body": "Le servveur de la salle"}));
    let ctx = egui::Context::default();
    a.ui.dialog = Some(Dialog::spelling());
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    assert!(a.ui.dialog.is_some(), "the dialog stays open");
    let words = crate::spellcheck::misspelt("Le servveur de la salle");
    let (range, word) = words.iter().find(|(_, w)| w == "servveur").cloned().expect("the word the dialog shows");
    assert!(!crate::spellcheck::suggest(&word, 8).is_empty(), "it has suggestions");
    // What Change runs.
    a.run("compose.replaceText", json!({"from": range.start, "to": range.end, "text": "serveur"}));
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.session.compose.as_ref().map(|c| c.body.clone()).unwrap_or_default(), "Le serveur de la salle");
    // The subject is checked too, and corrected with the same command.
    a.run("compose.update", json!({"subject": "Le servveur est là"}));
    let subject = a.session.compose.as_ref().map(|c| c.subject.clone()).unwrap_or_default();
    let (sr, _) = crate::spellcheck::misspelt(&subject).into_iter().find(|(_, w)| w == "servveur").expect("the subject's word");
    a.run("compose.replaceText", json!({"from": sr.start, "to": sr.end, "text": "serveur", "field": "subject"}));
    assert_eq!(a.session.compose.as_ref().map(|c| c.subject.clone()).unwrap_or_default(), "Le serveur est là");
    // Underlining can be turned off; the dialog still checks.
    a.run("view.spelling", json!({"on": false}));
    crate::spellcheck::set_on(a.session.prefs.spell_check);
    let mut job = egui::text::LayoutJob::simple("servveur".into(), egui::FontId::default(), egui::Color32::WHITE, 400.0);
    crate::spellcheck::underline(&mut job, "servveur", egui::Color32::RED);
    assert!(job.sections.iter().all(|s| s.format.underline.width == 0.0), "nothing underlined when it's off");
    crate::spellcheck::set_on(true);
    // Added to the dictionary: no longer underlined, from the preferences' list.
    a.run("spelling.add", json!({"word": "Servveur"}));
    let held = crate::spellcheck::TEST_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    crate::spellcheck::add_word("servveur");
    assert!(crate::spellcheck::misspelt("Le servveur").is_empty());
    drop(held);
    assert!(a.session.prefs.spelling.iter().any(|w| w == "servveur"));
    let _ = std::fs::remove_dir_all(dir);
}

/// Insert › Emoji puts the emoji clicked at the cursor, in colour as the rest of the text draws
/// them, keeps the picker open for the next one, and the Recent row starts with it (the owner
/// found no way to put one in, 29/10).
#[test]
fn an_emoji_is_put_in_at_the_cursor() {
    let (mut a, dir) = app("emoji");
    let ctx = egui::Context::default();
    a.run("mail.new", json!({}));
    a.run("compose.update", json!({"to": "ann@x.example", "subject": "Hi", "body": "Hello"}));
    let size = egui::vec2(1280.0, 800.0);
    let tab = settled_text_at(&ctx, &mut a, "Insert", size).expect("the ribbon's Insert tab");
    click_at(&ctx, &mut a, tab, 1, size);
    let button = settled_text_at(&ctx, &mut a, "Emoji", size).expect("Insert › Emoji");
    click_at(&ctx, &mut a, button, 1, size);
    let first = settled_text_at(&ctx, &mut a, "😀", size).expect("the picker's smileys");
    click_at(&ctx, &mut a, first, 1, size);
    frame_sized(&ctx, &mut a, vec![], size);
    let body = |a: &MailApp| a.session.compose.as_ref().map(|c| c.body.clone()).unwrap_or_default();
    assert!(body(&a).contains('😀'), "{:?}", body(&a));
    assert_eq!(a.session.prefs.recent_emoji.first().map(String::as_str), Some("😀"));
    // Still open: the next goes in after it.
    let next = settled_text_at(&ctx, &mut a, "😃", size).expect("the picker, still open");
    click_at(&ctx, &mut a, next, 1, size);
    frame_sized(&ctx, &mut a, vec![], size);
    assert!(body(&a).contains("😀😃"), "{:?}", body(&a));
    assert_eq!(a.session.prefs.recent_emoji, vec!["😃".to_string(), "😀".to_string()]);
    let _ = std::fs::remove_dir_all(dir);
}

/// What a command's params carry (a typed password) is wiped once the command has read them.
#[test]
fn command_params_are_wiped_after_the_run() {
    let mut params = json!({"account": "a1", "password": "hunter2", "list": ["x", {"deep": "y"}], "n": 3});
    crate::wipe_strings(&mut params);
    assert_eq!(params, json!({"account": "", "password": "", "list": ["", {"deep": ""}], "n": 3}));
}
