// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: Talk's conversations themselves: what was shared in one (`rooms/shared.rs`), its
//! settings (`rooms/rules.rs`), the open ones joined and the note to oneself
//! (`rooms/entering.rs`), their avatars (`rooms/avatars.rs`), their threads (`rooms/threads.rs`).

use quatrelle_engine::{ChatActionId, ChatService};

use super::*;
use crate::{Action, Dialog};

/// The rows' avatars, asked for on screen.
mod avatars;
/// The open conversations looked for and joined, the user's own notes.
mod entering;
/// The window of a conversation's settings.
mod rules;
/// The column of what was shared.
mod shared;
/// A thread beside its conversation, or in its place.
mod threads;

/// `r1`, which the user moderates, open in the whole window, on a server that has all of it.
fn capable(name: &str) -> (MailApp, std::path::PathBuf, Shared<Job>) {
    let (mut a, dir, jobs) = talk_app(name);
    let caps = NextcloudCaps {
        talk: true,
        chat: true,
        shared_items: true,
        note: true,
        avatars: true,
        read_only_rooms: true,
        lobby: true,
        expiration: true,
        mention_rules: true,
        open_rooms: true,
        room_description: true,
        ..Default::default()
    };
    a.session.apply(MailEvent::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    let pictured = TalkRoom { participant_type: 1, avatar: "v1".into(), custom_avatar: true, ..room("r1", "Agenda", 300) };
    rooms(&mut a, "sample", vec![pictured, room("r2", "Budget", 200)], vec![]);
    open(&mut a, "r1");
    (a, dir, jobs)
}

fn r1() -> String {
    row_id("sample", "r1")
}

/// The entries of `r1`'s menu.
fn menu(a: &MailApp) -> Vec<ChatActionId> {
    crate::panes::conversations::menu_entries(&a.session, ChatService::Talk, &r1()).into_iter().map(|e| e.id).collect()
}

/// Where the control a screen reader hears as `name` is, in the whole window: the first of them.
fn named_at(ctx: &egui::Context, a: &mut MailApp, name: &str) -> egui::Pos2 {
    let size = egui::vec2(SIZE.0 as f32, SIZE.1 as f32);
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    let nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
    let of = nodes.iter().find(|(_, n)| n.label() == Some(name)).and_then(|(_, n)| n.bounds());
    of.map(|b| egui::pos2((b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0)).unwrap_or_else(|| panic!("{name:?} isn't there"))
}
