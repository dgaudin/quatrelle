// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A conversation begun with people the directory gave (`talk.startWith`): with one of them, the
//! conversation of two (opened at once, and the text sent there, when it is listed); with several,
//! or a group, one made for them. Online only, one at a time, and never asked twice on its own: a
//! lost answer may have made it. Its first message is kept until it is answered: it goes with the
//! conversation, or waits in its box when no one could be added.
//!
//! What is hostile here: the answer. A conversation that isn't the one asked for (its token, its
//! kind, the other person) is never opened, and those said not to be in it are among those asked.

use quatrelle_model::pim::talk::{Left, NewRoom, NotStarted, StartedRoom, TalkPick, TalkSource, valid_token};

use super::super::*;

/// The refusal of `talk.startWith` while the server can't be reached.
pub const TALK_NEEDS_NETWORK: &str = "Talk can't be reached: a conversation is created online";
/// Its refusal of more than one person where the server makes no groups.
pub const TALK_ONLY_ONE: &str = "This server only lets you write to one person at a time";

/// How its refusal of a first message past the server's limit begins.
pub const TALK_TOO_LONG: &str = "a message is at most";

/// The refusal of a second conversation while one is being made.
const BEING_CREATED: &str = "a conversation is already being created";

/// The first message of a conversation being made, kept until the answer.
pub(in super::super) struct First {
    room: NewRoom,
    local: String,
    text: String,
}

/// Where the making of a conversation stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TalkStarting {
    /// Asked of `account`, `ask` its number.
    Waiting {
        ask: u64,
        account: String,
    },
    Failed {
        why: NotStarted,
    },
}

/// A conversation just made or found, now open, for the window once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TalkStarted {
    /// Its row id.
    pub chat: String,
    /// Those who aren't in it, and why.
    pub left: Vec<(TalkPick, Left)>,
    /// The first message goes; else it waits in the conversation's box.
    pub sent: bool,
}

/// What `talk.startWith` gave back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TalkBegun {
    /// A conversation of two there already, open, the message sent to it.
    Chat {
        chat: String,
        local: String,
    },
    Asked {
        ask: u64,
    },
}

impl Session {
    /// A conversation with `people` (as the directory gave them) on `account`'s server, named
    /// `name` (may be empty), begun with `text`.
    pub(crate) fn talk_start_with(&mut self, account: &str, people: &[(TalkSource, String)], name: &str, text: &str) -> Result<TalkBegun, CmdError> {
        self.talk_group_account(account)?;
        let mut room = NewRoom { people: self.talk_picked(account, people)?, name: name.trim().to_string() };
        room.check().map_err(|e| CmdError::Params(e.into()))?;
        if text.trim().is_empty() {
            return Err(CmdError::Params("`text` is empty".into()));
        }
        let longest = self.talk_longest(account);
        if text.chars().count() > longest {
            return Err(CmdError::Params(format!("{TALK_TOO_LONG} {longest} characters")));
        }
        if matches!(self.talk_chats.groups.starting, Some(TalkStarting::Waiting { .. })) {
            return Err(CmdError::Disabled(BEING_CREATED.into()));
        }
        match room.one_to_one().map(|p| p.id.clone()) {
            Some(person) => {
                if let Some(chat) = self.talk_two_with(account, &person) {
                    return self.talk_start_listed(chat, text);
                }
                // The conversation of two is named by the server.
                room.name.clear();
            }
            None if !self.talk_makes_groups(account) => return Err(CmdError::Disabled(TALK_ONLY_ONE.into())),
            None => {}
        }
        if self.talk_offline(account) {
            return Err(CmdError::Disabled(TALK_NEEDS_NETWORK.into()));
        }
        let ask = self.fresh_id();
        let local = format!("talk-{}", self.fresh_id());
        let (account, text) = (account.to_string(), text.to_string());
        let g = &mut self.talk_chats.groups;
        g.started = None;
        g.starting = Some(TalkStarting::Waiting { ask, account: account.clone() });
        g.first = Some(First { room: room.clone(), local: local.clone(), text: text.clone() });
        self.push_job(Job::Talk { job: talk::Job::StartRoom { account, ask, room, local, text } });
        Ok(TalkBegun::Asked { ask })
    }

