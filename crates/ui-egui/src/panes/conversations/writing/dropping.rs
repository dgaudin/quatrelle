// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Files let go of over a conversation, or copied in the system's file manager and pasted in its
//! box: they go with the message as those picked do ([`TeamsAct::Files`], `attach.rs`). Nothing is
//! sent by either: they wait in the box, for Enter.
//!
//! Dropped ([`dropped`]; Teams' and Talk's): while they are held over the window, the conversation's
//! edge and a card say what letting go does. The system doesn't say where over the window they are,
//! so the open conversation takes them wherever they fall, unless something is open over it; with a
//! thread beside it, the box that has the keyboard does, which the edge says before they are let go.
//!
//! Pasted (Talk's): a file manager puts the files' names on the clipboard as text beside the files
//! themselves, so a text pasted is held, with what came after it, until the window has looked at the
//! clipboard ([`hold`], [`TeamsAct::Clipboard`]): the files go with the message, or the text goes in
//! where it was pasted, before what came after it ([`pasted`]). Ctrl+Shift+V is the text alone, and
//! never asks. A clipboard with files and no text tells egui nothing: the window finds out on its own
//! (`Services::pasted_unseen`) for the box that has the keyboard ([`watch`]).
//!
//! What is hostile here: the paths are what the user dropped or copied, looked at one by one as those
//! picked are ([`attach::add_files`]); their count is bounded before that ([`DROPPED_MAX`]).

use std::path::PathBuf;

use egui::{Event, LayerId, Order, StrokeKind, Ui, vec2};

use super::*;

/// The most files looked at of one drop or one paste: one past what a message takes is enough to say
/// so, and some of them may not be files.
const DROPPED_MAX: usize = 100;
/// The most events held behind a text pasted.
const HELD_MAX: usize = 1_000;

/// The files held over the window, or let go of on it, while the conversation's box takes some: its
/// edge says so, in its whole pane (`ui`'s, under the bar), and those let go of are handed to the
/// window, once however many times the conversation is drawn. Nothing is said, nor taken, of files
/// the box doesn't take.
pub(super) fn dropped(foot: &Foot, ui: &Ui, d: &ChatDraft, acts: &mut Vec<Action>) {
    let reached = ui.is_enabled() && ui.memory(|m| m.allows_interaction(ui.layer_id()));
    if !foot.takes_files(d) || !reached || !falls_here(foot, ui) {
        return;
    }
    if ui.input(|i| !i.raw.hovered_files.is_empty()) {
        let room = ui.available_rect_before_wrap();
        let says = if d.go.is_some() { tl!("Files can't be sent later") } else { tl!("Drop to add them to your message") };
        held_over(foot, ui, room, says);
    }
    let let_go = ui.input_mut(|i| std::mem::take(&mut i.raw.dropped_files));
    let paths: Vec<PathBuf> = let_go.iter().map(|f| f.path()).filter(|p| p.is_absolute()).take(DROPPED_MAX).map(|p| p.to_path_buf()).collect();
    if !paths.is_empty() {
        acts.push(Action::Teams(TeamsAct::Files { chat: foot.key.to_string(), paths }));
    }
}

/// Whether files let go of over the window are this box's, a thread being open beside its conversation:
/// the thread's when it has the keyboard, or is alone on screen; the conversation's otherwise.
fn falls_here(foot: &Foot, ui: &Ui) -> bool {
    let Some(open) = foot.s.talk_chats.thread.as_ref().filter(|_| foot.rooms) else { return true };
    let has = |id| ui.memory(|m| m.has_focus(id));
    match foot.thread() {
        Some(_) => open.alone || has(foot.id),
        None => !has(box_id(&crate::conversations::thread_draft(foot.chat, &open.root.to_string()))),
    }
}

/// The edge of `room` in the accent, and `says` in its middle, over the messages.
fn held_over(foot: &Foot, ui: &Ui, room: egui::Rect, says: &str) {
    let (t, layer) = (foot.t, LayerId::new(Order::Foreground, egui::Id::unique(("files-held-over", foot.key))));
    let p = ui.ctx().layer_painter(layer).with_clip_rect(room);
    p.rect_stroke(room.shrink(2.0), 6.0, egui::Stroke::new(2.0, t.accent), StrokeKind::Inside);
    let mut words = egui::text::LayoutJob::simple(says.to_string(), theme::regular(15.0), t.text, (room.width() - 64.0).max(80.0));
    words.halign = egui::Align::Center;
    let words = p.layout_job(words);
    let card = egui::Rect::from_center_size(room.center(), words.size() + vec2(32.0, 20.0));
    p.rect(card, 8.0, t.surface, egui::Stroke::new(1.0, t.accent), StrokeKind::Inside);
    p.galley(egui::pos2(card.center().x, card.top() + 10.0), words, t.text);
}

/// The box as it is drawn, `focused` or not: what was held and the window never answered goes back in
/// as it was, and a text pasted in this frame is held in turn.
pub(super) fn hold(foot: &Foot, ui: &Ui, d: &mut ChatDraft, focused: bool, acts: &mut Vec<Action>) {
    if !d.held.is_empty() {
        pasted(d, Vec::new());
    }
    if !focused || !foot.files_apart() {
        return;
    }
    if crate::app::take_plain_pasted(ui.ctx()) {
        d.plain = true;
    }
    let ask = || Action::Teams(TeamsAct::Clipboard { chat: foot.key.to_string() });
    if crate::app::take_menu_pasted(ui.ctx()) && foot.takes_files(d) {
        acts.push(ask());
    }
    let held = ui.input_mut(|i| {
        let at = i.events.iter().position(|e| matches!(e, Event::Paste(_)))?;
        if std::mem::take(&mut d.plain) || !foot.takes_files(d) {
            return None;
        }
        let mut after = i.events.split_off(at).into_iter();
        let mut held: Vec<Event> = after.next().into_iter().collect();
        for e in after {
            if keys::for_the_box(&e) && held.len() < HELD_MAX {
                held.push(e);
            } else {
                i.events.push(e);
            }
        }
        Some(held)
    });
    if let Some(held) = held {
        d.held = held;
        acts.push(ask());
    }
}

/// The box of draft `key` has the keyboard and takes files: Ctrl+V, when egui says nothing of it, is
/// for it.
pub(super) fn watch(foot: &Foot, ui: &Ui, d: &ChatDraft, focused: bool, sendings: &mut Sendings) {
    let here = focused && foot.files_apart() && foot.takes_files(d) && ui.input(|i| i.focused);
    if here {
        sendings.pasting = Some(foot.key.to_string());
    } else {
        sendings.pasting.take_if(|k| k == foot.key);
    }
}

/// What the window found on the clipboard for a paste: `files`, which go with the message in place of
/// the text held (their names); without any, the text goes in where it was pasted. What came after it
/// follows, at the next frame.
pub(crate) fn pasted(d: &mut ChatDraft, files: Vec<PathBuf>) {
    let mut held = std::mem::take(&mut d.held);
    if !files.is_empty() {
        if matches!(held.first(), Some(Event::Paste(_))) {
            held.remove(0);
        }
        attach::add_files(d, files.into_iter().take(DROPPED_MAX).collect());
    }
    d.pending.append(&mut held);
}
