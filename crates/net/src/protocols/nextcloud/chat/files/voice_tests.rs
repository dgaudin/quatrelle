// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Voice messages: sent and listened to on the fake server.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use quatrelle_model::pim::talk::{Event, Job, LISTEN_MAX, Place, VOICE_MAX};
use quatrelle_model::zone::Zone;

use super::super::worker_tests::{ACCOUNT, Harness, Moved, connecting, harness, harness_after, room, serving};
use super::Tries;
use super::voice::voice_name;
use crate::fake_nextcloud::{ChatRoom, Data, Message};

const SHARES: &str = "POST /ocs/v2.php/apps/files_sharing/api/v1/shares";

/// A sound sent or asked for gets its answer: the window never waits for nothing.
#[test]
fn what_is_asked_of_a_sound_is_always_answered() {
    let mut h = harness(vec![room("abc123", 1..=3)]);
    h.settle();
    h.take();
    let (account, room) = ("n1".to_string(), "abc123".to_string());
    h.job(Job::Voice { account: account.clone(), room: room.clone(), ask: 1, file: "/nowhere/a.wav".into(), place: Place::default() });
    h.job(Job::Listen { account, room, ask: 2, path: "/../a.mp3".into(), size: Some(u64::MAX) });
    told(&h, |e| matches!(e, Event::VoiceSent { ask: 1, error: Some(_), .. }));
    told(&h, |e| matches!(e, Event::Heard { ask: 2, result: Err(_), .. }));
}

