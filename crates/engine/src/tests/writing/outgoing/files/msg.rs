// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: messages saved as Outlook message files (`.msg`), which the network layer makes.

use super::*;
use quatrelle_model::MsgFile;

/// The files a save asked the network layer for, and its number.
fn asked(s: &mut Session) -> (u64, Vec<MsgFile>) {
    let jobs = s.take_jobs();
    jobs.into_iter().find_map(|j| if let Job::SaveMsg { ask, files, .. } = j { Some((ask, files)) } else { None }).expect("no save asked")
}

/// Named `.msg`, the message read goes to the network layer with its source: nothing is said to
/// be saved until it is, and why it isn't is an error. Any other name is an `.eml` as before.
#[test]
fn a_message_named_msg_is_saved_by_the_network_layer() {
    let mut s = sample_session("save-msg");
    let dir = s.store.as_ref().unwrap().root().to_path_buf();
    s.run("list.open", &key_of(&s, "Storyboard review on Thursday")).unwrap();
    let path = dir.join("Review.MSG").to_string_lossy().into_owned();
    let v = s.run("message.saveAs", &json!({"path": path})).unwrap();
    assert_eq!((v["pending"].as_bool(), v.get("saved")), (Some(true), None), "{v}");
    let (ask, files) = asked(&mut s);
    assert_eq!((files.len(), files[0].path.as_str(), files[0].numbered), (1, path.as_str(), false));
    assert_eq!(files[0].raw, s.message_source().ok());
    assert_eq!(files[0].summary.subject, "Storyboard review on Thursday");
    assert_eq!((s.msgs.asked, s.msgs.pending.len(), s.msgs.done.len()), (Some(ask), 1, 0));
    s.apply(Event::MsgSaved { ask, saved: Vec::new(), failed: vec!["the disk is full".into()] });
    assert_eq!((s.msgs.pending.len(), s.msgs.done[0].answer()), (0, Err("the disk is full".to_string())));
    // Told twice, or of one never asked: nothing.
    s.apply(Event::MsgSaved { ask, saved: vec![path.clone()], failed: Vec::new() });
    assert_eq!(s.msgs.done.len(), 1);

    s.run("message.saveAs", &json!({"path": path, "format": "eml"})).unwrap();
    assert_eq!(std::fs::read(&path).ok(), s.message_source().ok(), "an .eml, as asked");
    assert!(s.run("message.saveAs", &json!({"path": path, "format": "pdf"})).is_err());
    done(s);
}

/// Several in a folder: each read from the cache as it's written, those not here counted, each
/// under its subject with a number when it's taken.
#[test]
fn several_messages_are_saved_as_msg_in_a_folder() {
    let mut s = sample_session("save-msgs");
    let id = |s: &Session, subject: &str| key_of(s, subject)["key"].as_str().unwrap().to_string();
    let (a, b) = (id(&s, "Storyboard review on Thursday"), id(&s, "Your proof for the festival poster is ready"));
    let gone = MessageKey { uid: 99_999, ..MessageKey::from_id(&a).unwrap() }.to_id();
    let v = s.run("messages.saveAs", &json!({"keys": [a, b, gone], "dir": "/a folder", "format": "msg"})).unwrap();
    assert_eq!((v["pending"].as_bool(), v["missing"].as_u64()), (Some(true), Some(1)), "{v}");
    let (ask, files) = asked(&mut s);
    assert!(files.iter().all(|f| f.numbered && f.raw.is_none()), "read as they're written");
    let names: Vec<_> = files.iter().map(|f| std::path::Path::new(&f.path).file_name().unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(names, ["Storyboard review on Thursday.msg", "Your proof for the festival poster is ready.msg"]);
    s.apply(Event::MsgSaved { ask, saved: vec!["1".into()], failed: vec!["no".into()] });
    let done_one = s.msgs.done.pop().unwrap();
    assert_eq!(
        (done_one.to.as_str(), done_one.folder, done_one.answer()),
        ("/a folder", true, Ok(json!({"saved": ["1"], "missing": 1, "failed": ["no"]})))
    );
    // Only what isn't here: nothing to wait for.
    let v = s.run("messages.saveAs", &json!({"keys": [gone], "dir": "/a folder", "format": "msg"})).unwrap();
    assert_eq!(v, json!({"saved": [], "missing": 1}));
    assert!(s.run("messages.saveAs", &json!({"keys": [a, b], "path": "/x.msg"})).is_err(), "a path is for one");
    done(s);
}

/// An email saved is the message as it came, who was in blind copy with it, less what Quatrelle
/// notes in it for itself; put in its place at once, whether named or in a folder.
#[test]
fn an_eml_leaves_quatrelle_s_own_fields_out() {
    let mut s = sample_session("save-eml-own");
    let store = s.store.clone().unwrap();
    let key = MessageKey::from_id(key_of(&s, "Storyboard review on Thursday")["key"].as_str().unwrap()).unwrap();
    let mail = "Bcc: kai@studio.example\r\nFrom: ana@studio.example\r\nSubject: Plans\r\n\r\nX-Quatrelle-Options: said in the text\r\n";
    store.write_body(&key, format!("X-Quatrelle-Source: reply sample:1:2:INBOX\r\n{mail}").as_bytes()).unwrap();
    let dir = store.root().join("own");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("one.eml"), b"the file before").unwrap();
    s.run("messages.saveAs", &json!({"keys": [key.to_id()], "path": dir.join("one.eml").to_string_lossy()})).unwrap();
    let v = s.run("messages.saveAs", &json!({"keys": [key.to_id()], "dir": dir.to_string_lossy()})).unwrap();
    for at in [dir.join("one.eml"), v["saved"][0].as_str().unwrap().into()] {
        assert_eq!(String::from_utf8(std::fs::read(&at).unwrap()).unwrap(), mail, "{}", at.display());
    }
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "nothing else is left there");
    done(s);
}
