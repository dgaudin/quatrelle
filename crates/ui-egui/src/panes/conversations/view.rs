// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the chat screen reads of a service: [`ChatView`]. The list, the open chat's messages and
//! the box to write in are drawn from this view and ask for their changes by the service's own
//! commands ([`Service::cmd`]), so that Teams and, later, Talk use the same screen. What only
//! one service has (Graph's members, photos, presence, teams and channels, meetings, the
//! sign-in, the search, a new conversation from the address book) keeps reading that service's
//! state, behind the matching [`Abilities`] flag or `service == Service::Teams`.

use std::collections::VecDeque;

use quatrelle_engine::Session;
use quatrelle_engine::model::pim::teams::{ChatMessage, ChatRow, Outgoing, Status};
use serde_json::Value;

use crate::Action;

/// The service a chat is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Service {
    Teams,
    // Used by Talk, task 7.
    #[allow(dead_code)]
    Talk,
}

/// The commands the screen asks of Teams, by verb: `Action::Run` takes names that live for the
/// whole run.
const TEAMS_COMMANDS: &[&str] = &[
    "teams.send",
    "teams.edit",
    "teams.delete",
    "teams.react",
    "teams.older",
    "teams.open",
    "teams.picture",
    "teams.openFile",
    "teams.discard",
    "teams.retry",
];

impl Service {
    /// The id of this service's command for `verb` ("send" is "teams.send" or "talk.send").
    pub(crate) fn cmd(self, verb: &str) -> String {
        let prefix = match self {
            Service::Teams => "teams",
            Service::Talk => "talk",
        };
        format!("{prefix}.{verb}")
    }

    /// The action asking this service's command for `verb`, when the screen knows it for the
    /// service (nothing otherwise: an unknown verb is never run).
    pub(crate) fn act(self, verb: &str, params: Value) -> Option<Action> {
        let id = self.cmd(verb);
        let name = TEAMS_COMMANDS.iter().copied().find(|c| *c == id).filter(|_| self == Service::Teams)?;
        Some(Action::Run(name, params))
    }
}

/// What a service lets the screen offer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Abilities {
    pub react: bool,
    pub edit: bool,
    pub delete: bool,
    pub mention: bool,
    pub attach: bool,
    pub new_chat: bool,
    pub presence: bool,
    pub search: bool,
    pub pictures: bool,
    pub open_in_web: bool,
    pub meetings: bool,
}

impl Abilities {
    /// What Teams offers: all of it.
    pub(crate) const TEAMS: Abilities = Abilities {
        react: true,
        edit: true,
        delete: true,
        mention: true,
        attach: true,
        new_chat: true,
        presence: true,
        search: true,
        pictures: true,
        open_in_web: true,
        meetings: true,
    };
}

/// A service's chats as the screen reads them.
pub(crate) struct ChatView<'a> {
    pub service: Service,
    pub status: &'a Status,
    /// The rows of the list, already filtered and in the order they are shown.
    pub rows: Vec<&'a ChatRow>,
    pub open: Option<&'a str>,
    pub window: &'a VecDeque<ChatMessage>,
    pub newer_left_out: bool,
    pub outgoing: &'a [Outgoing],
    pub read_only: bool,
    pub can: Abilities,
}

impl<'a> ChatView<'a> {
    /// Teams' chats, as the screen has always read them.
    pub(crate) fn of_teams(s: &'a Session) -> ChatView<'a> {
        ChatView {
            service: Service::Teams,
            status: &s.teams.status,
            rows: s.teams.listed(s.prefs.teams.show_unreadable).collect(),
            open: s.teams.open.as_deref(),
            window: &s.teams.window,
            newer_left_out: s.teams.newer_left_out,
            outgoing: &s.teams.outgoing,
            read_only: false,
            can: Abilities::TEAMS,
        }
    }

    /// The same view with other rows (the search's hits).
    pub(crate) fn with_rows(mut self, rows: Vec<&'a ChatRow>) -> ChatView<'a> {
        self.rows = rows;
        self
    }
}

#[cfg(test)]
mod tests {
    use quatrelle_engine::model::pim::teams::ChatKind;

    use super::*;

    #[test]
    fn a_service_names_its_commands() {
        assert_eq!(Service::Teams.cmd("send"), "teams.send");
        assert_eq!(Service::Talk.cmd("markRead"), "talk.markRead");
    }

    #[test]
    fn the_teams_view_is_what_teams_had() {
        let mut s = Session::open(None, quatrelle_engine::model::dates::Clock::new(1_791_979_200, 0));
        s.prefs.teams.on = true;
        s.prefs.teams.signed_in = true;
        s.teams.status = Status::UpToDate;
        let (kind, at) = (ChatKind::Group, Some(1_791_979_200));
        let row = ChatRow {
            id: "19:a".into(),
            name: "Chat".into(),
            kind,
            last_line: String::new(),
            last_external: false,
            at,
            unread: 1,
            hidden: false,
            left: false,
            unreadable: false,
            external: false,
            members: 3,
            person: None,
            call: false,
            federated: false,
            source: None,
        };
        s.teams.rows.push(row);
        let v = ChatView::of_teams(&s);
        assert_eq!(v.service, Service::Teams);
        assert!(v.can.react && v.can.edit && v.can.delete && v.can.mention && v.can.new_chat);
        assert_eq!(v.rows.len(), s.teams.listed(s.prefs.teams.show_unreadable).count());
        assert!(!v.read_only);
    }

    #[test]
    fn the_screen_runs_teams_commands_by_their_names() {
        assert!(matches!(Service::Teams.act("react", Value::Null), Some(Action::Run("teams.react", _))));
        assert!(Service::Teams.act("nothing", Value::Null).is_none());
        assert!(Service::Talk.act("send", Value::Null).is_none());
    }
}
