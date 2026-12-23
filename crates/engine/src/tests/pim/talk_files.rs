// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: files in Talk's conversations. A shared file is asked of the worker only when it
//! is on the user's own server (it has a path), to be opened or saved where the user says; what
//! the worker says it saved is taken only where it was asked to save; a local file is shared in
//! the open room; a stranger's names, paths and answers change nothing they shouldn't.

use quatrelle_model::pim::talk::{self, TalkRoom, row_id};
use quatrelle_model::pim::teams::{Attachment, ChatKind, ChatMessage, Sender};

use super::talk_chats::{event, started, talk_jobs};
use super::*;
use crate::{TalkSavedHow, TeamsOpen};

/// The conversations' avatars.
mod avatars;
/// Several files shared together, with their words.
mod parcel;
mod previews;
/// What was shared in the open conversation, by kind.
mod shared;
/// A voice message sent, a shared sound fetched to be listened to.
mod voice;

fn shared(id: &str, name: &str, path: Option<&str>) -> Attachment {
    Attachment::Shared {
        id: id.into(),
        name: name.into(),
        path: path.map(str::to_string),
        link: Some("https://cloud.example.org/f/9".into()),
        size: Some(8),
        mime: None,
        preview: None,
        audio: false,
        voice: false,
        no_save: false,
    }
}

/// The room `r2` open with message 7 carrying these files.
fn with_files(name: &str, files: Vec<Attachment>) -> Session {
    let mut s = started(name);
    s.run("talk.open", &json!({"chat": row_id("sample", "r2")})).unwrap();
    let m = ChatMessage {
        id: "7".into(),
        chat: "r2".into(),
        sender: Sender::User { id: "bob".into(), name: "Bob".into(), identity_type: None, tenant_id: None },
        created: 1_763_200_000_007,
        attachments: files,
        ..Default::default()
    };
    s.apply(event(talk::Event::Messages { account: "sample".into(), room: "r2".into(), messages: vec![m], older: false, more_before: false }));
    s.take_jobs();
    s
}

fn downloaded(s: &mut Session, ask: u64, result: Result<String, String>) {
    s.apply(event(talk::Event::Downloaded { account: "sample".into(), ask, result }));
}

/// A folder for files, whose name is never one of a store's ([`super::super::temp`]).
fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("quatrelle-talk-files-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_shared_file_is_asked_of_the_worker_to_be_opened_or_saved() {
    let mut s = with_files("talk-files-ask", vec![shared("9", "plan.pdf", Some("/Talk/plan.pdf"))]);
    let ask = s.run("talk.download", &json!({"message": "7", "attachment": "9"})).unwrap();
    assert_eq!(ask["asked"], true);
    let jobs = talk_jobs(&mut s);
    let [talk::Job::Download { ask, room, path, name, to, size, .. }] = &jobs[..] else { panic!("{jobs:?}") };
    assert_eq!((room.as_str(), path.as_str(), name.as_str(), to, *size), ("r2", "/Talk/plan.pdf", "plan.pdf", &None, Some(8)));
    // Asked again while it comes: nothing more is asked.
    assert_eq!(s.run("talk.download", &json!({"message": "7", "attachment": "9"})).unwrap()["asked"], false);
    assert!(talk_jobs(&mut s).is_empty());
    // It comes: opened with the app (a PDF is of a kind Quatrelle knows).
    let dir = crate::store::scratch_dir("open").unwrap();
    let at = dir.join("plan.pdf").to_string_lossy().into_owned();
    downloaded(&mut s, *ask, Ok(at.clone()));
    let saved = s.take_talk_saved().expect("handed to the window");
    assert_eq!((saved.path.as_str(), saved.how), (at.as_str(), TalkSavedHow::Open));
    assert!(s.take_talk_saved().is_none(), "once");
    // Saved where the user said: said, not opened.
    let place = temp("saved-as").join("plan.pdf").to_string_lossy().into_owned();
    s.run("talk.download", &json!({"message": "7", "attachment": "9", "to": place})).unwrap();
    let jobs = talk_jobs(&mut s);
    let [talk::Job::Download { ask, to, .. }] = &jobs[..] else { panic!("{jobs:?}") };
    assert_eq!(to.as_deref(), Some(place.as_str()));
    downloaded(&mut s, *ask, Ok(place.clone()));
    assert_eq!(s.take_talk_saved().map(|t| t.how), Some(TalkSavedHow::SavedAs));
    done(s);
}

