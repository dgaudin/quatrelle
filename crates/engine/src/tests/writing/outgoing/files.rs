// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a file of the message being written, saved to be opened by another app.

use super::*;

mod msg;

/// Upstream #77ad7279f: a file of the message being written is saved, to be opened in another
/// app as one in a message read is: one the original carried into a forward, and one attached
/// to new mail. Never one that could run a program, opened from here.
#[test]
fn a_file_of_the_message_written_is_saved_to_open() {
    let mut s = sample_session("compose-file-open");
    let dir = s.store.as_ref().unwrap().root().join("open");
    std::fs::create_dir_all(&dir).unwrap();
    s.run("list.open", &key_of(&s, "Character turnarounds")).unwrap();
    s.run("mail.forward", &json!({})).unwrap();
    let carried = s.compose.as_ref().unwrap().attachments[0].clone();
    let path = dir.join(quatrelle_mime::sanitize_filename(&carried.name));
    s.run("compose.saveAttachment", &json!({"index": 0, "path": path.to_string_lossy(), "open": true})).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), carried.data, "the forward's file");
    s.run("compose.close", &json!({"save": false})).unwrap();

    s.run("mail.new", &json!({})).unwrap();
    s.run("compose.attach", &json!({"name": "plan.txt", "data": b"The plan".to_vec()})).unwrap();
    s.run("compose.attach", &json!({"name": "tool.exe", "data": b"MZ".to_vec()})).unwrap();
    let path = dir.join("plan.txt");
    s.run("compose.saveAttachment", &json!({"index": 0, "path": path.to_string_lossy(), "open": true})).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"The plan", "new mail's file");
    let r = s.run("compose.saveAttachment", &json!({"index": 1, "path": dir.join("tool.exe").to_string_lossy(), "open": true}));
    assert!(matches!(&r, Err(CmdError::Disabled(m)) if m.contains("could run a program")), "{r:?}");
    assert!(!dir.join("tool.exe").exists());
    assert!(s.run("compose.saveAttachment", &json!({"index": 2, "path": dir.join("x").to_string_lossy()})).is_err(), "no third file");
}

/// What an AI agent's Send is bound to (adapted from upstream 9d94ce4f): the message as Send
/// builds it, digested on the window's lane, and compared as it is ([`Compose::sends_as`]) with
/// the copy that was digested. Both agree; a file's byte changes both; a file never passes for a
/// picture with the same parts (each list is counted); what only the window keeps is in neither.
#[test]
fn a_message_is_digested_as_send_builds_it() {
    let c = crate::Compose { id: 7, account: "sample".into(), to: "jane@studio.example".into(), subject: "Pay".into(), ..Default::default() };
    let mut filed = c.clone();
    filed.attachments.push(quatrelle_mime::OutAttachment { name: "a".into(), mime: "b".into(), content_id: "c".into(), data: b"d".to_vec() });
    let mut pictured = c.clone();
    pictured.inline.push(quatrelle_mime::InlinePicture { cid: "a".into(), name: "b".into(), mime: "c".into(), data: b"d".to_vec() });
    assert!(filed.sends_as(&filed.clone()));
    assert_eq!(filed.send_digest(), filed.clone().send_digest());
    assert!(!filed.sends_as(&pictured) && !c.sends_as(&filed));
    assert_ne!(filed.send_digest(), pictured.send_digest(), "a file isn't a picture");
    let mut changed = filed.clone();
    changed.attachments[0].data = b"e".to_vec();
    assert!(!filed.sends_as(&changed));
    assert_ne!(filed.send_digest(), changed.send_digest());
    let mut saved = filed.clone();
    (saved.saved_at, saved.window) = (Some(NOW), true);
    assert!(filed.sends_as(&saved));
    assert_eq!(filed.send_digest(), saved.send_digest());
}
