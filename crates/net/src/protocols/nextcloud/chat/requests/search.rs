// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Searching the messages of the conversations on the server (Nextcloud's unified search, the
//! providers `talk-message` and `talk-message-current`).
//!
//! * A search only reads (`GET`), whatever it finds: no read marker, no status.
//! * What is searched for is checked first (two to two hundred characters, one line), and the
//!   log never says it (`ocs_named` with a fixed name): a term is the user's own words.
//! * Everything a hit says is hostile. Of an entry only the conversation's token and the message's
//!   id are used to name it: read from its attributes, or, where an attribute is missing, from
//!   its `resourceUrl` (`…/call/<token>#message_<id>`), never the address itself, which is not
//!   kept and never opened. A token is one of Talk's words ([`valid_token`]), an id a whole number
//!   from 1 up; an entry that doesn't have both is left out, whatever else it says. A page keeps
//!   at most [`MAX_HITS`] hits, looking at no more than four times as many entries; the title and
//!   the line are cut to one line of at most [`HIT_TEXT`] characters; a cursor is kept only when
//!   it is a short plain word.
//! * A server without the provider answers 404: that is [`SEARCH_MISSING`], not a failure.

use quatrelle_model::pim::talk::{
    Event, HIT_TEXT, MAX_HITS, SEARCH_MAX, SEARCH_MIN, SEARCH_MISSING, TalkFound, TalkHit, cursor_ok, term_ok, valid_token,
};
use quatrelle_model::pim::teams::{Sender, short_line};

use super::super::worker::Worker;
use super::super::*;

/// What the log calls the request: never its term.
const NAMED: &str = "talk search";
/// The hits asked for in a page.
const PAGE_ASKED: &str = "20";
/// The longest address read for a token and an id.
const MAX_URL: usize = 2_048;

impl Nextcloud {
    /// The messages that hold `term`, in all the user's conversations or, with `here`, in the one
    /// of that token; `cursor` asks for the page after the one that gave it. `None`: the server
    /// has no such search (a 404). A term, a token or a cursor that isn't plain is refused before
    /// anything is sent.
    pub fn talk_search(&self, term: &str, here: Option<&str>, cursor: Option<&str>) -> Result<Option<TalkFound>, NextcloudError> {
        if !term_ok(term) {
            return Err(NextcloudError::Failed(format!("A search is {SEARCH_MIN} to {SEARCH_MAX} characters on one line")));
        }
        let from = match here {
            Some(token) if valid_token(token) => Some(format!("/call/{token}")),
            Some(_) => return Err(NextcloudError::Failed("not a Talk conversation".into())),
            None => None,
        };
        if cursor.is_some_and(|c| !cursor_ok(c)) {
            return Err(NextcloudError::Failed("That isn't a page of results".into()));
        }
        let provider = if from.is_some() { "talk-message-current" } else { "talk-message" };
        let mut fields = vec![("term", term.trim()), ("limit", PAGE_ASKED)];
        fields.extend(cursor.map(|c| ("cursor", c)));
        fields.extend(from.as_deref().map(|f| ("from", f)));
        match self.ocs_small("GET", &format!("search/providers/{provider}/search"), &fields, WITHIN, NAMED, MAX_CAPABILITIES) {
            Err(NextcloudError::Refused { status: 404, .. }) => Ok(None),
            answer => hits_of(&answer?.body).map(Some),
        }
    }
}

/// The hits of a provider's answer: at most [`MAX_HITS`], those without a plain token and a
/// usable id left out, and the cursor of the next page when it is a plain word. A fuzz target.
pub fn hits_of(body: &[u8]) -> Result<TalkFound, NextcloudError> {
    let data = ocs_data(body)?;
    let entries = data.get("entries").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let hits = entries.iter().take(MAX_HITS.saturating_mul(4)).filter_map(hit_of).take(MAX_HITS).collect();
    Ok(TalkFound { hits, cursor: cursor_of(data.get("cursor")) })
}

fn hit_of(v: &Value) -> Option<TalkHit> {
    let attributes = v.get("attributes");
    // A missing attribute (or a null one) is the address's to say; one that is there and isn't
    // right is never made right by it.
    let attribute = |name: &str| attributes.and_then(|a| a.get(name)).filter(|x| !x.is_null());
    let (address_token, address_id) = address_of(text(v.get("resourceUrl")));
    let token = match attribute("conversation") {
        Some(t) => t.as_str().filter(|t| valid_token(t))?.to_string(),
        None => address_token?,
    };
    let message = match attribute("messageId") {
        Some(m) => whole(m).filter(|n| *n >= 1)?,
        None => address_id.filter(|n| *n >= 1)?,
    };
    let actor_id = text(attribute("actorId"));
    let actor = match sender_of(text(attribute("actorType")), actor_id, "") {
        who @ (Sender::User { .. } | Sender::Guest { .. } | Sender::Federated { .. }) if !word(actor_id, MAX_WORD).is_empty() => Some(who),
        _ => None,
    };
    Some(TalkHit {
        token,
        message,
        title: short_line(text(v.get("title")), HIT_TEXT),
        line: short_line(text(v.get("subline")), HIT_TEXT),
        actor,
        at: attribute("timestamp").and_then(whole).unwrap_or(0).clamp(0, MAX_SECS),
        expires: None,
    })
}

/// A whole number out of JSON: a number, or a string of digits (Talk writes its attributes so).
fn whole(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64(),
        Value::String(s) if (1..=19).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit()) => s.parse().ok(),
        _ => None,
    }
}

/// The conversation's token and the message's id an address says (`…/call/<token>#message_<id>`),
/// each when it is a plain one; nothing else of the address is looked at.
fn address_of(url: &str) -> (Option<String>, Option<i64>) {
    let url: String = url.chars().take(MAX_URL).collect();
    let token = url.split_once("/call/").and_then(|(_, rest)| rest.split(['#', '?', '/']).next()).filter(|t| valid_token(t)).map(str::to_string);
    let id = url.split_once("#message_").and_then(|(_, id)| whole(&Value::String(id.into())));
    (token, id)
}

/// The cursor of the next page, when it is a short plain word (the server counts in numbers or in
/// words).
fn cursor_of(v: Option<&Value>) -> Option<String> {
    let cursor = match v? {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.as_u64()?.to_string(),
        _ => return None,
    };
    cursor_ok(&cursor).then_some(cursor)
}

impl Worker {
    /// Search for `term` and tell what was found: the hits and the cursor of the next page, or
    /// why there are none. A search that can't be made (a term that isn't one, the server
    /// unreachable) says so and slows nothing down.
    pub(in super::super) fn search_job(&mut self, ask: u64, term: &str, here: Option<&str>, cursor: Option<&str>) {
        let account = self.account.clone();
        let (found, error) = match self.asking() {
            Err(why) => (TalkFound::default(), Some(why)),
            Ok(n) => match n.talk_search(term, here, cursor) {
                Ok(Some(mut found)) => {
                    self.succeeded();
                    for hit in &mut found.hits {
                        hit.expires = self.expiry_of(hit);
                    }
                    (found, None)
                }
                Ok(None) => {
                    self.succeeded();
                    (TalkFound::default(), Some(SEARCH_MISSING.to_string()))
                }
                Err(e) => {
                    self.trouble_unless_refused(&e);
                    (TalkFound::default(), Some(e.to_string()))
                }
            },
        };
        self.emit(Event::Found { account, ask, hits: found.hits, cursor: found.cursor, error });
    }
}
