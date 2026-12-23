// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: sounds in the open Talk conversation (`talk.sendVoice`, `talk.listen`): what is
//! asked of the worker, and what is refused before anything is.

use quatrelle_model::NextcloudCaps;
use quatrelle_model::pim::talk::{LISTEN_MAX, VOICE_MAX};

use super::super::talk_chats::nextcloud;
use super::*;
use crate::TalkVoiceSent;

const WAV: &[u8] = b"RIFF\x2C\x00\x00\x00WAVEfmt the user's own words";

fn chat() -> String {
    row_id("sample", "r2")
}

/// The sample's server says it takes voice messages (and files in rooms of other servers, or not).
fn takes_voice(s: &mut Session, federated_files: bool) {
    let caps = NextcloudCaps { talk: true, chat: true, voice: true, federated_files, max_length: 32_000, ..Default::default() };
    s.apply(Event::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    s.take_jobs();
}

/// The room open with these files, on a server that takes voice messages.
fn speaking(name: &str, files: Vec<Attachment>) -> Session {
    let mut s = with_files(name, files);
    takes_voice(&mut s, false);
    s
}

/// A room again, as the server lists it.
fn listed(s: &mut Session, room: TalkRoom) {
    let room = TalkRoom { token: "r2".into(), name: "Budget".into(), kind: ChatKind::Group, last_activity: 200, ..room };
    s.apply(event(talk::Event::Rooms { account: "sample".into(), rooms: vec![room], invitations: vec![], full: false }));
    s.take_jobs();
}

/// A recording as the window makes one, in its own folder.
fn recording(name: &str) -> String {
    let at = crate::store::scratch_dir("voice").unwrap().join(format!("{name}-{}.wav", std::process::id()));
    std::fs::write(&at, WAV).unwrap();
    at.to_string_lossy().into_owned()
}

/// Sent by the window, on the user's click.
fn send(s: &mut Session, path: &str) -> u64 {
    s.talk_send_recording(&json!({"chat": chat(), "path": path})).unwrap()["ask"].as_u64().unwrap()
}

fn answered(s: &mut Session, account: &str, ask: u64, error: Option<&str>) {
    s.apply(event(talk::Event::VoiceSent { account: account.into(), ask, error: error.map(str::to_string) }));
}

fn sound(id: &str, size: Option<u64>) -> Attachment {
    let path = format!("/Talk/{id}.mp3");
    match shared(id, "a.mp3", Some(&path)) {
        Attachment::Shared { id, name, path, link, mime, preview, voice, no_save, .. } => {
            Attachment::Shared { id, name, path, link, size, mime, preview, audio: true, voice, no_save }
        }
        other => other,
    }
}

fn listen(s: &mut Session, id: &str) -> Result<bool, crate::CmdError> {
    s.run("talk.listen", &json!({"chat": chat(), "message": "7", "attachment": id})).map(|v| v["asked"] == true)
}

fn listen_ask(s: &mut Session) -> u64 {
    match &talk_jobs(s)[..] {
        [talk::Job::Listen { ask, .. }] => *ask,
        other => panic!("{other:?}"),
    }
}

fn came(s: &mut Session, ask: u64, result: Result<Vec<u8>, String>) {
    s.apply(event(talk::Event::Heard { account: "sample".into(), ask, result }));
}

/// Junk is refused by the command itself, before anything is asked of anyone.
#[test]
fn nothing_is_asked_of_the_worker_for_junk() {
    let mut s = with_files("talk-voice-junk", vec![shared("1", "a.mp3", Some("/Talk/a.mp3"))]);
    let chat = row_id("sample", "r2");
    for (id, params) in [
        ("talk.sendVoice", json!({"chat": chat, "path": "a.wav"})),
        ("talk.sendVoice", json!({"chat": chat, "path": "/nowhere/a.wav", "replyTo": 7})),
        ("talk.sendVoice", json!({"chat": "r1@sample", "path": "/nowhere/a.wav"})),
        ("talk.listen", json!({"chat": chat, "message": "8", "attachment": "1"})),
        ("talk.listen", json!({"chat": chat, "message": "7", "attachment": ""})),
    ] {
        assert!(s.run(id, &params).is_err(), "{id} {params}");
    }
    assert_eq!(talk_jobs(&mut s), []);
    done(s);
}

/// The file stays until the server has the message: a failure keeps it to be sent again, and
/// it goes only once that worked.
#[test]
fn a_recording_is_kept_until_it_is_sent() {
    let mut s = speaking("talk-voice-kept", vec![]);
    let other = s.run("account.add", &json!({"email": "b@example.org", "local": true})).unwrap()["account"].as_str().unwrap().to_string();
    nextcloud(&mut s, &other, true);
    s.take_jobs();
    assert!(s.talk_can_voice(&chat()));
    let path = recording("kept");
    let ask = send(&mut s, &path);
    let job = talk::Job::Voice { account: "sample".into(), room: "r2".into(), ask, file: path.clone(), place: talk::Place::default() };
    assert_eq!(talk_jobs(&mut s), [job]);
    assert!(s.talk_send_recording(&json!({"chat": chat(), "path": path})).is_err(), "it is on its way");
    // An answer to nothing asked, or of another account, is no answer.
    answered(&mut s, "sample", ask + 1_000, None);
    answered(&mut s, &other, ask, None);
    assert!(std::path::Path::new(&path).exists() && s.take_talk_voice_sent().is_none());
    answered(&mut s, "sample", ask, Some(&format!("It\nfailed {}", "x".repeat(900))));
    let sent = s.take_talk_voice_sent().unwrap();
    assert_eq!((sent.ask, sent.chat.as_str(), sent.path.as_str()), (ask, chat().as_str(), path.as_str()));
    assert!(sent.error.is_some_and(|w| !w.contains('\n') && w.chars().count() <= 300));
    assert_eq!(std::fs::read(&path).unwrap(), WAV, "kept");
    // Sent again, another conversation opened meanwhile: it is said of the one it was for.
    let ask = send(&mut s, &path);
    s.run("talk.open", &json!({"chat": row_id("sample", "r1")})).unwrap();
    answered(&mut s, "sample", ask, None);
    assert_eq!(s.take_talk_voice_sent(), Some(TalkVoiceSent { ask, chat: chat(), path: path.clone(), error: None }));
    assert!(s.take_talk_voice_sent().is_none(), "once");
    assert!(!std::path::Path::new(&path).exists(), "sent: it goes");
    done(s);
}

/// An agent may give any WAV: only the window's own recordings, as they were sent, are deleted.
#[test]
fn a_file_that_isnt_a_recording_is_never_deleted() {
    let mut s = speaking("talk-voice-mine", vec![]);
    let own = temp("voice-mine").join("song.wav");
    let dir = crate::store::scratch_dir("voice").unwrap();
    let deeper = dir.join(format!("deeper-{}", std::process::id()));
    std::fs::create_dir_all(&deeper).unwrap();
    let below = deeper.join("song.wav");
    let around = deeper.join("..").join(format!("around-{}.wav", std::process::id()));
    for path in [&own, &below, &around] {
        std::fs::write(path, WAV).unwrap();
        let ask = send(&mut s, &path.to_string_lossy());
        answered(&mut s, "sample", ask, None);
        assert!(s.take_talk_voice_sent().is_some_and(|v| v.error.is_none()));
        assert!(path.exists(), "{path:?}");
    }
    // Recorded over while the one before was going: this one wasn't sent.
    let path = recording("over");
    let ask = send(&mut s, &path);
    std::fs::write(&path, [WAV, b" and more"].concat()).unwrap();
    answered(&mut s, "sample", ask, None);
    assert!(std::path::Path::new(&path).exists());
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&around);
    let _ = std::fs::remove_dir_all(&deeper);
    done(s);
}

