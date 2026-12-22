// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: sounds in the open Talk conversation (`talk.sendVoice`, `talk.listen`): what is
//! asked of the worker, and what is refused before anything is.

use super::*;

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
