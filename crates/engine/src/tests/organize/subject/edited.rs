// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the subjects changed here (`edited-subjects.json`) read as the hostile file
//! they may be. A damaged or overlong one is set aside, never fatal, and a change made after
//! writes one anew; entries that can't be ones are left out; what's written is the user's alone.

use quatrelle_model::organize::edited_subjects::{EDITED_BYTES, EDITED_MAX, EDITED_SUBJECTS, EditedSubject, read_edited};

use super::*;

/// Where the account keeps it.
fn file(s: &Session, account: &str) -> std::path::PathBuf {
    s.store.as_ref().unwrap().root().join(account).join(EDITED_SUBJECTS)
}

/// What it holds, read as the engine reads it.
fn held(s: &Session, account: &str) -> Vec<EditedSubject> {
    read_edited(&std::fs::read(file(s, account)).unwrap_or_default())
}

/// Damaged: set aside (kept for a look, beside it), the change made and remembered all the same.
#[test]
fn a_damaged_file_is_set_aside() {
    let (mut s, account, key) = on_a_server("edited-damaged");
    std::fs::write(file(&s, &account), b"[{\"message\": \"42@x.example\", \"subj\xff").unwrap();
    s.run("mail.editSubject", &json!({"key": key.to_id(), "subject": "Paid"})).unwrap();
    assert!(file(&s, &account).with_extension("json.bad").exists(), "set aside");
    let held = held(&s, &account);
    assert_eq!(held.iter().map(|e| (e.message.as_str(), e.subject.as_str())).collect::<Vec<_>>(), [("42@x.example", "Paid")]);
}

/// Longer than its cap: set aside unread, never read whole.
#[test]
fn an_overlong_file_is_set_aside_unread() {
    let (mut s, account, key) = on_a_server("edited-huge");
    let huge = format!("[{}]", " ".repeat(usize::try_from(EDITED_BYTES).unwrap_or(0) + 16));
    std::fs::write(file(&s, &account), huge).unwrap();
    s.run("mail.editSubject", &json!({"key": key.to_id(), "subject": "Paid"})).unwrap();
    assert!(file(&s, &account).with_extension("json.bad").exists());
    assert_eq!(held(&s, &account).len(), 1);
}

/// Entries that can't be ones (a line break in a subject, one too long, too many) are left out
/// when it's read and when it's written again; the user's alone on the disk.
#[test]
fn hostile_entries_are_left_out() {
    let (mut s, account, key) = on_a_server("edited-hostile");
    let mut list: Vec<Value> = (0..EDITED_MAX + 50).map(|i| json!({"message": format!("{i}@x"), "subject": "S", "before": "B"})).collect();
    list.push(json!({"message": "evil@x", "subject": "Paid\r\nBcc: eve@evil.example", "before": "B"}));
    list.push(json!({"message": "long@x", "subject": "x".repeat(5000), "before": "B"}));
    list.push(json!({"message": "", "subject": "No message", "before": "B"}));
    std::fs::write(file(&s, &account), serde_json::to_vec(&list).unwrap()).unwrap();
    s.run("mail.editSubject", &json!({"key": key.to_id(), "subject": "Paid"})).unwrap();
    let held = held(&s, &account);
    assert_eq!(held.len(), EDITED_MAX);
    assert_eq!(held.last().map(|e| (e.message.as_str(), e.subject.as_str())), Some(("42@x.example", "Paid")));
    assert!(held.iter().all(|e| !["evil@x", "long@x", ""].contains(&e.message.as_str())));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(file(&s, &account)).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "{mode:o}");
    }
}