#[test]
fn a_file_that_could_run_code_is_shown_in_its_folder_not_opened() {
    let mut s =
        with_files("talk-files-code", vec![shared("9", "setup.exe", Some("/Talk/setup.exe")), shared("8", "page.html", Some("/Talk/page.html"))]);
    let dir = crate::store::scratch_dir("open").unwrap();
    for (id, name, how) in [("9", "setup.exe", TeamsOpen::CouldRun), ("8", "page.html", TeamsOpen::CouldRun)] {
        s.run("talk.download", &json!({"message": "7", "attachment": id})).unwrap();
        let jobs = talk_jobs(&mut s);
        let [talk::Job::Download { ask, .. }] = &jobs[..] else { panic!("{jobs:?}") };
        downloaded(&mut s, *ask, Ok(dir.join(name).to_string_lossy().into_owned()));
        assert_eq!(s.take_talk_saved().map(|t| t.how), Some(TalkSavedHow::Folder(how)), "{name}");
    }
    done(s);
}

#[test]
fn what_cant_be_asked_is_refused() {
    let mut s = with_files(
        "talk-files-refused",
        vec![shared("9", "plan.pdf", Some("/Talk/plan.pdf")), shared("5", "linked.pdf", None), shared("4", "empty.pdf", Some(""))],
    );
    let junk = |s: &mut Session, p: Value| s.run("talk.download", &p);
    assert!(junk(&mut s, json!({"message": "7", "attachment": "5"})).is_err(), "no path: only the link");
    assert!(junk(&mut s, json!({"message": "7", "attachment": "4"})).is_err(), "an empty path is none");
    assert!(junk(&mut s, json!({"message": "7", "attachment": "nope"})).is_err());
    assert!(junk(&mut s, json!({"message": "8", "attachment": "9"})).is_err(), "not in the window");
    for to in ["relative.pdf", "", "/a\u{7}b", &format!("/{}", "x".repeat(5000))] {
        assert!(junk(&mut s, json!({"message": "7", "attachment": "9", "to": to})).is_err(), "{to:?}");
    }
    assert!(junk(&mut s, json!({"attachment": "9"})).is_err());
    assert!(talk_jobs(&mut s).is_empty(), "nothing was asked");
    // No room open: nothing to ask.
    s.run("talk.open", &json!({"chat": null})).unwrap();
    s.take_jobs();
    assert!(junk(&mut s, json!({"message": "7", "attachment": "9"})).is_err());
    done(s);
}

#[test]
fn a_room_of_another_server_gives_no_files_without_the_capability() {
    let mut s = started("talk-files-federated");
    let federated =
        TalkRoom { token: "r9".into(), name: "Far".into(), kind: ChatKind::Group, federated: true, last_activity: 300, ..Default::default() };
    s.apply(event(talk::Event::Rooms { account: "sample".into(), rooms: vec![federated], invitations: vec![], full: false }));
    s.run("talk.open", &json!({"chat": row_id("sample", "r9")})).unwrap();
    let m =
        ChatMessage { id: "7".into(), chat: "r9".into(), attachments: vec![shared("9", "plan.pdf", Some("/Talk/plan.pdf"))], ..Default::default() };
    s.apply(event(talk::Event::Messages { account: "sample".into(), room: "r9".into(), messages: vec![m], older: false, more_before: false }));
    s.take_jobs();
    let file = temp("federated").join("a.txt");
    std::fs::write(&file, "a").unwrap();
    assert!(s.run("talk.download", &json!({"message": "7", "attachment": "9"})).is_err());
    assert!(s.run("talk.attach", &json!({"chat": row_id("sample", "r9"), "path": file.to_string_lossy()})).is_err());
    assert!(talk_jobs(&mut s).is_empty());
    done(s);
}

