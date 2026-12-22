// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The server's directory, searched for whom to write to or to add to a conversation
//! (`talk.people`): what the last search found, for the window's "To:", and the entries remembered
//! of each account, as only someone the directory gave can be written to or added.
//!
//! What is hostile here: the directory's answer (each entry checked again, those that can't be
//! added and the user left out, at most [`FOUND_MAX`] of an answer and [`TALK_KNOWN_MAX`] remembered
//! of an account), a name that is someone else's (both then say their id, in what is shown beside
//! the name), and an answer to an earlier search or of another account, which is dropped.

use quatrelle_model::pim::talk::{FOUND_MAX, MAX_PICKS, NotStarted, TalkPick, TalkSource, pick_of};
use quatrelle_model::pim::teams::{PEOPLE_QUERY_CHARS, short_line};

use super::super::settings::Changing;
use super::super::*;
use super::starting::First;
use super::{TalkStarted, TalkStarting};

/// The most entries remembered of an account's directory, the oldest out.
pub const TALK_KNOWN_MAX: usize = 500;
/// The most characters shown beside a name, its id first when another has the same name.
const DETAIL_CHARS: usize = 100;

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
    pub(crate) known: HashMap<String, VecDeque<TalkPick>>,
    /// The first message of the conversation being made, and with whom.
    pub(in super::super) first: Option<First>,
    /// What is asked of the people of conversations, and not answered.
    pub(in super::super) changing: Changing,
}

/// A name as two are compared: whatever its capitals.
fn folded(name: &str) -> String {
    name.to_lowercase()
}

impl Groups {
    /// `account`'s worker stopped: what was asked of it isn't waited for, what it gave is
    /// forgotten. A conversation it was making may be there.
    pub(in super::super) fn forget(&mut self, account: &str) {
        self.known.remove(account);
        self.found.take_if(|f| f.account == account);
        if matches!(&self.starting, Some(TalkStarting::Waiting { account: a, .. }) if a == account) {
            self.starting = Some(TalkStarting::Failed { why: NotStarted::MayExist });
            self.first = None;
        }
        let of = |chat: &str| talk::split_row_id(chat).is_some_and(|(a, _)| a == account);
        self.started.take_if(|s| of(&s.chat));
        self.members.take_if(|m| of(&m.chat));
        self.changing.forget(account);
    }

    /// `people`, `account`'s directory's answer, as they are kept and shown: each usable and once,
    /// not the user (`me`), and with its id beside its name when another entry, of this answer or
    /// of an earlier one, has that name. Remembered: they can be written to and added.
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
        let names: Vec<(TalkSource, String, String)> = kept.iter().chain(known.iter()).map(|p| (p.source, p.id.clone(), folded(&p.name))).collect();
        for p in &mut kept {
            let name = folded(&p.name);
            if names.iter().any(|(source, id, n)| *n == name && !p.is(*source, id)) {
                let detail = if p.detail.is_empty() || p.detail == p.id { p.id.clone() } else { format!("{} · {}", p.id, p.detail) };
                p.detail = short_line(&detail, DETAIL_CHARS);
            }
        }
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

    /// [`talk::Event::FoundPeople`]: the answer to the search waited for only.
    pub(in super::super) fn talk_directory_said(&mut self, account: &str, ask: u64, people: Vec<TalkPick>, failed: bool) {
        let me = self.talk_user(account).unwrap_or_default().to_string();
        let g = &mut self.talk_chats.groups;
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
            picked.push(
                found
                    .or_else(|| self.talk_peer(account, *source, id))
                    .ok_or_else(|| CmdError::Params("a person the directory didn't give".into()))?,
            );
        }
        Ok(picked)
    }

    /// `account`'s server can't be reached, as its worker last said.
    pub(in super::super) fn talk_offline(&self, account: &str) -> bool {
        self.talk_chats.accounts.get(account).is_some_and(|a| a.status == Status::Offline)
    }
}
