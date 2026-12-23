// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: a voice message once recorded: listened to in the box's place, let go (asked first when
//! it is longer than five seconds), sent with the message it answers, and kept with "Send again"
//! when it isn't sent.

use quatrelle_engine::model::pim::talk::VOICE_KEPT;
use quatrelle_engine::model::{Event as EngineEvent, NextcloudCaps};

use super::*;
use crate::services::audio::fake::WithSound;

/// Recorded for `ms`, and stopped by the user.
fn recorded(name: &str, ms: u64) -> Rig {
    let mut r = Rig::new(name, vec![]);
    r.record(ms);
    r.click("Stop");
    assert!(!r.sound.listening());
    assert_eq!(r.sound.asked(), ["record", "stop"]);
    assert_eq!(r.kept(), [(row_id("sample", "r1"), Stage::Ready)]);
    r
}

/// Listened to with the keyboard alone: Space stops the recording, plays and pauses it, the arrows
/// go by five seconds; nothing is sent by it.
#[test]
fn a_recording_is_listened_to_before_it_goes() {
    let mut r = Rig::new("talk-voice-review", vec![]);
    r.record(20_000);
    r.key(Key::Space);
    assert!(!r.sound.listening(), "Space is Stop");
    let _ = r.sound.asked();
    assert!(r.sees("0:00 / 0:20"), "{:?}", r.texts());
    r.key(Key::Space);
    let n = r.ui().kept[0].n;
    assert_eq!(r.sound.asked(), [format!("play \n{n}@0")]);
    r.sound.pass(7_000);
    assert!(r.sees("0:07 / 0:20"), "{:?}", r.texts());
    r.key(Key::ArrowRight);
    assert!(r.sees("0:12 / 0:20"), "{:?}", r.texts());
    r.key(Key::ArrowLeft);
    r.key(Key::ArrowLeft);
    r.key(Key::ArrowLeft);
    assert!(r.sees("0:00 / 0:20"), "never before its start: {:?}", r.texts());
    r.key(Key::Space);
    assert_eq!(r.sound.asked(), ["seek 12000", "seek 7000", "seek 2000", "seek 0", "pause"]);
    r.key(Key::Space);
    r.sound.pass(20_000);
    assert!(r.sees("0:00 / 0:20"), "at its end, ready to start over: {:?}", r.texts());
    r.key(Key::Space);
    assert_eq!(r.sound.asked(), ["resume", "resume"]);
    assert!(r.ran().is_empty(), "nothing is sent");
}

/// Esc and Discard: at once up to five seconds, asked past them; the question's Esc keeps it, and
/// the microphone stays open and seen meanwhile. The file goes with the recording.
#[test]
fn a_long_recording_is_let_go_only_once_asked() {
    const ASKS: &str = "Discard this recording?";
    let mut r = Rig::new("talk-voice-escape", vec![]);
    r.record(5_000);
    r.key(Key::Escape);
    assert!(!r.sound.listening() && r.kept().is_empty() && !r.sees(ASKS));
    assert_eq!(r.sound.asked(), ["record", "discard"]);
    r.record(5_100);
    r.key(Key::Escape);
    assert!(r.sees(ASKS) && r.sound.listening());
    r.key(Key::Escape);
    assert!(!r.sees(ASKS) && r.sound.listening(), "kept: {:?}", r.sound.asked());
    r.key(Key::Escape);
    r.a.act(Action::Sound(SoundAct::Discard { what: Voice::Now, sure: true }));
    r.frames(1);
    assert!(!r.sound.listening() && r.kept().is_empty());

    let mut r = recorded("talk-voice-discard", 8_000);
    r.click("Discard");
    assert!(r.sees(ASKS) && r.file.exists());
    r.click("Cancel");
    assert_eq!(r.kept().len(), 1);
    r.click("Discard");
    // The question's own button, drawn last.
    let at = r.named("Discard").iter().map(|b| b.center()).min_by(|a, b| a.y.total_cmp(&b.y)).unwrap();
    click_at(&r.ctx, &mut r.a, at, 1, r.size);
    assert!(r.kept().is_empty() && !r.file.exists(), "the file goes too");
    assert!(r.sees("Write a message") && r.ran().is_empty());
}

