// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A thread in its conversation: its title over the words of its first message ([`titled`]), and under
//! that message the way in it, with how many answered and when last ([`line`]).
//!
//! To come: the dot of new replies, the bell of one followed.

use egui::{RichText, Sense, Ui, vec2};
use quatrelle_engine::model::pim::teams::ChatMessage;
use serde_json::json;

use super::super::Pane;
use super::{begun, replies, when};
use crate::icons::{self, Icon};
use crate::{Action, theme, widgets};

/// The title of the thread `m` begins, over its words, `width` wide at most.
pub(in super::super) fn titled(p: &Pane, ui: &mut Ui, m: &ChatMessage, width: f32) {
    let Some(thread) = begun(&p.view, m) else { return };
    let Some(title) = thread.title.as_deref() else { return };
    ui.horizontal(|ui| {
        let (at, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
        icons::paint(ui.painter(), at, Icon::Threads, p.t.dim);
        let g = widgets::one_line(ui, title, theme::bold(13.5), p.t.text, (width - 24.0).max(40.0));
        ui.label(g);
    });
}

/// Under the first message of a thread: how many answered it, and a click that opens it.
pub(in super::super) fn line(p: &Pane, ui: &mut Ui, m: &ChatMessage, acts: &mut Vec<Action>) {
    let (Some(thread), Some(chat)) = (begun(&p.view, m), p.view.open) else { return };
    let words = match thread.replies {
        0 => tl!("Reply in the thread").to_string(),
        1 => tf!("1 reply · last at {time}", time = when(thread.last_at, &p.session().clock)),
        n => tf!("{n} replies · last at {time}", n = n, time = when(thread.last_at, &p.session().clock)),
    };
    let link = ui.link(RichText::new(words.as_str()).size(12.5).color(p.t.accent));
    let said = tf!("Thread: {title}", title = thread.title.as_deref().unwrap_or_default());
    widgets::named(ui, &link, &format!("{said}, {}", replies(thread.replies)), true, None);
    if link.clicked() {
        acts.extend(p.view.service.act("openThread", json!({"chat": chat, "thread": thread.root})));
    }
}
