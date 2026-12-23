// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is said in the box's place where the user can't write: a space of Webex's whose moderators alone
//! do, one that is read-only, or one that Webex doesn't let be read. What its box held is kept, for when
//! they can again.

use egui::{RichText, Ui};
use quatrelle_engine::Session;
use quatrelle_engine::model::pim::webex::MayWrite;

use super::super::view::{ChatView, Service};
use super::at_foot;
use crate::theme::Tokens;

/// Why there is no box in the open conversation, where that is said in its place.
pub(super) fn why(s: &Session, view: &ChatView) -> Option<&'static str> {
    match view.service {
        // Talk's bar says it, over the messages; every conversation of Teams has its box.
        Service::Teams | Service::Talk => None,
        Service::Webex => match s.webex_chats.may_write {
            MayWrite::Yes => None,
            MayWrite::Moderators => Some(tl!("Only moderators write here")),
            MayWrite::ReadOnly => Some(tl!("This conversation is read-only")),
            MayWrite::Unreadable => Some(tl!("Webex doesn't let this space be read here")),
        },
    }
}

/// `why`, at the foot of the pane drawn at `place` (`Reading::place`), where the box would be.
pub(super) fn line(ui: &mut Ui, t: &Tokens, place: &str, why: &str) {
    let frame = egui::Frame::new().stroke(egui::Stroke::new(1.0, t.border)).corner_radius(6).inner_margin(egui::Margin::symmetric(10, 9));
    at_foot(place, t).show(ui, |ui| {
        frame.show(ui, |ui| {
            ui.vertical_centered(|ui| ui.add(egui::Label::new(RichText::new(why).size(13.0).color(t.dim)).wrap()));
        });
    });
}
