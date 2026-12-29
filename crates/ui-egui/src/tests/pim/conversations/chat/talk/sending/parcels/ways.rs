// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: how what is written in a Talk conversation goes, chosen in the clock's menu and said over
//! the box: without notifying anyone, for the conversation until it is taken back, and when, for one
//! message. Choosing sends nothing. Files and a time don't go together, and it is said.

use quatrelle_engine::model::NextcloudCaps;
use quatrelle_engine::model::dates;

use super::*;
use crate::conversations::TeamsAct;
use crate::conversations::writing::voice::Taking;

const QUIET: &str = "Send without notifying";
const LATER: &str = "Send later";
const PAST: &str = "Pick a time in the future.";

/// What is said over the box of a message that goes at `at`.
fn when(at: i64) -> String {
    format!("Will be sent {}", dates::full_time(at, &dates::Clock::new(NOW, 0)))
}

/// Chosen in the menu, said in so many words over the box until its cross; it holds for texts, files
/// and later messages, in this conversation alone.
#[test]
fn nobody_is_notified_until_it_is_taken_back() {
    let mut r = Rig::new("talk-quiet");
    assert!(!r.sees(QUIETLY));
    r.click(LATER);
    r.click(QUIET);
    assert!(r.sees(QUIETLY) && r.sent.is_empty());
    // The keyboard is the box's again.
    r.frame(vec![Event::Text("Hush".into())]);
    assert_eq!(r.enter(), [("talk.send", json!({"chat": r1(), "text": "Hush", "bold": [], "italic": [], "silent": true}))]);
    assert!(r.sees(QUIETLY), "it stays");
    let paths = files(&r.dir, &["plan.pdf"]);
    r.a.act(Action::Teams(TeamsAct::Files { chat: r1(), paths: paths.clone() }));
    assert_eq!(r.enter(), [("talk.sendFiles", json!({"chat": r1(), "paths": named(&paths), "silent": true}))]);
    // Set in the menu, as a screen reader hears it.
    r.click(LATER);
    r.frame(vec![]);
    assert!(r.on.iter().any(|l| l == QUIET), "{:?}", r.on);
    r.frame(vec![key(Key::Escape, Modifiers::NONE)]);
    open(&mut r.a, "r2");
    assert!(!r.sees(QUIETLY), "the one beside it notifies");
    open(&mut r.a, "r1");
    r.click("Notify again");
    assert!(!r.sees(QUIETLY));
    r.write("Aloud");
    assert_eq!(r.enter()[0].1.get("silent"), None);
}

