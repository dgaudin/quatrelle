// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The threads listed beside a conversation, the most recently active first: each its title, who
//! wrote last and what, how many answered; a click opens it.
//!
//! To come: who wrote last, the dot of new replies, "Start a thread…", those followed in all the
//! conversations (each with its own).

use egui::{RichText, Ui};
use quatrelle_engine::model::dates::Clock;
use quatrelle_engine::model::pim::teams::ThreadSummary;
use serde_json::json;

use super::super::view::Service;
use super::{replies, when};
use crate::Action;
use crate::theme::Tokens;

/// `threads` of conversation `chat` of `service`.
pub(crate) fn list(ui: &mut Ui, t: &Tokens, clock: &Clock, service: Service, chat: &str, threads: &[ThreadSummary], acts: &mut Vec<Action>) {
    if threads.is_empty() {
        ui.label(RichText::new(tl!("No thread in this conversation")).color(t.dim));
        return;
    }
    egui::ScrollArea::vertical().id_salt(("threads", chat)).auto_shrink([false, false]).show(ui, |ui| {
        for thread in threads {
            let title = thread.title.as_deref().unwrap_or_default();
            if ui.link(RichText::new(title).size(13.5).color(t.text)).clicked() {
                acts.extend(service.act("openThread", json!({"chat": chat, "thread": thread.root})));
            }
            ui.label(RichText::new(format!("{} · {}", replies(thread.replies), when(thread.last_at, clock))).size(12.0).color(t.dim));
            ui.add_space(8.0);
        }
    });
}