/// What the user said to the window is theirs to send, from the window: a command that names one of
/// its recordings, an agent's or a script's, is refused before anything is asked, however the path
/// is written, and so is any other command of an agent's that would take the file elsewhere.
#[test]
fn a_command_never_sends_the_windows_recordings() {
    let mut s = speaking("talk-voice-agent", vec![]);
    let path = recording("agent");
    let folder = std::path::Path::new(&path).parent().unwrap().to_path_buf();
    let around = folder.join("..").join(folder.file_name().unwrap()).join(std::path::Path::new(&path).file_name().unwrap());
    // Another Quatrelle's, or left by one that ended.
    let elsewhere = folder.parent().unwrap().join(format!("of-another-{}", std::process::id()));
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::fs::write(elsewhere.join("voice-1.wav"), WAV).unwrap();
    let mine = temp("voice-agent").join("song.wav");
    std::fs::write(&mine, WAV).unwrap();
    let mut named = vec![path.clone(), around.to_string_lossy().into_owned(), elsewhere.join("voice-1.wav").to_string_lossy().into_owned()];
    let link = mine.with_file_name("link.wav");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&path, &link).unwrap();
    named.extend(link.exists().then(|| link.to_string_lossy().into_owned()));
    s.prefs.agents = true;
    s.prefs.agents_run = true;
    for path in &named {
        let params = json!({"chat": chat(), "path": path});
        assert!(s.run("talk.sendVoice", &params).is_err(), "{path}");
        assert!(s.agent_may_run("talk.sendVoice", &params).is_err(), "{path}");
        assert!(s.agent_may_run("compose.attach", &json!({"path": path})).is_err(), "{path}");
        assert!(s.agent_may_run("teams.send", &json!({"chat": "c", "text": "", "files": [path]})).is_err(), "{path}");
    }
    assert_eq!(talk_jobs(&mut s), []);
    // Any other WAV is the agent's to name, once the user allows it.
    let params = json!({"chat": chat(), "path": mine.to_string_lossy()});
    assert!(s.agent_may_run("talk.sendVoice", &params).is_ok() && s.run("talk.sendVoice", &params).is_ok());
    assert!(s.agent_may_run("compose.attach", &json!({"path": mine.to_string_lossy()})).is_ok());
    assert!(s.agent_may_run("teams.send", &json!({"chat": "c", "text": "", "files": [mine.to_string_lossy()]})).is_ok());
    // The window's own way.
    let ask = send(&mut s, &path);
    answered(&mut s, "sample", ask, None);
    assert!(!std::path::Path::new(&path).exists());
    let _ = std::fs::remove_dir_all(&elsewhere);
    done(s);
}

