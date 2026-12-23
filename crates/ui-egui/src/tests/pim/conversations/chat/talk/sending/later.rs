// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: messages the server sends later: the line under the bar, their window where one is
//! changed or deleted, and one that wasn't made, back in the box with why. With
//! `QUATRELLE_FRAME_PNG` set to a folder, the window is painted there: light, dark, in Arabic.

use quatrelle_engine::model::pim::talk::{LaterError, NewLater, TalkLater};

use super::super::super::super::list::follow_up::{Textures, frame_with_size};
use super::*;
use crate::panes::talk::later;

const MAYBE: &str = "It may have been scheduled: look at the list before trying again";
const AWAY: &str = "Nextcloud can't be reached right now";
const NO_LONGER: &str = "This message is no longer scheduled";

fn one(id: &str, text: &str) -> TalkLater {
    TalkLater { id: id.into(), text: text.into(), at: NOW + 3_600, ..Default::default() }
}

/// The app with `r1` open, `list` waiting there.
struct App {
    a: MailApp,
    dir: std::path::PathBuf,
    jobs: Shared<Job>,
    ctx: egui::Context,
}

impl App {
    fn of(name: &str, list: Vec<TalkLater>) -> App {
        let (a, dir, jobs) = capable(name);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut w = App { a, dir, jobs, ctx };
        w.texts();
        let asked = w.asked();
        assert!(matches!(asked[..], [talk::Job::Laters { .. }]), "the line asks for the list, once: {asked:?}");
        w.read(ask_of(&asked[0]), Ok(list));
        w
    }

    /// With the window opened from the line.
    fn window(name: &str, list: Vec<TalkLater>) -> App {
        let mut w = App::of(name, list);
        w.click("Show");
        assert!(w.sees("Scheduled messages"));
        let asked = w.asked();
        assert!(matches!(asked[..], [talk::Job::Laters { .. }]), "read again as it opens: {asked:?}");
        let list = w.a.session.talk_chats.laters(&r1()).unwrap().list.clone().unwrap();
        w.read(ask_of(&asked[0]), Ok(list));
        w
    }

    fn texts(&mut self) -> Vec<(String, egui::Rect)> {
        for _ in 0..30 {
            frame(&self.ctx, &mut self.a, vec![]);
        }
        texts(&self.ctx, &mut self.a)
    }

    fn sees(&mut self, text: &str) -> bool {
        rect_of(&self.texts(), text).is_some()
    }

    fn press_at(&mut self, at: egui::Pos2) {
        let press = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        for e in [Event::PointerMoved(at), press(true), press(false)] {
            frame(&self.ctx, &mut self.a, vec![e]);
        }
    }

    /// `text` clicked where it was drawn last.
    fn click(&mut self, text: &str) {
        let seen = self.texts();
        let at = seen.iter().rev().find(|(t, _)| t == text).unwrap_or_else(|| panic!("{text:?} in {seen:?}")).1.center();
        self.press_at(at);
    }

    /// The ⋯ of the message whose time is drawn on row `n`, and `entry` in its menu.
    fn pick(&mut self, text: &str, entry: &str) {
        let seen = self.texts();
        let words = rect_of(&seen, text).unwrap_or_else(|| panic!("{text:?} in {seen:?}"));
        self.press_at(egui::pos2(words.left() - 8.0 + 556.0 - 15.0, words.top() - 12.0));
        self.click(entry);
    }

    fn key(&mut self, k: Key) {
        frame(&self.ctx, &mut self.a, vec![key(k, Modifiers::NONE)]);
    }

    /// What was asked of the worker of these messages since.
    fn asked(&self) -> Vec<talk::Job> {
        let of = |j: Job| match j {
            Job::Talk {
                job: job @ (talk::Job::Laters { .. } | talk::Job::MakeLater { .. } | talk::Job::ChangeLater { .. } | talk::Job::DropLater { .. }),
            } => Some(job),
            _ => None,
        };
        self.jobs.borrow_mut().drain(..).filter_map(of).collect()
    }

