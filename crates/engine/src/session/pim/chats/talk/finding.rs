// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Searching the conversations on the server: a term asked of each running account's Nextcloud (or
//! of the open room only), the hits it gives page by page, and a click on a hit that opens its
//! conversation at its message. Only the worker talks to the server; the engine hands it jobs and
//! applies what it reports.
//!
//! At most one search is in flight for an account: a search typed while another is in flight waits
//! for its answer (and goes with the newest term), the answer to an old one is dropped. A search
//! changes nothing on the server, so no agent is asked first.
//!
//! What is hostile here: the term (checked before anything is asked), and what the server reports:
//! a page is cut to [`MAX_HITS`], an account keeps [`HITS_KEPT`], each hit is checked again (a
//! plain token, an id above 0, its texts on one line and bounded), a cursor must be a plain word
//! and new (one that comes back, or a page with nothing new, ends the paging), and an answer to
//! a search that is not the current one is dropped. What it protects: a result that can't be
//! opened is never shown as if it could (the click is refused unless the room is listed), and a
//! server that loops can't make the client ask for ever.

use quatrelle_model::pim::talk::{HIT_TEXT, HITS_KEPT, MAX_HITS, SEARCH_MISSING, SEARCH_NO_ANSWER, TalkHit, cursor_ok, term_ok, valid_token};
use quatrelle_model::pim::teams::{Sender, short_line};

use super::*;

/// How long a search in flight is waited for before the account may be asked again, in seconds
/// (a worker that never answered doesn't stop the searches for ever).
const FLIGHT_SECS: i64 = 120;

/// What is searched for, and what each account's server found.
#[derive(Debug, Clone, Default)]
pub struct TalkSearch {
    /// The search's number: what the workers' answers are checked against.
    pub ask: u64,
    /// The term, trimmed.
    pub term: String,
    /// The open room's row id when only that conversation is searched.
    pub here: Option<String>,
    /// One for each running account asked (in order of id).
    pub groups: Vec<TalkSearchGroup>,
}

/// What one account's server found.
#[derive(Debug, Clone, Default)]
pub struct TalkSearchGroup {
    pub account: String,
    /// At most [`HITS_KEPT`], in the order the server gave them.
    pub hits: Vec<TalkHit>,
    /// The server has more pages ([`Session::talk_search_more`] asks for the next).
    pub more: bool,
    /// A page is waited for (or the account's answer to an older search is, first).
    pub busy: bool,
    /// Why the account found nothing: [`SEARCH_MISSING`], or the server's words, on one line.
    pub error: Option<String>,
    /// The cursor of the next page.
    cursor: Option<String>,
    /// The first page waits for the answer to an older search of this account.
    queued: bool,
    /// When the page now waited for (or the wait for the older search) began, by the session's
    /// clock.
    since: i64,
}

impl TalkSearchGroup {
    /// A page of what the server found: kept as far as [`HITS_KEPT`] allows, each hit checked again.
    fn take_page(&mut self, hits: Vec<TalkHit>, cursor: Option<String>, error: Option<String>) {
        self.busy = false;
        self.more = false;
        if let Some(why) = error {
            self.error = Some(if why == SEARCH_MISSING { why } else { bounded_name(&why) });
            self.cursor = None;
            return;
        }
        self.error = None;
        let mut added = 0usize;
        for h in hits.into_iter().take(MAX_HITS) {
            if self.hits.len() >= HITS_KEPT {
                break;
            }
            let Some(h) = bounded_hit(h) else { continue };
            if self.hits.iter().any(|x| x.token == h.token && x.message == h.message) {
                continue;
            }
            self.hits.push(h);
            added = added.saturating_add(1);
        }
        // A next page only when it is a plain word, a new one, and the page gave something new.
        let next = cursor.filter(|c| cursor_ok(c)).filter(|c| self.cursor.as_deref() != Some(c.as_str()));
        self.more = next.is_some() && added > 0 && self.hits.len() < HITS_KEPT;
        self.cursor = if self.more { next } else { None };
    }
}

/// A hit as it is kept: a plain token, an id above 0, texts on one line and bounded, an author of
/// a kind a name can be given to (never an app or a deleted user). `None` for one that can't be opened.
fn bounded_hit(h: TalkHit) -> Option<TalkHit> {
    if !valid_token(&h.token) || h.message <= 0 {
        return None;
    }
    let actor = h.actor.filter(|a| matches!(a, Sender::User { .. } | Sender::Guest { .. } | Sender::Federated { .. }));
    Some(TalkHit { title: short_line(&h.title, HIT_TEXT), line: short_line(&h.line, HIT_TEXT), actor, at: h.at.max(0), ..h })
}

impl TalkChats {
    /// Whether `account` has a search in flight the answer of which may still come.
    fn search_in_flight(&self, account: &str, now: i64) -> bool {
        self.search_flights.get(account).is_some_and(|(_, at)| now.saturating_sub(*at) < FLIGHT_SECS)
    }
}

