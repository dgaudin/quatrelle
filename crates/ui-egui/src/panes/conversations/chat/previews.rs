// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The previews of images shared in a conversation of Talk's or of Webex's: a thumbnail above the file's
//! card, and, in Talk, a small one beside the name in the quote of a reply to such a message. They come
//! without a click (the owner's decision: only for files of the user's own server, or of Webex, which
//! Quatrelle already talks to for the conversation), through the same circuit as Teams' pictures: asked
//! of the engine (`talk.preview`, `webex.preview`) for what is on screen, decoded off the window's thread within its limits,
//! kept in the same budget.
//!
//! What is hostile here: the image (the other person chose it), its shape and its number (a
//! message's). A preview is asked for only when its message is on screen and the chat is settled,
//! and only for a file the engine knows the window holds (it checks again). The shape only
//! reserves the room before the image comes (so the list doesn't jump): it is drawn within the
//! thumbnail's size whatever it claims, and the image is drawn at its own proportions. While the
//! image isn't there, or when it can't be, no word says so: the card alone is shown. A click on the
//! thumbnail does what "Open" does.

use egui::{Rect, Sense, Ui, Vec2, vec2};
use quatrelle_engine::model::pim::teams::{Picture, SharedPreview};
use serde_json::json;

use super::parts::{HELD, PICTURE_MIN, THUMB};
use super::{ConversationsUi, Pane, Service, Shown};
use crate::Action;
use crate::icons::{self, Icon};
use crate::look::portraits::Portrait;

/// The side of the small thumbnail in a quote.
pub(super) const SMALL: f32 = 38.0;

/// The preview's picture for the open conversation's file `file`.
fn picture(p: &Pane, file: &str) -> Option<Picture> {
    if !p.view.can.previews {
        return None;
    }
    Some(Picture::Shared { room: p.view.open?.to_string(), file: file.to_string() })
}

/// What a preview is, as the screen has it.
enum State<'a> {
    Ready(&'a Portrait),
    /// Asked, or to be: its place is held.
    Waiting,
    /// It can't be had or shown: nothing is drawn.
    Nothing,
}

fn state<'a>(p: &'a Pane, picture: &Picture) -> State<'a> {
    match p.pics.image(picture) {
        Some(Shown::Ready(image)) => State::Ready(image),
        Some(Shown::Failed | Shown::Unavailable) => State::Nothing,
        None => State::Waiting,
    }
}

/// `shape` drawn at most [`THUMB`] (and no wider than `room`), its proportions kept.
fn fitted(shape: Vec2, room: f32) -> Vec2 {
    let most = vec2(THUMB.x.min(room).max(PICTURE_MIN), THUMB.y);
    let scale = (most.x / shape.x.max(1.0)).min(most.y / shape.y.max(1.0)).min(1.0);
    shape * scale
}

/// The place held for a preview whose shape is `shape`: its proportions within the thumbnail's
/// size, a fixed place without a shape.
fn held(shape: SharedPreview, room: f32) -> Vec2 {
    if shape.width == 0 || shape.height == 0 {
        return vec2(HELD.x.min(room).max(PICTURE_MIN), HELD.y);
    }
    fitted(vec2(shape.width as f32, shape.height as f32), room).max(vec2(1.0, 1.0))
}

