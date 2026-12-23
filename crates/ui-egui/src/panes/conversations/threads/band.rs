// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The band over a conversation's messages: the threads that have something new, the most recent
//! first, at most [`SHOWN`]; a click opens one. Nothing when there is none.

use egui::{RichText, Ui};
use serde_json::json;

use super::super::Pane;
use crate::{Action, widgets};

/// The most threads the band names.
const SHOWN: usize = 20;
/// The most characters of a title in it.
const TITLE: usize = 40;

pub(in super::super) fn band(p: &Pane, ui: &mut Ui, acts: &mut Vec<Action>) {
    let Some(chat) = p.view.open.filter(|_| p.view.can.threads && p.view.thread.is_none()) else { return };
    let new = || p.view.threads.iter().filter(|t| t.fresh.any()).take(SHOWN);
    if new().next().is_none() {
        return;
    }
    egui::Frame::new().fill(p.t.surface).inner_margin(egui::Margin::symmetric(16, 5)).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tl!("New replies:")).size(12.5).color(p.t.dim));
            for t in new() {
                let title = widgets::shorten(t.title.as_deref().unwrap_or_default(), TITLE);
                if ui.link(RichText::new(title).size(12.5).color(p.t.accent)).clicked() {
                    acts.extend(p.view.service.act("openThread", json!({"chat": chat, "thread": t.root})));
                }
            }
        });
    });
}
