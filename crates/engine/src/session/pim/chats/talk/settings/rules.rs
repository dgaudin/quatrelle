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

use quatrelle_model::pim::talk::{RoomRule, RuleError, RuleKey, RuleState, Rules, TALK_AWAY, rules_of};

use super::*;

/// A setting the conversation doesn't have, or that its server can't change.
const NO_SUCH: &str = "this conversation has no such setting, or this Nextcloud server's Talk can't change it";
/// Another change of the conversation waits for the server.
const ONE_AT_A_TIME: &str = "a change of this conversation's settings is already on its way";

/// What the engine keeps of the settings asked to be changed.
#[derive(Debug, Default)]
pub(in super::super) struct Rulings {
    /// The change on its way for a conversation (a row id): its ask and its setting.
    going: HashMap<String, (u64, RuleKey)>,
    /// The last one refused, until another is asked.
    refused: HashMap<String, (RuleKey, RuleError)>,
    /// The conversation whose settings the window shows, on the screen: a refusal is said there.
    window: Option<String>,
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
        true
    }

    /// The conversation whose settings the window shows now, on the screen; none when it shows none.
    /// Called at each wake. What was said there of the last change goes with it: from then on it is
    /// said as a notice.
    pub fn talk_rules_window(&mut self, chat: Option<&str>) {
        let r = &mut self.talk_chats.rulings;
        if r.window.as_deref() == chat {
            return;
        }
        if let Some(before) = r.window.take() {
            r.refused.remove(&before);
        }
        r.window = chat.map(str::to_string);
    }

    /// Which settings conversation `chat` (a row id) has, and which the user can change; none for one
    /// that isn't listed.
    pub fn talk_rules(&self, chat: &str) -> Rules {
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

    /// `rule` asked for `chat` (a listed conversation's row id); its ask. Refused here when the
    /// conversation or its server can't take it, without the network, and while another change of the
    /// same conversation is on its way: nothing waits.
    pub(crate) fn talk_set_rule(&mut self, chat: &str, rule: RoomRule) -> Result<u64, CmdError> {
        let (account, token, _) = self.talk_aimed(chat)?;
        let (rules, key) = (self.talk_rules(chat), rule.key());
        if rules.of(key) == RuleState::Absent {
            return Err(CmdError::Disabled(NO_SUCH.into()));
        }
        rules.check(&rule, self.clock.now).map_err(|why| {
            let said = why.said().to_string();
            match why {
                RuleError::Time | RuleError::PasswordNeeded | RuleError::Refused { .. } => CmdError::Params(said),
                _ => CmdError::Disabled(said),
            }
        })?;
        if self.talk_offline(&account) {
            return Err(CmdError::Failed(TALK_AWAY.into()));
        }
        let row = talk::row_id(&account, &token);
        if self.talk_chats.rulings.going.contains_key(&row) {
            return Err(CmdError::Disabled(ONE_AT_A_TIME.into()));
        }
        let ask = self.fresh_id();
        let r = &mut self.talk_chats.rulings;
        r.refused.remove(&row);
        r.going.insert(row, (ask, key));
        self.push_job(Job::Talk { job: talk::Job::Rule { account, room: token, ask, rule } });
        Ok(ask)
    }

    /// [`talk::Event::RuleDone`]: of the change on its way only. The conversation given back takes
    /// the place of ours; a refusal is said in the window that shows it, else as a notice.
    pub(in super::super) fn talk_rule_done(&mut self, account: &str, room: &str, ask: u64, result: Result<Box<TalkRoom>, RuleError>) {
        let row = talk::row_id(account, room);
        let r = &mut self.talk_chats.rulings;
        if r.going.get(&row).is_none_or(|(a, _)| *a != ask) {
            return;
        }
        let Some((_, key)) = r.going.remove(&row) else { return };
        match result {
            Ok(given) => self.talk_room_given(account, room, *given),
            Err(RuleError::Gone) => self.talk_gone_said(account, room),
            Err(why) if r.window.as_ref() == Some(&row) => {
                r.refused.insert(row, (key, why));
            }
            Err(RuleError::Offline) => self.notice(TALK_AWAY, true),
            Err(_) => self.talk_refused(&row),
        }
    }

    /// `given`, room `token` as the server just said it, in place of ours, if it is listed.
    fn talk_room_given(&mut self, account: &str, token: &str, given: TalkRoom) {
        let t = &mut self.talk_chats;
        let Some(ours) = t.accounts.get_mut(account).and_then(|a| a.rooms.get_mut(token)).filter(|_| given.token == token) else { return };
        // Read alone, a room doesn't say the other person's status: the list's stays.
        *ours = TalkRoom { name: bounded_name(&given.name), status: ours.status.take(), ..given };
        t.remake_rows();
    }
}
