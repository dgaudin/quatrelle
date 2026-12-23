// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: a voice message said in a thread. It goes in that thread or nowhere, whatever is open since;
//! one said to the conversation never goes in a thread. Each box has its own, the microphone is one, and
//! Esc lets go of the one whose box the keyboard is in.

use quatrelle_engine::OpenThread;
use quatrelle_engine::model::NextcloudCaps;
use quatrelle_engine::model::pim::talk::ThreadPage;
use quatrelle_engine::model::pim::teams::{ThreadMark, ThreadSummary};

use super::*;
use crate::conversations::draft;
use crate::panes::conversations::thread_draft;

const KEPT_THERE: &str = "The recording stopped; it is kept in its thread";

fn r1() -> String {
    row_id("sample", "r1")
}

/// `r1` in a window with room for a thread beside it, on a server that has them.
fn threaded(name: &str) -> Rig {
    let mut r = Rig::new(name, vec![]);
    r.a.session.talk_chats.threads.apart = true;
    let caps = NextcloudCaps { talk: true, chat: true, threads: true, ..Default::default() };
    r.a.session.apply(MailEvent::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    r.size.x = 1700.0;
    r.frames(4);
    r
}

fn reply(root: &str, id: i64) -> ChatMessage {
    let thread = Some(ThreadMark { root: root.into(), ..ThreadMark::default() });
    ChatMessage { thread, replyable: true, ..from("r1", id, bo(), "Tiles") }
}

/// The thread `root` opened beside it (or none), as the engine has it.
fn beside(r: &mut Rig, root: Option<i64>) {
    r.a.session.talk_chats.thread = root.map(|root| {
        let mut t = OpenThread::default();
        t.root = root;
        t
    });
    if let Some(root) = root {
        let summary = ThreadSummary { root: root.to_string(), title: Some(format!("Thread {root}")), ..ThreadSummary::default() };
        let page = ThreadPage { summary, messages: vec![reply(&root.to_string(), root + 1)], ..ThreadPage::default() };
        r.a.session.apply(talk_event(talk::Event::Thread { account: "sample".into(), room: "r1".into(), thread: root, page: Ok(Box::new(page)) }));
    }
    r.frames(3);
}

/// What is called `label` on the side of the thread, or of the conversation: they share the window
/// where the thread begins.
fn at(r: &mut Rig, label: &str, in_thread: bool) -> Option<egui::Pos2> {
    let edge = r.size.x - if r.a.session.talk_chats.thread.is_some() { 380.0 } else { 0.0 };
    r.named(label).iter().map(|b| b.center()).find(|p| (p.x > edge) == in_thread)
}

/// A click there, once what was said in the window's corner is gone: it is over the box at its right.
fn click_in(r: &mut Rig, label: &str, in_thread: bool) {
    r.a.ui.toasts.clear();
    let at = at(r, label, in_thread).unwrap_or_else(|| panic!("{label:?} there: {:?}", r.texts()));
    click_at(&r.ctx, &mut r.a, at, 1, r.size);
}

/// Recorded for `ms` from the box of the thread or of the conversation.
fn say(r: &mut Rig, ms: u64, in_thread: bool) {
    click_in(r, RECORD, in_thread);
    assert!(r.sound.listening(), "the click opens it");
    r.sound.pass(ms);
    r.frames(1);
}

/// The threads of the recordings kept, and where each is.
fn places(r: &Rig) -> Vec<(Option<String>, Stage)> {
    r.ui().kept.iter().map(|k| (k.thread.clone(), k.stage.clone())).collect()
}

/// Sent from the thread, it goes in it with what it answers there; the conversation's own quote and
/// words stay. From the conversation, with a thread open beside it, it goes in the conversation.
#[test]
fn a_voice_message_goes_where_it_was_said() {
    let mut r = threaded("talk-voice-thread");
    beside(&mut r, Some(5));
    let path = r.file.to_string_lossy().into_owned();
    r.a.ui.conversations.reading.replying = Some((r1(), "5".into()));
    r.a.ui.conversations.threads.reading.replying = Some((r1(), "6".into()));
    draft(&mut r.a.ui.conversations, &r1()).text = "For everyone".into();
    say(&mut r, 2_000, true);
    assert!(at(&mut r, "Stop", true).is_some() && at(&mut r, "Stop", false).is_none());
    assert_eq!(r.named(RECORD).len(), 0, "one microphone: not offered in the other box meanwhile");
    click_in(&mut r, "Stop", true);
    click_in(&mut r, "Send", true);
    let sent = json!({"chat": r1(), "path": path, "thread": "5", "replyTo": "6"});
    assert_eq!(r.ran(), [("talk.sendVoice".to_string(), sent)]);
    assert_eq!(places(&r), [(Some("5".into()), Stage::Sending)]);
    let c = &r.a.ui.conversations;
    assert_eq!((c.reading.replying.clone(), c.threads.reading.replying.clone()), (Some((r1(), "5".into())), None));
    assert!(at(&mut r, "Sending…", true).is_some() && at(&mut r, "Sending…", false).is_none());
    // The conversation's.
    r.went(1, None);
    say(&mut r, 2_000, false);
    click_in(&mut r, "Stop", false);
    click_in(&mut r, "Send", false);
    assert_eq!(r.ran(), [("talk.sendVoice".to_string(), json!({"chat": r1(), "path": path, "replyTo": "5"}))]);
    assert_eq!(places(&r), [(None, Stage::Sending)]);
    assert_eq!(draft(&mut r.a.ui.conversations, &r1()).text, "For everyone");
}

/// Another thread opened while one speaks, or this one closed: the microphone closes, it is said, and
/// what was recorded waits in its thread. Nothing sends it from elsewhere, neither in the other thread
/// nor in the conversation.
#[test]
fn another_thread_opened_meanwhile_never_gets_the_voice() {
    for next in [Some(9), None] {
        let mut r = threaded(&format!("talk-voice-thread-moved-{}", next.is_some()));
        beside(&mut r, Some(5));
        say(&mut r, 3_000, true);
        beside(&mut r, next);
        assert!(!r.sound.listening() && r.said(KEPT_THERE), "{:?}", r.sound.asked());
        assert_eq!(places(&r), [(Some("5".into()), Stage::Ready)]);
        assert!(r.named("Send").is_empty(), "no other box shows it: {:?}", r.texts());
        let n = r.ui().kept[0].n;
        r.a.act(Action::Sound(SoundAct::Send(n)));
        r.frames(2);
        assert!(r.ran().is_empty() && places(&r) == [(Some("5".into()), Stage::Ready)]);
        // Said to the conversation meanwhile, another goes there.
        say(&mut r, 2_000, false);
        click_in(&mut r, "Stop", false);
        click_in(&mut r, "Send", false);
        assert_eq!(r.ran().iter().map(|(_, p)| p.get("thread").cloned()).collect::<Vec<_>>(), [None]);
        // Back in its thread, it is there to be sent.
        beside(&mut r, Some(5));
        click_in(&mut r, "Send", true);
        let ran = r.ran();
        assert!(ran.len() == 1 && ran[0].1["thread"] == json!("5"), "{ran:?}");
    }
    // Clicked as the thread closed: nothing is recorded for a thread that isn't open.
    let mut r = threaded("talk-voice-thread-late");
    r.a.act(Action::Sound(SoundAct::Record { chat: r1(), thread: Some("5".into()) }));
    assert!(!r.sound.listening());
    // Said to the conversation, a thread opened beside it changes nothing.
    say(&mut r, 1_000, false);
    beside(&mut r, Some(5));
    assert!(r.sound.listening() && at(&mut r, "Stop", false).is_some());
    click_in(&mut r, "Stop", false);
    click_in(&mut r, "Send", false);
    assert!(r.ran()[0].1.get("thread").is_none());
}

/// A voice message begins no thread: while one is begun it isn't offered, or it would go in the
/// conversation instead.
#[test]
fn no_voice_message_begins_a_thread() {
    let mut r = threaded("talk-voice-thread-begun");
    assert_eq!(r.named(RECORD).len(), 1);
    draft(&mut r.a.ui.conversations, &r1()).title = Some("Delivery".into());
    assert!(r.named(RECORD).is_empty());
    beside(&mut r, Some(5));
    assert!(at(&mut r, RECORD, true).is_some() && at(&mut r, RECORD, false).is_none());
}

/// Not sent, it stays in its thread, which is said when that isn't on screen.
#[test]
fn a_voice_message_not_sent_stays_in_its_thread() {
    let mut r = threaded("talk-voice-thread-failed");
    beside(&mut r, Some(5));
    say(&mut r, 2_000, true);
    click_in(&mut r, "Stop", true);
    click_in(&mut r, "Send", true);
    beside(&mut r, None);
    let listed = vec![ThreadSummary { root: "5".into(), title: Some("Roof".into()), ..ThreadSummary::default() }];
    r.a.session.apply(talk_event(talk::Event::Threads { account: "sample".into(), room: "r1".into(), threads: listed, up_to: 6 }));
    r.went(1, Some("Nextcloud can't be reached right now"));
    let said = format!("Agenda › Roof: {}", quatrelle_engine::model::pim::talk::VOICE_KEPT);
    assert!(r.said(&said) && !r.sees("Send again"));
    beside(&mut r, Some(5));
    assert!(at(&mut r, "Send again", true).is_some() && at(&mut r, "Send again", false).is_none());
    let first = r.ran();
    click_in(&mut r, "Send again", true);
    assert_eq!(r.ran(), first, "the same, in the same thread");
}

/// Esc is the recording's whose bar has the keyboard; from the other box it leaves it alone, and so it
/// does when it can't be told which is meant.
#[test]
fn escape_lets_go_of_the_recording_it_is_typed_for() {
    let mut r = threaded("talk-voice-thread-escape");
    beside(&mut r, Some(5));
    say(&mut r, 2_000, false);
    click_in(&mut r, "Stop", false);
    let there = thread_draft(&r1(), "5");
    crate::panes::conversations::keyboard_to(&mut r.a.ui.conversations, &there);
    r.frames(3);
    draft(&mut r.a.ui.conversations, &there).text = "half".into();
    r.frames(1);
    r.key(Key::Escape);
    assert_eq!(places(&r), [(None, Stage::Ready)], "typed in the thread's box");
    assert!(r.a.session.talk_chats.thread.is_some(), "it only left the box");
    say(&mut r, 2_000, true);
    click_in(&mut r, "Stop", true);
    assert_eq!(places(&r), [(None, Stage::Ready), (Some("5".into()), Stage::Ready)]);
    // The keyboard is in the bar of the last one.
    r.key(Key::Escape);
    assert_eq!(places(&r), [(None, Stage::Ready)]);
    // Two of them, and the keyboard in neither bar.
    say(&mut r, 2_000, true);
    click_in(&mut r, "Stop", true);
    r.a.ui.talk_search.focus = true;
    r.frames(2);
    r.key(Key::Escape);
    assert_eq!(places(&r).len(), 2);
}

/// In a pane too narrow for both, the box that has the microphone stays in sight: the thread's in its
/// own place, the conversation's over a thread opened meanwhile.
#[test]
fn the_microphone_is_never_hidden_by_the_other_column() {
    let mut r = threaded("talk-voice-thread-narrow");
    r.size.x = 900.0;
    beside(&mut r, Some(5));
    assert!(r.a.ui.conversations.column.alone);
    r.click(RECORD);
    r.sound.pass(1_000);
    r.frames(6);
    assert!(r.sound.listening() && r.sees("in Agenda"));
    r.click("Stop");
    beside(&mut r, None);
    r.click(RECORD);
    r.sound.pass(1_000);
    beside(&mut r, Some(9));
    assert!(r.sound.listening() && !r.sees("in Agenda") && !r.a.ui.conversations.column.alone, "{:?}", r.texts());
    let hidden = |r: &Rig| r.a.session.talk_chats.thread.as_ref().is_some_and(|t| t.hidden);
    assert!(hidden(&r), "the engine knows that it isn't seen");
    r.click("Stop");
    r.frames(2);
    assert!(r.sees("in Agenda") && !hidden(&r), "then the thread has its place");
}

/// The threads of `r1` as its worker says them: none.
fn no_thread_left(r: &mut Rig) {
    r.a.session.apply(talk_event(talk::Event::Threads { account: "sample".into(), room: "r1".into(), threads: vec![], up_to: 6 }));
    r.frames(2);
}

/// Its thread gone, a voice message is in the conversation, which says why: listened to, sent there by
/// the user's click, or let go. While it is on its way it stays what it is.
#[test]
fn a_voice_message_of_a_thread_that_is_gone_is_its_conversations() {
    let mut r = threaded("talk-voice-thread-gone");
    let gone = "This thread is no longer there";
    beside(&mut r, Some(5));
    r.a.ui.conversations.threads.reading.replying = Some((r1(), "6".into()));
    say(&mut r, 2_000, true);
    click_in(&mut r, "Stop", true);
    click_in(&mut r, "Send", true);
    assert_eq!(r.ran()[0].1["replyTo"], json!("6"));
    beside(&mut r, None);
    no_thread_left(&mut r);
    assert_eq!(places(&r), [(Some("5".into()), Stage::Sending)], "how it went isn't known");
    r.went(1, Some("This thread is no longer there"));
    r.frames(2);
    assert!(matches!(&places(&r)[..], [(None, Stage::Failed(_))]), "{:?}", places(&r));
    assert!(r.sees(gone) && r.named("Discard").len() == 1);
    click_in(&mut r, "Send again", false);
    let path = r.file.to_string_lossy().into_owned();
    assert_eq!(r.ran(), [("talk.sendVoice".to_string(), json!({"chat": r1(), "path": path}))], "it answers nothing there");
    r.went(2, None);
    // The thread goes while one speaks in it: what was said is in the conversation, and nothing says
    // that it is in the thread.
    beside(&mut r, Some(5));
    say(&mut r, 3_000, true);
    r.a.session.notices.clear();
    let refusal = talk::Event::Thread { account: "sample".into(), room: "r1".into(), thread: 5, page: Err(gone.into()) };
    r.a.session.apply(talk_event(refusal));
    no_thread_left(&mut r);
    assert!(!r.sound.listening() && !r.said(KEPT_THERE), "{:?}", r.a.session.notices);
    assert!(r.said("The recording stopped; it is kept in its conversation"));
    assert_eq!(places(&r), [(None, Stage::Ready)]);
    assert!(r.sees(gone));
    click_in(&mut r, "Discard", false);
    assert!(places(&r).is_empty());
}
