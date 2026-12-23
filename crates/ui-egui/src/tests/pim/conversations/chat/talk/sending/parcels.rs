// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: files sent together in a Talk conversation. The paperclip, a drop on the conversation
//! and a paste put them in its box as chips ([`pasting`]), nothing goes before Enter, which sends them
//! with their words (`talk.sendFiles`); what isn't taken, or isn't shared, is back in the box with
//! why. What is sent without notifying anyone, and when, is in [`ways`]; [`looks`] draws them.

use std::path::{Path, PathBuf};

use quatrelle_engine::TalkParcelLeft;
use quatrelle_engine::model::pim::talk::{PARCEL_NO_ROOM, PARCEL_UNREAD, ParcelLeft};
use serde_json::Value;

use super::*;
use crate::FileAsk;
use crate::conversations::TeamsAct;
use crate::conversations::writing::voice::engine::pretend::{self, Pretence};
use crate::tests::pim::conversations::chat::CHAT;

mod looking;
mod looks;
mod pasting;
mod ways;

const BOX: &str = "Write a message";
const NOT_LATER: &str = "Files can't be sent later";
const QUIETLY: &str = "What you send here notifies no one";

/// Files of the test's, of a few bytes each, in a folder of its own.
fn files(dir: &Path, names: &[&str]) -> Vec<PathBuf> {
    names
        .iter()
        .map(|n| {
            let path = dir.join(n);
            std::fs::write(&path, b"a few bytes").unwrap();
            path
        })
        .collect()
}

fn named(paths: &[PathBuf]) -> Vec<String> {
    paths.iter().map(|p| p.to_string_lossy().into_owned()).collect()
}

/// The system's file dialog and clipboard, as the test answers for them.
#[derive(Default)]
struct Desk {
    asked: Vec<FileAsk>,
    answer: Option<Vec<PathBuf>>,
    /// The files copied in the file manager, and how many times they were read.
    files: Vec<PathBuf>,
    reads: usize,
    /// Ctrl+V was pressed and egui says nothing of it.
    unseen: bool,
    font: Option<Vec<u8>>,
}

struct Desktop(Rc<RefCell<Desk>>);

impl crate::Services for Desktop {
    fn clock(&self) -> (i64, i32) {
        (NOW, 0)
    }
    fn open_path(&mut self, _: &Path) -> Result<(), String> {
        Ok(())
    }
    fn ask_file(&mut self, ask: FileAsk) -> bool {
        self.0.borrow_mut().asked.push(ask);
        true
    }
    fn take_file_answer(&mut self) -> Option<Vec<PathBuf>> {
        self.0.borrow_mut().answer.take()
    }
    fn clipboard_files(&mut self) -> Vec<PathBuf> {
        let mut desk = self.0.borrow_mut();
        desk.reads += 1;
        desk.files.clone()
    }
    fn pasted_unseen(&mut self) -> bool {
        std::mem::take(&mut self.0.borrow_mut().unseen)
    }
    fn rtl_font(&mut self) -> Option<Vec<u8>> {
        self.0.borrow().font.clone()
    }
}

