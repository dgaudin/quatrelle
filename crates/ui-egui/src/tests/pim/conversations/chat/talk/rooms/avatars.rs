// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the avatars of the conversations in the list.

use super::*;

/// Until they can be had, the rows keep the drawing of their kind and nothing is asked.
#[test]
fn a_row_keeps_its_drawing_until_its_avatar_can_be_had() {
    let (mut a, dir, jobs) = capable("talk-avatar-rows");
    let ctx = egui::Context::default();
    let seen = texts(&ctx, &mut a);
    assert!(rect_of(&seen, "Budget").is_some(), "{seen:?}");
    assert!(a.session.talk_chats.avatar(&r1()).is_none());
    assert!(!jobs.borrow().iter().any(|j| matches!(j, Job::Talk { job: talk::Job::Avatar { .. } })));
    let _ = std::fs::remove_dir_all(dir);
}