/// Send comes where Stop was: neither a double click on Stop nor the keyboard left on it sends what
/// nobody listened to; nor does a double click on the microphone stop it at once.
#[test]
fn what_stops_a_recording_never_sends_it() {
    let mut r = Rig::new("talk-voice-double", vec![]);
    let at = r.named(RECORD)[0].center();
    r.double_click(at);
    assert!(r.sound.listening(), "{:?}", r.sound.asked());
    assert!(r.named("Stop")[0].contains(at), "Stop is where the microphone's was");
    r.sound.pass(2_000);
    r.double_click(at);
    assert!(r.named("Send")[0].contains(at), "Send is where Stop was");
    assert_eq!(r.kept(), [(row_id("sample", "r1"), Stage::Ready)]);
    assert!(r.ran().is_empty());
    r.click("Discard");
    // The keyboard is on Stop when the recording stops by itself.
    r.record(599_500);
    r.sound.pass(500);
    r.frames(2);
    assert!(!r.sound.listening());
    r.key(Key::Space);
    r.key(Key::Enter);
    assert!(r.ran().is_empty() && r.kept().len() == 1);
}

/// Sent with the message answered; the words written before are in the box again. Once the
/// server has it, it isn't kept (its file is the engine's to delete).
#[test]
fn a_recording_is_sent_with_the_message_it_answers() {
    let mut r = Rig::new("talk-voice-send", vec![]);
    let chat = row_id("sample", "r1");
    crate::conversations::draft(&mut r.a.ui.conversations, &chat).text = "Half a sentence".into();
    r.a.ui.conversations.reading.replying = Some((chat.clone(), "5".into()));
    r.record(2_000);
    assert!(r.sees("Replying to Bo Exemple"));
    r.click("Stop");
    r.click("Send");
    let path = r.file.to_string_lossy().into_owned();
    assert_eq!(r.ran(), [("talk.sendVoice".to_string(), json!({"chat": chat, "path": path, "replyTo": "5"}))]);
    assert_eq!(r.kept(), [(chat, Stage::Sending)]);
    assert!(r.a.ui.conversations.reading.replying.is_none(), "the quote went with it");
    assert!(r.sees("Sending…") && r.sees("Half a sentence") && !r.sees("Replying to Bo Exemple"));
    // The next one can be recorded meanwhile.
    assert_eq!(r.named(RECORD).len(), 1);
    r.went(1, None);
    assert!(r.kept().is_empty() && !r.sees("Sending…"));
    assert!(r.file.exists(), "the engine's to delete");
}

/// Not sent, it stays over the box with why, to be listened to, let go or sent again, for as
/// long as it takes, in its own conversation; the box takes words meanwhile.
#[test]
fn a_recording_that_isnt_sent_stays_to_be_sent_again() {
    let mut r = recorded("talk-voice-failed", 2_000);
    let chat = row_id("sample", "r1");
    r.a.ui.conversations.reading.replying = Some((chat.clone(), "5".into()));
    r.click("Send");
    let first = r.ran();
    r.went(1, Some("Nextcloud can't be reached right now"));
    let seen = r.texts();
    for wanted in [VOICE_KEPT, "Nextcloud can't be reached right now", "Send again", "Discard", "0:00 / 0:02", "Write a message"] {
        assert!(seen.iter().any(|t| t == wanted), "{wanted:?} in {seen:?}");
    }
    assert!(r.file.exists());
    // Elsewhere and back: there still, and not shown in another conversation.
    open(&mut r.a, "r2");
    assert!(!r.sees("Send again"));
    open(&mut r.a, "r1");
    r.a.ui.conversations.reading.replying = None;
    r.click("Send again");
    assert_eq!(r.ran(), first, "the same one, answering the same message");
    assert!(r.sees("Sending…"));
    // Refused at once by the engine: the same.
    r.went(2, Some(VOICE_KEPT));
    pretend::with(|p| p.refuses = true);
    r.click("Send again");
    assert!(r.sees("Send again") && r.sees(VOICE_KEPT));
    // A stranger's words are never drawn.
    r.click("Send again");
    r.went(3, Some("http://evil.example/ <b>stole</b> it"));
    assert!(r.sees("Send again") && !r.texts().iter().any(|t| t.contains("evil")));
    r.click("Send again");
    // An earlier try that failed says nothing of this one; one that went after all does: the server
    // has it.
    r.went(1, Some(VOICE_KEPT));
    assert!(r.kept() == [(chat, Stage::Sending)]);
    r.went(1, None);
    assert!(r.kept().is_empty());
    r.went(4, None);
    assert!(r.kept().is_empty() && r.file.exists());
}