/// `r1` open and `r2` beside it, where files and later messages can be sent, the pane drawn alone:
/// what it asks of the window is done, what it sends is kept.
struct Rig {
    a: MailApp,
    dir: PathBuf,
    desk: Rc<RefCell<Desk>>,
    ctx: egui::Context,
    size: egui::Vec2,
    sent: Vec<(&'static str, Value)>,
    /// What a screen reader is told of the last frame: the names, where they are, and those on.
    controls: Vec<(String, egui::Rect)>,
    on: Vec<String>,
    _engine: Pretence,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Rig {
    fn new(name: &str) -> Rig {
        let engine = Pretence::new();
        let (mut a, dir, _) = capable(name);
        crate::conversations::paste_into(dir.join("pasted"));
        pretend::with(|p| (p.files, p.later) = (Some(true), Some(true)));
        let bob = Sender::User { id: "bob".into(), name: "Bob Exemple".into(), identity_type: None, tenant_id: None };
        let asked = ChatMessage { replyable: true, ..from("r1", 5, bob, "Is the quote ready?") };
        messages(&mut a, "r1", vec![asked]);
        let desk = Rc::new(RefCell::new(Desk::default()));
        a.services = Box::new(Desktop(desk.clone()));
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut r = Rig { a, dir, desk, ctx, size: egui::vec2(900.0, 700.0), sent: vec![], controls: vec![], on: vec![], _engine: engine };
        r.frame(vec![]);
        r
    }

    fn input(&mut self, input: RawInput) -> Vec<(String, egui::Rect)> {
        self.a.teams_files();
        let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size));
        let (a, mut acts) = (&mut self.a, Vec::new());
        let teams = a.session.module == quatrelle_engine::Module::Conversations;
        let mut out = self.ctx.run_ui(RawInput { screen_rect, focused: true, ..input }, |ui| {
            egui::CentralPanel::default().show(ui, |ui| match teams {
                true => crate::panes::conversations::chat(&a.session, &mut a.ui, ui, &mut acts),
                false => crate::panes::talk::chat(&a.session, &mut a.ui, ui, &mut acts),
            });
        });
        out.textures_delta.clear();
        for act in acts {
            match act {
                Action::Run(id @ ("talk.send" | "talk.sendFiles" | "talk.schedule" | "talk.sendPrivately" | "teams.send"), p) => {
                    self.sent.push((id, p))
                }
                act => self.a.act(act),
            }
        }
        let nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
        let place = |b: egui::accesskit::Rect| egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32));
        let label = |n: &egui::accesskit::Node| n.label().or(n.value()).map(str::to_string);
        self.controls = nodes.iter().filter_map(|(_, n)| Some((label(n)?, place(n.bounds()?)))).collect();
        let is_on = |n: &egui::accesskit::Node| n.toggled() == Some(egui::accesskit::Toggled::True);
        self.on = nodes.iter().filter(|(_, n)| is_on(n)).filter_map(|(_, n)| label(n)).collect();
        let mut shapes = Vec::new();
        out.shapes.into_iter().for_each(|s| flat(s.shape, &mut shapes));
        texts_of(&shapes)
    }

    fn frame(&mut self, events: Vec<Event>) -> Vec<(String, egui::Rect)> {
        self.input(RawInput { events, ..Default::default() })
    }

    /// A frame of the whole window, which also has the answers of the system's dialogs and the menus of
    /// the text boxes.
    fn window(&mut self, events: Vec<Event>) -> Vec<(String, egui::Rect)> {
        let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size));
        let a = &mut self.a;
        let mut out = self.ctx.run_ui(RawInput { screen_rect, focused: true, events, ..Default::default() }, |ui| a.ui(ui));
        out.textures_delta.clear();
        let mut shapes = Vec::new();
        out.shapes.into_iter().for_each(|s| flat(s.shape, &mut shapes));
        texts_of(&shapes)
    }

    /// The system's file dialog answers `paths`.
    fn answer(&mut self, paths: &[PathBuf]) {
        self.desk.borrow_mut().answer = Some(paths.to_vec());
        // The first frame of the whole window only gives it its letters.
        self.window(vec![]);
        self.window(vec![]);
        assert!(self.desk.borrow().answer.is_none(), "taken");
    }

    fn texts(&mut self) -> Vec<(String, egui::Rect)> {
        for _ in 0..3 {
            self.frame(vec![]);
        }
        self.frame(vec![])
    }

    fn sees(&mut self, text: &str) -> bool {
        self.texts().iter().any(|(t, _)| t == text)
    }

    /// Where the control or the words `label` are, once the panels have their heights.
    fn find(&mut self, label: &str) -> Option<egui::Rect> {
        let texts = self.texts();
        self.controls.iter().chain(&texts).find(|(l, _)| l == label).map(|(_, r)| *r)
    }

    fn click(&mut self, label: &str) {
        let at = self.find(label).unwrap_or_else(|| panic!("{label:?} on screen: {:?}", self.controls)).center();
        let press = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        for e in [Event::PointerMoved(at), press(true), press(false)] {
            self.frame(vec![e]);
        }
        self.frame(vec![]);
    }

    /// Words typed in the box, which is given the keyboard first.
    fn write(&mut self, words: &str) {
        self.texts();
        let id = egui::Id::unique(("teams-box", if self.a.session.module == quatrelle_engine::Module::Talk { r1() } else { CHAT.into() }));
        let at = self.ctx.read_response(id).expect("the box").rect.center();
        let press = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        for e in [Event::PointerMoved(at), press(true), press(false), Event::Text(words.into())] {
            self.frame(vec![e]);
        }
        self.frame(vec![]);
    }

    fn enter(&mut self) -> Vec<(&'static str, Value)> {
        self.sent.clear();
        self.frame(vec![key(Key::Enter, Modifiers::NONE)]);
        self.frame(vec![]);
        std::mem::take(&mut self.sent)
    }

    fn draft(&self) -> &crate::conversations::ChatDraft {
        self.a.ui.conversations.drafts.get(&r1()).expect("drawn")
    }

    /// The files let go of over the window, or held over it.
    fn drop_files(&mut self, paths: &[PathBuf]) {
        let mut input = RawInput::default();
        for p in paths {
            input.dropped_files.push(std::sync::Arc::new(LetGo(p.clone())));
        }
        self.input(input);
    }

    fn hold_files(&mut self, paths: &[PathBuf]) -> Vec<(String, egui::Rect)> {
        let held = || paths.iter().map(|p| egui::HoveredFile { path: Some(p.clone()), mime: String::new() }).collect();
        self.input(RawInput { hovered_files: held(), ..Default::default() });
        self.input(RawInput { hovered_files: held(), ..Default::default() })
    }
}

