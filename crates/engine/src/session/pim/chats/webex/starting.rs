// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A new one-to-one conversation: who the directory finds, and its first message, which makes it. One at
//! a time, and online only: a message to a conversation that isn't there can't wait in the outbox.
//!
//! An agent's search ([`Session::run_for_agent`]) has a place of its own: whoever it finds can be written
//! to, and the window's box, which waits for the user's, never shows it.
//!
//! What is hostile here: the directory's answer (checked and bounded in `apply.rs`, at most [`KEPT`]
//! people remembered), and the params: a person is one the directory gave or whose conversation is
//! listed, an address is whole ([`webex_address_ok`]), and nobody writes to themself.

use quatrelle_mime::Typed;
use quatrelle_model::pim::teams::{ChatKind, NotCreated, Person as Found};
use quatrelle_model::pim::webex::{DirectTo, app_address, webex_address_ok};

use super::super::Created;
use super::super::TALK_SEARCH_AGAIN;
use super::super::teams::NOT_A_MEMBER;
use super::*;

/// The refusal of `webex.startWith` while Webex can't be reached, which the window says in its own words.
pub const WEBEX_NEEDS_NETWORK: &str = "Webex can't be reached: a conversation is created online";
/// The most people remembered from the directory's answers, the oldest out.
const KEPT: usize = 500;
/// How long an agent's search is waited for before another is taken, in seconds.
const AGENT_WAITS: i64 = 60;

/// Who the directory found for the query last asked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WebexFound {
    pub ask: u64,
    pub query: String,
    pub people: Vec<Found>,
    /// The directory couldn't be asked.
    pub failed: bool,
    /// The answer is waited for.
    pub waiting: bool,
}

/// Where the first message of a new conversation stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WebexStarting {
    Waiting { local: String },
    Failed { why: NotCreated },
}

/// What `starting.rs` keeps beside what the window shows.
#[derive(Default)]
pub(super) struct Starts {
    /// Whom the directory gave, the newest last.
    known: VecDeque<Found>,
    /// An agent's search not answered: its ask, and when it was asked.
    agents: Option<(u64, i64)>,
}

impl Starts {
    /// Whether `ask` is the agent's search waited for: it no longer is.
    pub(super) fn agent_answered(&mut self, ask: u64) -> bool {
        self.agents.take_if(|(waited, _)| *waited == ask).is_some()
    }

    /// The directory gave these people.
    pub(super) fn remember(&mut self, people: &[Found]) {
        for p in people {
            self.known.retain(|k| k.id != p.id);
            if self.known.len() >= KEPT {
                self.known.pop_front();
            }
            self.known.push_back(p.clone());
        }
    }

    pub(super) fn known(&self, id: &str) -> Option<&Found> {
        self.known.iter().find(|p| p.id == id)
    }

    /// Someone the directory gave with this address.
    pub(super) fn at(&self, address: &str) -> Option<&Found> {
        self.known.iter().rev().find(|p| p.address.eq_ignore_ascii_case(address))
    }
}

impl Session {
    /// `query` looked up in the organisation's directory: the ask's number (0: emptied, nothing asked).
    /// The same query still waited for isn't asked again.
    pub(crate) fn webex_search_people(&mut self, query: &str) -> Result<u64, CmdError> {
        let (agents, now) = (self.talk_chats.groups.by_agent, self.clock.now);
        let c = &mut self.webex_chats;
        let waited = c.found.as_ref().filter(|f| f.waiting);
        if agents {
            let busy = c.starts.agents.is_some_and(|(_, since)| (0..AGENT_WAITS).contains(&now.saturating_sub(since)));
            if query.is_empty() {
                return Ok(0);
            }
            // The worker answers the last search only: the user's isn't taken from them.
            if busy || waited.is_some() {
                return Err(CmdError::Disabled("a search is under way: try again once it is answered".into()));
            }
        } else if query.is_empty() {
            c.found = None;
            return Ok(0);
        } else if let Some(f) = waited.filter(|f| f.query == query) {
            return Ok(f.ask);
        }
        let ask = self.fresh_id();
        let c = &mut self.webex_chats;
        if agents {
            c.starts.agents = Some((ask, now));
        } else {
            c.found = Some(WebexFound { ask, query: query.to_string(), waiting: true, ..WebexFound::default() });
        }
        self.push_job(Job::WebexChat { job: webex::Job::People { ask, query: query.to_string() } });
        Ok(ask)
    }

