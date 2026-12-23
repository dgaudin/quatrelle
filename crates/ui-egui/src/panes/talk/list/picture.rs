// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What stands at the start of a conversation's row: its avatar once there is one here, asked for as
//! the row comes on screen (`talk.avatar`), else the drawing of its kind: the people of a group, the
//! initials of the other person. Asked for once: the engine says when it wants it again.

use egui::{Painter, Pos2, Rect, Ui, vec2};
use quatrelle_engine::Session;
use quatrelle_engine::model::pim::teams::ChatRow;
use serde_json::json;

use crate::Action;
use crate::icons::{self, Icon};
use crate::panes::conversations::{RowPicture, picture_of};
use crate::theme::{self, Tokens};
use crate::widgets;

/// Its radius: it is drawn round.
const RADIUS: f32 = 18.0;

/// The picture of conversation `r`, its middle at `at`.
pub(super) fn picture(s: &Session, ui: &Ui, p: &Painter, t: &Tokens, r: &ChatRow, at: Pos2, acts: &mut Vec<Action>) {
    if s.talk_wants_avatar(&r.id) {
        acts.push(Action::Run("talk.avatar", json!({"chat": r.id})));
    }
    match picture_of(r) {
        RowPicture::Group | RowPicture::Meeting => {
            p.circle_filled(at, RADIUS, t.accent_soft);
            icons::paint(p, icons::centered(Rect::from_center_size(at, vec2(20.0, 20.0)), 20.0), Icon::People, t.accent);
        }
        RowPicture::Person { initials, .. } | RowPicture::Initials(initials) => {
            widgets::avatar(ui, at, RADIUS, &initials, theme::avatar_color(&r.id, t.dark))
        }
    }
}
