// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The settings of a conversation its moderators change, as the engine keeps them ([`Rulings`]):
//! which it has and can be changed from here ([`Session::talk_rules`]: one rule for the window, the
//! command and what an agent is asked), one changed (`talk.configure`), and why one wasn't.
//!
//! A change is asked now or never, as leaving is: nothing waits for the network, nothing is shown
//! done before the server's answer, whose conversation takes the place of ours. One change at a
//! time for a conversation.
//!
//! What is hostile here: the rights the server announces are hints, its refusal stands. A password is
//! a [`Secret`](quatrelle_model::job::Secret): it goes with its job, and nothing here keeps, shows
//! or writes it.

use quatrelle_model::pim::talk::{NOT_YET, RoomRule, RuleError, RuleKey, Rules, rules_of};

use super::*;

/// A conversation's settings can be changed: said once they can.
const WRITTEN: bool = false;

/// What the engine keeps of the settings asked to be changed.
#[derive(Debug, Default)]
pub(in super::super) struct Rulings {
    /// The change on its way for a conversation (a row id): its ask and its setting.
    going: HashMap<String, (u64, RuleKey)>,
    /// The last one refused, until another is asked.
    refused: HashMap<String, (RuleKey, RuleError)>,
}

impl Rulings {
    pub(in super::super) fn forget_account(&mut self, account: &str) {
        let others = |row: &str| talk::split_row_id(row).is_some_and(|(a, _)| a != account);
        self.going.retain(|row, _| others(row));
        self.refused.retain(|row, _| others(row));
    }

    pub(in super::super) fn forget_room(&mut self, row: &str) {
        self.going.remove(row);
        self.refused.remove(row);
    }
}

impl Session {
    /// Whether settings can be changed from here at all: their window then has its place in the
    /// menus.
    pub(in crate::session::pim::chats) fn talk_has_settings(&self) -> bool {
        WRITTEN
    }

    /// Which settings conversation `chat` (a row id) has, and which the user can change; none for one
    /// that isn't listed.
    pub fn talk_rules(&self, chat: &str) -> Rules {
        if !WRITTEN {
            return Rules::default();
        }
        let Ok((account, _, room)) = self.talk_aimed(chat) else { return Rules::default() };
        self.talk_caps(&account).map(|caps| rules_of(&room, caps)).unwrap_or_default()
    }

    /// The setting of `chat` being changed.
    pub fn talk_rule_going(&self, chat: &str) -> Option<RuleKey> {
        self.talk_chats.rulings.going.get(chat).map(|(_, key)| *key)
    }

    /// The setting of `chat` that wasn't changed the last time, and why.
    pub fn talk_rule_refused(&self, chat: &str) -> Option<(RuleKey, &RuleError)> {
        self.talk_chats.rulings.refused.get(chat).map(|(key, why)| (*key, why))
    }

    /// `rule` asked for `chat` (a listed conversation's row id); its ask.
    pub(crate) fn talk_set_rule(&mut self, chat: &str, _rule: RoomRule) -> Result<u64, CmdError> {
        self.talk_aimed(chat)?;
        Err(CmdError::Disabled(NOT_YET.into()))
    }

    /// [`talk::Event::RuleDone`].
    pub(in super::super) fn talk_rule_done(&mut self, account: &str, room: &str, ask: u64, _result: Result<Box<TalkRoom>, RuleError>) {
        let row = talk::row_id(account, room);
        if self.talk_chats.rulings.going.get(&row).is_some_and(|(a, _)| *a == ask) {
            self.talk_chats.rulings.going.remove(&row);
        }
    }
}
