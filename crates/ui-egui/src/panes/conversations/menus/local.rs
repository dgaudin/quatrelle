// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What Quatrelle keeps of a Teams conversation on this computer only (a favourite, its
//! notifications, a mute, the archive), as the menu, the ribbon and the list say it. Teams, its
//! application and the user's other devices never see these settings, so the menu puts them under
//! a heading of their own, with a text on hover that says so; the notifications' submenu, the
//! archived view and the star carry Quatrelle's name; and the first time one is made a note in the
//! list says it stays on this computer, until "Got it" is clicked (a preference, so it never comes
//! back, even after a restart). No text here says or lets anyone think that Teams, its
//! application or other people are told: they aren't.
//!
//! What is hostile here: nothing of what is drawn comes from a server (the names of the
//! conversations are drawn elsewhere, on one line); a mute is for a time counted from the engine's
//! clock, and the engine checks it again.

use egui::{Response, RichText, Ui};
use quatrelle_engine::model::dates;
use quatrelle_engine::model::pim::teams::{ChatFilter, NotifyLevel};
use quatrelle_engine::{ChatAction, ChatActionId, ChatService, Session};
use serde_json::{Value, json};

use super::{icon_of, pick_of};
use crate::theme::Tokens;
use crate::{Action, widgets};

/// The heading over the entries only Quatrelle keeps.
pub(crate) const HEADING: &str = "Only in Quatrelle";
/// What an entry under it says on hover.
pub(crate) const HOVER: &str = "Teams doesn't know this setting: it only holds in Quatrelle, on this computer.";
/// The same for Webex.
const WEBEX_HOVER: &str = "Webex doesn't know this setting: it only holds in Quatrelle, on this computer.";
/// The note shown in the list when the first one is made.
pub(crate) const NOTE: &str = "This setting stays on this computer: the Teams app and your other devices don't see it.";
const GOT_IT: &str = "Got it";
const NOTIFICATIONS: &str = "Quatrelle's notifications";
const ARCHIVED_VIEW: &str = "Archived in Quatrelle";
const FAVORITES_VIEW: &str = "Favorites in Quatrelle";
/// What the star on a row says on hover.
pub(crate) const STAR: &str = "Favorite in Quatrelle";
const MUTE_HOUR: &str = "For 1 hour";
const MUTE_DAY: &str = "For 8 hours";
const MUTE_MORNING: &str = "Until tomorrow at 8:00";

/// Every text of this section, for the tests that read them and the catalogs' check.
#[cfg(test)]
pub(crate) fn local_texts() -> Vec<&'static str> {
    vec![HEADING, HOVER, WEBEX_HOVER, NOTE, GOT_IT, NOTIFICATIONS, ARCHIVED_VIEW, FAVORITES_VIEW, STAR, MUTE_HOUR, MUTE_DAY, MUTE_MORNING]
}

/// The English label of an entry as the menu and the ribbon show it: Quatrelle's own notifications
/// are not the service's.
pub(crate) fn label_of(a: &ChatAction) -> &'static str {
    if a.local && a.id == ChatActionId::Notifications { NOTIFICATIONS } else { a.id.label() }
}

/// The English name of a list's view for `service`: Teams' favourites and archive are Quatrelle's, as
/// Webex's favourites are.
pub(crate) fn filter_label(service: ChatService, f: ChatFilter) -> &'static str {
    match (service, f) {
        (ChatService::Teams, ChatFilter::Archived) => ARCHIVED_VIEW,
        (ChatService::Teams | ChatService::Webex, ChatFilter::Favorites) => FAVORITES_VIEW,
        _ => f.label(),
    }
}

/// What says that an entry of `service`'s only holds here. Talk's server keeps its settings itself.
fn hover_of(service: ChatService) -> &'static str {
    match service {
        ChatService::Webex => WEBEX_HOVER,
        ChatService::Teams | ChatService::Talk => HOVER,
    }
}

/// `r` with the hover text that says the entry of `service`'s only holds here, when it does.
pub(crate) fn mark(service: ChatService, r: Response, a: &ChatAction) -> Response {
    if a.local { r.on_hover_text(tl!(hover_of(service))) } else { r }
}

