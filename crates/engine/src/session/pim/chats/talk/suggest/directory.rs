// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The server's directory, searched for whom to write to or to add to a conversation
//! (`talk.people`): what the last search found, for the window's "To:", and the entries remembered
//! of each account, as only someone the directory gave can be written to or added.
//!
//! An agent's search (`Session::run_for_agent`) has a place of its own: it gives the agent people to
//! name, and never takes the place of what the user's "To:" waits for.
//!
//! What is hostile here: the directory's answer (each entry checked again, those that can't be
//! added and the user left out, at most [`FOUND_MAX`] of an answer and [`TALK_KNOWN_MAX`] remembered
//! of an account), and an answer to an earlier search or of another account, which is dropped. A
//! name may be someone else's, or read like it: the window always shows the id beside it.

use quatrelle_model::pim::talk::{FOUND_MAX, MAX_PICKS, NotStarted, TalkPick, TalkSource, pick_of};
use quatrelle_model::pim::teams::PEOPLE_QUERY_CHARS;

use super::super::settings::Changing;
use super::super::*;
use super::starting::First;
use super::{TalkStarted, TalkStarting};

/// The most entries remembered of an account's directory, the oldest out.
pub const TALK_KNOWN_MAX: usize = 500;
/// What is said of someone the account's directory didn't give, or whom it is no longer known to
/// have given: they are searched for again.
pub const TALK_SEARCH_AGAIN: &str = "a person the directory didn't give";
/// How long an agent's search is waited for before another is taken, in seconds.
const AGENT_WAITS: i64 = 60;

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
    /// The conversation whose people the window shows now ([`Session::talk_people_window`]).
    pub(in super::super) window: Option<String>,
    /// The entries the directory gave, by account, the newest last.
    pub(crate) known: HashMap<String, VecDeque<TalkPick>>,
    /// The server and the user `known` is of, by account.
    known_of: HashMap<String, (String, String)>,
    /// The command running is an agent's ([`Session::run_for_agent`]).
    pub(crate) by_agent: bool,
    pub(in super::super) agents: ForAgents,
    /// The first message of the conversation being made, and with whom.
    pub(in super::super) first: Option<First>,
    /// What is asked of the people of conversations, and not answered.
    pub(in super::super) changing: Changing,
}

/// What agents asked, beside what the window shows.
#[derive(Default)]
pub(in super::super) struct ForAgents {
    /// The search not answered: its ask, its account and when it was asked (the clock's seconds).
    finding: Option<(u64, String, i64)>,
    /// The people of the conversation an agent last asked for.
    pub(in super::super) members: Option<TalkMembers>,
}

impl Groups {
    /// How many people the conversation `chat` has, from a list of them read whole.
    pub(in super::super) fn how_many(&self, chat: &str) -> Option<usize> {
        let lists = [&self.members, &self.agents.members];
        lists.into_iter().flatten().find(|m| m.chat == chat && !m.cut && !m.people.is_empty()).map(|m| m.people.len())
    }

    /// `account`'s worker starts for `user` of the server `base`: whom another server gave, or the
    /// same to another user, isn't who this one gives. The same again, those picked from it stay
    /// good (a connection lost and found, an app password made again).
    pub(in super::super) fn begins(&mut self, account: &str, base: &str, user: &str) {
        self.forget(account);
        let now = (base.to_string(), user.to_string());
        if self.known_of.get(account) != Some(&now) {
            self.known.remove(account);
            self.known_of.insert(account.to_string(), now);
        }
    }

    /// `account` is signed out, or left its server: whom it gave is forgotten.
    pub(in super::super) fn left(&mut self, account: &str) {
        self.forget(account);
        self.known.remove(account);
        self.known_of.remove(account);
    }

    /// `account`'s worker stopped: what was asked of it isn't waited for. A conversation it was
    /// making may be there.
    pub(in super::super) fn forget(&mut self, account: &str) {
        self.found.take_if(|f| f.account == account);
        self.agents.finding.take_if(|(_, a, _)| a == account);
        if matches!(&self.starting, Some(TalkStarting::Waiting { account: a, .. }) if a == account) {
            self.starting = Some(TalkStarting::Failed { why: NotStarted::MayExist });
            self.first = None;
        }
        let of = |chat: &str| talk::split_row_id(chat).is_some_and(|(a, _)| a == account);
        self.started.take_if(|s| of(&s.chat));
        self.members.take_if(|m| of(&m.chat));
        self.agents.members.take_if(|m| of(&m.chat));
        self.changing.forget(account);
    }

    /// `people`, `account`'s directory's answer, as they are kept and shown: each usable and once,
    /// not the user (`me`). Remembered: they can be written to and added.
    fn take(&mut self, account: &str, me: &str, people: Vec<TalkPick>) -> Vec<TalkPick> {
        let mut kept: Vec<TalkPick> = Vec::new();
        for p in people {
            let Some(p) = pick_of(p.source, &p.id, &p.name, &p.detail) else { continue };
            let user = p.source == TalkSource::User && !me.is_empty() && p.id.eq_ignore_ascii_case(me);
            if !user && !kept.iter().any(|k| k.is(p.source, &p.id)) {
                kept.push(p);
            }
            if kept.len() >= FOUND_MAX {
                break;
            }
        }
        let known = self.known.entry(account.to_string()).or_default();
        for p in &kept {
            known.retain(|k| !k.is(p.source, &p.id));
            known.push_back(p.clone());
        }
        let extra = known.len().saturating_sub(TALK_KNOWN_MAX);
        known.drain(..extra);
        kept
    }
}