    fn read(&mut self, ask: u64, result: Result<Vec<TalkLater>, LaterError>) {
        self.a.session.apply(talk_event(talk::Event::LatersRead { account: "sample".into(), room: "r1".into(), ask, result }));
    }

    fn done(&mut self, ask: u64, error: Option<LaterError>) {
        self.a.session.apply(talk_event(talk::Event::LaterDone { account: "sample".into(), room: "r1".into(), ask, error }));
    }

    fn form(&mut self) -> &mut later::LaterForm {
        match &mut self.a.ui.dialog {
            Some(Dialog::TalkLater(f)) => f,
            other => panic!("the window is there: {other:?}"),
        }
    }

    fn said(&self) -> Option<&'static str> {
        self.a.ui.conversations.drafts.get(&r1()).and_then(|d| d.said())
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn ask_of(job: &talk::Job) -> u64 {
    match job {
        talk::Job::Laters { ask, .. } | talk::Job::MakeLater { ask, .. } | talk::Job::ChangeLater { ask, .. } | talk::Job::DropLater { ask, .. } => {
            *ask
        }
        other => panic!("{other:?}"),
    }
}

/// A server that doesn't send later shows nothing of it, and isn't asked.
#[test]
fn nothing_is_offered_where_the_server_doesnt_send_later() {
    let (mut a, dir, jobs) = capable("talk-later-offered");
    let caps = NextcloudCaps { talk: true, chat: true, max_length: 32_000, ..Default::default() };
    a.session.apply(MailEvent::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    let seen = texts(&egui::Context::default(), &mut a);
    assert!(rect_of(&seen, "Write a message").is_some() && !seen.iter().any(|(t, _)| t.starts_with("Scheduled messages")), "{seen:?}");
    assert!(later::open(&a.session, &r1()).is_none());
    assert!(!jobs.borrow().iter().any(|j| matches!(j, Job::Talk { job: talk::Job::Laters { .. } })), "nor asked of the server");
    let _ = std::fs::remove_dir_all(dir);
}

/// The line says how many as the list does, and opens the window; without any there is none, and
/// the server isn't asked at every frame.
#[test]
fn the_line_counts_what_waits_and_opens_the_window() {
    let mut w = App::of("talk-later-line", vec![one("12", "The quote is ready"), one("13", "See you")]);
    assert!(w.sees("Scheduled messages: 2"));
    w.click("Show");
    assert!(w.sees("The quote is ready") && w.sees("See you"));
    let asked = w.asked();
    assert_eq!(asked.len(), 1, "{asked:?}");
    w.read(ask_of(&asked[0]), Ok(vec![]));
    assert!(w.sees("No message is scheduled here"));
    w.key(Key::Escape);
    assert!(w.a.ui.dialog.is_none() && !w.sees("Scheduled messages: 2"));
    assert_eq!(w.asked(), [], "the room says two wait, the list none: not asked again at once");
}

/// Refused at once, or by the server later, a message comes back in its box with why. When the
/// answer was lost, it is never said that it couldn't be scheduled: it may have been.
#[test]
fn a_message_that_wasnt_scheduled_comes_back_in_the_box() {
    let mut w = App::of("talk-later-refused", vec![]);
    let given = |at: i64| Action::Run("talk.schedule", json!({"chat": r1(), "text": "See you", "at": at}));
    w.a.act(given(NOW - 60));
    assert_eq!((held(&w.a).0.as_str(), w.said()), ("See you", Some("Pick a time in the future.")));
    for (why, said) in [
        (LaterError::MaybeMade, MAYBE),
        (LaterError::Offline, AWAY),
        (LaterError::Time, "Pick a time in the future."),
        (LaterError::Refused { status: 400 }, "This message couldn't be scheduled"),
    ] {
        w.a.ui.conversations.drafts.clear();
        w.a.act(given(NOW + 3_600));
        w.texts();
        assert_eq!(held(&w.a).0, "", "on its way");
        let asked = w.asked();
        let talk::Job::MakeLater { ask, later: NewLater { text, at, .. }, .. } = &asked[0] else { panic!("{asked:?}") };
        assert_eq!((text.as_str(), *at, asked.len()), ("See you", NOW + 3_600, 1));
        w.done(*ask, Some(why));
        w.read(*ask, Ok(vec![]));
        w.texts();
        assert_eq!((held(&w.a).0.as_str(), w.said()), ("See you", Some(said)));
        assert_eq!(w.asked(), [], "never asked again on its own");
    }
    w.a.ui.conversations.drafts.clear();
    w.a.session.apply(talk_event(talk::Event::Status { account: "sample".into(), status: Status::Offline }));
    w.a.act(given(NOW + 3_600));
    assert_eq!((held(&w.a).0.as_str(), w.said()), ("See you", Some(AWAY)));
}

/// The conversation left while its message was being scheduled: the words are kept, and it is said.
#[test]
fn a_conversation_left_meanwhile_is_said() {
    let mut w = App::of("talk-later-left", vec![]);
    w.a.act(Action::Run("talk.schedule", json!({"chat": r1(), "text": "See you", "at": NOW + 3_600})));
    w.texts();
    let ask = ask_of(&w.asked()[0]);
    w.a.session.apply(talk_event(talk::Event::Gone { account: "sample".into(), room: "r1".into() }));
    w.done(ask, Some(LaterError::Gone));
    w.texts();
    assert_eq!(w.a.session.notices.last().map(|n| n.text.as_str()), Some("This conversation is no longer there"));
    assert_eq!(held(&w.a).0, "See you");
}

/// Quatrelle closed before the server has answered: it is asked first, as for files on their way; an
/// answer, whichever, and nothing is.
#[test]
fn a_message_being_scheduled_is_said_before_quatrelle_closes() {
    const GOING: &str = "Messages being scheduled: 1. They may not be if Quatrelle closes now: wait a moment, or close anyway.";
    let mut w = App::of("talk-later-close", vec![]);
    assert!(!w.a.ask_about_lost(false));
    for answer in [None, Some(LaterError::Refused { status: 403 })] {
        w.a.act(Action::Run("talk.schedule", json!({"chat": r1(), "text": "See you", "at": NOW + 3_600})));
        w.texts();
        let ask = ask_of(&w.asked()[0]);
        assert!(w.a.ask_about_lost(false) && w.sees(GOING), "{answer:?}");
        w.a.ui.dialog = None;
        w.done(ask, answer);
        w.read(ask, Ok(vec![]));
        assert!(!w.a.ask_about_lost(false), "{answer:?}");
    }
}

/// Another conversation, or the mail, is on screen as the server refuses: the words are back in the
/// box they were written in, and a notice says which.
#[test]
fn a_refusal_while_elsewhere_names_the_conversation() {
    let mut w = App::of("talk-later-elsewhere", vec![]);
    for (elsewhere, why, said) in [
        (true, LaterError::Refused { status: 403 }, "This message couldn't be scheduled"),
        (true, LaterError::MaybeMade, MAYBE),
        (false, LaterError::Offline, "This message couldn't be scheduled"),
    ] {
        w.a.session.module = quatrelle_engine::Module::Talk;
        open(&mut w.a, "r1");
        w.a.ui.conversations.drafts.clear();
        w.asked();
        w.a.session.notices.clear();
        w.a.act(Action::Run("talk.schedule", json!({"chat": r1(), "text": "See you", "at": NOW + 3_600})));
        w.texts();
        let ask = w.asked().iter().find_map(|j| if let talk::Job::MakeLater { ask, .. } = j { Some(*ask) } else { None }).expect("asked");
        if elsewhere {
            open(&mut w.a, "r2")
        } else {
            w.a.session.module = quatrelle_engine::Module::Mail
        }
        w.done(ask, Some(why));
        w.texts();
        assert_eq!(held(&w.a).0, "See you", "kept in its box");
        let name = w.a.session.talk_chats.row(&r1()).unwrap().name.clone();
        let notices: Vec<&str> = w.a.session.notices.iter().map(|n| n.text.as_str()).collect();
        assert_eq!(notices, [format!("{name}: {said}")], "{why:?}");
    }
}

/// A message is changed in the window, its time as the user's clock says it: the form stays until
/// the server has answered, and a refusal leaves in it what was typed.
#[test]
fn a_message_is_changed_and_kept_until_it_is() {
    let mut w = App::window("talk-later-change", vec![one("12", "The quote is ready"), one("13", "See you")]);
    w.pick("See you", "Change…");
    assert!(w.sees("Change a scheduled message") && !w.sees("The quote is ready"));
    let e = w.form().editing.as_mut().expect("the form");
    assert_eq!((e.id.as_str(), e.text.as_str()), ("13", "See you"));
    let was = (e.day.clone(), e.time.clone());
    (e.text, e.time) = ("See you there".into(), "99:99".into());
    assert!(w.sees("Pick a time in the future."));
    w.click("Save");
    assert_eq!(w.asked(), [], "without a time, nothing is asked");
    w.form().editing.as_mut().unwrap().time = was.1;
    w.click("Save");
    w.texts();
    let asked = w.asked();
    let [talk::Job::ChangeLater { ask, id, later, .. }] = &asked[..] else { panic!("{asked:?}") };
    assert_eq!((id.as_str(), later.text.as_str(), later.at), ("13", "See you there", (NOW + 3_600) / 60 * 60));
    w.click("Save");
    w.key(Key::Escape);
    assert!(w.asked().is_empty() && w.form().editing.is_some(), "asked once, and not left meanwhile");
    // Refused: said there, the words kept, and they can be tried again.
    w.done(*ask, Some(LaterError::Offline));
    w.read(*ask, Err(LaterError::Offline));
    assert!(w.sees(AWAY));
    assert_eq!(w.form().editing.as_ref().map(|e| e.text.as_str()), Some("See you there"));
    w.click("Save");
    w.texts();
    let ask = ask_of(&w.asked()[0]);
    w.done(ask, None);
    w.texts();
    assert!(w.form().editing.is_some(), "until the list says how it is now");
    w.read(ask, Ok(vec![one("12", "The quote is ready"), one("13", "See you there")]));
    assert!(w.sees("See you there") && w.sees("Scheduled messages") && w.form().editing.is_none());
}

/// A message sent while it was being changed: it can't be saved, and its words aren't lost.
#[test]
fn a_message_sent_meanwhile_is_no_longer_changed() {
    let mut w = App::window("talk-later-sent", vec![one("12", "See you")]);
    w.pick("See you", "Change…");
    w.form().editing.as_mut().unwrap().text = "See you there".into();
    w.read(0, Ok(vec![]));
    assert!(w.sees(NO_LONGER));
    w.click("Save");
    assert_eq!((w.asked(), w.form().editing.as_ref().map(|e| e.text.as_str())), (vec![], Some("See you there")));
    w.key(Key::Escape);
    assert!(w.sees("No message is scheduled here"), "back to the list");
}

/// Deleting is asked: Esc and Enter are a no, a click as the question appears too.
#[test]
fn a_message_is_deleted_only_after_a_question() {
    let mut w = App::window("talk-later-delete", vec![one("12", "The quote is ready"), one("13", "See you")]);
    for no in [Key::Escape, Key::Enter] {
        w.pick("See you", "Delete");
        assert!(w.sees("Delete this scheduled message? It won't be sent.") && w.sees("See you") && !w.sees("The quote is ready"));
        w.key(no);
        assert!(w.sees("The quote is ready"), "back to the list on {no:?}");
    }
    w.pick("See you", "Delete");
    let seen = w.texts();
    let yes = seen.iter().rev().find(|(t, _)| t == "Delete").unwrap().1.center();
    w.key(Key::Escape);
    w.pick("See you", "Delete");
    // The question is just there, laid out, and the pointer where its yes is.
    for _ in 0..10 {
        frame(&w.ctx, &mut w.a, vec![]);
    }
    w.press_at(yes);
    assert_eq!((w.asked(), w.form().deleting.as_ref().map(|(id, _)| id.as_str())), (vec![], Some("13")), "too soon to be meant");
    w.click("Delete");
    w.texts();
    let asked = w.asked();
    let [talk::Job::DropLater { ask, id, .. }] = &asked[..] else { panic!("{asked:?}") };
    assert_eq!(id, "13");
    w.done(*ask, Some(LaterError::Gone));
    w.read(*ask, Ok(vec![one("12", "The quote is ready")]));
    assert!(w.sees(NO_LONGER) && w.sees("The quote is ready") && !w.sees("See you"));
}

/// One the server says it didn't send may have gone: it is said so, never as a plain failure; what
/// a message answers and that nobody is notified are said too, a long one cut, its ⋯ named.
#[test]
fn a_message_says_how_it_goes_and_what_became_of_it() {
    let list = vec![
        TalkLater { failed: true, at: NOW - 600, ..one("12", "The quote is ready") },
        TalkLater { silent: true, answers: Some("Is it\u{202E} ready?\nSoon".into()), ..one("13", &"See you ".repeat(4_000)) },
    ];
    let mut w = App::window("talk-later-shown", list);
    let seen = w.texts();
    for said in ["The server says this one wasn't sent: look at the conversation first", "Silent", "In answer to “Is it ready? Soon”"] {
        assert!(rect_of(&seen, said).is_some(), "{said}: {seen:?}");
    }
    let long = seen.iter().find(|(t, _)| t.starts_with("See you See")).expect("the long one");
    assert!(long.0.chars().count() <= 300 && long.0.ends_with('…'));
    assert!(rect_of(&seen, "Close").is_some());
    assert!(labelled(&w.ctx, &mut w.a).iter().any(|(l, _)| l == "More actions: The quote is ready"));
}

/// Offline, the window says so and asks nothing; it reads the list once the server is back.
#[test]
fn the_window_waits_for_the_server() {
    let mut w = App::of("talk-later-away", vec![]);
    w.a.session.apply(talk_event(talk::Event::Status { account: "sample".into(), status: Status::Offline }));
    w.a.ui.dialog = Some(Dialog::TalkLater(Box::new(later::LaterForm { chat: r1(), name: "Agenda".into(), ..Default::default() })));
    assert!(w.sees(AWAY));
    assert_eq!(w.asked(), []);
    w.a.session.apply(talk_event(talk::Event::Status { account: "sample".into(), status: Status::UpToDate }));
    assert!(!w.sees(AWAY));
    assert_eq!(w.asked().len(), 1);
}

/// The thread a message goes in is named wherever the message is: in the list, as it is changed, before it
/// is deleted. One whose title isn't known here is said to be in a thread all the same.
#[test]
fn the_thread_a_message_goes_in_is_named() {
    let list = vec![
        TalkLater { thread: Some(5), ..one("11", "The crane comes.") },
        TalkLater { thread: Some(9), ..one("12", "It is late.") },
        one("13", "See you."),
    ];
    let mut w = App::window("talk-later-thread", list);
    let count = |w: &mut App, text: &str| w.texts().iter().filter(|(t, _)| t == text).count();
    assert_eq!(count(&mut w, "In a thread"), 2, "nothing said which: {:?}", w.texts());
    w.a.session.talk_chats.threads.apart = true;
    let caps = NextcloudCaps { talk: true, chat: true, threads: true, later: true, ..Default::default() };
    w.a.session.apply(MailEvent::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    let delivery = quatrelle_engine::model::pim::teams::ThreadSummary { root: "5".into(), title: Some("Delivery".into()), ..Default::default() };
    w.a.session.apply(talk_event(talk::Event::Threads { account: "sample".into(), room: "r1".into(), threads: vec![delivery], up_to: 9 }));
    let named = "In the thread “Delivery”";
    assert_eq!((count(&mut w, named), count(&mut w, "In a thread")), (1, 1), "{:?}", w.texts());
    w.form().deleting = Some(("11".into(), None));
    assert_eq!(count(&mut w, named), 1);
    w.form().deleting = None;
    w.form().editing = Some(later::Editing { id: "11".into(), text: "The crane comes.".into(), ..Default::default() });
    assert_eq!(count(&mut w, named), 1);
}

/// The window painted, light, dark and in Arabic: the list, the form, the question; and the line.
#[test]
fn the_window_light_dark_and_arabic() {
    let pictures = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
    let list = || {
        vec![
            TalkLater { failed: true, at: NOW - 600, ..one("11", "The crane comes on Monday at eight.") },
            TalkLater {
                silent: true,
                answers: Some("Is the quote ready?".into()),
                ..one("12", "Yes, I'm sending it this afternoon.\nTell me if you need the plans too.")
            },
            TalkLater { at: NOW + 90_000, thread: Some(5), ..one("13", &"The site stays closed on Friday, see you on Monday. ".repeat(12)) },
        ]
    };
    for (name, lang, dark) in [
        ("light", "fr", false),
        ("dark", "en", true),
        ("arabic", "ar", false),
        ("form", "fr", false),
        ("formdark", "fr", true),
        ("question", "fr", false),
        ("menu", "fr", false),
        ("line", "fr", false),
        ("back", "fr", false),
    ] {
        let (mut a, dir, _) = capable("talk-later-frame");
        (a.ui.dark, a.ui.language) = (Some(dark), lang.into());
        a.session.apply(talk_event(talk::Event::LatersRead { account: "sample".into(), room: "r1".into(), ask: 0, result: Ok(list()) }));
        let (ctx, mut tex) = (egui::Context::default(), Textures::default());
        if let Some(font) = std::env::var_os("QUATRELLE_FRAME_RTL_FONT").filter(|_| lang == "ar").and_then(|p| std::fs::read(p).ok()) {
            crate::theme::install_fonts_with(&ctx, None, None, Vec::new(), Some(font));
            a.ui.fonts_ready = true;
        }
        if name == "back" {
            let params = json!({"chat": r1(), "text": "See you", "at": NOW + 3_600});
            let e = quatrelle_engine::CmdError::Failed(MAYBE.into());
            crate::panes::conversations::refused(&mut a.ui.conversations, None, "talk.schedule", &params, &e);
        } else if name != "line" {
            let Some(Action::Dialog(d)) = later::open(&a.session, &r1()) else { panic!("no window") };
            a.ui.dialog = Some(d);
        }
        for _ in 0..30 {
            frame_with_size(&ctx, &mut a, &mut tex, vec![], None, SIZE);
        }
        a.session.apply(talk_event(talk::Event::LatersRead { account: "sample".into(), room: "r1".into(), ask: 0, result: Ok(list()) }));
        if let Some(Dialog::TalkLater(f)) = a.ui.dialog.as_mut() {
            match name {
                "form" | "formdark" => {
                    let words = "Yes, I'm sending it this afternoon.".to_string();
                    f.editing = Some(later::Editing { id: "12".into(), text: words, day: "2030-01-07".into(), time: "14:30".into(), saving: None });
                }
                "question" => f.deleting = Some(("12".into(), None)),
                _ => {}
            }
        }
        for _ in 0..30 {
            frame_with_size(&ctx, &mut a, &mut tex, vec![], None, SIZE);
        }
        if name == "menu" {
            let at =
                settled_text_at(&ctx, &mut a, "The crane comes on Monday at eight.", egui::vec2(SIZE.0 as f32, SIZE.1 as f32)).expect("the list");
            for event in [None, Some(true), Some(false)] {
                let press = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Secondary, pressed, modifiers: Modifiers::NONE };
                frame_with_size(&ctx, &mut a, &mut tex, vec![event.map_or(Event::PointerMoved(at), press)], None, SIZE);
            }
            for _ in 0..30 {
                frame_with_size(&ctx, &mut a, &mut tex, vec![], None, SIZE);
            }
        }
        let png = pictures.as_ref().map(|d| d.join(format!("talk-a3-{name}.png")));
        let (_, shapes) = frame_with_size(&ctx, &mut a, &mut tex, vec![], png, SIZE);
        let seen = texts_of(&shapes);
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(SIZE.0 as f32, SIZE.1 as f32));
        assert!(
            seen.iter().filter(|(t, _)| t.starts_with("The crane") || t.starts_with("Yes, I'm")).all(|(_, r)| bounds.contains_rect(*r)),
            "{name}"
        );
        crate::i18n::set_current(crate::i18n::Lang::EN);
        let _ = std::fs::remove_dir_all(dir);
    }
}
