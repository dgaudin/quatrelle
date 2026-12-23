// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The threads the user follows, in the conversations of every account whose server has threads: read
//! by each worker, one list of them all here. "Followed" is what the server lists, and nothing else.
//!
//! What is hostile here: the lists are the servers', bounded again; one of a conversation that isn't
//! listed can't be opened, so it isn't shown.

use std::collections::BTreeMap;

use quatrelle_model::pim::talk::FOLLOWED_MAX;
use quatrelle_model::pim::teams::{ThreadSummary, listed_threads};

use super::*;

/// The threads the user follows, in all the conversations.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TalkFollowed {
    /// The list shows them in place of the conversations.
    pub shown: bool,
    /// Each with its conversation's row id, the most recently active first.
    pub list: Vec<(String, ThreadSummary)>,
    /// Some account has more than are kept.
    pub more: bool,
    /// The accounts whose answer is waited for.
    pub waiting: HashSet<String>,
    /// Why an account's couldn't be read; what it said before stays.
    pub error: Option<String>,
    /// What each account last said: whether it has more, and why it couldn't be read.
    said: BTreeMap<String, (bool, Option<String>)>,
}

impl TalkFollowed {
    pub(in crate::session::pim::chats::talk) fn forget_account(&mut self, account: &str) {
        self.waiting.remove(account);
        self.said.remove(account);
        self.list.retain(|(row, _)| talk::split_row_id(row).is_some_and(|(a, _)| a != account));
        self.sum_up();
    }

    pub(in crate::session::pim::chats::talk) fn forget_room(&mut self, row: &str) {
        self.list.retain(|(r, _)| r != row);
    }

    /// Thread `root` of conversation `row` is gone.
    pub(super) fn forget_thread(&mut self, row: &str, root: &str) {
        self.list.retain(|(r, t)| r != row || t.root != root);
    }

    /// The threads of conversation `row` as its worker now says them: those followed say the same.
    pub(super) fn say_again(&mut self, row: &str, threads: &[ThreadSummary]) {
        for (_, t) in self.list.iter_mut().filter(|(r, _)| r == row) {
            if let Some(said) = threads.iter().find(|x| x.root == t.root) {
                *t = ThreadSummary { followed: true, ..said.clone() };
            }
        }
        self.sort();
    }

    fn sort(&mut self) {
        self.list.sort_by(|(a, x), (b, y)| (y.last_at, a, &x.root).cmp(&(x.last_at, b, &y.root)));
    }

    fn sum_up(&mut self) {
        self.more = self.said.values().any(|(more, _)| *more);
        self.error = self.said.values().find_map(|(_, why)| why.clone());
    }
}

impl Session {
    /// The threads followed read again, of each account whose server has them, and shown in place of
    /// the conversations, or no longer (`show`); whether they were asked for: not of an account that
    /// hasn't answered yet, nor when they are put away.
    pub(crate) fn talk_ask_followed(&mut self, show: Option<bool>) -> Result<bool, CmdError> {
        if let Some(why) = self.talk_threads_unavailable() {
            return Err(CmdError::Disabled(why.into()));
        }
        let t = &mut self.talk_chats;
        if let Some(show) = show {
            t.followed.shown = show;
        }
        if show == Some(false) {
            return Ok(false);
        }
        let mut accounts: Vec<String> = t.running.keys().filter(|a| t.threads_on(a) && !t.followed.waiting.contains(*a)).cloned().collect();
        accounts.sort();
        t.followed.waiting.extend(accounts.iter().cloned());
        let asked = !accounts.is_empty();
        for account in accounts {
            self.push_job(Job::Talk { job: talk::Job::Followed { account } });
        }
        Ok(asked)
    }

    /// [`talk::Event::Followed`]: those of `account`, each with its conversation's token, in place of
    /// the ones it had said; those stay when they couldn't be read.
    pub(in crate::session::pim::chats::talk) fn talk_followed_said(
        &mut self,
        account: &str,
        threads: Vec<(String, ThreadSummary)>,
        more: bool,
        error: Option<String>,
    ) {
        let t = &mut self.talk_chats;
        t.followed.waiting.remove(account);
        if !t.threads_on(account) {
            return;
        }
        let error = error.map(|why| bounded_name(&why));
        if error.is_none() {
            let mut by_room: BTreeMap<String, Vec<ThreadSummary>> = BTreeMap::new();
            for (token, thread) in threads.into_iter().take(FOLLOWED_MAX) {
                let row = talk::row_id(account, &token);
                if t.room(&row).is_some() && message_number(&thread.root).is_ok() {
                    by_room.entry(row).or_default().push(ThreadSummary { followed: true, ..thread });
                }
            }
            t.followed.list.retain(|(row, _)| talk::split_row_id(row).is_some_and(|(a, _)| a != account));
            for (row, threads) in by_room {
                t.followed.list.extend(listed_threads(threads, FOLLOWED_MAX).into_iter().map(|x| (row.clone(), x)));
            }
            t.followed.sort();
        }
        let more = if error.is_none() { more } else { t.followed.said.get(account).is_some_and(|(more, _)| *more) };
        t.followed.said.insert(account.to_string(), (more, error));
        t.followed.sum_up();
    }
}
