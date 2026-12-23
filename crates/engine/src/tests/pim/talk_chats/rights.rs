// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a conversation the user has no right to write in (a channel, one of announcements,
//! a right taken away) is read-only to them, everywhere it is asked: nothing typed there is refused
//! only once it was sent.

use super::actions::{checked, full_caps};
use super::*;
use crate::{ChatActionId as A, ChatService};

const ACCOUNT: &str = "sample";

/// What may be done in a conversation without writing: everything but Talk's 128.
const ALL_BUT_WRITING: u32 = 254 - 128;

fn caps(by_right: bool) -> NextcloudCaps {
    NextcloudCaps { reactions: true, polls: true, voice: true, chat_permission: by_right, ..full_caps() }
}

/// `r1` (Bob's message 10) with these rights, `r2` with every one.
fn list(s: &mut Session, permissions: u32) {
    let of = |token: &str, name: &str, permissions| TalkRoom { participant_type: 3, permissions, ..room(token, name, 100) };
    rooms(s, ACCOUNT, vec![of("r1", "News", permissions), of("r2", "Budget", 254)]);
}

/// What each way to write in `r1` (open) says: the box's, a text, a reaction, a file, a voice
/// message, a poll, a message forwarded there, its menu's answer.
fn ways_to_write(s: &mut Session) -> [bool; 8] {
    let chat = row_id(ACCOUNT, "r1");
    // Each test's own: they run side by side.
    let test = std::thread::current().name().unwrap_or_default().rsplit("::").next().unwrap_or_default().to_string();
    let dir = std::env::temp_dir().join(format!("quatrelle-talk-rights-{test}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("plan.txt");
    std::fs::write(&file, "the plan").unwrap();
    let ways = [
        !s.talk_chats.read_only,
        s.run("talk.send", &json!({"text": "hello"})).is_ok(),
        s.run("talk.react", &json!({"chat": chat, "message": "10", "emoji": "\u{1F44D}"})).is_ok(),
        s.run("talk.attach", &json!({"chat": chat, "path": file.to_string_lossy()})).is_ok(),
        s.talk_can_voice(&chat),
        s.talk_can_poll(&chat),
        s.talk_forward_targets(&row_id(ACCOUNT, "r2")).iter().any(|r| r.id == chat),
        s.message_actions(ChatService::Talk, &chat, "10").iter().any(|a| a.id == A::Reply && a.possible),
    ];
    let _ = std::fs::remove_dir_all(&dir);
    ways
}

fn opened(name: &str, by_right: bool, permissions: u32) -> Session {
    let mut s = started(name);
    checked(&mut s, caps(by_right));
    list(&mut s, permissions);
    open(&mut s, "r1");
    let mut said = message("r1", 10, user("bob", "Bob Stone"));
    said.replyable = true;
    s.apply(event(talk::Event::Messages { account: ACCOUNT.into(), room: "r1".into(), messages: vec![said], older: false, more_before: false }));
    s.take_jobs();
    s
}

/// Whether a job that writes in a conversation was handed to the worker.
fn wrote(s: &mut Session) -> bool {
    use talk::Job as J;
    talk_jobs(s).iter().any(|j| matches!(j, J::Send { .. } | J::Change { .. } | J::Attach { .. } | J::Voice { .. } | J::MakePoll { .. }))
}

#[test]
fn a_conversation_without_the_right_to_write_is_read_only() {
    let mut s = opened("talk-rights", true, ALL_BUT_WRITING);
    assert_eq!(ways_to_write(&mut s), [false; 8]);
    assert!(!wrote(&mut s), "nothing goes to be refused");
    // The right given, then taken away again: the list says it, the box follows.
    list(&mut s, 254);
    assert_eq!(ways_to_write(&mut s), [true; 8]);
    assert!(wrote(&mut s));
    list(&mut s, 1);
    assert!(s.talk_chats.read_only);
    // The other conversation is as it was.
    open(&mut s, "r2");
    assert!(!s.talk_chats.read_only);
    done(s);
}

/// A server without that right (`chat-permission`) says nothing by it, and a room that doesn't say
/// lets everyone write: nothing is taken away from who could write until now.
#[test]
fn a_server_without_that_right_takes_nothing_away() {
    let mut s = opened("talk-rights-old", false, ALL_BUT_WRITING);
    assert_eq!(ways_to_write(&mut s), [true; 8]);
    // Known to have it only later: what is open follows.
    checked(&mut s, caps(true));
    assert!(s.talk_chats.read_only);
    list(&mut s, 0);
    assert!(!s.talk_chats.read_only);
    done(s);
}