    /// The listed conversation with `to`, which can be written to: by their id, or by the address its
    /// link gives.
    pub(super) fn webex_direct_with(&self, to: &DirectTo) -> Option<&ChatRow> {
        let c = &self.webex_chats;
        let (id, address) = match to {
            DirectTo::Person(id) => (Some(id.as_str()), c.starts.known(id).map(|p| p.address.as_str())),
            DirectTo::Address(a) => (c.starts.at(a).map(|p| p.id.as_str()), Some(a.as_str())),
        };
        let theirs = |r: &&ChatRow| match (r.person.as_deref(), id) {
            // Known both, they alone say who it is: an address may have been someone else's before.
            (Some(person), Some(id)) => person == id,
            _ => {
                let linked = || r.link.as_deref().and_then(app_address);
                address.is_some_and(|a| !a.is_empty() && linked().is_some_and(|l| l.eq_ignore_ascii_case(a)))
            }
        };
        c.rows.iter().filter(|r| r.kind == ChatKind::OneOnOne && !r.left && !r.unreadable).find(theirs)
    }

    /// Whether `to` is the user.
    pub(super) fn webex_to_oneself(&self, to: &DirectTo) -> bool {
        let me = &self.prefs.webex_chat.me;
        match to {
            DirectTo::Person(id) => *id == me.id,
            DirectTo::Address(a) => a.eq_ignore_ascii_case(&me.address),
        }
    }

    /// `typed` written to `to`: in the conversation there is with them, opened, else in one made with it.
    pub(crate) fn webex_start_with(&mut self, to: DirectTo, typed: &Typed) -> Result<Created, CmdError> {
        if self.webex_to_oneself(&to) {
            return Err(CmdError::Params("this is your own address: write to someone else".into()));
        }
        if !typed.mentions.is_empty() {
            return Err(CmdError::Params(NOT_A_MEMBER.into()));
        }
        let text = writing::text_of(typed)?;
        if text.body.blocks.is_empty() {
            return Err(CmdError::Params("there's nothing to send".into()));
        }
        if matches!(self.webex_chats.starting, Some(WebexStarting::Waiting { .. })) {
            return Err(CmdError::Disabled("a conversation is already being created".into()));
        }
        if let Some(chat) = self.webex_direct_with(&to).map(|r| r.id.clone()) {
            // Handed over first: refused, nothing changes and the box keeps what was typed.
            let locals = self.webex_send(NewSend { chat: chat.clone(), typed: typed.clone(), ..NewSend::default() })?;
            self.webex_chats.starting = None;
            if self.webex_chats.open.as_deref() != Some(chat.as_str()) {
                self.webex_show(Some(chat.clone()));
            }
            return Ok(Created::Chat { chat, local: locals.into_iter().next().unwrap_or_default() });
        }
        match &to {
            DirectTo::Person(id) if self.webex_chats.starts.known(id).is_none() => return Err(CmdError::Params(TALK_SEARCH_AGAIN.into())),
            DirectTo::Address(a) if !webex_address_ok(a) => return Err(CmdError::Params("that isn't a whole address".into())),
            _ => {}
        }
        if self.webex_chats.status == Status::Offline {
            return Err(CmdError::Disabled(WEBEX_NEEDS_NETWORK.into()));
        }
        let n = self.fresh_id();
        let local = self.webex_local(n);
        self.webex_chats.starting = Some(WebexStarting::Waiting { local: local.clone() });
        self.push_job(Job::WebexChat { job: webex::Job::StartDirect { local: local.clone(), to, text } });
        Ok(Created::Creating { local })
    }

    /// The conversation just made, once, for the window to show.
    pub fn take_webex_started(&mut self) -> Option<String> {
        self.webex_chats.reading.started.take()
    }
}
