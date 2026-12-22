// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: mail copied to a folder, and mail moved or copied to another account.

use super::*;

/// On this computer (a local account), a copy is made at once: the messages stay, and are in the
/// other folder too under new numbers with their sources and marks; into their own folder, they
/// are there twice.
#[test]
fn copy_op_on_local() {
    let mut s = sample_session("copy-local");
    let store = s.store.clone().unwrap();
    let inbox = store.load_folder("sample", "INBOX").unwrap().messages;
    let before = store.load_folder("sample", "Projects").unwrap().messages;
    let two: Vec<MessageKey> = inbox.iter().take(2).map(|m| m.key.clone()).collect();
    s.apply_op("sample", Op::Copy { keys: two.clone(), to: "Projects".into(), ahead: None });
    let after = store.load_folder("sample", "Projects").unwrap().messages;
    assert_eq!(after.len(), before.len() + 2);
    assert_eq!(store.load_folder("sample", "INBOX").unwrap().messages.len(), inbox.len(), "the originals stay");
    for m in inbox.iter().take(2) {
        let copy = after.iter().find(|c| c.message_id == m.message_id && !before.iter().any(|b| b.key == c.key)).unwrap();
        assert_eq!((&copy.subject, copy.size, copy.flags.seen), (&m.subject, m.size, m.flags.seen));
        assert_eq!(store.load_body(&copy.key).unwrap(), store.load_body(&m.key).unwrap(), "its source too");
    }
    s.apply_op("sample", Op::Copy { keys: two, to: "INBOX".into(), ahead: None });
    assert_eq!(store.load_folder("sample", "INBOX").unwrap().messages.len(), inbox.len() + 2);
    done(s);
}
