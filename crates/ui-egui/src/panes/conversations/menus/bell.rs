// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The bell in the open conversation's header, Talk's and Teams' alike: it shows how the
//! conversation tells of its messages (struck through when it says nothing), and opens what the
//! menu's Notifications holds. Nothing where the service can't change it.

use egui::{Ui, vec2};
use quatrelle_engine::model::pim::teams::{ChatRow, NotifyLevel, NotifyOf};
use quatrelle_engine::{ChatActionId as A, ChatService, Session};
use serde_json::Value;

use super::{local_notifications_items, mark, notifications_items};
use crate::icons::{self, Icon};
use crate::theme::Tokens;
use crate::{Action, widgets};

/// What a level left at the default stands for, as File › Options › Notifications has it.
fn default_words(of: NotifyOf) -> &'static str {
    match of {
        NotifyOf::All => tl!("All messages"),
        NotifyOf::Direct => tl!("Direct messages and mentions"),
        NotifyOf::None => tl!("Nothing"),
    }
}

/// Whether the conversation announces nothing.
fn is_silent(s: &Session, service: ChatService, row: &ChatRow, level: NotifyLevel) -> bool {
    let own = s.prefs.chat_notify(service);
    row.muted || !own.show || level == NotifyLevel::Never || (level == NotifyLevel::Default && own.of == NotifyOf::None)
}

/// The bell of `row`, the open conversation of `service`.
pub(crate) fn bell(ui: &mut Ui, s: &Session, t: &Tokens, service: ChatService, row: &ChatRow, acts: &mut Vec<Action>) {
    let list = s.chat_actions(service, Some(&row.id));
    let Some(a) = list.iter().find(|a| a.id == A::Notifications && a.possible) else { return };
    let level = a.params.get("level").and_then(Value::as_str).and_then(NotifyLevel::from_code).unwrap_or_default();
    let silent = is_silent(s, service, row, level);
    let own = s.prefs.chat_notify(service);
    let words = match level {
        _ if !own.show => tl!("Off in File › Options › Notifications"),
        _ if row.muted && level != NotifyLevel::Never => tl!("Muted"),
        NotifyLevel::Default => default_words(own.of),
        _ => tl!(level.label()),
    };
    let said = tf!("Notifications: {level}", level = words);
    let (rect, resp) = ui.allocate_exact_size(vec2(28.0, 26.0), egui::Sense::click());
    widgets::named(ui, &resp, &said, true, None);
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(rect, 6.0, t.hover);
    }
    let icon = if silent { Icon::ReminderOff } else { Icon::Reminder };
    icons::paint(ui.painter(), icons::centered(rect, 18.0), icon, if silent { t.dim } else { t.text });
    let resp = mark(service, resp.on_hover_text(said), a);
    egui::Popup::menu(&resp).show(|ui| {
        if a.local {
            let mute = list.iter().find(|c| matches!(c.id, A::Mute | A::Unmute) && c.possible);
            local_notifications_items(ui, service, &row.id, a, mute, acts);
        } else {
            let calls = list.iter().find(|c| c.id == A::Calls && c.possible);
            notifications_items(ui, service, &row.id, a, calls, acts);
        }
    });
}
