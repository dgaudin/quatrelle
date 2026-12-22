// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Who is there: the presence of the people of Talk's conversations, as the worker reports it. A
//! one-to-one room carries the other person's status (its dot on the row, a line in the bar); the
//! open room has its participants listed with theirs. Nothing here is ever asked of the server
//! by the engine: the worker reads it (the list of rooms, the open room's participants once a
//! minute).
//!
//! What is hostile here: every status and name came from a server. A message is put on one line
//! and cut ([`talk::STATUS_TEXT`]), an icon is cut ([`talk::STATUS_ICON`]) and holds no control
//! or invisible character, a time before 1970 is "never", the participants kept are at most
//! [`talk::MAX_PEOPLE`], and only a user of this server keeps a status: a guest never has a dot, and
//! a status the server gives a group isn't kept.

use quatrelle_model::pim::talk::{MAX_NAME, MAX_PEOPLE, STATUS_ICON, STATUS_TEXT, TalkPerson, TalkStatus};
use quatrelle_model::pim::teams::{Sender, is_invisible, short_line};

use super::settings::same_people;
use super::*;

/// A status as it's kept: the message on one line and cut, the icon cut and plain, the time a
/// real one (none is 0).
pub fn bounded_status(s: TalkStatus) -> TalkStatus {
    TalkStatus {
        kind: s.kind,
        icon: s.icon.chars().filter(|c| !c.is_control() && !c.is_whitespace() && !is_invisible(*c)).take(STATUS_ICON).collect(),
        message: short_line(&s.message, STATUS_TEXT),
        clear_at: s.clear_at.max(0),
    }
}

/// A participant as it's kept: the name on one line and cut, and a status only for a user of this
/// server (a guest, a user of another server or a bot never has one).
fn bounded_person(p: TalkPerson) -> TalkPerson {
    let status = match &p.who {
        Sender::User { .. } => p.status.map(bounded_status),
        _ => None,
    };
    let who = match p.who {
        Sender::User { id, name, identity_type, tenant_id } => Sender::User { id, name: bounded_name(&name), identity_type, tenant_id },
        Sender::App { id, name } => Sender::App { id, name: bounded_name(&name) },
        Sender::Guest { id, name } => Sender::Guest { id, name: bounded_name(&name) },
        Sender::Federated { id, name, server } => {
            Sender::Federated { id, name: bounded_name(&name), server: server.chars().take(MAX_NAME).collect() }
        }
        other @ (Sender::Deleted | Sender::Nobody) => other,
    };
    TalkPerson { who, status }
}

impl TalkChats {
    /// The other person's status of a one-to-one room (by its row id); none for any other room,
    /// and for a person whose status isn't known.
    pub fn status_of(&self, row: &str) -> Option<&TalkStatus> {
        self.room(row).filter(|r| r.kind == ChatKind::OneOnOne).and_then(|r| r.status.as_ref())
    }

    /// The open room's participants, as the server last said (none until it has).
    pub fn people_of_open(&self) -> &[TalkPerson] {
        match (&self.people, &self.open) {
            (Some((row, people)), Some(open)) if row == open => people,
            _ => &[],
        }
    }
}

impl Session {
    /// The participants of the open room, with their status: kept for the open room only, at most
    /// [`MAX_PEOPLE`]. In a one-to-one room the other person's status is the room's (the one who
    /// isn't the user, by the id the server gave), and the rows are made again.
    pub(super) fn talk_people(&mut self, account: &str, room: &str, people: Vec<TalkPerson>, count: u32) {
        let row = talk::row_id(account, room);
        if self.talk_chats.open.as_deref() != Some(row.as_str()) {
            return;
        }
        let people: Vec<TalkPerson> = people.into_iter().take(MAX_PEOPLE).map(bounded_person).collect();
        // The id the server gave for the user, never the login (it may differ): until it is told,
        // nobody can be told from the user.
        let me = self.talk_chats.user_ids.get(account).cloned().unwrap_or_default();
        let t = &mut self.talk_chats;
        let one_to_one = t.accounts.get(account).and_then(|a| a.rooms.get(room)).is_some_and(|r| r.kind == ChatKind::OneOnOne);
        if one_to_one
            && !me.is_empty()
            && let Some(other) = people.iter().find(|p| matches!(&p.who, Sender::User { id, .. } if *id != me))
            && let Some(r) = t.accounts.get_mut(account).and_then(|a| a.rooms.get_mut(room))
        {
            r.status.clone_from(&other.status);
            t.remake_rows();
        }
        let count = count.max(u32::try_from(people.len()).unwrap_or(u32::MAX));
        let moved = t.people.as_ref().is_some_and(|(_, before)| t.people_count != count || !same_people(before, &people));
        t.people_count = count;
        t.people = Some((row.clone(), people));
        if moved {
            self.talk_people_moved(&row);
        }
    }
}