/// The entries kept here, under their heading: a line, the heading, then each entry. Notifications
/// hold the mute. Nothing to show draws nothing.
pub(crate) fn local_section(ui: &mut Ui, service: ChatService, chat: &str, actions: &[ChatAction], acts: &mut Vec<Action>) {
    if actions.is_empty() {
        return;
    }
    ui.separator();
    ui.label(RichText::new(tl!(HEADING)).small().weak()).on_hover_text(tl!(hover_of(service)));
    let mute = actions.iter().find(|a| matches!(a.id, ChatActionId::Mute | ChatActionId::Unmute));
    for a in actions {
        match a.id {
            ChatActionId::Mute | ChatActionId::Unmute => {}
            ChatActionId::Notifications => {
                let r = ui.menu_button((widgets::menu_icon(Some(icon_of(a.id))), tl!(label_of(a))), |ui| {
                    notifications_items(ui, service, chat, a, mute, acts)
                });
                mark(service, r.response, a);
            }
            _ => {
                let r = ui.button((widgets::menu_icon(Some(icon_of(a.id))), tl!(a.id.label())));
                if mark(service, r, a).clicked() {
                    acts.push(pick_of(service, chat, a, a.params.clone()));
                    ui.close();
                }
            }
        }
    }
}

/// Quatrelle's notifications: the levels (the one kept marked), then the mute: its times, or
/// Unmute while one is on.
pub(crate) fn notifications_items(ui: &mut Ui, service: ChatService, chat: &str, a: &ChatAction, mute: Option<&ChatAction>, acts: &mut Vec<Action>) {
    let current = a.params.get("level").and_then(Value::as_str).and_then(NotifyLevel::from_code);
    for level in [NotifyLevel::Default, NotifyLevel::All, NotifyLevel::Mentions, NotifyLevel::Never] {
        let item = egui::Button::new((widgets::menu_icon(None), tl!(level.label()))).selected(current == Some(level));
        if ui.add(item).clicked() {
            acts.push(pick_of(service, chat, a, json!({"chat": chat, "level": level.code()})));
            ui.close();
        }
    }
    let Some(m) = mute else { return };
    ui.separator();
    if m.id == ChatActionId::Unmute {
        if ui.button((widgets::menu_icon(Some(icon_of(m.id))), tl!(m.id.label()))).clicked() {
            acts.push(pick_of(service, chat, m, m.params.clone()));
            ui.close();
        }
        return;
    }
    ui.menu_button((widgets::menu_icon(Some(icon_of(m.id))), tl!(m.id.label())), |ui| {
        for (label, code) in [(MUTE_HOUR, "1h"), (MUTE_DAY, "8h"), (MUTE_MORNING, "tomorrow")] {
            if ui.button((widgets::menu_icon(None), tl!(label))).clicked() {
                acts.push(pick_of(service, chat, m, json!({"chat": chat, "for": code})));
                ui.close();
            }
        }
    });
}

/// The params a pick runs with: a mute's `for` (an hour, eight hours, tomorrow at 8:00) becomes
/// the time it ends, counted from the clock now. Any other pick keeps its params; an unknown
/// `for` runs nothing.
pub(crate) fn resolved(s: &Session, id: ChatActionId, params: Value) -> Option<Value> {
    let Some(code) = params.get("for").and_then(Value::as_str).filter(|_| id == ChatActionId::Mute) else { return Some(params) };
    let now = s.clock.now;
    let until = match code {
        "1h" => now.saturating_add(3_600),
        "8h" => now.saturating_add(28_800),
        "tomorrow" => {
            let day = dates::today(&s.clock).saturating_add(1);
            s.clock.utc(day.saturating_mul(86_400).saturating_add(8 * 3_600))
        }
        _ => return None,
    };
    Some(json!({"chat": params.get("chat").cloned().unwrap_or_default(), "until": until}))
}

/// The note, above the rows, from the first setting made until "Got it" is clicked.
pub(crate) fn first_local_note(ui: &mut Ui, s: &Session, t: &Tokens, acts: &mut Vec<Action>) {
    if s.prefs.teams_local_noted || s.teams.local.values().all(|c| c.is_plain()) {
        return;
    }
    egui::Frame::new().fill(t.accent_soft).corner_radius(6).inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
        ui.add(egui::Label::new(RichText::new(tl!(NOTE)).color(t.text).size(12.5)).wrap());
        if ui.button(tl!(GOT_IT)).clicked() {
            acts.push(Action::Run("teams.localNoted", json!({})));
        }
    });
    ui.add_space(4.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is kept here is said not to be known of the service whose menu it is in.
    #[test]
    fn what_is_kept_here_names_its_service() {
        assert!(hover_of(ChatService::Webex).starts_with("Webex doesn't know") && !hover_of(ChatService::Webex).contains("Teams"));
        assert!(hover_of(ChatService::Teams).starts_with("Teams doesn't know"));
    }
}