/// The server makes no poll without notifying: where nobody is to be notified, that is said where one
/// is asked for and in its window, and nowhere else.
#[test]
fn a_poll_notifies_all_the_same_and_says_so() {
    const NOTIFIES: &str = "A poll notifies people all the same";
    let mut r = Rig::new("talk-quiet-poll");
    let caps = NextcloudCaps { talk: true, chat: true, max_length: 32_000, silent: true, captions: true, polls: true, ..Default::default() };
    r.a.session.apply(MailEvent::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    for quiet in [false, true] {
        if quiet {
            r.a.ui.conversations.sendings.silent.insert(r1());
        }
        r.click("Attach a file");
        assert_eq!((r.sees("Create a poll…"), r.sees(NOTIFIES)), (true, quiet));
        r.click("Create a poll…");
        assert!(matches!(r.a.ui.dialog, Some(Dialog::TalkPoll(_))));
        for _ in 0..4 {
            r.window(vec![]);
        }
        let seen = r.window(vec![]);
        assert_eq!(seen.iter().any(|(t, _)| t == NOTIFIES), quiet, "{seen:?}");
        r.a.ui.dialog = None;
    }
}

/// It is said over a recording too, which goes the same way; not over a private reply, which goes
/// elsewhere.
#[test]
fn what_it_holds_for_says_so() {
    let mut r = Rig::new("talk-quiet-where");
    r.a.ui.conversations.sendings.silent.insert(r1());
    r.a.ui.conversations.sound.taking = Some(Taking { chat: r1(), ..Default::default() });
    let (line, stop) = (r.find(QUIETLY).expect("over the recording"), r.find("Stop").expect("the recording"));
    assert!(line.bottom() <= stop.top(), "{line:?} {stop:?}");
    r.click("Notify again");
    assert!(!r.a.ui.conversations.sendings.quiet(&r1()));
    r.a.ui.conversations.sound.taking = None;
    r.a.ui.conversations.sendings.silent.insert(r1());
    r.a.ui.conversations.reading.private_draft = Some(private_reply());
    assert!(r.sees("Private reply to Bob Exemple") && !r.sees(QUIETLY));
}

/// A server that would notify of a file all the same takes none while nobody is to be notified; one
/// that does neither has no clock.
#[test]
fn only_what_the_server_holds_to_is_offered() {
    let mut r = Rig::new("talk-quiet-old");
    let caps = |r: &mut Rig, silent| {
        let caps = NextcloudCaps { talk: true, chat: true, max_length: 32_000, silent, ..Default::default() };
        r.a.session.apply(MailEvent::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    };
    pretend::with(|p| p.later = Some(false));
    caps(&mut r, true);
    assert!(r.find(LATER).is_none() && r.find("Attach a file").is_some());
    r.click(QUIET);
    r.click(QUIET);
    assert!(r.sees(QUIETLY) && r.find("Attach a file").is_none());
    r.click("Notify again");
    assert!(r.find("Attach a file").is_some());
    caps(&mut r, false);
    assert!(r.find(QUIET).is_none() && r.find(LATER).is_none());
}

/// The time chosen is said over the box and nothing goes; Enter hands the message to the server with
/// it, then it is gone: the next goes as it is written.
#[test]
fn a_time_chosen_is_said_and_enter_schedules() {
    let mut r = Rig::new("talk-later-enter");
    r.write("See you");
    r.click(LATER);
    r.click("Tomorrow morning");
    let at = r.draft().go.expect("chosen");
    assert!(at > NOW && r.sees(&when(at)) && r.sent.is_empty(), "{at}");
    r.frame(vec![Event::Text(" there".into())]);
    let sent = r.enter();
    assert_eq!(sent, [("talk.schedule", json!({"chat": r1(), "text": "See you there", "at": at}))]);
    assert_eq!((r.draft().go, held(&r.a).0.as_str()), (None, ""));
    assert!(!r.sees(&when(at)));
    r.write("Now");
    assert_eq!(r.enter()[0].0, "talk.send");
    // Its cross takes it back.
    r.a.ui.conversations.drafts.get_mut(&r1()).unwrap().go = Some(at);
    r.click("Send right away");
    assert_eq!(r.draft().go, None);
}

/// The hours open in the clock's menu: the one clicked is said, on the day chosen before, and the
/// menu stays.
#[test]
fn a_time_is_picked_in_the_menu() {
    let mut r = Rig::new("talk-later-picked");
    r.write("See you");
    r.click(LATER);
    r.click("Tomorrow morning");
    r.click(LATER);
    r.click("Pick a time");
    // (It comes to the hour set in a moment.)
    for _ in 0..60 {
        r.frame(vec![]);
    }
    // (In the menu: the conversation behind it says hours too.)
    let day = r.find("Don't send before").expect("the menu");
    let hours: Vec<(String, egui::Rect)> = r
        .texts()
        .into_iter()
        .filter(|(t, at)| {
            t.len() == 5 && (t.ends_with(":00") || t.ends_with(":30")) && at.top() > day.bottom() + 30.0 && (at.left() - day.left()).abs() < 20.0
        })
        .collect();
    let before = r.draft().go.expect("chosen");
    let at = hours.iter().find(|(t, _)| t == "09:00").map(|(_, at)| at.center()).unwrap_or_else(|| panic!("two rows under the time set: {hours:?}"));
    let press = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    for e in [Event::PointerMoved(at), press(true), press(false)] {
        r.frame(vec![e]);
    }
    assert_eq!(r.draft().go, Some(before + 3_600), "the day chosen before, at the time clicked");
    assert!(r.sees("Don't send before") && r.sent.is_empty());
}

/// The time went by while the message was written: said, and it stays with its words.
#[test]
fn a_time_past_is_refused() {
    let mut r = Rig::new("talk-later-past");
    r.write("Too late");
    for at in [NOW, NOW - 60, NOW + 800 * 86_400] {
        r.a.ui.conversations.drafts.get_mut(&r1()).unwrap().go = Some(at);
        assert!(r.enter().is_empty());
        assert_eq!((held(&r.a).0.as_str(), r.draft().go), ("Too late", Some(at)));
        assert!(r.sees(PAST), "{at}");
    }
    r.click(LATER);
    r.click("Tomorrow morning");
    assert!(!r.sees(PAST), "another time: no longer said");
    assert_eq!(r.enter().len(), 1);
}

/// With files the times can't be chosen, and the menu says why; with a time no file is taken, however
/// it comes, and the box says why. Both there (files that came back): nothing goes, and it is said.
#[test]
fn files_and_a_time_exclude_each_other() {
    let mut r = Rig::new("talk-later-files");
    let paths = files(&r.dir, &["plan.pdf"]);
    r.a.act(Action::Teams(TeamsAct::Files { chat: r1(), paths: paths.clone() }));
    r.click(LATER);
    assert!(r.sees(NOT_LATER));
    r.click("Tomorrow morning");
    assert_eq!(r.draft().go, None);
    r.frame(vec![key(Key::Escape, Modifiers::NONE)]);
    r.click("Remove: plan.pdf");

    let at = NOW + 3_600;
    r.write("See you");
    r.a.ui.conversations.drafts.get_mut(&r1()).unwrap().go = Some(at);
    let refused = |r: &mut Rig, what: &str| {
        r.frame(vec![]);
        assert!(r.sees(NOT_LATER) && held(&r.a) == ("See you".to_string(), vec![]), "{what}: {:?}", held(&r.a));
        r.frame(vec![Event::Text("!".into())]);
        r.frame(vec![key(Key::Backspace, Modifiers::NONE)]);
        assert!(!r.sees(NOT_LATER));
    };
    assert!(r.hold_files(&paths).iter().any(|(t, _)| t == NOT_LATER), "said before they're let go");
    r.drop_files(&paths);
    refused(&mut r, "dropped");
    r.desk.borrow_mut().files = paths.clone();
    r.frame(vec![Event::Paste("/home/ana/plan.pdf".into())]);
    refused(&mut r, "pasted");
    r.frame(vec![Event::PasteImage(std::sync::Arc::new(egui::ColorImage::filled([4, 3], egui::Color32::RED)))]);
    refused(&mut r, "a picture");
    assert!(std::fs::read_dir(r.dir.join("pasted")).map_or(0, Iterator::count) == 0, "not even written");
    r.click("Attach a file");
    assert!(r.sees(NOT_LATER) && r.desk.borrow().asked.is_empty(), "the dialog isn't opened for nothing");

    pretend::with(|p| p.left.push_back(left(&paths, None, &[PARCEL_NO_ROOM])));
    r.texts();
    assert_eq!(held(&r.a).1, ["plan.pdf"]);
    r.write("");
    assert!(r.enter().is_empty() && r.sees(NOT_LATER));
    r.click("Send right away");
    let sent = r.enter();
    assert!(matches!(sent.as_slice(), [("talk.sendFiles", _)]), "{sent:?} {:?}", held(&r.a));
}

/// Refused by the server or here, a message to go later comes back with its time and what it
/// answered; a time chosen since is kept.
#[test]
fn a_message_refused_comes_back_with_its_time() {
    let mut r = Rig::new("talk-later-back");
    let back = |r: &mut Rig, at: i64| {
        let params = json!({"chat": r1(), "text": "See you", "at": at, "replyTo": "5"});
        let refused = quatrelle_engine::CmdError::Failed(String::new());
        crate::conversations::refused(&mut r.a.ui.conversations, Some(&r1()), "talk.schedule", &params, &refused);
    };
    back(&mut r, NOW + 60);
    assert!(r.sees("This message couldn't be scheduled") && r.sees(&when(NOW + 60)) && r.sees("Replying to Bob Exemple"));
    r.a.ui.conversations.drafts.get_mut(&r1()).unwrap().go = Some(NOW + 120);
    back(&mut r, NOW + 60);
    assert_eq!(r.draft().go, Some(NOW + 120));
}
