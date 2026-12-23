// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A file shared in a Talk conversation, as a card: the icon by type, the name, the size when
//! known, and what can be done with it: "Open" and "Save as…" (the engine fetches it from the
//! user's own Nextcloud, `talk.download`; the window opens or says what was saved,
//! `panes/talk.rs`) and "Open in browser".
//!
//! What is hostile here: the name, the size and the link are the sender's. The name is said on one
//! line without bidi or control characters, cut. A file without a path on the user's server (a
//! conversation of another server, a file not shared with the user) offers its link alone, opened
//! only on a click and only if a browser may be handed it (`parts::openable`); nothing is
//! downloaded without a click. A file that could run a program says so on its card: it is shown in
//! its folder, not opened; one whose kind Quatrelle doesn't know says that instead. A share that asks
//! that its file not be saved has no "Save as…".

use egui::{RichText, Sense, Ui, vec2};
use quatrelle_engine::mime::{self, AttachmentKind};
use quatrelle_engine::model::pim::teams::{Attachment, ChatMessage, ChatText, is_bidi, one_line};
use quatrelle_engine::{TeamsOpen, teams_open};
use serde_json::json;

use super::parts::{openable, shown};
use super::{ConversationsUi, Pane, audio, previews, text};
use crate::conversations::TeamsAct;
use crate::icons::{self, Icon};
use crate::theme::{self, Tokens};
use crate::{Action, widgets};

/// The most files of a message drawn.
const MOST: usize = 20;

/// A file's name as it is drawn: on one line, without bidi characters.
pub(crate) fn plain_name(name: &str) -> String {
    one_line(name).chars().filter(|&c| !is_bidi(c)).collect()
}

/// What Open does with a file of that name when it isn't handed to another app; nothing when it is.
pub(crate) fn opening_note(ui: &mut Ui, t: &Tokens, name: &str) {
    let note = match teams_open(name) {
        TeamsOpen::CouldRun => tl!("This file could run a program: it is shown in its folder, not opened."),
        TeamsOpen::Unknown => tl!("Quatrelle doesn't know this kind of file: it is shown in its folder, not opened."),
        TeamsOpen::Opened => return,
    };
    ui.label(RichText::new(note).size(11.5).color(t.dim));
}

/// The message's shared files, each a card, or a player for a sound that can be listened to here
/// (`audio.rs`).
pub(crate) fn cards(p: &Pane, c: &ConversationsUi, ui: &mut Ui, m: &ChatMessage, width: f32, acts: &mut Vec<Action>) {
    let t = &p.t;
    for a in m.attachments.iter().filter(|a| matches!(a, Attachment::Shared { .. })).take(MOST) {
        let Attachment::Shared { id, name, path, link, size, preview, no_save, .. } = a else { continue };
        if audio::player(p, c, ui, m, a, width, acts) {
            continue;
        }
        let line = plain_name(name);
        let on_server = path.as_deref().is_some_and(|p| !p.is_empty());
        let busy = p.s.talk_downloading(&m.id, id);
        // An image of the user's own server: its preview above the card, and a click on it is
        // "Open".
        if let Some(shape) = preview
            && previews::above(p, c, ui, id, *shape, acts)
            && on_server
            && !busy
        {
            acts.extend(p.view.service.act("download", json!({"message": m.id, "attachment": id})));
        }
        ui.add_space(4.0);
        egui::Frame::new().stroke(egui::Stroke::new(1.0, t.border)).corner_radius(6).inner_margin(8).show(ui, |ui| {
            ui.set_max_width(width.min(340.0));
            ui.horizontal_top(|ui| {
                let icon = match mime::kind_of("", name) {
                    AttachmentKind::Image => Icon::Image,
                    AttachmentKind::Video => Icon::Video,
                    _ => Icon::File,
                };
                let (r, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
                icons::paint(ui.painter(), r, icon, t.accent);
                ui.vertical(|ui| {
                    let g = widgets::one_line(ui, &line, theme::bold(13.0), t.text, ui.available_width());
                    ui.label(g);
                    if let Some(size) = size {
                        ui.label(RichText::new(widgets::size_text(*size)).size(11.5).color(t.dim));
                    }
                    opening_note(ui, t, name);
                    if busy {
                        ui.label(RichText::new(tl!("Downloading…")).size(11.5).color(t.dim));
                    }
                    ui.horizontal_wrapped(|ui| {
                        if on_server && !busy {
                            if ui.button(tl!("Open")).clicked() {
                                acts.extend(p.view.service.act("download", json!({"message": m.id, "attachment": id})));
                            }
                            if !no_save && ui.button(tl!("Save as…")).clicked() {
                                acts.push(Action::Teams(TeamsAct::SaveShared { message: m.id.clone(), attachment: id.clone(), name: name.clone() }));
                            }
                        }
                        if let Some(link) = link.as_deref().filter(|l| openable(l, false)) {
                            let label = if on_server { tl!("Open in browser") } else { tl!("Open the link in the browser") };
                            if ui.button(label).on_hover_text(shown(link)).clicked() {
                                acts.push(Action::OpenUrl(link.to_string()));
                            }
                        }
                    });
                });
            });
        });
    }
}

/// The words `body` of message `m` alone, `width` wide, their links opened on a click as in its bubble.
pub(crate) fn words(p: &Pane, ui: &mut Ui, m: &ChatMessage, body: &ChatText, width: f32, acts: &mut Vec<Action>) {
    let cx = text::Context { me: p.me, members: p.members, color: p.t.text, clean_links: p.s.prefs.clean_links };
    text::body(ui, &p.t, body, &m.mentions, &cx, width, acts);
}
