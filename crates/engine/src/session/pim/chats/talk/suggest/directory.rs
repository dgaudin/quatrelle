// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The server's directory, searched for whom to write to or to add to a conversation
//! (`talk.people`): what the last search found, for the window's "To:", and the entries remembered
//! of each account, as only someone the directory gave can be written to or added.
//!
//! What is hostile here: the directory's answer (each entry checked again, those that can't be
//! added left out, at most [`FOUND_MAX`] of an answer and [`KNOWN_MAX`] remembered of an account),
//! and an answer to an earlier search or of another account, which is dropped.

use quatrelle_model::pim::talk::{NOT_YET, TalkPick};

use super::super::*;
use super::{TalkStarted, TalkStarting};

/// The most entries remembered of an account's directory, the oldest out.
pub const TALK_KNOWN_MAX: usize = 500;

/// What the directory found for the search last asked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TalkFoundPeople {
    pub account: String,
    pub ask: u64,
    pub query: String,
    /// The conversation someone is to be added to (its row id); none: one to be made.
    pub chat: Option<String>,
    pub people: Vec<TalkPick>,
    /// The directory couldn't be asked.
    pub failed: bool,
    /// The answer is waited for.
    pub waiting: bool,
}

/// What Talk keeps of who is written to and who is in its conversations.
#[derive(Default)]
pub struct Groups {
    /// The last search of the directory; none once it is emptied.
    pub found: Option<TalkFoundPeople>,
    /// A conversation being made, or why the last one wasn't; none otherwise.
    pub starting: Option<TalkStarting>,
    /// How the conversation just made went, until the window takes it.
    pub(in super::super) started: Option<TalkStarted>,
    /// The people of the conversation last asked for (`talk.members`).
    pub members: Option<TalkMembers>,
    /// The entries the directory gave, by account, the newest last.
    pub(in super::super) known: HashMap<String, VecDeque<TalkPick>>,
}

impl Groups {
    /// `account`'s worker stopped: what was asked of it isn't waited for, what it gave is
    /// forgotten.
    pub(in super::super) fn forget(&mut self, account: &str) {
        self.known.remove(account);
    }
}

impl Session {
    /// Why nobody can be looked for, written to or added now, for a command to say.
    pub(crate) fn talk_groups_unavailable(&self) -> Option<&'static str> {
        self.talk_unavailable().or(Some(NOT_YET))
    }

    /// The accounts a conversation can be begun with, in the order of the accounts: their ids.
    pub fn talk_writers(&self) -> Vec<&str> {
        self.accounts.iter().map(|a| a.config.id.as_str()).filter(|id| self.talk_chats.runs_for(id)).collect()
    }

    /// Whether `account`'s server lets a group's conversation be made; else one person at a time.
    pub fn talk_makes_groups(&self, account: &str) -> bool {
        self.nextcloud.accounts.get(account).and_then(|n| n.caps.as_ref()).is_none_or(|c| c.create_groups)
    }

    /// `query` looked for in `account`'s directory, those in `chat` (a row id) left out; an empty
    /// one forgets what was found. Whether it was asked: not again while the same one waits.
    pub(crate) fn talk_search_people(&mut self, _account: &str, _query: &str, _chat: Option<&str>) -> Result<bool, CmdError> {
        Err(CmdError::Disabled(NOT_YET.into()))
    }

    /// [`talk::Event::FoundPeople`].
    pub(in super::super) fn talk_directory_said(&mut self, _account: &str, _ask: u64, _people: Vec<TalkPick>, _failed: bool) {}
}
