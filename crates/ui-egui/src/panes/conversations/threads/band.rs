// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The band over a conversation's messages: the threads that have something new, the most recent
//! first, at most [`SHOWN`]; a click opens one. Nothing when there is none. Two lines high at most: it
//! scrolls past them, the messages keep the rest of the pane.

use egui::{Align, Layout, RichText, Sense, Ui, vec2};
use serde_json::json;

use super::super::Pane;
use super::{DOT, called, dot, said};
use crate::{Action, i18n, widgets};

/// The most threads the band names.
const SHOWN: usize = 20;
/// The most characters of a title in it.
const TITLE: usize = 40;
/// The tallest it is.
const TALLEST: f32 = 44.0;

pub(in super::super) fn band(p: &Pane, ui: &mut Ui, acts: &mut Vec<Action>) {
    let Some(chat) = p.view.open.filter(|_| p.view.can.threads && p.view.thread.is_none()) else { return };
    let new = || p.view.threads.iter().filter(|t| t.fresh.any()).take(SHOWN);
    if new().next().is_none() {
        return;
    }
    let row = if i18n::current().rtl() { Layout::right_to_left(Align::Center) } else { Layout::left_to_right(Align::Center) };
    egui::Frame::new().fill(p.t.surface).inner_margin(egui::Margin::symmetric(16, 5)).show(ui, |ui| {
        egui::ScrollArea::vertical().id_salt(("threads-new", chat)).max_height(TALLEST).min_scrolled_height(TALLEST).auto_shrink([false, true]).show(
            ui,
            |ui| {
                let size = vec2(ui.available_width(), 18.0);
                ui.allocate_ui_with_layout(size, row.with_main_wrap(true), |ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                    ui.spacing_mut().interact_size.y = 18.0;
                    let (r, _) = ui.allocate_exact_size(vec2(DOT - 4.0, 18.0), Sense::hover());
                    dot(ui.painter(), &p.t, r.left(), r.center().y);
                    ui.label(RichText::new(tl!("New replies:")).size(12.5).color(p.t.dim));
                    for (i, thread) in new().enumerate() {
                        if i > 0 {
                            ui.label(RichText::new("·").size(12.5).color(p.t.dim));
                        }
                        let link = ui.link(RichText::new(widgets::shorten(&called(thread), TITLE)).size(12.5).color(p.t.accent));
                        widgets::named(ui, &link, &said(thread, &[]), true, None);
                        if link.clicked() {
                            acts.extend(p.view.service.act("openThread", json!({"chat": chat, "thread": thread.root})));
                        }
                    }
                });
            },
        );
    });
}
