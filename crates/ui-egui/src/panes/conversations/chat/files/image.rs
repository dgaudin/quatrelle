// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The image of a file shared in Teams, drawn as Talk's and Webex's are (`previews.rs`): in its card's place,
//! or above it when the card has something to say. It is asked of the engine without a click
//! (`teams.picture`), for a message on screen in a chat that is settled, when the file is an image of the
//! user's own organisation's drives (`Session::teams_shows_image`; the engine and the worker look
//! again). Its place is held while it comes; one that can't be had or shown leaves the card alone, without
//! a word.

use egui::{Rect, Ui};
use quatrelle_engine::model::pim::teams::{Attachment, ChatMessage, Picture, SharedPreview};

use super::super::previews::{self, Did, Over};
use super::super::{ConversationsUi, Pane, Service, picture_params};
use crate::Action;

/// The image `a`, a file of message `m`, has, if any.
fn picture(p: &Pane, m: &ChatMessage, a: &Attachment) -> Option<Picture> {
    let Attachment::File { id, .. } = a else { return None };
    let shown = p.view.service == Service::Teams && p.s.teams_shows_image(a);
    shown.then(|| Picture::File { chat: m.chat.clone(), message: m.id.clone(), attachment: id.clone() })
}

/// The image of `a` in its card's place, and what was done with it; none: its card is to be drawn.
pub(super) fn alone(
    p: &Pane,
    c: &ConversationsUi,
    ui: &mut Ui,
    m: &ChatMessage,
    a: &Attachment,
    over: &Over,
    acts: &mut Vec<Action>,
) -> Option<Option<Did>> {
    let picture = picture(p, m, a)?;
    let (rect, did) = previews::laid(p, ui, &picture, SharedPreview::default(), over)?;
    ask(p, c, ui, m, &picture, rect, acts);
    Some(did)
}

/// The image of `a` above its card, when it has one. Whether it was clicked.
pub(super) fn above(p: &Pane, c: &ConversationsUi, ui: &mut Ui, m: &ChatMessage, a: &Attachment, acts: &mut Vec<Action>) -> bool {
    let Some(picture) = picture(p, m, a) else { return false };
    let Some((rect, clicked)) = previews::plain(p, ui, &picture, SharedPreview::default()) else { return false };
    ask(p, c, ui, m, &picture, rect, acts);
    clicked
}

/// `picture`, whose place is `rect`, asked for once on screen, unless it is here, or on its way.
fn ask(p: &Pane, c: &ConversationsUi, ui: &Ui, m: &ChatMessage, picture: &Picture, rect: Rect, acts: &mut Vec<Action>) {
    // Not at the chat's first frame: it isn't scrolled to its newest yet.
    let settled = c.reading.chat_view.as_ref().is_some_and(|v| v.chat == m.chat);
    let here = p.pics.image(picture).is_some() || p.pics.decoding(picture) || p.s.teams.is_asked(picture);
    if settled && !here && ui.is_rect_visible(rect) {
        acts.extend(p.view.service.act("picture", picture_params(picture)));
    }
}