#[test]
fn a_local_file_is_shared_in_the_open_room() {
    let mut s = with_files("talk-files-attach", vec![]);
    let dir = temp("attach");
    let file = dir.join("notes.txt");
    std::fs::write(&file, "notes").unwrap();
    let path = file.to_string_lossy().into_owned();
    // Only for the open conversation: one listed but not open, or none named, is refused.
    for other in [json!({"chat": row_id("sample", "r1"), "path": path}), json!({"path": path})] {
        assert!(s.run("talk.attach", &other).is_err(), "{other}");
    }
    assert!(talk_jobs(&mut s).is_empty());
    let ask = s.run("talk.attach", &json!({"chat": row_id("sample", "r2"), "path": path})).unwrap()["ask"].as_u64().unwrap();
    assert_eq!(
        talk_jobs(&mut s),
        [talk::Job::Attach { account: "sample".into(), room: "r2".into(), ask, file: path.clone(), place: talk::Place::default() }]
    );
    // Said to have failed: told once, on one line and cut.
    s.apply(event(talk::Event::Attached { account: "sample".into(), ask, error: Some(format!("It\nfailed {}", "x".repeat(900))) }));
    let why = s.take_talk_file_error().unwrap();
    assert!(!why.contains('\n') && why.chars().count() <= 300, "{why}");
    assert!(s.take_talk_file_error().is_none());
    // An answer to nothing asked, or for another account, changes nothing.
    s.apply(event(talk::Event::Attached { account: "sample".into(), ask, error: Some("again".into()) }));
    s.apply(event(talk::Event::Attached { account: "sample".into(), ask: 424_242, error: Some("never asked".into()) }));
    assert!(s.take_talk_file_error().is_none());
    // What can't be shared.
    let open = row_id("sample", "r2");
    for bad in [
        json!({"chat": open, "path": "relative.txt"}),
        json!({"chat": open, "path": dir.to_string_lossy()}),
        json!({"chat": open, "path": dir.join("none").to_string_lossy()}),
        json!({"chat": open}),
    ] {
        assert!(s.run("talk.attach", &bad).is_err(), "{bad}");
    }
    assert!(talk_jobs(&mut s).is_empty());
    done(s);
}

