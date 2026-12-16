// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Teams' entries: what Teams has now (a new conversation, the open chat's link copied and opened
//! in Teams, a call, the filter: all or unread); the settings of the menu come with their own
//! work. Teams never has a description, a link by mail, a call to join, its history cleared nor
//! a chat deleted (an administrator's). The open chat's link and members are the only ones known:
//! another chat's link, call and Teams are not offered.
//!
//! The list as filtered: the hidden left out (alone under "Hidden"), and those whose messages
//! Graph refuses unless the user shows them (File › Options › Teams).

use quatrelle_model::ical::teams_call_link;
use serde_json::json;

use super::*;

use ActionGroup as G;
use ChatActionId as A;

impl Session {
    /// Teams' entries for `chat` (a chat's id), in the order of the menu.
    pub(super) fn teams_actions(&self, chat: Option<&str>) -> Vec<ChatAction> {
        let ready = self.prefs.teams.on && self.prefs.teams.signed_in;
        let aimed = chat.filter(|c| ready && self.teams.has_chat(c));
        let open = aimed.filter(|c| self.teams.open.as_deref() == Some(*c));
        let link = open.and_then(|_| self.teams.teams_link());
        let me = self.prefs.teams.object_id.as_str();
        let calls = open.is_some() && self.teams.callable(me).is_some_and(|a| teams_call_link(&a, false).is_some());

        let copy = match (aimed, link) {
            (Some(c), Some(l)) => json!({"chat": c, "link": l}),
            _ => json!({}),
        };
        vec![
            ChatAction::new(A::NewChat, None, json!({}), G::New, ready),
            ChatAction::new(A::CopyLink, None, copy, G::Share, link.is_some()),
            ChatAction::new(A::Call, Some("teams.call"), json!({}), G::Call, calls),
            ChatAction::new(A::OpenInTeams, Some("teams.openInTeams"), json!({}), G::Share, link.is_some()),
            ChatAction::new(A::Filter, Some("teams.filter"), json!({"filter": self.teams.filter.code()}), G::View, ready),
        ]
    }

    /// The rows the list shows: the filter chosen ([`TeamsState::filter`]), favourites first, then
    /// by activity; a hidden chat only under "Hidden", and one whose messages Graph refuses only
    /// when `show_unreadable`.
    pub fn teams_listed(&self, show_unreadable: bool) -> Vec<&ChatRow> {
        let filter = self.teams.filter;
        self.teams
            .rows
            .iter()
            .filter(|r| (show_unreadable || !r.unreadable) && (filter == ChatFilter::Hidden || !r.hidden) && shows(filter, r))
            .collect()
    }
}
