// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: how what is written in a Talk conversation goes: without notifying anyone, several files
//! with their words (`sending/parcels.rs`), later (`sending/later.rs`).

use super::*;
use crate::{Action, Dialog};

/// Files sent together with their words, dropped or pasted, and nobody notified.
mod parcels;

/// Messages the server sends later: the clock's menu, the line under the bar, their window.
mod later;

/// `r1` open in the whole window, on a server that can do all this.
fn capable(name: &str) -> (MailApp, std::path::PathBuf, Shared<Job>) {
    let (mut a, dir, jobs) = talk_app(name);
    let caps = NextcloudCaps { talk: true, chat: true, max_length: 32_000, silent: true, captions: true, later: true, ..Default::default() };
    a.session.apply(MailEvent::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    rooms(&mut a, "sample", vec![TalkRoom { scheduled: 2, participant_type: 2, ..room("r1", "Agenda", 300) }, room("r2", "Budget", 200)], vec![]);
    open(&mut a, "r1");
    (a, dir, jobs)
}

fn r1() -> String {
    row_id("sample", "r1")
}

/// What the box of `r1` holds: its words, and its files by name.
fn held(a: &MailApp) -> (String, Vec<String>) {
    a.ui.conversations.drafts.get(&r1()).map(|d| (d.text.clone(), d.parts.iter().map(|p| p.name.clone()).collect())).unwrap_or_default()
}