impl Session {
    /// Search `query` in the conversations of every running account, or of the open room only
    /// (`here`). The search's number; an empty `query` closes the search (0).
    pub(crate) fn talk_search(&mut self, query: &str, here: bool) -> Result<u64, CmdError> {
        let term = query.trim();
        if term.is_empty() {
            self.talk_chats.search = None;
            return Ok(0);
        }
        if let Some(why) = self.talk_unavailable() {
            return Err(CmdError::Disabled(why.into()));
        }
        if !term_ok(query) {
            return Err(CmdError::Params(format!(
                "`query` is {} to {} characters, none of them a control character",
                quatrelle_model::pim::talk::SEARCH_MIN,
                quatrelle_model::pim::talk::SEARCH_MAX
            )));
        }
        let (row, accounts) = if here {
            let (account, _) = self.talk_open_room()?;
            (self.talk_chats.open.clone(), vec![account])
        } else {
            let mut all: Vec<String> = self.talk_chats.running.keys().cloned().collect();
            all.sort();
            (None, all)
        };
        let ask = self.fresh_id();
        let now = self.clock.now;
        let mut groups = Vec::new();
        for account in &accounts {
            let queued = self.talk_chats.search_in_flight(account, now);
            groups.push(TalkSearchGroup { account: account.clone(), busy: true, queued, since: now, ..Default::default() });
        }
        self.talk_chats.search = Some(TalkSearch { ask, term: term.to_string(), here: row, groups });
        let free: Vec<String> = accounts.into_iter().filter(|a| !self.talk_chats.search_in_flight(a, now)).collect();
        for account in &free {
            self.talk_search_send(account, None);
        }
        Ok(ask)
    }

    /// The next page asked of each account that has one and isn't waiting for one; whether any was.
    pub(crate) fn talk_search_more(&mut self) -> Result<bool, CmdError> {
        if let Some(why) = self.talk_unavailable() {
            return Err(CmdError::Disabled(why.into()));
        }
        let now = self.clock.now;
        let Some(search) = self.talk_chats.search.as_mut() else { return Ok(false) };
        let mut next: Vec<(String, Option<String>)> = Vec::new();
        for g in search.groups.iter_mut().filter(|g| g.more && !g.busy) {
            g.busy = true;
            g.more = false;
            g.since = now;
            next.push((g.account.clone(), g.cursor.clone()));
        }
        let asked = !next.is_empty();
        for (account, cursor) in next {
            self.talk_search_send(&account, cursor);
        }
        Ok(asked)
    }

    /// A search or a page the server hasn't answered in [`FLIGHT_SECS`] is an error ("no answer"):
    /// the screen doesn't wait for ever for a worker that lost it. Called from `Session::tick`;
    /// an answer that comes later is dropped (the group isn't waiting).
    pub(crate) fn talk_search_expire(&mut self) {
        let now = self.clock.now;
        let Some(search) = self.talk_chats.search.as_mut() else { return };
        for g in search.groups.iter_mut().filter(|g| g.busy && now.saturating_sub(g.since) >= FLIGHT_SECS) {
            (g.busy, g.queued, g.more, g.cursor) = (false, false, false, None);
            g.error = Some(SEARCH_NO_ANSWER.to_string());
        }
    }

    /// The job of the current search for `account`, and its flight noted.
    fn talk_search_send(&mut self, account: &str, cursor: Option<String>) {
        let Some(s) = self.talk_chats.search.as_ref() else { return };
        let (ask, term) = (s.ask, s.term.clone());
        let here = s.here.as_deref().and_then(talk::split_row_id).map(|(_, token)| token.to_string());
        self.talk_chats.search_flights.insert(account.to_string(), (ask, self.clock.now));
        self.push_job(Job::Talk { job: talk::Job::Search { account: account.to_string(), ask, term, here, cursor } });
    }

    /// What an account's server found: kept when it answers the current search, dropped when it
    /// answers an older one (the account is then free, and what waited for it goes).
    pub(super) fn talk_found(&mut self, account: &str, ask: u64, hits: Vec<TalkHit>, cursor: Option<String>, error: Option<String>) {
        let t = &mut self.talk_chats;
        if t.search_flights.get(account).is_some_and(|(a, _)| *a == ask) {
            t.search_flights.remove(account);
        }
        let Some(search) = t.search.as_mut() else { return };
        let current = search.ask == ask;
        let Some(group) = search.groups.iter_mut().find(|g| g.account == account) else { return };
        if current && group.busy && !group.queued {
            group.take_page(hits, cursor, error);
        }
        let waiting = group.queued && !t.search_flights.contains_key(account);
        if waiting {
            group.queued = false;
            self.talk_search_send(account, None);
        }
    }

    /// A search result opened: its conversation (when it isn't the open one) at its message.
    /// Refused, nothing changed, when the conversation isn't listed or `message` isn't an id.
    pub(crate) fn talk_open_hit(&mut self, chat: &str, message: &str) -> Result<bool, CmdError> {
        if self.talk_chats.row(chat).is_none() {
            return Err(CmdError::Params("that conversation isn't listed".into()));
        }
        message_number(message)?;
        if self.talk_chats.open.as_deref() != Some(chat) {
            self.talk_show(Some(chat.to_string()));
        }
        self.talk_open_at(chat, message)
    }

    /// The search of an account whose worker stopped is let go.
    pub(super) fn talk_search_forget(&mut self, account: &str) {
        let t = &mut self.talk_chats;
        t.search_flights.remove(account);
        if let Some(search) = t.search.as_mut() {
            search.groups.retain(|g| g.account != account);
        }
    }
}