/// A private reply to message 5 of `r1`, being written.
fn private_reply() -> crate::panes::conversations::menus::PrivateDraft {
    let (account, user, name) = ("sample".into(), "bob".into(), "Bob Exemple".into());
    crate::panes::conversations::menus::PrivateDraft { account, user, name, origin: (r1(), "5".into()), text: String::new() }
}

/// A file dropped, by its path.
#[derive(Debug)]
struct LetGo(PathBuf);

impl egui::DroppedFile for LetGo {
    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

/// A shape, its groups taken apart.
fn flat(s: egui::Shape, out: &mut Vec<egui::Shape>) {
    match s {
        egui::Shape::Vec(v) => v.into_iter().for_each(|s| flat(s, out)),
        s => out.push(s),
    }
}

/// The files picked wait as chips, nothing is sent; Enter sends them together, in their order, with
/// the words as their caption, its mentions and what it answers; the box is empty after.
#[test]
fn files_wait_in_the_box_and_go_together_with_their_words() {
    let mut r = Rig::new("talk-files-together");
    let paths = files(&r.dir, &["plan.pdf", "roof.jpg"]);
    r.click("Attach a file");
    assert_eq!(r.desk.borrow().asked, [FileAsk::Attach], "the system's dialog opened");
    r.answer(&paths);
    let texts = r.texts();
    for wanted in ["plan.pdf", "roof.jpg", "11 B"] {
        assert!(texts.iter().any(|(t, _)| t == wanted), "{wanted}: {texts:?}");
    }
    assert!(r.sent.is_empty(), "nothing goes by choosing: {:?}", r.sent);
    // The keyboard is the box's: the caption is typed at once.
    r.frame(vec![Event::Text("The @Bob plan".into())]);
    let d = r.a.ui.conversations.drafts.get_mut(&r1()).unwrap();
    d.mentions = vec![crate::conversations::writing::BoxMention { chars: 4..8, user: "bob".into() }];
    r.a.ui.conversations.reading.replying = Some((r1(), "5".into()));
    let sent = r.enter();
    let asked = json!({"chat": r1(), "paths": named(&paths), "text": "The @Bob plan", "mentions": [[4, 8, "bob"]], "replyTo": "5"});
    assert_eq!(sent, [("talk.sendFiles", asked)]);
    assert_eq!(held(&r.a), (String::new(), vec![]));
    // A cross takes one away; without a word, no caption.
    r.a.act(Action::Teams(TeamsAct::Files { chat: r1(), paths: paths.clone() }));
    r.click("Remove: plan.pdf");
    assert_eq!(r.enter(), [("talk.sendFiles", json!({"chat": r1(), "paths": named(&paths[1..])}))]);
}

/// Files picked while another conversation was opened wait in the box they were picked for.
#[test]
fn files_picked_for_a_conversation_wait_there() {
    let mut r = Rig::new("talk-files-elsewhere");
    let paths = files(&r.dir, &["plan.pdf"]);
    r.click("Attach a file");
    open(&mut r.a, "r2");
    r.answer(&paths);
    assert_eq!(held(&r.a).1, ["plan.pdf"]);
    let other = row_id("sample", "r2");
    assert!(r.a.ui.conversations.drafts.get(&other).is_none_or(|d| d.parts.is_empty()) && !r.sees("plan.pdf"));
    assert!(r.enter().is_empty(), "and none goes to the other");
}

/// What can't go is said by its name, in a conversation's words.
#[test]
fn a_file_too_big_for_a_conversation_is_said() {
    let mut r = Rig::new("talk-files-big");
    let big = r.dir.join("film.mov");
    std::fs::File::create(&big).unwrap().set_len(quatrelle_engine::model::pim::teams::FILE_MAX + 1).unwrap();
    r.a.act(Action::Teams(TeamsAct::Files { chat: r1(), paths: vec![big, r.dir.join("gone.pdf")] }));
    assert!(held(&r.a).1.is_empty());
    assert!(r.sees("film.mov is bigger than a conversation takes (100 MB)") && r.sees("gone.pdf can't be read"));
}

/// No file goes with an edit nor a private reply, nor in a conversation that takes none: the paperclip
/// isn't there, and a drop does nothing.
#[test]
fn some_messages_take_no_file() {
    let mut r = Rig::new("talk-files-none");
    let paths = files(&r.dir, &["plan.pdf"]);
    let offered = |r: &mut Rig| r.find("Attach a file").is_some();
    assert!(offered(&mut r));
    r.a.ui.conversations.reading.private_draft = Some(private_reply());
    assert!(!offered(&mut r), "a private reply");
    r.drop_files(&paths);
    r.a.ui.conversations.reading.private_draft = None;
    pretend::with(|p| p.files = Some(false));
    assert!(!offered(&mut r), "a conversation that takes none");
    r.drop_files(&paths);
    assert!(!r.hold_files(&paths).iter().any(|(t, _)| t.starts_with("Drop to add")));
    assert!(r.a.ui.conversations.drafts.values().all(|d| d.parts.is_empty()), "nor taken by a drop");
}

/// The files on their way are counted over the box, which can be written in meanwhile.
#[test]
fn how_far_the_files_are_is_said() {
    let mut r = Rig::new("talk-files-going");
    assert!(!r.texts().iter().any(|(t, _)| t.starts_with("Sending files")));
    pretend::with(|p| p.parcel = Some((1, 3)));
    assert!(r.sees("Sending files: 1 of 3"));
    r.write("Meanwhile");
    assert_eq!(r.enter().len(), 1);
}

/// What `left` of files sent together was given back.
fn left(paths: &[PathBuf], text: Option<&str>, why: &[&str]) -> TalkParcelLeft {
    let mut params = json!({"chat": r1(), "paths": named(paths)});
    if let Some(text) = text {
        (params["text"], params["replyTo"]) = (json!(text), json!("5"));
    }
    let why = (0u32..).zip(why).map(|(file, why)| ParcelLeft { file, why: why.to_string() }).collect();
    TalkParcelLeft { chat: r1(), params, why }
}

/// The files that weren't shared are back in the box, before what was written since, each with why;
/// the words too when they didn't go, and what they answered. Said once.
#[test]
fn what_was_not_shared_comes_back_with_why() {
    let mut r = Rig::new("talk-files-left");
    let paths = files(&r.dir, &["plan.pdf", "roof.jpg", "since.txt"]);
    let give = |r: &mut Rig, what: TalkParcelLeft| {
        r.a.ui.conversations.drafts.clear();
        r.a.act(Action::Teams(TeamsAct::Files { chat: r1(), paths: paths[2..].to_vec() }));
        pretend::with(|p| p.left.push_back(what));
        r.texts().into_iter().map(|(t, _)| t).collect::<Vec<_>>()
    };
    // One of several, its words gone with the last.
    let seen = give(&mut r, left(&paths[1..2], None, &[PARCEL_NO_ROOM]));
    assert_eq!(held(&r.a), (String::new(), vec!["roof.jpg".to_string(), "since.txt".into()]));
    assert!(seen.iter().any(|t| t == "Not shared: roof.jpg. Your Nextcloud has no room left for this file"), "{seen:?}");
    assert!(!seen.iter().any(|t| t == "These files couldn't be shared"));
    // Several for one reason, with the words and what they answered.
    let seen = give(&mut r, left(&paths[..2], Some("The plan"), &[PARCEL_NO_ROOM, PARCEL_NO_ROOM]));
    assert_eq!(held(&r.a), ("The plan".to_string(), vec!["plan.pdf".to_string(), "roof.jpg".into(), "since.txt".into()]));
    for said in ["These files couldn't be shared", "Your Nextcloud has no room left for this file", "Replying to Bob Exemple"] {
        assert_eq!(seen.iter().filter(|t| *t == said).count(), 1, "{said}: {seen:?}");
    }
    r.a.ui.conversations.reading.replying = None;
    // Each its own.
    let seen = give(&mut r, left(&paths[..2], None, &[PARCEL_UNREAD, PARCEL_NO_ROOM]));
    for said in ["Not shared: plan.pdf. This file can't be read", "Not shared: roof.jpg. Your Nextcloud has no room left for this file"] {
        assert!(seen.iter().any(|t| t == said), "{said}: {seen:?}");
    }
    // The words alone.
    let seen = give(&mut r, left(&[], Some("The plan"), &[]));
    assert_eq!(held(&r.a), ("The plan".to_string(), vec!["since.txt".to_string()]));
    assert!(seen.iter().any(|t| t == "This message couldn't be sent"), "{seen:?}");
    assert!(r.a.session.notices.is_empty(), "its box is on screen");
    // Another conversation is open: a notice says where it is.
    open(&mut r.a, "r2");
    give(&mut r, left(&paths[..1], None, &[PARCEL_NO_ROOM]));
    assert_eq!(held(&r.a).1, ["plan.pdf", "since.txt"]);
    assert!(r.a.session.notices.iter().any(|n| n.text == "Agenda: These files couldn't be shared"));
}

/// Files given back without anyone knowing whether they went say so when they are sent again; one taken
/// away and added anew is another.
#[test]
fn files_nobody_knows_about_say_so_when_they_are_sent_again() {
    let mut r = Rig::new("talk-files-again");
    let paths = files(&r.dir, &["plan.pdf", "roof.jpg"]);
    let give = |r: &mut Rig| {
        r.a.ui.conversations.drafts.clear();
        let mut what = left(&paths, None, &[PARCEL_NO_ROOM, PARCEL_NO_ROOM]);
        what.params["again"] = json!(named(&paths));
        pretend::with(|p| p.left.push_back(what));
        r.texts();
    };
    give(&mut r);
    assert_eq!(r.enter(), [("talk.sendFiles", json!({"chat": r1(), "paths": named(&paths), "again": named(&paths)}))]);
    give(&mut r);
    r.a.ui.conversations.drafts.get_mut(&r1()).unwrap().parts.remove(1);
    r.a.act(Action::Teams(TeamsAct::Files { chat: r1(), paths: paths.clone() }));
    assert_eq!(r.enter(), [("talk.sendFiles", json!({"chat": r1(), "paths": named(&paths), "again": named(&paths[..1])}))]);
}

/// A conversation where nobody is notified stays so, and the one beside it isn't: each text says how
/// it goes.
#[test]
fn a_text_goes_as_its_conversation_was_set_to() {
    let (mut a, dir, jobs) = capable("talk-send-quiet");
    let ctx = egui::Context::default();
    a.ui.conversations.sendings.silent.insert(r1());
    let write = |a: &mut MailApp, words: &str| {
        let hint = rect_of(&texts(&ctx, a), BOX).expect("the box").center();
        let press = |pressed| Event::PointerButton { pos: hint, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        for e in [Event::PointerMoved(hint), press(true), press(false), Event::Text(words.into()), key(Key::Enter, Modifiers::NONE)] {
            frame(&ctx, a, vec![e]);
        }
        frame(&ctx, a, vec![]);
    };
    write(&mut a, "quietly");
    open(&mut a, "r2");
    write(&mut a, "aloud");
    let sent: Vec<(String, bool)> = jobs
        .borrow()
        .iter()
        .filter_map(|j| match j {
            Job::Talk { job: talk::Job::Send { text, place, .. } } => Some((text.clone(), place.silent)),
            _ => None,
        })
        .collect();
    assert_eq!(sent, [("quietly".to_string(), true), ("aloud".to_string(), false)]);
    let _ = std::fs::remove_dir_all(dir);
}

/// A command refused (here: another conversation is open) gives everything back: the files, the words
/// and their mentions, before what was written since.
#[test]
fn files_refused_come_back_with_their_words() {
    let (mut a, dir, _) = capable("talk-send-files-back");
    let paths = files(&dir, &["plan.pdf", "roof.jpg"]);
    open(&mut a, "r2");
    let params = json!({"chat": r1(), "paths": named(&paths), "text": "The @Bob plan", "mentions": [[4, 8, "bob"]]});
    a.act(Action::Run("talk.sendFiles", params.clone()));
    assert_eq!(held(&a), ("The @Bob plan".to_string(), vec!["plan.pdf".to_string(), "roof.jpg".into()]));
    let d = a.ui.conversations.drafts.get(&r1()).unwrap();
    assert_eq!((d.said(), d.mentions.len()), (Some("These files couldn't be shared"), 1));
    // Without a word, the files alone.
    let mut alone = params;
    alone.as_object_mut().unwrap().retain(|k, _| matches!(k.as_str(), "chat" | "paths"));
    a.ui.conversations.drafts.clear();
    a.act(Action::Run("talk.sendFiles", alone));
    assert_eq!(held(&a), (String::new(), vec!["plan.pdf".to_string(), "roof.jpg".into()]));
    let _ = std::fs::remove_dir_all(dir);
}

/// The whole window with the engine as it is: `words` typed in the box of `r1`.
fn typed_in_the_window(ctx: &egui::Context, a: &mut MailApp, words: &str) {
    texts(ctx, a);
    let pos = ctx.read_response(egui::Id::unique(("teams-box", r1()))).expect("the box").rect.center();
    let press = |pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    for e in [Event::PointerMoved(pos), press(true), press(false), Event::Text(words.into())] {
        frame(ctx, a, vec![e]);
    }
}

/// Enter, then a frame for what it did.
fn enter_in_the_window(ctx: &egui::Context, a: &mut MailApp) {
    for events in [vec![], vec![key(Key::Enter, Modifiers::NONE)], vec![]] {
        frame(ctx, a, events);
    }
}

/// Enter hands the worker the files and their words, silent as the conversation is, and what it says
/// of them since is seen: how far they are, then what wasn't shared, back in the box with why; the
/// words alone when they alone didn't go; everything when the account stops.
#[test]
fn files_go_to_the_worker_and_what_it_left_comes_back() {
    let (mut a, dir, jobs) = capable("talk-send-whole");
    let ctx = egui::Context::default();
    let paths = files(&dir, &["plan.pdf", "roof.jpg"]);
    a.ui.conversations.sendings.silent.insert(r1());
    let send = |a: &mut MailApp| {
        a.ui.conversations.drafts.clear();
        typed_in_the_window(&ctx, a, "The plan");
        a.act(Action::Teams(TeamsAct::Files { chat: r1(), paths: paths.clone() }));
        jobs.borrow_mut().clear();
        enter_in_the_window(&ctx, a);
        assert_eq!(held(a), (String::new(), vec![]), "they left the box");
        let asked = jobs.borrow().iter().find_map(|j| match j {
            Job::Talk { job: talk::Job::Parcel { ask, parcel, .. } } => Some((*ask, parcel.clone())),
            _ => None,
        });
        let (ask, parcel) = asked.expect("asked of the worker");
        assert_eq!((parcel.files, parcel.caption.as_str(), parcel.place.silent), (named(&paths), "The plan", true));
        ask
    };
    let done = |a: &mut MailApp, ask, left: Vec<(u32, &str)>, caption_left| {
        let left = left.into_iter().map(|(file, why)| ParcelLeft { file, why: why.into() }).collect();
        a.session.apply(talk_event(talk::Event::ParcelDone { account: "sample".into(), ask, left, caption_left }));
        texts(&ctx, a).into_iter().map(|(t, _)| t).collect::<Vec<_>>()
    };
    let ask = send(&mut a);
    assert!(rect_of(&texts(&ctx, &mut a), "Sending files: 0 of 2").is_some());
    a.session.apply(talk_event(talk::Event::ParcelStep { account: "sample".into(), ask, done: 1, of: 2 }));
    assert!(rect_of(&texts(&ctx, &mut a), "Sending files: 1 of 2").is_some());
    let seen = done(&mut a, ask, vec![(1, PARCEL_NO_ROOM)], false);
    assert_eq!(held(&a), (String::new(), vec!["roof.jpg".to_string()]));
    assert!(seen.iter().any(|t| t == "Not shared: roof.jpg. Your Nextcloud has no room left for this file"), "{seen:?}");
    assert!(!seen.iter().any(|t| t.starts_with("Sending files")));

    let ask = send(&mut a);
    let seen = done(&mut a, ask, vec![], true);
    assert_eq!(held(&a), ("The plan".to_string(), vec![]));
    assert!(seen.iter().any(|t| t == "This message couldn't be sent"), "{seen:?}");

    let ask = send(&mut a);
    done(&mut a, ask, vec![(0, PARCEL_NO_ROOM), (1, PARCEL_NO_ROOM)], true);
    assert_eq!(held(&a), ("The plan".to_string(), vec!["plan.pdf".to_string(), "roof.jpg".into()]));

    let ask = send(&mut a);
    done(&mut a, ask, vec![], false);
    assert_eq!(held(&a), (String::new(), vec![]), "all of them there: nothing comes back");
    let _ = std::fs::remove_dir_all(dir);
}

/// What an agent's files couldn't do is said by a notice, the conversation and the files named: what
/// the user is writing isn't mixed with an agent's words, even in the conversation on screen.
#[test]
fn what_an_agent_could_not_share_is_a_notice() {
    let (mut a, dir, _) = capable("talk-send-agent");
    let ctx = egui::Context::default();
    let paths = files(&dir, &["plan.pdf", "roof.jpg"]);
    typed_in_the_window(&ctx, &mut a, "Mine");
    let params = json!({"chat": r1(), "paths": named(&paths), "text": "The agent's"});
    for (left, words, said) in [
        (vec![(1, PARCEL_NO_ROOM)], false, "Agenda: Not shared: roof.jpg. Your Nextcloud has no room left for this file"),
        (
            vec![(0, PARCEL_NO_ROOM), (1, PARCEL_NO_ROOM)],
            true,
            "Agenda: Not shared: plan.pdf, roof.jpg. Your Nextcloud has no room left for this file",
        ),
        (vec![(0, PARCEL_UNREAD), (1, PARCEL_NO_ROOM)], true, "Agenda: Not shared: plan.pdf, roof.jpg"),
        (vec![], true, "Agenda: This message couldn't be sent"),
    ] {
        a.session.notices.clear();
        let ask = a.session.run_for_agent("talk.sendFiles", &params).unwrap()["ask"].as_u64().unwrap();
        let left = left.into_iter().map(|(file, why)| ParcelLeft { file, why: why.into() }).collect();
        a.session.apply(talk_event(talk::Event::ParcelDone { account: "sample".into(), ask, left, caption_left: words }));
        texts(&ctx, &mut a);
        assert_eq!(held(&a), ("Mine".to_string(), vec![]));
        let notices: Vec<&str> = a.session.notices.iter().map(|n| n.text.as_str()).collect();
        assert_eq!(notices, [said]);
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// One bad file among them (gone since it was picked) and none goes: all are back but that one, with
/// the words, and it is said.
#[test]
fn a_file_gone_since_it_was_picked_keeps_the_others_in_the_box() {
    let (mut a, dir, jobs) = capable("talk-send-gone");
    let ctx = egui::Context::default();
    let paths = files(&dir, &["plan.pdf", "roof.jpg"]);
    typed_in_the_window(&ctx, &mut a, "The plan");
    a.act(Action::Teams(TeamsAct::Files { chat: r1(), paths: paths.clone() }));
    std::fs::remove_file(&paths[1]).unwrap();
    enter_in_the_window(&ctx, &mut a);
    assert!(!jobs.borrow().iter().any(|j| matches!(j, Job::Talk { job: talk::Job::Parcel { .. } })), "nothing goes");
    assert_eq!(held(&a), ("The plan".to_string(), vec!["plan.pdf".to_string()]));
    let seen = texts(&ctx, &mut a);
    assert!(rect_of(&seen, "roof.jpg can't be read").is_some() && rect_of(&seen, "These files couldn't be shared").is_some(), "{seen:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// A text for later goes to the worker with its time, or, where the engine takes none, is back in the
/// box with it: never both, nor neither.
#[test]
fn a_text_for_later_goes_or_is_back() {
    let (mut a, dir, jobs) = capable("talk-send-whole-later");
    let ctx = egui::Context::default();
    let at = NOW + 3_600;
    typed_in_the_window(&ctx, &mut a, "The plan");
    a.ui.conversations.drafts.get_mut(&r1()).unwrap().go = Some(at);
    jobs.borrow_mut().clear();
    enter_in_the_window(&ctx, &mut a);
    let went = jobs.borrow().iter().any(|j| match j {
        Job::Talk { job: talk::Job::MakeLater { later, .. } } => later.text == "The plan" && later.at == at,
        _ => false,
    });
    let d = a.ui.conversations.drafts.get(&r1()).unwrap();
    assert_eq!((d.text.as_str(), d.go), if went { ("", None) } else { ("The plan", Some(at)) });
    assert_eq!(went, a.session.talk_can_schedule(&r1()));
    let _ = std::fs::remove_dir_all(dir);
}