    /// The listed conversation of two with `person` (their id on `account`'s server): its row id.
    /// Not one of another server: whoever it names there isn't this server's `person`.
    pub(in super::super) fn talk_two_with(&self, account: &str, person: &str) -> Option<String> {
        let two = |r: &&ChatRow| r.kind == ChatKind::OneOnOne && !r.federated && r.source.as_deref() == Some(account);
        let rows = self.talk_chats.rows.iter().filter(two);
        rows.filter(|r| r.person.as_deref() == Some(person)).map(|r| r.id.clone()).next()
    }

    /// The conversation of two there already: open, and `text` (checked) sent to it. Read-only,
    /// nothing changes.
    fn talk_start_listed(&mut self, chat: String, text: &str) -> Result<TalkBegun, CmdError> {
        if self.talk_chats.room(&chat).is_none_or(|r| r.read_only) {
            return Err(CmdError::Disabled("this conversation is read-only".into()));
        }
        self.talk_show(Some(chat.clone()));
        let local = self.talk_send_text(text, text, None)?;
        let g = &mut self.talk_chats.groups;
        g.starting = None;
        g.started = Some(TalkStarted { chat: chat.clone(), left: Vec::new(), sent: true });
        Ok(TalkBegun::Chat { chat, local })
    }

    /// The conversation just made, once: the window leaves the pane for it.
    pub fn take_talk_started(&mut self) -> Option<TalkStarted> {
        self.talk_chats.groups.started.take()
    }

    /// [`talk::Event::RoomStarted`]: for the conversation waited for only. Made, it is listed
    /// (until the worker's list says it) and open; its first message goes, or waits in its box when
    /// no one could be added. Else nothing was sent, and the window keeps what was typed.
    pub(in super::super) fn talk_room_started(&mut self, account: &str, ask: u64, result: Result<StartedRoom, NotStarted>) {
        let g = &mut self.talk_chats.groups;
        if !matches!(&g.starting, Some(TalkStarting::Waiting { ask: k, account: a }) if *k == ask && a == account) {
            return;
        }
        let first = g.first.take();
        // An answer that isn't what was asked for: something may have been made all the same.
        let made = result.and_then(|r| {
            let first = first.ok_or(NotStarted::MayExist)?;
            if asked_for(&first.room, &r.room) { Ok((first, r)) } else { Err(NotStarted::MayExist) }
        });
        let (first, StartedRoom { room, left, sent }) = match made {
            Ok(made) => made,
            Err(why) => {
                g.starting = Some(TalkStarting::Failed { why });
                return;
            }
        };
        let row = talk::row_id(account, &room.token);
        let two = first.room.one_to_one().map(|p| p.id.clone());
        let named = if two.is_some() { first.room.people.first().map(|p| p.name.clone()).unwrap_or_default() } else { first.room.shown_name() };
        let name = Some(bounded_name(&room.name)).filter(|n| !n.is_empty()).unwrap_or(named);
        let status = room.status.clone().filter(|_| two.is_some()).map(bounded_status);
        let last_activity = if room.last_activity > 0 { room.last_activity } else { self.clock.now };
        let t = &mut self.talk_chats;
        if let Some(a) = t.accounts.get_mut(account) {
            // Listed meanwhile, the list's word stands.
            a.rooms.entry(room.token.clone()).or_insert(TalkRoom { name, status, last_activity, peer: two, ..room });
        }
        t.remake_rows();
        if sent {
            t.keep_shown(&first.local, &first.text);
        }
        t.groups.starting = None;
        t.groups.started = Some(TalkStarted { chat: row.clone(), left: left_of(&first.room.people, left), sent });
        self.talk_show(Some(row.clone()));
        if !sent {
            self.talk_chats.prepared = Some((row, first.text));
        }
    }
}

/// Whether `made`, the server's answer, is the conversation `asked` for: with that person alone, or
/// a group's (one an e-mail address was added to is public).
fn asked_for(asked: &NewRoom, made: &TalkRoom) -> bool {
    let kind = match asked.one_to_one() {
        Some(p) => made.kind == ChatKind::OneOnOne && made.peer.as_ref().is_none_or(|peer| *peer == p.id),
        None => matches!(made.kind, ChatKind::Group | ChatKind::Public),
    };
    kind && !made.federated && valid_token(&made.token)
}

/// Those of `asked` the server left out, each once and as the directory gave them, and why.
pub(in super::super) fn left_of(asked: &[TalkPick], said: Vec<(TalkPick, Left)>) -> Vec<(TalkPick, Left)> {
    asked.iter().filter_map(|p| said.iter().find(|(q, _)| q.is(p.source, &p.id)).map(|(_, why)| (p.clone(), *why))).collect()
}
