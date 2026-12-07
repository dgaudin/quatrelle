// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a file of the message being written, saved to be opened by another app.

use super::*;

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
