// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the list of Webex's spaces: where the connection stands, in words, and the way to mend it;
//! the note on what stays on this computer, once; unread, external and untitled rows; the filter; what a
//! notification says, and where a click on it leads; the keys. With `QUATRELLE_FRAME_PNG` set to a folder,
//! the list is painted there, light, dark and right to left.

use quatrelle_engine::model::pim::teams::{LocalChat, News, NotifyLevel};
use quatrelle_engine::{ChatService, Module, TeamsAnnouncement};

use super::super::super::super::super::list::follow_up::{Textures, frame_with_size};
use super::super::{off_ribbon, settled_at, texts_with};
use super::*;
use crate::{ChatButtons, ChatNoteAction, ChatSpot};

const SIZE: (usize, usize) = (1280, 800);
const ROOF: &str = "Uk9PTTE";
const KARIM: &str = "UEVPUExFL2thcmlt";

fn size() -> egui::Vec2 {
    egui::vec2(SIZE.0 as f32, SIZE.1 as f32)
}

/// A notification as the desktop was given it: title, text, what it is about, its buttons, its sound.
type Note = (String, String, ChatSpot, Option<ChatButtons>, bool);

/// The desktop's notifications as they were given, and what was done on them.
#[derive(Default)]
struct Told {
    notes: Vec<Note>,
    answers: Vec<(ChatSpot, ChatNoteAction)>,
}

struct Desk(Rc<RefCell<Told>>);

impl crate::Services for Desk {
    fn clock(&self) -> (i64, i32) {
        (NOW, 0)
    }
    fn open_path(&mut self, _: &std::path::Path) -> Result<(), String> {
        Err("refused".into())
    }
    fn notify_chat(&mut self, title: &str, body: &str, about: &ChatSpot, buttons: Option<&ChatButtons>, sound: bool) {
        self.0.borrow_mut().notes.push((title.into(), body.into(), about.clone(), buttons.cloned(), sound));
    }
    fn take_chat_answers(&mut self) -> Vec<(ChatSpot, ChatNoteAction)> {
        std::mem::take(&mut self.0.borrow_mut().answers)
    }
}

fn desk(a: &mut MailApp) -> Rc<RefCell<Told>> {
    let told = Rc::new(RefCell::new(Told::default()));
    a.services = Box::new(Desk(told.clone()));
    told
}

fn spot(chat: &str, message: &str) -> ChatSpot {
    ChatSpot { service: ChatService::Webex, chat: chat.into(), message: message.into(), thread: None }
}

/// A few wakes and frames.
fn settle(ctx: &egui::Context, a: &mut MailApp) {
    for _ in 0..4 {
        a.logic(ctx);
        frame(ctx, a, vec![]);
    }
}

/// The texts of the window, the ribbon's apart.
fn seen(ctx: &egui::Context, a: &mut MailApp) -> Vec<(String, egui::Rect)> {
    let drawn = settled_at(ctx, a, SIZE);
    off_ribbon(a, drawn)
}

fn click(ctx: &egui::Context, a: &mut MailApp, text: &str) {
    let at = settled_text_at(ctx, a, text, size()).unwrap_or_else(|| panic!("no {text:?} in {:?}", seen(ctx, a)));
    click_at(ctx, a, at, 1, size());
}

/// What the worker reports, as if it had just said it.
pub(in super::super) fn says(a: &mut MailApp, jobs: &Shared<Job>, event: webex::Event) {
    a.flush_jobs();
    let run = jobs.borrow().iter().rev().find_map(|j| match j {
        Job::WebexChat { job: webex::Job::Start { run, .. } } => Some(*run),
        _ => None,
    });
    a.session.webex_apply(run.expect("the worker is started"), event);
}

fn signs_in(jobs: &Shared<Job>) -> usize {
    jobs.borrow().iter().filter(|j| matches!(j, Job::WebexSignIn { chat: true, .. })).count()
}

