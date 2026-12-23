// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the column of what was shared in a conversation.

use super::*;
use crate::panes::talk::shared;

#[test]
fn nothing_is_offered_before_it_can_be_shown() {
    let (mut a, dir, _) = capable("talk-shared-offered");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    texts(&ctx, &mut a);
    assert!(!menu(&a).contains(&ChatActionId::SharedItems));
    assert!(!labelled(&ctx, &mut a).iter().any(|(l, _)| l == "Files and links"), "neither in the bar nor in the ribbon");
    assert!(shared::toggle(&a.session, &mut a.ui.conversations, &r1()).is_none() && a.ui.conversations.shared.chat.is_none());
    // Asked to be shown all the same, it isn't, and Esc isn't taken for it.
    a.ui.conversations.shared.chat = Some(r1());
    assert!(!shared::escape(&ctx, &a.session, &mut a.ui.conversations));
    let seen = texts(&ctx, &mut a);
    assert!(rect_of(&seen, "Write a message").is_some() && rect_of(&seen, "Files and links").is_none(), "{seen:?}");
    let _ = std::fs::remove_dir_all(dir);
}