#[test]
fn what_isnt_a_voice_message_isnt_sent() {
    let mut s = speaking("talk-voice-junk-files", vec![]);
    let dir = temp("voice-junk");
    let (text, big, good) = (dir.join("notes.wav"), dir.join("big.wav"), dir.join("good.wav"));
    std::fs::write(&text, "my notes").unwrap();
    std::fs::write(&good, WAV).unwrap();
    std::fs::write(&big, WAV).unwrap();
    std::fs::File::options().write(true).open(&big).unwrap().set_len(VOICE_MAX + 1).unwrap();
    for bad in [&text, &big, &dir, &dir.join("none.wav")] {
        assert!(s.run("talk.sendVoice", &json!({"chat": chat(), "path": bad.to_string_lossy()})).is_err(), "{bad:?}");
    }
    let good = json!({"chat": chat(), "path": good.to_string_lossy()});
    let mut reply = good.clone();
    reply["replyTo"] = json!("99");
    assert!(s.run("talk.sendVoice", &reply).is_err(), "a message that isn't there");
    assert_eq!(talk_jobs(&mut s), []);
    assert!(s.run("talk.sendVoice", &good).is_ok(), "the file itself was good");
    done(s);
}

/// Offered only where it can be: not read-only, not past a lobby, not on another server that takes
/// no files, not where Talk has no voice messages. The command refuses the same.
#[test]
fn a_voice_message_is_offered_only_where_it_can_be_sent() {
    let mut s = with_files("talk-voice-where", vec![]);
    let path = temp("voice-where").join("a.wav");
    std::fs::write(&path, WAV).unwrap();
    let ask = json!({"chat": chat(), "path": path.to_string_lossy()});
    let offered = |s: &mut Session| {
        let (can, ran) = (s.talk_can_voice(&chat()), s.run("talk.sendVoice", &ask).is_ok());
        assert_eq!(can, ran);
        can
    };
    assert!(!offered(&mut s), "this server has none");
    takes_voice(&mut s, false);
    for (room, can) in [
        (TalkRoom { read_only: true, ..Default::default() }, false),
        (TalkRoom { lobby: true, participant_type: 3, ..Default::default() }, false),
        (TalkRoom { federated: true, ..Default::default() }, false),
        (TalkRoom { lobby: true, participant_type: 2, ..Default::default() }, true),
    ] {
        let said = format!("{room:?}");
        listed(&mut s, room);
        assert_eq!(offered(&mut s), can, "{said}");
    }
    assert!(!s.talk_can_voice("nope") && !s.talk_can_voice(&row_id("other", "r2")) && !s.talk_can_voice(&row_id("sample", "r9")));
    takes_voice(&mut s, true);
    listed(&mut s, TalkRoom { federated: true, ..Default::default() });
    assert!(s.talk_can_voice(&chat()));
    done(s);
}

#[test]
fn a_sound_is_asked_for_and_handed_over_once() {
    let mut s = speaking("talk-listen", vec![sound("1", Some(9)), sound("2", None)]);
    assert!(s.talk_can_listen("7", "1") && listen(&mut s, "1").unwrap());
    let jobs = talk_jobs(&mut s);
    let [talk::Job::Listen { ask, room, path, size, .. }] = &jobs[..] else { panic!("{jobs:?}") };
    assert_eq!((room.as_str(), path.as_str(), *size), ("r2", "/Talk/1.mp3", Some(9)));
    assert!(s.talk_fetching_sound("7", "1") && !s.talk_fetching_sound("7", "2"));
    assert!(!listen(&mut s, "1").unwrap(), "it is coming");
    came(&mut s, *ask, Ok(vec![1, 0xFF]));
    let heard = s.take_talk_heard().unwrap();
    assert_eq!((heard.message.as_str(), heard.attachment.as_str(), heard.result), ("7", "1", Ok(vec![1, 0xFF])));
    assert!(s.take_talk_heard().is_none() && !s.talk_fetching_sound("7", "1"));
    // Another asked for takes its place: what comes of the first is let go.
    listen(&mut s, "1").unwrap();
    let first = listen_ask(&mut s);
    listen(&mut s, "2").unwrap();
    let second = listen_ask(&mut s);
    assert!(!s.talk_fetching_sound("7", "1") && s.talk_fetching_sound("7", "2"));
    came(&mut s, first, Err("Another sound was asked for".into()));
    assert!(s.take_talk_heard().is_none());
    came(&mut s, second, Ok(vec![0; usize::try_from(LISTEN_MAX).unwrap() + 1]));
    assert!(s.take_talk_heard().is_some_and(|h| h.attachment == "2" && h.result.is_err()), "past the cap");
    done(s);
}

