// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A conversation's picture, round, wherever it is shown: its avatar once there is one here (an
//! image the server gave, decoded off the window's thread; or an emoji, drawn as the text's are, on
//! the theme's own ground), else the drawing of its kind: the people of a group, the initials of the
//! other person. The list asks for the avatars of the rows on screen; this only draws.

use egui::{Align2, Painter, Pos2, Rect, Ui, vec2};
use quatrelle_engine::Session;
use quatrelle_engine::model::pim::talk::AvatarLook;
use quatrelle_engine::model::pim::teams::ChatRow;

use crate::icons::{self, Icon};
use crate::panes::conversations::{RowPicture, TeamsPictures, picture_of};
use crate::theme::{self, Tokens};
use crate::widgets;

/// The picture of conversation `r`, its middle and its radius as `at` says.
pub(crate) fn picture(s: &Session, pics: &TeamsPictures, ui: &Ui, p: &Painter, t: &Tokens, r: &ChatRow, (at, radius): (Pos2, f32)) {
    match s.talk_chats.avatar(&r.id) {
        Some(AvatarLook::Image { hash }) => {
            if let Some(image) = pics.avatar(hash) {
                // Under one with see-through parts, the ground the drawings have.
                p.circle_filled(at, radius - 0.5, t.accent_soft);
                return image.round(ui, at, radius);
            }
        }
        // One this window would draw as a letter keeps the drawing of the kind.
        Some(AvatarLook::Emoji { emoji }) if crate::look::emoji::wants(emoji) => {
            p.circle_filled(at, radius, t.accent_soft);
            p.text(at, Align2::CENTER_CENTER, emoji, theme::regular(radius * 1.1), t.text);
            return;
        }
        _ => {}
    }
    match picture_of(r) {
        RowPicture::Group | RowPicture::Meeting => {
            p.circle_filled(at, radius, t.accent_soft);
            let side = radius * 10.0 / 9.0;
            icons::paint(p, icons::centered(Rect::from_center_size(at, vec2(side, side)), side), Icon::People, t.accent);
        }
        RowPicture::Person { initials, .. } | RowPicture::Initials(initials) => {
            widgets::avatar(ui, at, radius, &initials, theme::avatar_color(&r.id, t.dark))
        }
    }
}