/// Failed while the user is in another conversation: said there.
#[test]
fn a_recording_not_sent_is_said_wherever_the_user_is() {
    let mut r = recorded("talk-voice-elsewhere", 2_000);
    r.click("Send");
    open(&mut r.a, "r2");
    r.frames(2);
    assert!(!r.said(VOICE_KEPT));
    r.went(1, Some("Nextcloud can't be reached right now"));
    assert!(r.said(&format!("Agenda: {VOICE_KEPT}")));
    assert_eq!(r.kept().len(), 1);
}

/// A recording whose file is gone says so instead of playing nothing.
#[test]
fn a_recording_whose_file_is_gone_says_so() {
    let mut r = recorded("talk-voice-gone", 2_000);
    std::fs::remove_file(&r.file).unwrap();
    r.click("Play: Voice message");
    assert!(r.sees("The file couldn't be read") && r.sound.asked().is_empty());
}

/// At most four wait in a conversation: past them no other is recorded there.
#[test]
fn a_few_recordings_wait_and_no_more() {
    let mut r = Rig::new("talk-voice-many", vec![]);
    for _ in 0..4 {
        r.record(1_000);
        r.click("Stop");
        r.click("Send");
    }
    assert_eq!(r.kept().len(), 4);
    assert!(r.named(RECORD).is_empty());
    r.went(1, None);
    assert_eq!(r.named(RECORD).len(), 1);
}

/// With the real engine: a recording is in a folder no command sends from, and the user's click on
/// Send does.
#[test]
fn the_engine_takes_the_windows_own_recordings() {
    let (mut a, dir, jobs) = talk_app("talk-voice-engine");
    rooms(&mut a, "sample", vec![room("r1", "Agenda", 300)], vec![]);
    let caps = NextcloudCaps { talk: true, chat: true, voice: true, ..Default::default() };
    a.session.apply(EngineEvent::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    open(&mut a, "r1");
    let folder = quatrelle_engine::store::scratch_dir(quatrelle_engine::store::VOICE).unwrap();
    let file = folder.join(format!("window-{}.wav", std::process::id()));
    std::fs::write(&file, b"RIFF\x04\x00\x00\x00WAVE").unwrap();
    let (sound, chat) = (Sound::new(&file, 0), row_id("sample", "r1"));
    a.services = Box::new(WithSound(NOW, sound.clone()));
    let ctx = egui::Context::default();
    for _ in 0..4 {
        frame(&ctx, &mut a, vec![]);
    }
    a.act(Action::Sound(SoundAct::Record { chat: chat.clone(), thread: None }));
    assert!(sound.listening());
    sound.pass(2_000);
    frame(&ctx, &mut a, vec![]);
    a.act(Action::Sound(SoundAct::Stop));
    let n = a.ui.conversations.sound.kept[0].n;
    let path = file.to_string_lossy().into_owned();
    assert!(a.session.run("talk.sendVoice", &json!({"chat": chat, "path": path})).is_err(), "no command does");
    a.act(Action::Sound(SoundAct::Send(n)));
    assert_eq!(a.ui.conversations.sound.kept[0].stage, Stage::Sending);
    frame(&ctx, &mut a, vec![]);
    let sent = |j: &Job| matches!(j, Job::Talk { job: talk::Job::Voice { file, .. } } if *file == path);
    assert_eq!(jobs.borrow().iter().filter(|j| sent(j)).count(), 1);
    let _ = std::fs::remove_file(&file);
    let _ = std::fs::remove_dir_all(dir);
}