/// The preview of the image file `file`, above its card, when it has one: the image, or its place
/// held while it comes; nothing when it can't be had. Whether it was clicked.
pub(super) fn above(p: &Pane, c: &ConversationsUi, ui: &mut Ui, file: &str, shape: SharedPreview, acts: &mut Vec<Action>) -> bool {
    let Some(picture) = picture(p, file) else { return false };
    let room = ui.max_rect().width();
    let (image, size) = match state(p, &picture) {
        State::Nothing => return false,
        State::Ready(image) => {
            let own = fitted(image.size(), room);
            // The place held is kept when the message said its shape: the list doesn't move.
            let size = if shape.width == 0 || shape.height == 0 { own } else { held(shape, room).max(own) };
            (Some((image, own)), size)
        }
        State::Waiting => (None, held(shape, room)),
    };
    ui.add_space(4.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tl!("Picture")));
    match image {
        Some((image, own)) if ui.is_rect_visible(rect) => image.framed(ui, Rect::from_min_size(rect.min, own), 4.0),
        Some(_) => {}
        None => {
            ui.painter().rect_stroke(rect, 4.0, egui::Stroke::new(1.0, p.t.border), egui::StrokeKind::Inside);
            icons::paint(ui.painter(), Rect::from_center_size(rect.center(), vec2(22.0, 22.0)), Icon::Image, p.t.faint);
        }
    }
    ask(p, c, &picture, file, ui.is_rect_visible(rect), acts);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}

/// Whether a quote has a slot for the small preview of `file`: unless it can't be had.
pub(super) fn has_slot(p: &Pane, file: &str) -> bool {
    picture(p, file).is_some_and(|pic| !matches!(state(p, &pic), State::Nothing))
}

/// The preview of `file` drawn whole in `slot` (a quote's, [`SMALL`] on a side), never enlarged: the
/// image, or its place held while it comes. Asked for once on screen.
pub(super) fn small(p: &Pane, c: &ConversationsUi, ui: &mut Ui, file: &str, slot: Rect, acts: &mut Vec<Action>) {
    let Some(picture) = picture(p, file) else { return };
    match state(p, &picture) {
        State::Nothing => {}
        State::Ready(image) => {
            if ui.is_rect_visible(slot) {
                image.framed(ui, Rect::from_min_size(slot.min, within(image.size(), slot)), 3.0);
            }
        }
        State::Waiting => {
            ui.painter().rect_stroke(slot, 3.0, egui::Stroke::new(1.0, p.t.border), egui::StrokeKind::Inside);
        }
    }
    ask(p, c, &picture, file, ui.is_rect_visible(slot), acts);
}

/// `shape` whole in `slot`, never enlarged.
fn within(shape: Vec2, slot: Rect) -> Vec2 {
    shape * (slot.width() / shape.x.max(1.0)).min(slot.height() / shape.y.max(1.0)).min(1.0)
}

/// The preview of `file` whole in the middle of `slot`, asked for once on screen; whether it is here.
pub(crate) fn thumbnail(p: &Pane, c: &ConversationsUi, ui: &mut Ui, file: &str, slot: Rect, acts: &mut Vec<Action>) -> bool {
    let Some(picture) = picture(p, file) else { return false };
    let visible = ui.is_rect_visible(slot);
    ask(p, c, &picture, file, visible, acts);
    let State::Ready(image) = state(p, &picture) else { return false };
    if visible {
        image.framed(ui, Rect::from_center_size(slot.center(), within(image.size(), slot)), 3.0);
    }
    true
}

/// Whether the engine was asked for `picture` already.
fn asked(p: &Pane, picture: &Picture) -> bool {
    match p.view.service {
        Service::Webex => p.s.webex_chats.preview_asked(picture),
        Service::Teams | Service::Talk => p.s.talk_chats.preview_asked(picture),
    }
}

/// The preview asked of the engine when it is on screen, the chat settled, and nothing has it
/// yet: not shown, not being decoded, not asked, not answered.
fn ask(p: &Pane, c: &ConversationsUi, picture: &Picture, file: &str, visible: bool, acts: &mut Vec<Action>) {
    let Picture::Shared { room, .. } = picture else { return };
    // What was shared, in the messages' place: there is no list to settle.
    let settled = c.reading.chat_view.as_ref().is_some_and(|v| v.chat == *room) || c.shared.alone;
    if !visible || !settled || p.pics.image(picture).is_some() || p.pics.decoding(picture) || asked(p, picture) {
        return;
    }
    acts.extend(p.view.service.act("preview", json!({ "file": file })));
}
