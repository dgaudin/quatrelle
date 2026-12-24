// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: files on a share that doesn't answer. The window never waits for them: their chips come
//! once they were looked at, Enter waits for that, and past a while they are said not to be readable.

use std::time::{Duration, Instant};

use super::*;
use crate::conversations::writing::slow;

const LOOKING: &str = "Looking at the files…";

/// What the window does with `f` takes it no time.
fn at_once<T>(f: impl FnOnce() -> T) -> T {
    let before = Instant::now();
    let made = f();
    assert!(before.elapsed() < Duration::from_secs(1), "the window waited {:?}", before.elapsed());
    made
}

/// Frames drawn until `is`, for some seconds at most.
fn until(r: &mut Rig, is: impl Fn(&Rig) -> bool) {
    let before = Instant::now();
    while !is(r) && before.elapsed() < Duration::from_secs(10) {
        r.frame(vec![]);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(is(r));
}

fn long_ago(r: &mut Rig) {
    slow::long_ago(r.a.ui.conversations.drafts.get_mut(&r1()).expect("drawn"));
}

/// Dropped, then Enter: nothing goes until every file was looked at, then all of them do, once, with
/// the words.
#[test]
fn enter_waits_for_the_files_dropped() {
    let mut r = Rig::new("talk-looking-enter");
    let paths = files(&r.dir, &["plan.pdf", "slow.pdf", "roof.jpg"]);
    slow::hold(&paths[1]);
    at_once(|| r.drop_files(&paths));
    until(&mut r, |r| held(&r.a).1 == ["plan.pdf"]);
    r.write("The plans");
    assert_eq!(r.enter(), []);
    assert_eq!(held(&r.a), ("The plans".to_string(), vec!["plan.pdf".to_string()]), "nothing left the box");
    std::thread::sleep(Duration::from_millis(300));
    assert!(r.sees(LOOKING), "said once it lasts");
    slow::answer(&paths[1]);
    until(&mut r, |r| !r.sent.is_empty());
    r.texts();
    assert_eq!(r.sent, [("talk.sendFiles", json!({"chat": r1(), "text": "The plans", "paths": named(&paths)}))]);
    assert_eq!(held(&r.a), (String::new(), vec![]));
    assert!(!r.sees(LOOKING));
}

/// Pasted from a share that never answers: they are said, with those behind them, and an Enter that
/// waited sends nothing without them.
#[test]
fn files_that_never_answer_are_said() {
    let mut r = Rig::new("talk-looking-never");
    let paths = files(&r.dir, &["slow.pdf", "behind.pdf"]);
    slow::hold(&paths[0]);
    r.write("The plans");
    r.desk.borrow_mut().files = paths.clone();
    at_once(|| r.frame(vec![Event::Paste(named(&paths).join("\n"))]));
    at_once(|| r.enter());
    assert!(r.sent.is_empty());
    long_ago(&mut r);
    assert!(r.sees("slow.pdf can't be read") && r.sees("behind.pdf can't be read") && !r.sees(LOOKING));
    assert_eq!((held(&r.a), r.sent.len()), (("The plans".to_string(), vec![]), 0));
    // Answering after all, they are no longer waited for.
    slow::answer(&paths[0]);
    std::thread::sleep(Duration::from_millis(50));
    r.texts();
    assert_eq!((held(&r.a).1.len(), r.sent.len()), (0, 0));
    assert_eq!(r.enter().len(), 1, "the words go by themselves, asked again");
}

/// An Enter that waits is for what was written then: something typed since, and it is to be pressed
/// again. The conversation left meanwhile, nothing goes from out of sight: it is said.
#[test]
fn an_enter_that_waits_is_let_go() {
    let mut r = Rig::new("talk-looking-let-go");
    let paths = files(&r.dir, &["slow.pdf"]);
    for leaves in [false, true] {
        r.a.ui.conversations.drafts.clear();
        slow::hold(&paths[0]);
        at_once(|| r.drop_files(&paths));
        r.write("The plan");
        assert_eq!(r.enter(), []);
        assert!(r.a.ask_about_lost(false), "closing would lose it");
        r.a.ui.dialog = None;
        if leaves {
            open(&mut r.a, "r2");
        } else {
            r.frame(vec![Event::Text("s".into())]);
        }
        r.texts();
        assert!(!r.a.ask_about_lost(false));
        slow::answer(&paths[0]);
        until(&mut r, |r| held(&r.a).1 == ["slow.pdf"]);
        open(&mut r.a, "r1");
        r.texts();
        assert_eq!((r.sent.len(), held(&r.a).0.as_str()), (0, if leaves { "The plan" } else { "The plans" }));
        let said = r.a.session.notices.iter().any(|n| n.text == "Agenda: This message couldn't be sent");
        assert_eq!(said, leaves);
    }
}

/// What a late refusal gives back is looked at away from the window too, and is before what was added
/// since.
#[test]
fn files_given_back_are_looked_at_away_from_the_window() {
    let mut r = Rig::new("talk-looking-back");
    let paths = files(&r.dir, &["slow.pdf", "roof.jpg", "since.txt"]);
    r.a.act(Action::Teams(TeamsAct::Files { chat: r1(), paths: paths[2..].to_vec() }));
    slow::hold(&paths[0]);
    pretend::with(|p| p.left.push_back(left(&paths[..2], Some("The plans"), &[PARCEL_NO_ROOM, PARCEL_NO_ROOM])));
    at_once(|| r.frame(vec![]));
    assert_eq!(held(&r.a), ("The plans".to_string(), vec!["since.txt".to_string()]));
    slow::answer(&paths[0]);
    until(&mut r, |r| held(&r.a).1.len() == 3);
    assert_eq!(held(&r.a).1, ["slow.pdf", "roof.jpg", "since.txt"]);
}

/// A share that is gone holds every thread sent to it, for as long as the system waits: however many
/// were, a file of this computer is still taken, and a file asked for again holds no other thread.
#[test]
fn a_share_that_is_gone_never_bars_the_files_of_this_computer() {
    let mut r = Rig::new("talk-looking-gone");
    let names: Vec<String> = (0..40).map(|n| format!("gone-{n}.pdf")).collect();
    let paths = files(&r.dir, &names.iter().map(String::as_str).chain(["here.txt"]).collect::<Vec<_>>());
    let (here, gone) = paths.split_last().unwrap();
    gone.iter().for_each(|p| slow::hold(p));
    for path in gone.iter().chain([&gone[0], &gone[0]]) {
        r.drop_files(std::slice::from_ref(path));
        assert!(slow::holds_one(path), "a thread asks for it");
        long_ago(&mut r);
        r.frame(vec![]);
        assert!(held(&r.a).1.is_empty(), "{}", path.display());
    }
    assert_eq!(slow::asking_for(gone), gone.len(), "tried again, no thread more");
    r.drop_files(std::slice::from_ref(here));
    until(&mut r, |r| held(&r.a).1 == ["here.txt"]);
    gone.iter().for_each(|p| slow::answer(p));
}