impl Session {
    /// Why nobody can be looked for, written to or added now, for a command to say.
    pub(crate) fn talk_groups_unavailable(&self) -> Option<&'static str> {
        self.talk_unavailable()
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
    pub(crate) fn talk_search_people(&mut self, account: &str, query: &str, chat: Option<&str>) -> Result<bool, CmdError> {
        self.talk_group_account(account)?;
        let query = query.trim();
        if query.chars().count() > PEOPLE_QUERY_CHARS || query.chars().any(char::is_control) {
            return Err(CmdError::Params(format!("a search is at most {PEOPLE_QUERY_CHARS} characters on one line")));
        }
        let room = match chat {
            None => None,
            Some(c) => {
                let (of, token, _) = self.talk_aimed(c)?;
                if of != account {
                    return Err(CmdError::Params("that conversation is on another account's server".into()));
                }
                Some(token)
            }
        };
        if self.talk_chats.groups.by_agent {
            return self.talk_search_for_agent(account, query, room);
        }
        if query.is_empty() {
            self.talk_chats.groups.found = None;
            return Ok(false);
        }
        let same = |f: &TalkFoundPeople| f.waiting && f.account == account && f.query == query && f.chat.as_deref() == chat;
        if self.talk_chats.groups.found.as_ref().is_some_and(same) {
            return Ok(false);
        }
        let ask = self.fresh_id();
        self.talk_chats.groups.found = Some(TalkFoundPeople {
            account: account.to_string(),
            ask,
            query: query.to_string(),
            chat: chat.map(str::to_string),
            waiting: true,
            ..TalkFoundPeople::default()
        });
        self.push_job(Job::Talk { job: talk::Job::Find { account: account.to_string(), ask, query: query.to_string(), room } });
        Ok(true)
    }

    /// An agent's search: what it finds is only remembered, for the agent to name. One at a time,
    /// the window's left as it is.
    fn talk_search_for_agent(&mut self, account: &str, query: &str, room: Option<String>) -> Result<bool, CmdError> {
        if query.is_empty() {
            return Ok(false);
        }
        let now = self.clock.now;
        if self.talk_chats.groups.agents.finding.as_ref().is_some_and(|(_, _, at)| (0..AGENT_WAITS).contains(&now.saturating_sub(*at))) {
            return Err(CmdError::Disabled("a search of the directory is under way: wait for it".into()));
        }
        let ask = self.fresh_id();
        self.talk_chats.groups.agents.finding = Some((ask, account.to_string(), now));
        self.push_job(Job::Talk { job: talk::Job::Find { account: account.to_string(), ask, query: query.to_string(), room } });
        Ok(true)
    }

    /// [`talk::Event::FoundPeople`]: the answer to the search waited for only.
    pub(in super::super) fn talk_directory_said(&mut self, account: &str, ask: u64, people: Vec<TalkPick>, failed: bool) {
        let me = self.talk_user(account).unwrap_or_default().to_string();
        let g = &mut self.talk_chats.groups;
        if g.agents.finding.take_if(|(k, a, _)| *k == ask && a == account).is_some() {
            g.take(account, &me, people);
            return;
        }
        if !g.found.as_ref().is_some_and(|f| f.waiting && f.ask == ask && f.account == account) {
            return;
        }
        let people = g.take(account, &me, people);
        if let Some(f) = g.found.as_mut() {
            (f.people, f.failed, f.waiting) = (people, failed, false);
        }
    }

    /// `account` has a server that chats, its worker running.
    pub(in super::super) fn talk_group_account(&self, account: &str) -> Result<(), CmdError> {
        if self.talk_chats.runs_for(account) { Ok(()) } else { Err(CmdError::Params(format!("`{account}` has no Nextcloud server that chats"))) }
    }

    /// The other person of a conversation of two listed on `account`'s server: known without its
    /// directory, for a group begun from there.
    fn talk_peer(&self, account: &str, source: TalkSource, id: &str) -> Option<TalkPick> {
        let two = |r: &&ChatRow| r.kind == ChatKind::OneOnOne && !r.federated && r.source.as_deref() == Some(account);
        let row = self.talk_chats.rows.iter().filter(two).find(|r| r.person.as_deref() == Some(id))?;
        pick_of(source, id, &row.name, "").filter(|_| source == TalkSource::User)
    }

    /// `people` as `account`'s directory gave them, or as [`Session::talk_peer`] knows them: 1 to
    /// [`MAX_PICKS`], each once, none the user, none neither gave.
    pub(in super::super) fn talk_picked(&self, account: &str, people: &[(TalkSource, String)]) -> Result<Vec<TalkPick>, CmdError> {
        if !(1..=MAX_PICKS).contains(&people.len()) {
            return Err(CmdError::Params(format!("1 to {MAX_PICKS} people at once")));
        }
        let me = self.talk_user(account).unwrap_or_default();
        let known = self.talk_chats.groups.known.get(account);
        let mut picked: Vec<TalkPick> = Vec::with_capacity(people.len());
        for (source, id) in people {
            let user = *source == TalkSource::User && !me.is_empty() && id.eq_ignore_ascii_case(me);
            if user || picked.iter().any(|p| p.is(*source, id)) {
                return Err(CmdError::Params("each person once, and not yourself".into()));
            }
            let found = known.and_then(|k| k.iter().find(|p| p.is(*source, id))).cloned();
            picked.push(found.or_else(|| self.talk_peer(account, *source, id)).ok_or_else(|| CmdError::Params(TALK_SEARCH_AGAIN.into()))?);
        }
        Ok(picked)
    }

    /// `account`'s server can't be reached, as its worker last said.
    pub(in super::super) fn talk_offline(&self, account: &str) -> bool {
        self.talk_chats.accounts.get(account).is_some_and(|a| a.status == Status::Offline)
    }
}