/// Where the connection stands is said in words, with the time of the next try when there is one, and what
/// is the user's to mend has its button; up to date, nothing is said.
#[test]
fn where_it_stands_is_said_in_words() {
    let (mut a, dir, jobs) = webex_app("webex-states");
    a.session.webex_chats.rows = vec![space(ROOF, "Roof", 0)];
    let ctx = egui::Context::default();
    // 10:46, whatever the day.
    let again = NOW - NOW.rem_euclid(86_400) + 10 * 3_600 + 46 * 60;
    let said = [
        (Status::UpToDate, Some(again), "Webex asks to wait: next try at 10:46", None),
        (Status::Offline, Some(again), "Webex can't be reached: next try at 10:46", None),
        (Status::Offline, None, "Offline", None),
        (Status::Copying { done: 4, of: 30 }, None, "Copying your conversations… 4 of 30 conversations", None),
        (Status::SignInAgain, None, "Webex: sign in again to go on", Some("Sign in to Webex")),
        (
            Status::PermissionMissing { scope: "spark:rooms_read".into() },
            None,
            "Allow messaging again: Webex refuses to list your spaces",
            Some("Allow messaging"),
        ),
        (Status::Failed { why: webex::WHOSE_UNKNOWN.into() }, Some(again), "Webex didn't say who is signed in: next try at 10:46", None),
        (Status::Failed { why: webex::COPY_UNWRITTEN.into() }, None, "The copy of the conversations can't be written: what you send waits", None),
        (
            Status::Failed { why: "/home/ana/.local/webex-0011.quatrelle: damaged".into() },
            None,
            "The local copy of the conversations couldn't be opened",
            None,
        ),
    ];
    for (status, again, words, button) in said {
        (a.session.webex_chats.status, a.session.webex_chats.again) = (status.clone(), again);
        let texts = seen(&ctx, &mut a);
        assert!(shown(&texts, words), "{status:?}: {texts:?}");
        assert!(shown(&texts, "Roof"), "{status:?}: the rows stay");
        assert!(texts_with(&texts, "/home/").is_empty() && texts_with(&texts, "spark:").is_empty(), "{status:?}: {texts:?}");
        for word in ["Sign in to Webex", "Allow messaging"] {
            assert_eq!(shown(&texts, word), button == Some(word), "{status:?}: {word}");
        }
        if let Some(word) = button {
            let before = signs_in(&jobs);
            click(&ctx, &mut a, word);
            assert_eq!(signs_in(&jobs), before + 1, "{status:?}: {:?}", jobs.borrow());
            // The browser is waited for: not asked twice.
            let texts = seen(&ctx, &mut a);
            assert!(shown(&texts, "Waiting for the browser…") && !shown(&texts, word), "{status:?}: {texts:?}");
            // Refused by the organisation: said, and it can be tried again.
            let error = Some(quatrelle_engine::model::WebexError::NotAllowed { code: "policy_denied".into() });
            a.session.apply(MailEvent::WebexSignedIn { user: None, me: None, error });
            let texts = seen(&ctx, &mut a);
            assert!(!texts_with(&texts, "(policy_denied)").is_empty() && shown(&texts, word), "{status:?}: {texts:?}");
            a.session.webex.sign_in_error = None;
        }
    }
    (a.session.webex_chats.status, a.session.webex_chats.again) = (Status::UpToDate, None);
    let texts = seen(&ctx, &mut a);
    for part in ["Webex asks", "can't be reached", "Offline", "Copying", "again"] {
        assert!(texts_with(&texts, part).is_empty(), "{part}: {texts:?}");
    }
    // The first listing on its way: not said to be none.
    a.session.webex_chats.rows.clear();
    a.session.webex_chats.status = Status::Copying { done: 0, of: 30 };
    assert!(!shown(&seen(&ctx, &mut a), "No conversations yet"));
    let _ = std::fs::remove_dir_all(dir);
}