/// The fake says a voice message and a read-only room as Talk does.
#[test]
fn the_fake_says_a_voice_message_and_a_read_only_room() {
    let spoken = Message { voice: true, ..Message::said(4, "bob", "{file}") };
    let server = serving(vec![ChatRoom { read_only: true, messages: vec![spoken], ..room("abc123", 1..=1) }]);
    let n = connecting(&server)().unwrap();
    assert!(n.talk_rooms(None, false).unwrap().rooms[0].read_only);
    let fields = [("lookIntoFuture", "0"), ("limit", "10")];
    let page = n.ocs("GET", "apps/spreed/api/v1/chat/abc123", &fields, std::time::Duration::from_secs(60)).unwrap();
    assert!(String::from_utf8_lossy(&page.body).contains(r#""messageType":"voice-message""#));
}

/// A worker whose server has the room `abc123` (messages 1 to 3) and Talk's folder, where it puts
/// the files of every room.
fn talking() -> Harness {
    talking_to(true)
}

fn talking_to(flat: bool) -> Harness {
    let mut h = harness(vec![room("abc123", 1..=3)]);
    with(&h, |d| d.chat.no_subfolders = flat);
    h.settle();
    h.take();
    with(&h, |d| {
        d.dav.folders.insert("/Talk".into());
        d.calls.clear();
    });
    h
}

fn with<T>(h: &Harness, f: impl FnOnce(&mut Data) -> T) -> T {
    f(&mut h.server().data.lock().unwrap())
}

/// A folder of this test's own, empty.
fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quatrelle-talk-voice-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A WAV as far as its first bytes say, whose sound isn't text.
fn wav() -> Vec<u8> {
    let mut bytes = b"RIFF\x2C\x00\x00\x00WAVEfmt ".to_vec();
    bytes.extend_from_slice(&[0xFF, 0xFE, 0x00, 0x80, 0xC3]);
    bytes
}

fn recorded(dir: &Path) -> String {
    let file = dir.join("recording.wav");
    std::fs::write(&file, wav()).unwrap();
    file.to_string_lossy().into_owned()
}

/// The event a thread of a transfer tells, waited for.
fn told(h: &Harness, wanted: impl Fn(&Event) -> bool) -> Event {
    told_in(&h.events, wanted)
}

fn told_in(events: &std::sync::Mutex<Vec<Event>>, wanted: impl Fn(&Event) -> bool) -> Event {
    let until = Instant::now() + Duration::from_secs(60);
    while Instant::now() < until {
        let mut events = events.lock().unwrap();
        if let Some(i) = events.iter().position(&wanted) {
            return events.remove(i);
        }
        drop(events);
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("the transfer never ended");
}

/// `file` sent to `abc123`: why it wasn't, when it wasn't.
fn sent(h: &mut Harness, ask: u64, file: &str, reply_to: Option<i64>) -> Option<String> {
    h.job(Job::Voice { account: ACCOUNT.into(), room: "abc123".into(), ask, file: file.into(), place: Place::answering(reply_to) });
    let Event::VoiceSent { error, .. } = told(h, |e| matches!(e, Event::VoiceSent { ask: a, .. } if *a == ask)) else { panic!("told") };
    error
}

fn listen(h: &mut Harness, ask: u64, path: &str, size: Option<u64>) {
    h.job(Job::Listen { account: ACCOUNT.into(), room: "abc123".into(), ask, path: path.into(), size });
}

fn heard(h: &Harness, ask: u64) -> Result<Vec<u8>, String> {
    let Event::Heard { result, .. } = told(h, |e| matches!(e, Event::Heard { ask: a, .. } if *a == ask)) else { panic!("told") };
    result
}

fn puts(h: &Harness) -> usize {
    h.routes_matching("PUT ").len()
}

/// A voice message can go without notifying anyone, and stays a voice message.
#[test]
fn a_silent_recording_notifies_no_one() {
    let dir = temp("silent");
    let file = recorded(&dir);
    let mut h = talking();
    let place = Place { silent: true, ..Place::answering(Some(2)) };
    h.job(Job::Voice { account: ACCOUNT.into(), room: "abc123".into(), ask: 1, file, place });
    told(&h, |e| matches!(e, Event::VoiceSent { ask: 1, error: None, .. }));
    let last = with(&h, |d| d.chat.rooms[0].messages.last().cloned()).unwrap();
    assert!(last.silent && last.voice && last.parent["id"] == 2, "{last:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Put on the server byte for byte, then shared as Talk wants a voice message; it stays one.
#[test]
fn a_recording_is_put_then_shared_as_a_voice_message() {
    let dir = temp("sent");
    let file = recorded(&dir);
    let mut h = talking();
    assert_eq!(sent(&mut h, 1, &file, Some(2)), None);
    let calls = h.server().calls();
    let share = calls.iter().find(|c| c.route() == SHARES).expect("a share");
    let field = |k: &str| share.form.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    assert_eq!((field("shareType"), field("shareWith")), (Some("10"), Some("abc123")));
    assert_eq!(field("talkMetaData"), Some(r#"{"messageType":"voice-message","replyTo":2}"#));
    let at = field("path").unwrap().to_string();
    assert!(at.starts_with("/Talk/Voice message 20") && at.ends_with(".wav"), "{at}");
    with(&h, |d| {
        assert_eq!(d.dav.raw.get(&at), Some(&wav()));
        let last = d.chat.rooms[0].messages.last().unwrap();
        assert!(last.voice && !last.reference.is_empty() && last.parent["id"] == 2, "{last:?}");
    });
    assert!(Path::new(&file).exists(), "the worker deletes nothing");
    // The same said again on purpose goes again, answering nothing: nothing is said of it.
    assert_eq!(sent(&mut h, 2, &file, None), None);
    assert_eq!(h.routes_matching("/shares").len(), 2);
    let last = h.server().calls().into_iter().rfind(|c| c.route() == SHARES).unwrap();
    assert!(last.form.iter().any(|(k, v)| k == "talkMetaData" && v == r#"{"messageType":"voice-message"}"#));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A server that keeps each room's files apart has a voice message there too, and it stays one;
/// its answer lost, it is found; the move refused, it goes flat, once.
#[test]
fn a_recording_goes_to_the_rooms_own_folder() {
    let dir = temp("own-folder");
    let file = recorded(&dir);
    let mut h = talking_to(false);
    for (ask, own) in [(1, true), (2, true), (3, false)] {
        with(&h, |d| match ask {
            1 => {}
            2 => d.dav.attachments.lose_next = true,
            _ => d.dav.attachments.refuse_publish = [422].into(),
        });
        assert_eq!(sent(&mut h, ask, &file, Some(2)), None, "{ask}");
        let last = with(&h, |d| d.chat.rooms[0].messages.last().cloned()).unwrap();
        assert!(last.voice && last.parent["id"] == 2 && last.reference.len() == 64, "{last:?}");
        let path = last.parameters["file"]["path"].as_str().unwrap().to_string();
        assert!(path.starts_with(if own { "Talk/Budget-abc123/Voice message 20" } else { "Talk/Voice message 20" }), "{path}");
        assert_eq!(voices_in(&h), usize::try_from(ask).unwrap());
        with(&h, |d| assert_eq!(d.dav.raw.get(&format!("/{path}")), Some(&wav())));
    }
    assert!(with(&h, |d| d.dav.files.keys().all(|f| !f.contains("/Draft/"))));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The server made the message and its answer never came: it is found, not made twice.
#[test]
fn a_share_whose_answer_is_lost_is_looked_for_not_made_again() {
    let dir = temp("lost");
    let file = recorded(&dir);
    let mut h = talking();
    with(&h, |d| d.dav.lose_next_share = true);
    assert_eq!(sent(&mut h, 1, &file, None), None);
    assert_eq!(h.routes_matching("/shares").len(), 1);
    assert_eq!(with(&h, |d| d.chat.rooms[0].messages.iter().filter(|m| m.voice).count()), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The answer lost and the room out of reach: said not to have gone; sent again by the user, it
/// is looked for before anything is asked, and found.
#[test]
fn sent_again_after_a_lost_answer_it_is_looked_for_first() {
    let dir = temp("again");
    let file = recorded(&dir);
    let mut h = talking();
    with(&h, |d| (d.dav.lose_next_share, d.chat.busy) = (true, 1));
    assert!(sent(&mut h, 1, &file, None).is_some());
    assert_eq!(sent(&mut h, 2, &file, None), None);
    assert_eq!((puts(&h), h.routes_matching("/shares").len()), (1, 1));
    assert_eq!(with(&h, |d| d.chat.rooms[0].messages.iter().filter(|m| m.voice).count()), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Two workers of the same account on the same server, as when it stops and starts again (its
/// sign-in lost and made again, the server's answer about Talk cut): the second comes after the
/// first, ready before the test begins.
fn one_after_the_other() -> (Harness, Harness) {
    let server = serving(vec![room("abc123", 1..=3)]);
    let tries = Tries::default();
    let ready = || {
        let who = (server.base.as_str(), "ana");
        let mut h = harness_after(quatrelle_store::Store::memory(), Some(server.clone()), connecting(&server), Moved::new(), who, tries.clone());
        h.settle();
        h.take();
        h
    };
    let (first, second) = (ready(), ready());
    with(&first, |d| {
        d.dav.folders.insert("/Talk".into());
        d.chat.no_subfolders = true;
        d.calls.clear();
    });
    (first, second)
}

/// The account's worker ends: what is on its way goes on, on a thread of its own.
fn stopped(h: Harness) -> Arc<std::sync::Mutex<Vec<Event>>> {
    let Harness { mut w, events, .. } = h;
    assert!(!w.job(Job::Stop { account: ACCOUNT.into(), forget: false }));
    events
}

fn voices_in(h: &Harness) -> usize {
    with(h, |d| d.chat.rooms[0].messages.iter().filter(|m| m.voice).count())
}

/// The answer lost, then the worker stopped: the next one, asked to send it again, looks for it in
/// the room first, as the same worker would have.
#[test]
fn a_new_worker_looks_for_what_the_last_one_shared() {
    let dir = temp("next-worker");
    let file = recorded(&dir);
    let (mut first, mut second) = one_after_the_other();
    with(&first, |d| (d.dav.lose_next_share, d.chat.busy) = (true, 1));
    assert!(sent(&mut first, 1, &file, None).is_some());
    stopped(first);
    assert_eq!(sent(&mut second, 2, &file, None), None);
    assert_eq!((puts(&second), second.routes_matching("/shares").len(), voices_in(&second)), (1, 1, 1));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The worker stopped while the sound goes up: the user is told it didn't go, and it goes all the
/// same. Sent again meanwhile, it isn't put twice; sent again after, it is there: one message.
#[test]
fn sent_again_while_the_last_worker_still_sends_it_makes_one_message() {
    let dir = temp("still-going");
    let file = recorded(&dir);
    let (mut first, mut second) = one_after_the_other();
    let hold: Arc<_> = Arc::default();
    with(&first, |d| d.dav.hold_put = Some(Arc::clone(&hold)));
    first.job(Job::Voice { account: ACCOUNT.into(), room: "abc123".into(), ask: 1, file: file.clone(), place: Place::default() });
    hold.come();
    let events = stopped(first);
    assert!(sent(&mut second, 2, &file, None).is_some_and(|why| why.contains("already")));
    hold.let_go();
    told_in(&events, |e| matches!(e, Event::VoiceSent { ask: 1, error: None, .. }));
    assert_eq!(sent(&mut second, 3, &file, None), None, "it went: said so");
    assert_eq!((puts(&second), second.routes_matching("/shares").len(), voices_in(&second)), (1, 1, 1));
    // Said once: the same sound given again on purpose goes again.
    assert_eq!(sent(&mut second, 4, &file, None), None);
    assert_eq!(voices_in(&second), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Refused: said with the server's status. Sent again, what is on the server already is shared.
#[test]
fn a_share_refused_is_said_and_what_was_put_serves_again() {
    let dir = temp("refused");
    let file = recorded(&dir);
    let mut h = talking();
    with(&h, |d| d.dav.refuse_share = Some(403));
    let why = sent(&mut h, 1, &file, None).expect("refused");
    assert!(why.contains("403"), "{why}");
    assert!(h.routes_matching("/chat/").is_empty(), "a refusal is an answer: nothing to look for");
    assert_eq!(sent(&mut h, 2, &file, None), None);
    assert_eq!((puts(&h), h.routes_matching("/shares").len()), (1, 2));
    // A put refused leaves nothing to go on with.
    with(&h, |d| d.dav.refuse_put = Some(507));
    assert!(sent(&mut h, 3, &file, None).is_some());
    assert_eq!(h.routes_matching("/shares").len(), 2);
    assert!(Path::new(&file).exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// What isn't a WAV of the size taken never leaves the computer.
#[test]
fn only_a_wav_within_the_cap_is_sent() {
    let dir = temp("junk");
    let mut h = talking();
    let (text, big, webp) = (dir.join("notes.wav"), dir.join("big.wav"), dir.join("webp.wav"));
    std::fs::write(&text, "my notes").unwrap();
    std::fs::write(&webp, b"RIFF\0\0\0\0WEBPVP8 ").unwrap();
    std::fs::write(&big, wav()).unwrap();
    std::fs::File::options().write(true).open(&big).unwrap().set_len(VOICE_MAX + 1).unwrap();
    for (i, bad) in [text, webp, big, dir.clone(), dir.join("none.wav")].iter().enumerate() {
        assert!(sent(&mut h, u64::try_from(i).unwrap(), &bad.to_string_lossy(), None).is_some(), "{bad:?}");
    }
    assert!(h.server().calls().is_empty(), "{:?}", h.server().routes());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_server_that_takes_no_voice_message_is_sent_none() {
    let dir = temp("without");
    let file = recorded(&dir);
    let mut h = talking();
    with(&h, |d| d.chat.features_off = vec!["voice-message-sharing"]);
    assert!(sent(&mut h, 1, &file, None).is_some());
    assert_eq!((puts(&h), h.routes_matching("/shares").len()), (0, 0));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_sound_is_fetched_byte_for_byte_within_the_cap() {
    let mut h = talking();
    let over = usize::try_from(LISTEN_MAX).unwrap() + 1;
    with(&h, |d| {
        d.dav.raw.insert("/Talk/a.mp3".into(), wav());
        d.dav.raw.insert("/Talk/big.mp3".into(), vec![0xFF; over]);
    });
    listen(&mut h, 1, "/Talk/a.mp3", Some(26));
    assert_eq!(heard(&h, 1), Ok(wav()));
    // The size said was a lie: what comes is counted.
    listen(&mut h, 2, "/Talk/big.mp3", Some(5));
    assert!(heard(&h, 2).is_err_and(|why| why.contains("bigger")));
    listen(&mut h, 3, "/Talk/none.mp3", None);
    assert!(heard(&h, 3).is_err());
    // Said to be too big, or out of the user's files: the server isn't asked.
    let before = h.calls();
    listen(&mut h, 4, "/Talk/a.mp3", Some(LISTEN_MAX + 1));
    assert!(heard(&h, 4).is_err());
    listen(&mut h, 5, "/Talk/../../bob/a.mp3", None);
    assert!(heard(&h, 5).is_err());
    assert_eq!(h.calls(), before);
}

/// One sound at a time: another asked for ends the one coming, the last asked for wins, and one
/// passed over meanwhile is never asked of the server.
#[test]
fn another_sound_takes_the_place_of_the_one_coming() {
    let mut h = talking();
    let hold: Arc<_> = Arc::default();
    with(&h, |d| {
        for name in ["a", "b", "c"] {
            d.dav.raw.insert(format!("/Talk/{name}.mp3"), [name.as_bytes(), &[0xFF]].concat());
        }
        d.dav.hold = Some(Arc::clone(&hold));
    });
    listen(&mut h, 1, "/Talk/a.mp3", None);
    hold.come();
    listen(&mut h, 2, "/Talk/b.mp3", None);
    listen(&mut h, 3, "/Talk/c.mp3", None);
    assert!(heard(&h, 2).is_err(), "passed over at once");
    assert!(h.take().is_empty(), "the one coming holds the place");
    hold.let_go();
    assert!(heard(&h, 1).is_err(), "no longer wanted");
    assert_eq!(heard(&h, 3), Ok(vec![b'c', 0xFF]));
    assert_eq!(h.routes_matching("GET /remote.php").len(), 2, "{:?}", h.server().routes());
    // The place is free again.
    listen(&mut h, 4, "/Talk/b.mp3", None);
    assert_eq!(heard(&h, 4), Ok(vec![b'b', 0xFF]));
}

#[test]
fn a_voice_message_is_named_by_the_local_time() {
    assert_eq!(voice_name(1_793_000_000, Zone::Fixed(0)), "Voice message 2026-10-26 07-33-20.wav");
    assert_eq!(voice_name(1_793_000_000, Zone::Fixed(-28_800)), "Voice message 2026-10-25 23-33-20.wav");
    assert!(voice_name(i64::MIN, Zone::Fixed(0)).ends_with(".wav") && voice_name(i64::MAX, Zone::Fixed(50_400)).ends_with(".wav"));
}

/// A voice message goes in its thread, or nowhere: not even put on the server once its thread is gone,
/// which the server wouldn't say.
#[test]
fn a_voice_message_goes_in_its_thread_or_nowhere() {
    let dir = temp("thread");
    let file = recorded(&dir);
    for flat in [false, true] {
        let mut h = talking_to(flat);
        with(&h, |d| {
            d.chat.rooms[0].messages[2].thread = 3;
            d.chat.rooms[0].threads.push(crate::fake_nextcloud::FakeThread::new(3, "Roof"));
        });
        let say = |h: &mut Harness, ask: u64, place: Place| {
            h.job(Job::Voice { account: ACCOUNT.into(), room: "abc123".into(), ask, file: file.clone(), place });
            let Event::VoiceSent { error, .. } = told(h, |e| matches!(e, Event::VoiceSent { ask: a, .. } if *a == ask)) else { panic!("told") };
            error
        };
        let there = |h: &Harness| with(h, |d| d.chat.rooms[0].messages.iter().filter(|m| m.voice).map(|m| m.thread).collect::<Vec<_>>());
        let inside = Place { thread: Some(3), ..Place::default() };
        assert_eq!(say(&mut h, 1, inside.clone()), None);
        assert_eq!(there(&h), [3]);
        with(&h, |d| (d.chat.rooms[0].threads.clear(), d.calls.clear()));
        for (ask, place) in [(2, inside.clone()), (3, Place { reply_to: Some(3), ..inside }), (4, Place { thread: Some(0), ..Place::default() })] {
            assert_eq!(say(&mut h, ask, place).as_deref(), Some(quatrelle_model::pim::talk::THREAD_GONE));
        }
        assert_eq!(there(&h), [3]);
        assert!(h.routes_matching("PUT ").is_empty(), "{:?}", h.server().routes());
    }
    let _ = std::fs::remove_dir_all(dir);
}