/// The room left, its sound is not heard in another: neither one on its way nor one that came.
#[test]
fn a_sound_of_a_room_left_is_let_go() {
    let mut s = speaking("talk-listen-left", vec![sound("1", None)]);
    let leave = |s: &mut Session| {
        s.run("talk.open", &json!({"chat": row_id("sample", "r1")})).unwrap();
        s.take_jobs();
    };
    listen(&mut s, "1").unwrap();
    let ask = listen_ask(&mut s);
    leave(&mut s);
    assert!(!s.talk_fetching_sound("7", "1"));
    came(&mut s, ask, Ok(vec![1]));
    assert!(s.take_talk_heard().is_none());
    done(s);
    let mut s = speaking("talk-listen-came", vec![sound("1", None)]);
    listen(&mut s, "1").unwrap();
    let ask = listen_ask(&mut s);
    came(&mut s, ask, Ok(vec![1]));
    leave(&mut s);
    assert!(s.take_talk_heard().is_none());
    done(s);
}

/// Only a sound on the user's own server, of a size taken: never a link, never another file.
#[test]
fn only_a_sound_of_the_users_server_is_listened_to() {
    let mut linked = sound("3", None);
    if let Attachment::Shared { path, .. } = &mut linked {
        *path = None;
    }
    let files = vec![shared("1", "plan.pdf", Some("/Talk/plan.pdf")), sound("2", Some(LISTEN_MAX + 1)), linked, sound("4", None)];
    let mut s = speaking("talk-listen-what", files);
    for id in ["1", "2", "3", "9"] {
        assert!(!s.talk_can_listen("7", id) && listen(&mut s, id).is_err(), "{id}");
    }
    assert!(s.talk_can_listen("7", "4") && !s.talk_can_listen("8", "4"));
    listed(&mut s, TalkRoom { federated: true, ..Default::default() });
    assert!(!s.talk_can_listen("7", "4") && listen(&mut s, "4").is_err(), "a room of another server");
    assert_eq!(talk_jobs(&mut s), []);
    done(s);
}

/// The account signed out while a voice message was going: it is said not to have gone, and kept.
/// It goes on without its account, and may arrive: then it is said, and the recording goes, for it
/// would be sent a second time. That it didn't is no news.
#[test]
fn signing_out_keeps_the_recording_until_it_is_known_to_have_gone() {
    let mut s = speaking("talk-voice-out", vec![sound("1", None)]);
    let (path, other) = (recording("out"), recording("out-2"));
    let (ask, second) = (send(&mut s, &path), send(&mut s, &other));
    assert_eq!(s.talk_voices_sending(), 2);
    listen(&mut s, "1").unwrap();
    s.run("nextcloud.signOut", &json!({"account": "sample"})).unwrap();
    s.apply(Event::NextcloudSignedOut { account: "sample".into(), error: None });
    for (ask, path) in [(ask, &path), (second, &other)] {
        let sent = s.take_talk_voice_sent().expect("said");
        assert!(sent.ask == ask && sent.path == *path && sent.error.is_some());
        assert!(std::path::Path::new(path).exists());
    }
    assert_eq!(s.talk_voices_sending(), 0);
    answered(&mut s, "another", ask, None);
    answered(&mut s, "sample", second, Some("it failed"));
    assert!(s.take_talk_voice_sent().is_none() && std::path::Path::new(&other).exists());
    answered(&mut s, "sample", ask, None);
    assert_eq!(s.take_talk_voice_sent(), Some(TalkVoiceSent { ask, chat: chat(), path: path.clone(), error: None }));
    assert!(!std::path::Path::new(&path).exists(), "it went");
    answered(&mut s, "sample", ask, None);
    answered(&mut s, "sample", second, None);
    assert!(s.take_talk_voice_sent().is_none(), "once");
    let _ = std::fs::remove_file(&other);
    done(s);
}