/// An unread space's name and time are in bold; a read one's aren't.
#[test]
fn an_unread_space_is_in_bold() {
    let (mut a, dir, _) = webex_app("webex-bold");
    a.session.webex_chats.rows = vec![space(ROOF, "Roof", 2), space("Uk9PTTI", "Garden", 0)];
    let ctx = egui::Context::default();
    seen(&ctx, &mut a);
    let shapes = frame_shapes(&ctx, &mut a, vec![], size());
    let font = |text: &str| {
        shapes
            .iter()
            .find_map(|s| match s {
                egui::Shape::Text(t) if t.galley.text() == text => t.galley.job.sections.first().map(|x| x.format.font_id.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{text} drawn"))
    };
    assert_eq!((font("Roof"), font("Garden")), (crate::theme::bold(14.0), crate::theme::regular(14.0)));
    let _ = std::fs::remove_dir_all(dir);
}

/// Hostile: a name of 200 characters doesn't push "External" off its row, nor does one with a line break
/// and a direction mark; and a space without a name is said to have none.
#[test]
fn external_is_whole_whatever_the_name() {
    let (mut a, dir, _) = webex_app("webex-external");
    let long = "Karim Exemple ".repeat(15);
    let outside = |id: &str, name: &str| ChatRow { external: true, last_external: true, last_line: "Plan attached".into(), ..space(id, name, 0) };
    a.session.webex_chats.rows =
        vec![outside(ROOF, &long[..200]), outside("Uk9PTTI", "Gar\nden\u{202E}lanretni"), space("Uk9PTTM", " \u{200B}\n", 0)];
    let ctx = egui::Context::default();
    let texts = seen(&ctx, &mut a);
    let rows = |part: &str| texts_with(&texts, part);
    let (names, marks) = (rows("Karim Exemple Karim"), rows("External"));
    assert_eq!((names.len(), marks.len()), (1, 4), "{texts:?}");
    let pane = rows("Plan attached").iter().fold(0.0f32, |w, r| w.max(r.right())).max(names[0].right());
    assert!(marks[0].right() <= names[0].left() && marks[0].top() - names[0].top() < 8.0, "before the name: {marks:?} {names:?}");
    assert!(texts.iter().any(|(t, _)| t == "Garden lanretni" || t == "Gar denlanretni"), "on one line: {texts:?}");
    assert!(names[0].width() < 260.0 && pane < 330.0, "cut to the pane: {names:?}");
    assert!(shown(&texts, "Title unavailable"), "{texts:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The rows on screen are told to the worker, which reads who is in them; no others, and none once another
/// module is shown.
#[test]
fn the_rows_on_screen_are_told_to_the_worker() {
    let (mut a, dir, jobs) = webex_app("webex-shown");
    a.session.webex_chats.rows = (0..200).map(|n| space(&format!("Uk9PTT{n:03}"), &format!("Space {n}"), 0)).collect();
    let ctx = egui::Context::default();
    seen(&ctx, &mut a);
    let told = |a: &mut MailApp| {
        a.flush_jobs();
        let said = jobs.borrow_mut().drain(..).collect::<Vec<_>>();
        let shown = |j: Job| if let Job::WebexChat { job: webex::Job::Shown { chats } } = j { Some(chats) } else { None };
        said.into_iter().filter_map(shown).collect::<Vec<_>>()
    };
    let first = told(&mut a);
    let last = first.last().expect("told");
    assert!((5..60).contains(&last.len()) && last[0] == "Uk9PTT000" && last.windows(2).all(|w| w[0] < w[1]), "{last:?}");
    seen(&ctx, &mut a);
    assert_eq!(told(&mut a), [[""; 0]; 0], "once");
    a.session.module = quatrelle_engine::Module::Mail;
    seen(&ctx, &mut a);
    assert_eq!(told(&mut a), [[""; 0]]);
    let _ = std::fs::remove_dir_all(dir);
}

/// The note comes with the first setting kept here, says where it stays, and "Got it" ends it for good.
#[test]
fn the_note_on_local_settings_is_shown_once() {
    const NOTE: &str = "This setting stays on this computer: the Webex app and your other devices don't see it.";
    let (mut a, dir, jobs) = webex_app("webex-note");
    a.session.webex_chats.rows = vec![space(ROOF, "Roof", 0)];
    let ctx = egui::Context::default();
    assert!(!shown(&seen(&ctx, &mut a), NOTE), "nothing is set");
    for set in [|r: &mut ChatRow| r.favorite = true, |r: &mut ChatRow| r.muted = true] {
        a.session.webex_chats.rows = vec![space(ROOF, "Roof", 0)];
        set(&mut a.session.webex_chats.rows[0]);
        assert!(shown(&seen(&ctx, &mut a), NOTE));
    }
    // A level alone, which no mark on the row tells.
    a.session.webex_chats.rows = vec![space(ROOF, "Roof", 0)];
    assert!(!shown(&seen(&ctx, &mut a), NOTE));
    let level = LocalChat { chat: ROOF.into(), level: NotifyLevel::Never, ..LocalChat::default() };
    says(&mut a, &jobs, webex::Event::Kept { chats: vec![level] });
    assert!(shown(&seen(&ctx, &mut a), NOTE));
    click(&ctx, &mut a, "Got it");
    assert!(a.session.prefs.webex_chat.noted, "a preference, kept over a restart");
    assert!(!shown(&seen(&ctx, &mut a), NOTE));
    let _ = std::fs::remove_dir_all(dir);
}

/// The filter's box: all, unread, Quatrelle's favourites; the space open stays open, and a filter that
/// leaves nothing says so.
#[test]
fn the_filter_chooses_the_spaces() {
    let (mut a, dir, _) = webex_app("webex-filter");
    a.session.webex_chats.rows = vec![space(ROOF, "Roof", 2), space("Uk9PTTI", "Garden", 0)];
    a.run("webex.open", json!({"chat": "Uk9PTTI"}));
    let ctx = egui::Context::default();
    let pick = |a: &mut MailApp, now: &str, to: &str| {
        click(&ctx, a, now);
        click(&ctx, a, to);
        egui::Popup::close_all(&ctx);
        // In the pane of the list, left of the open space's name.
        seen(&ctx, a).into_iter().filter(|(_, r)| r.left() < 315.0).collect::<Vec<_>>()
    };
    let texts = pick(&mut a, "All", "Unread");
    assert!(shown(&texts, "Roof") && !shown(&texts, "Garden"), "{texts:?}");
    assert_eq!(a.session.webex_chats.open.as_deref(), Some("Uk9PTTI"));
    let texts = pick(&mut a, "Unread", "Favorites in Quatrelle");
    assert!(shown(&texts, "No conversation found") && !shown(&texts, "Roof"), "{texts:?}");
    let texts = pick(&mut a, "Favorites in Quatrelle", "All");
    assert!(shown(&texts, "Roof") && shown(&texts, "Garden"), "{texts:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// What the notification of a message says: who, from outside or not, where, and its first line, or not; it
/// is about its message, with its buttons. A burst is Webex's, about none.
#[test]
fn a_notification_says_who_and_where() {
    let told = Rc::new(RefCell::new(Told::default()));
    let mut desk = Desk(told.clone());
    let one = TeamsAnnouncement {
        chat: ROOF.into(),
        message: "TTE".into(),
        sender: "Karim Exemple".into(),
        chat_name: Some("Roof".into()),
        text: "Plan attached".into(),
        count: 1,
        chats: 1,
        ..Default::default()
    };
    let long = "Karim ".repeat(30);
    let cases = [
        (one.clone(), "Karim Exemple in Roof", "Plan attached"),
        (TeamsAnnouncement { external: true, ..one.clone() }, "Karim Exemple (External) in Roof", "Plan attached"),
        (TeamsAnnouncement { mentioned: true, ..one.clone() }, "Karim Exemple mentioned you in Roof", "Plan attached"),
        (TeamsAnnouncement { chat_name: None, text: String::new(), ..one.clone() }, "Karim Exemple", "New message"),
        (TeamsAnnouncement { count: 3, ..one.clone() }, "Karim Exemple in Roof", "3 new messages"),
        (TeamsAnnouncement { sender: String::new(), chat_name: None, ..one.clone() }, "Webex", "Plan attached"),
    ];
    for (a, title, body) in cases {
        crate::panes::webex::tell(&mut desk, a, false);
        let buttons = Some(ChatButtons { reply: "Reply".into(), read: Some("Mark as read".into()) });
        assert_eq!(told.borrow_mut().notes.pop(), Some((title.into(), body.into(), spot(ROOF, "TTE"), buttons, false)));
    }
    crate::panes::webex::tell(&mut desk, TeamsAnnouncement { external: true, sender: long, ..one }, true);
    let (title, .., sound) = told.borrow_mut().notes.pop().unwrap();
    assert!(title.ends_with("… (External) in Roof") && title.chars().count() < 60 && sound, "{title:?}");
    let burst = TeamsAnnouncement { count: 9, chats: 4, ..Default::default() };
    crate::panes::webex::tell(&mut desk, burst, false);
    let nothing = ("Webex".into(), "9 new messages in 4 conversations".into(), spot("", ""), None, false);
    assert_eq!(told.borrow_mut().notes.pop(), Some(nothing));
}

/// A long space, `ROOF`, and the time its messages were written.
fn long_space(from_: i64, to: i64) -> std::collections::VecDeque<ChatMessage> {
    (from_..to).map(|i| from(&format!("TT{i}"), KARIM, "Karim Exemple", i, &format!("Line number {i}"))).collect()
}

/// Whether `text` is drawn where the open space's messages are.
fn on_screen(ctx: &egui::Context, a: &mut MailApp, text: &str) -> bool {
    seen(ctx, a).iter().any(|(t, r)| t == text && r.left() > 330.0 && r.top() > 150.0 && r.bottom() < 760.0)
}

/// A notification clicked shows its module and its space, and goes to its message among the last ones; one
/// that isn't among them leaves the newest shown, and never takes the screen once older ones come.
#[test]
fn a_notification_goes_to_its_message() {
    let (mut a, dir, jobs) = webex_app("webex-notice-open");
    a.session.webex_chats.rows = vec![space("Uk9PTTI", "Garden", 0), space(ROOF, "Roof", 40)];
    let told = desk(&mut a);
    let ctx = egui::Context::default();
    a.session.module = Module::Mail;
    settle(&ctx, &mut a);
    jobs.borrow_mut().clear();
    told.borrow_mut().answers.push((spot(ROOF, "TT105"), ChatNoteAction::Open));
    settle(&ctx, &mut a);
    assert_eq!((a.session.module, a.session.webex_chats.open.as_deref()), (Module::Webex, Some(ROOF)));
    let opened = |j: &&Job| matches!(j, Job::WebexChat { job: webex::Job::Open { chat: Some(c), .. } } if c == ROOF);
    assert_eq!(jobs.borrow().iter().filter(opened).count(), 1, "{:?}", jobs.borrow());
    // Its messages come after.
    a.session.webex_chats.window = long_space(100, 150);
    assert!(on_screen(&ctx, &mut a, "Line number 105") && !on_screen(&ctx, &mut a, "Line number 149"), "{:?}", seen(&ctx, &mut a));
    // Another of the space on screen, then the same again after the user went elsewhere.
    for (message, line) in [("TT149", "Line number 149"), ("TT105", "Line number 105"), ("TT105", "Line number 105")] {
        told.borrow_mut().answers.push((spot(ROOF, message), ChatNoteAction::Open));
        settle(&ctx, &mut a);
        a.session.webex_chats.window = long_space(100, 150);
        assert!(on_screen(&ctx, &mut a, line), "{line}");
    }
    // One that isn't among the last: the newest are shown.
    told.borrow_mut().answers.push((spot("Uk9PTTI", "TT7"), ChatNoteAction::Open));
    settle(&ctx, &mut a);
    a.session.webex_chats.window = long_space(100, 150);
    assert!(on_screen(&ctx, &mut a, "Line number 149"));
    // The user goes up to the older ones, which hold it: what is read stays on screen.
    let over = egui::pos2(900.0, 500.0);
    let up = Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, 20_000.0),
        modifiers: Modifiers::NONE,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
    };
    frame(&ctx, &mut a, vec![Event::PointerMoved(over)]);
    frame(&ctx, &mut a, vec![up]);
    settle(&ctx, &mut a);
    assert!(on_screen(&ctx, &mut a, "Line number 100"), "{:?}", seen(&ctx, &mut a));
    a.session.webex_chats.window = long_space(0, 150);
    settle(&ctx, &mut a);
    assert!(on_screen(&ctx, &mut a, "Line number 100") && !on_screen(&ctx, &mut a, "Line number 7"), "{:?}", seen(&ctx, &mut a));
    let _ = std::fs::remove_dir_all(dir);
}

/// "Reply" gives the keyboard to the space's box; a notification that outlived its space shows the module
/// and nothing else, whatever it names.
#[test]
fn reply_and_a_space_gone() {
    let (mut a, dir, _) = webex_app("webex-notice-reply");
    a.session.webex_chats.rows = vec![space(ROOF, "Roof", 1)];
    let told = desk(&mut a);
    let ctx = egui::Context::default();
    a.session.module = Module::Mail;
    settle(&ctx, &mut a);
    for (chat, message) in [("Uk9PTTk", "TT1"), ("", ""), ("\u{202e}", "../x")] {
        for what in [ChatNoteAction::Open, ChatNoteAction::Reply, ChatNoteAction::Read] {
            told.borrow_mut().answers.push((spot(chat, message), what));
        }
    }
    settle(&ctx, &mut a);
    assert_eq!((a.session.module, a.session.webex_chats.open.clone(), a.ui.write_in.clone()), (Module::Webex, None, None));
    a.session.module = Module::Mail;
    told.borrow_mut().answers.push((spot(ROOF, "TT1"), ChatNoteAction::Reply));
    settle(&ctx, &mut a);
    a.session.webex_chats.window = long_space(0, 3);
    settle(&ctx, &mut a);
    assert_eq!(a.ui.write_in, None, "asked for only until the box has it");
    frame(&ctx, &mut a, vec![Event::Text("On my way".into())]);
    settle(&ctx, &mut a);
    assert_eq!(crate::conversations::draft(&mut a.ui.conversations, ROOF).text, "On my way");
    let _ = std::fs::remove_dir_all(dir);
}

/// "Mark as read" on a notification marks no further than its message, and leaves the window where it is.
#[test]
fn mark_as_read_stops_at_the_message() {
    let (mut a, dir, jobs) = webex_app("webex-notice-read");
    a.session.webex_chats.rows = vec![space(ROOF, "Roof", 3)];
    let told = desk(&mut a);
    let ctx = egui::Context::default();
    a.session.module = Module::Mail;
    settle(&ctx, &mut a);
    told.borrow_mut().answers.push((spot(ROOF, "TT2"), ChatNoteAction::Read));
    told.borrow_mut().answers.push((spot(ROOF, ""), ChatNoteAction::Read));
    settle(&ctx, &mut a);
    assert_eq!((a.session.module, a.session.webex_chats.open.clone()), (Module::Mail, None));
    let marks: Vec<webex::Job> = jobs
        .borrow()
        .iter()
        .filter_map(|j| match j {
            Job::WebexChat { job: job @ webex::Job::Mark { .. } } => Some(job.clone()),
            _ => None,
        })
        .collect();
    let one = webex::Job::Mark { chat: ROOF.into(), mark: webex::Mark::UpTo("TT2".into()) };
    assert_eq!(marks, [one]);
    let _ = std::fs::remove_dir_all(dir);
}

/// The engine is told whether the window is looked at: a space opened while it isn't isn't on screen.
#[test]
fn the_engine_knows_whether_the_window_is_looked_at() {
    let (mut a, dir, jobs) = webex_app("webex-focus");
    a.session.webex_chats.rows = vec![space(ROOF, "Roof", 0)];
    let ctx = egui::Context::default();
    let wake = |a: &mut MailApp, focused: bool| {
        let screen = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size()));
        let mut out = ctx.run_ui(RawInput { screen_rect: screen, focused, ..Default::default() }, |ui| {
            a.logic(ui.ctx());
            a.ui(ui);
        });
        out.textures_delta.clear();
        jobs.borrow_mut().clear();
        a.run("webex.open", json!({"chat": ROOF}));
        a.flush_jobs();
        jobs.borrow().iter().find_map(|j| match j {
            Job::WebexChat { job: webex::Job::Open { focused, .. } } => Some(*focused),
            _ => None,
        })
    };
    assert_eq!(wake(&mut a, true), Some(true));
    assert_eq!(wake(&mut a, false), Some(false));
    assert_eq!(wake(&mut a, true), Some(true));
    // Under the File page, no one looks at it.
    a.ui.backstage = Some(crate::backstage::Backstage::new(crate::backstage::Page::Options));
    assert_eq!(wake(&mut a, true), Some(false));
    let _ = std::fs::remove_dir_all(dir);
}

/// The engine is asked every wake, whatever the module: a space's news are announced from Mail, once, by its
/// own settings; the worker is told that the open space isn't looked at any more; and once it is again, what
/// it has is read rather than announced.
#[test]
fn news_are_announced_whatever_the_module() {
    let (mut a, dir, jobs) = webex_app("webex-news");
    a.session.webex_chats.rows = vec![space(ROOF, "Roof", 0)];
    let told = desk(&mut a);
    let ctx = egui::Context::default();
    a.run("webex.open", json!({"chat": ROOF}));
    settle(&ctx, &mut a);
    let looked = |jobs: &Shared<Job>| {
        jobs.borrow().iter().rev().find_map(|j| match j {
            Job::WebexChat { job: webex::Job::Open { focused, .. } } => Some(*focused),
            _ => None,
        })
    };
    assert_eq!(looked(&jobs), Some(true));
    a.session.module = Module::Mail;
    settle(&ctx, &mut a);
    assert_eq!(looked(&jobs), Some(false), "another module is shown");
    let news = |message: &str, secs: i64| News {
        chat: ROOF.into(),
        message: message.into(),
        sender: "Karim Exemple".into(),
        external: true,
        app: false,
        mentions_me: false,
        chat_name: Some("Roof".into()),
        direct: false,
        hidden: false,
        text: "Plan attached".into(),
        at: (NOW + secs) * 1_000,
        ..Default::default()
    };
    says(&mut a, &jobs, webex::Event::News { news: vec![news("TT1", 0)] });
    settle(&ctx, &mut a);
    let buttons = Some(ChatButtons { reply: "Reply".into(), read: Some("Mark as read".into()) });
    let first: Note = ("Karim Exemple (External) in Roof".into(), "Plan attached".into(), spot(ROOF, "TT1"), buttons.clone(), false);
    assert_eq!(std::mem::take(&mut told.borrow_mut().notes), [first]);
    // Its words left out, with its sound, as its card has it.
    a.run("notify.source", json!({"source": "webex", "text": false, "sound": true}));
    a.session.set_clock(NOW + 3_600, 0);
    says(&mut a, &jobs, webex::Event::News { news: vec![news("TT2", 3_600)] });
    settle(&ctx, &mut a);
    let second: Note = ("Karim Exemple (External) in Roof".into(), "New message".into(), spot(ROOF, "TT2"), buttons, true);
    assert_eq!(std::mem::take(&mut told.borrow_mut().notes), [second]);
    // Back at it: its last message is read, and nothing more is said of it.
    a.session.module = Module::Webex;
    a.session.webex_chats.rows = vec![space(ROOF, "Roof", 2)];
    let messages = vec![from("TT1", KARIM, "Karim Exemple", 1, "Plan attached"), from("TT2", KARIM, "Karim Exemple", 2, "And the stairs")];
    says(&mut a, &jobs, webex::Event::Messages { chat: ROOF.into(), messages, fresh: true, older: false });
    settle(&ctx, &mut a);
    assert_eq!((looked(&jobs), told.borrow().notes.len()), (Some(true), 0));
    let read = Job::WebexChat { job: webex::Job::Mark { chat: ROOF.into(), mark: webex::Mark::UpTo("TT2".into()) } };
    assert_eq!(jobs.borrow().iter().filter(|j| **j == read).count(), 1, "{:?}", jobs.borrow());
    let _ = std::fs::remove_dir_all(dir);
}

/// The keys: Ctrl+Z takes back nothing of the mail, Ctrl+E keeps no search for later, Escape answers what is
/// asked over the space and leaves the mail's search, and Shift+F10 opens the open space's menu.
#[test]
fn the_keys_are_the_module_s() {
    let (mut a, dir, _) = webex_app("webex-keys");
    let inbox = |a: &mut MailApp| a.session.folder_state("sample", "INBOX").messages.len();
    let first = a.session.list[0].key.to_id();
    a.session.run("list.select", &json!({"key": first})).unwrap();
    let all = inbox(&mut a);
    a.session.run("mail.delete", &json!({})).unwrap();
    a.session.webex_chats.rows = vec![space(ROOF, "Roof", 0)];
    a.run("webex.open", json!({"chat": ROOF}));
    a.session.webex_chats.window = long_space(0, 3);
    a.session.webex_chats.window.push_back(from("TT3", &me().id, "Ana Exemple", 3, "Thirty-five percent"));
    let ctx = egui::Context::default();
    settle(&ctx, &mut a);
    // Out of the box one writes in, where the keys are the text's.
    let let_go = |ctx: &egui::Context| ctx.memory_mut(|m| m.focused().inspect(|id| m.surrender_focus(*id)));
    let_go(&ctx);
    frame(&ctx, &mut a, vec![key(Key::Z, Modifiers::COMMAND)]);
    settle(&ctx, &mut a);
    assert_eq!((inbox(&mut a), a.session.undo.len()), (all - 1, 1));
    frame(&ctx, &mut a, vec![key(Key::E, Modifiers::COMMAND)]);
    settle(&ctx, &mut a);
    assert!(!a.ui.focus_search && !a.ui.conversations.focus_search, "nothing is searched here, nor when Mail is back");
    a.session.run("search.run", &json!({"query": "roof", "scope": "all"})).unwrap();
    a.ui.conversations.reading.deleting = Some("TT3".into());
    settle(&ctx, &mut a);
    assert!(a.ui.conversations.reading.deleting.is_some(), "the question is asked");
    let_go(&ctx);
    frame(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)]);
    settle(&ctx, &mut a);
    assert!(a.ui.conversations.reading.deleting.is_none(), "the question's");
    assert!(a.session.search.is_some(), "and nothing else's");
    let_go(&ctx);
    frame(&ctx, &mut a, vec![key(Key::F10, Modifiers::SHIFT)]);
    assert!(!a.ui.conversations.menu_on_open, "taken by the list");
    assert!(shown(&seen(&ctx, &mut a), "Add to Favorites"), "the open space's menu");
    let _ = std::fs::remove_dir_all(dir);
}

/// "New conversation", at the head of the list and by Ctrl+N, opens its pane.
#[test]
fn new_conversation_opens_its_pane() {
    for way in ["list", "key"] {
        let (mut a, dir, _) = webex_app("webex-new-ways");
        let ctx = egui::Context::default();
        settle(&ctx, &mut a);
        match way {
            "list" => {
                let at = seen(&ctx, &mut a).into_iter().find(|(t, _)| t == "New conversation").expect("the button").1.center();
                click_at(&ctx, &mut a, at, 1, size());
            }
            _ => frame(&ctx, &mut a, vec![key(Key::N, Modifiers::COMMAND)]),
        }
        assert!(!texts_with(&seen(&ctx, &mut a), "To:").is_empty(), "{way}");
        // Escape puts it aside.
        frame(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)]);
        settle(&ctx, &mut a);
        assert!(texts_with(&seen(&ctx, &mut a), "To:").is_empty() && a.ui.conversations.new_webex_aside.is_some(), "{way}");
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// The fonts of the pictures painted, when they are given (`QUATRELLE_FRAME_FONTS`: a folder with
/// `regular.ttf`, `bold.ttf` and `rtl.ttf`): the built-in ones have no bold and no Arabic. After a first
/// frame, which installs the app's.
pub(super) fn picture_fonts(ctx: &egui::Context) {
    let painted = std::env::var_os("QUATRELLE_FRAME_PNG").is_some();
    if let Some(fonts) = std::env::var_os("QUATRELLE_FRAME_FONTS").filter(|_| painted) {
        let [regular, bold, rtl] = ["regular.ttf", "bold.ttf", "rtl.ttf"].map(|f| std::fs::read(std::path::Path::new(&fonts).join(f)).ok());
        crate::theme::install_fonts_with(ctx, regular, bold, Vec::new(), rtl);
    }
}

/// The list, its line, its note and every kind of row, painted light, dark and right to left.
#[test]
fn the_list_renders() {
    let (mut a, dir, _) = webex_app("webex-list-render");
    let at = |hours: i64| Some((NOW - hours * 3_600) * 1_000);
    let person = |id: &str, name: &str, line: &str, hours, unread| ChatRow {
        kind: ChatKind::OneOnOne,
        person: Some(format!("P-{id}")),
        last_line: line.into(),
        at: at(hours),
        ..space(id, name, unread)
    };
    let group = |id: &str, name: &str, line: &str, hours, members| ChatRow { last_line: line.into(), at: at(hours), members, ..space(id, name, 0) };
    a.session.webex_chats.rows = vec![
        ChatRow { favorite: true, ..person("Uk9PTTM", "Bruno Lemaire", "See you on Monday", 20, 0) },
        person("Uk9PTTI", "Ana Exemple", "Do we keep the room downstairs?", 1, 2),
        ChatRow { external: true, last_external: true, ..group(ROOF, "Roof project, second floor and terrace", "Karim: plan attached", 3, 5) },
        ChatRow { unread: 1, ..group("Uk9PTTQ", "", "", 50, 0) },
        group("Uk9PTTU", "Garden", "Ana: thirty-five percent", 80, 12),
    ];
    a.run("webex.open", json!({"chat": ROOF}));
    a.session.webex_chats.window = long_space(0, 4);
    a.session.webex_chats.status = Status::Offline;
    a.session.webex_chats.again = Some(NOW - NOW.rem_euclid(86_400) + 10 * 3_600 + 46 * 60);
    let (ctx, mut tex) = (egui::Context::default(), Textures::default());
    frame_with_size(&ctx, &mut a, &mut tex, vec![], None, SIZE);
    picture_fonts(&ctx);
    let pictures = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
    for (code, dark, name) in [("en", false, "light"), ("en", true, "dark"), ("ar", false, "ar"), ("fr", false, "fr")] {
        a.ui.dark = Some(dark);
        a.ui.language = code.into();
        for _ in 0..6 {
            frame_with_size(&ctx, &mut a, &mut tex, vec![], None, SIZE);
        }
        let png = pictures.as_ref().map(|d| d.join(format!("webex-list-{name}.png")));
        let (_, shapes) = frame_with_size(&ctx, &mut a, &mut tex, vec![], png, SIZE);
        let drawn = texts_of(&shapes);
        for wanted in ["New conversation", "Filter", "External", "Title unavailable", "Got it"] {
            let wanted = crate::i18n::t(wanted);
            let at = texts_with(&drawn, wanted);
            assert!(!at.is_empty(), "{name}: {wanted:?} in {drawn:?}");
            assert!(at.iter().all(|r| r.left() >= 0.0 && r.right() <= SIZE.0 as f32), "{name}: {wanted:?} at {at:?}");
        }
        assert!(!texts_with(&drawn, "10:46").is_empty(), "{name}: {drawn:?}");
        // Its ribbon: what a space offers, and no group left empty.
        for (wanted, there) in [("Quatrelle's notifications", true), ("Open in Webex", true), ("Call in Webex", true), ("Manage", false)] {
            // A button's words may be on two lines.
            let words = crate::i18n::t(wanted).split(' ').next().unwrap_or_default().to_string();
            let ribbon = a.ui.ribbon_rect.unwrap_or(egui::Rect::NOTHING);
            assert_eq!(drawn.iter().any(|(t, r)| ribbon.contains_rect(*r) && t.starts_with(&words)), there, "{name}: {wanted}");
        }
    }
    crate::i18n::set_current(crate::i18n::Lang::EN);
    let _ = std::fs::remove_dir_all(dir);
}