#[test]
fn what_the_worker_says_saved_is_taken_only_where_it_was_asked() {
    let mut s = with_files("talk-files-where", vec![shared("9", "plan.pdf", Some("/Talk/plan.pdf"))]);
    let ask = |s: &mut Session, to: Option<&str>| {
        let p = match to {
            Some(to) => json!({"message": "7", "attachment": "9", "to": to}),
            None => json!({"message": "7", "attachment": "9"}),
        };
        s.run("talk.download", &p).unwrap();
        match &talk_jobs(s)[..] {
            [talk::Job::Download { ask, .. }] => *ask,
            other => panic!("{other:?}"),
        }
    };
    // An Open said saved outside the folder for other apps, deeper in it, or under a name that
    // isn't its own safe name: refused.
    let dir = crate::store::scratch_dir("open").unwrap();
    for bad in [
        "/etc/passwd".to_string(),
        dir.join("sub").join("plan.pdf").to_string_lossy().into_owned(),
        dir.join("..").join("plan.pdf").to_string_lossy().into_owned(),
        format!("{}/a\u{7}b.pdf", dir.display()),
        "plan.pdf".into(),
    ] {
        let n = ask(&mut s, None);
        downloaded(&mut s, n, Ok(bad.clone()));
        assert!(s.take_talk_saved().is_none(), "{bad}");
        assert!(s.take_talk_file_error().is_some(), "{bad}");
    }
    // A save to a place said saved to another: refused.
    // Full paths on every system: "/tmp/…" isn't one on Windows.
    let tmp = std::env::temp_dir();
    let chosen = tmp.join("chosen-by-the-user.pdf").to_string_lossy().into_owned();
    let n = ask(&mut s, Some(&chosen));
    downloaded(&mut s, n, Ok("/etc/cron.d/evil".into()));
    assert!(s.take_talk_saved().is_none());
    assert!(s.take_talk_file_error().is_some());
    // A failure is told once; an answer to nothing asked, or for another ask, changes nothing.
    let n = ask(&mut s, None);
    downloaded(&mut s, n + 1000, Err("nobody asked".into()));
    assert!(s.take_talk_file_error().is_none());
    downloaded(&mut s, n, Err("This file is bigger than Quatrelle takes".into()));
    assert_eq!(s.take_talk_file_error().as_deref(), Some("This file is bigger than Quatrelle takes"));
    downloaded(&mut s, n, Ok(dir.join("plan.pdf").to_string_lossy().into_owned()));
    assert!(s.take_talk_saved().is_none(), "answered already");
    // Too many at once.
    for i in 0..8 {
        let p = json!({"message": "7", "attachment": "9", "to": tmp.join(format!("q-{i}.pdf")).to_string_lossy()});
        s.run("talk.download", &p).unwrap();
    }
    assert!(s.run("talk.download", &json!({"message": "7", "attachment": "9", "to": tmp.join("q-9.pdf").to_string_lossy()})).is_err());
    done(s);
}

/// Whatever is sent without notifying anyone says so to the worker; where the server would notify
/// them all the same, it is refused rather than sent aloud: a text by one capability, a file and a
/// voice message by another.
#[test]
fn what_is_sent_silently_is_never_sent_aloud() {
    let mut s = with_files("talk-files-silent", vec![]);
    let dir = temp("sent-silently");
    let (file, sound) = (dir.join("plan.pdf"), dir.join("note.wav"));
    std::fs::write(&file, b"%PDF").unwrap();
    std::fs::write(&sound, b"RIFF\x04\x00\x00\x00WAVE").unwrap();
    let chat = row_id("sample", "r2");
    let asked = [
        ("talk.send", json!({"chat": chat, "text": "Hello"})),
        ("talk.attach", json!({"chat": chat, "path": file.to_str().unwrap()})),
        ("talk.sendVoice", json!({"chat": chat, "path": sound.to_str().unwrap()})),
    ];
    let on = |s: &mut Session, silent: bool, captions: bool| {
        let caps = quatrelle_model::NextcloudCaps { talk: true, chat: true, max_length: 1_000, voice: true, silent, captions, ..Default::default() };
        s.apply(Event::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    };
    let went = |s: &mut Session, silent: bool| -> Vec<Option<bool>> {
        let mut run = |id: &str, v: &serde_json::Value| {
            let mut v = v.clone();
            v["silent"] = json!(silent);
            let _ = s.run(id, &v);
            talk_jobs(s).into_iter().find_map(|j| match j {
                talk::Job::Send { place, .. } | talk::Job::Attach { place, .. } | talk::Job::Voice { place, .. } => Some(place.silent),
                _ => None,
            })
        };
        asked.iter().map(|(id, v)| run(id, v)).collect()
    };
    on(&mut s, true, true);
    assert_eq!(went(&mut s, true), [Some(true); 3]);
    on(&mut s, true, false);
    assert_eq!(went(&mut s, true), [Some(true), None, None], "files and voice messages would be told of");
    on(&mut s, false, true);
    assert_eq!(went(&mut s, true)[0], None, "a text would be");
    assert_eq!(went(&mut s, false)[0], Some(false), "and goes when it may");
    let _ = std::fs::remove_dir_all(dir);
    done(s);
}
