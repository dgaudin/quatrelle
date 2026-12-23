// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Writing a mention in Talk: the people the server suggests for an "@" typed (asked by the box,
//! answered by the worker, the answer of the last search kept), and a message's mentions written
//! as Talk takes them, `@"<id>"` in place of the name.
//!
//! What is hostile here: the suggestions (the worker checked them, the engine bounds them again:
//! at most [`MAX_SUGGESTIONS`], an id that can be written between quotes, a name on one line), and
//! the mentions of a send (byte ranges of the text: out of it, off a character's boundary, empty,
//! overlapping, with an id carrying a quote or a control character: the message is refused and
//! nothing is sent).

use std::ops::Range;

use quatrelle_model::pim::talk::{MAX_SUGGESTIONS, TalkSuggestion, mention_id_ok};
use quatrelle_model::pim::teams::{MAX_MENTIONS, one_line};

use super::*;

mod directory;
mod entering;
mod starting;

pub use directory::{Groups, TALK_KNOWN_MAX, TALK_SEARCH_AGAIN, TalkFoundPeople};
pub use entering::{Entering, TalkEntering, TalkListed, TalkNoted};
pub(super) use starting::left_of;
pub use starting::{TALK_NEEDS_NETWORK, TALK_ONLY_ONE, TALK_TOO_LONG, TalkBegun, TalkStarted, TalkStarting};

/// The longest name kept of a suggestion, in characters.
const NAME_CHARS: usize = 100;
/// The longest search asked for, in characters.
pub(crate) const SEARCH_MAX: usize = 100;

/// The last search for people and what the server answered.
#[derive(Default)]
pub(super) struct Suggested {
    /// The search's number: an answer to another is of an old search, and dropped.
    ask: u64,
    account: String,
    search: String,
    list: Vec<TalkSuggestion>,
    answered: bool,
}

impl Session {
    /// The people the server suggests in the open room for `search`: the search's number. The
    /// answer comes as [`talk::Event::Mentions`]; one that answers an earlier search is dropped.
    pub(crate) fn talk_ask_mentions(&mut self, search: &str) -> Result<u64, CmdError> {
        let (account, room) = self.talk_open_room()?;
        if search.chars().count() > SEARCH_MAX || search.chars().any(char::is_control) {
            return Err(CmdError::Params(format!("`search` is at most {SEARCH_MAX} characters on one line")));
        }
        let ask = self.fresh_id();
        self.talk_chats.suggested = Suggested { ask, account: account.clone(), search: search.to_string(), list: Vec::new(), answered: false };
        self.push_job(Job::Talk { job: talk::Job::Mentions { account, room, ask, search: search.to_string() } });
        Ok(ask)
    }

    /// The last answer to a search for people: (the search, the people), once the server answered
    /// (an empty list too: nobody, or no answer). None before, and after another room is opened.
    pub fn talk_suggestions(&self) -> Option<(&str, &[TalkSuggestion])> {
        let s = &self.talk_chats.suggested;
        s.answered.then_some((s.search.as_str(), s.list.as_slice()))
    }

    /// The worker's answer to the search `ask`: kept when it is the last one asked.
    pub(super) fn talk_suggested(&mut self, account: &str, ask: u64, list: Vec<TalkSuggestion>) {
        let s = &mut self.talk_chats.suggested;
        if s.ask != ask || s.account != account || s.answered {
            return;
        }
        s.list = list
            .into_iter()
            .filter(|p| mention_id_ok(&p.id) && matches!(p.source.as_str(), "users" | "guests" | "calls" | "federated_users"))
            .map(|p| TalkSuggestion { name: one_line(&p.name).chars().take(NAME_CHARS).collect(), ..p })
            .take(MAX_SUGGESTIONS)
            .collect();
        s.answered = true;
    }

    /// `text` with its mentions (`[[from, to, "id"], …]`, byte ranges of `text`) written as Talk
    /// takes them: each range gives way to `@"id"`. One that is out of the text, off a character's
    /// boundary, empty, overlapping another, past [`MAX_MENTIONS`], or whose id can't be written
    /// between quotes refuses the message.
    pub(crate) fn talk_written(&self, text: &str, mentions: Option<&Value>) -> Result<String, CmdError> {
        let bad = |why: &str| CmdError::Params(format!("`mentions` isn't usable: {why}"));
        let Some(given) = mentions.filter(|m| !m.is_null()) else { return Ok(text.to_string()) };
        let given = given.as_array().ok_or_else(|| bad("a list of [from, to, id] is expected"))?;
        if given.len() > MAX_MENTIONS {
            return Err(bad("too many"));
        }
        let mut marks: Vec<(Range<usize>, &str)> = Vec::new();
        for m in given {
            let number = |i: usize| m.get(i).and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok());
            let (Some(from), Some(to), Some(id)) = (number(0), number(1), m.get(2).and_then(Value::as_str)) else {
                return Err(bad("each is [from, to, id]"));
            };
            if from >= to || to > text.len() || !text.is_char_boundary(from) || !text.is_char_boundary(to) {
                return Err(bad("a range is outside the text"));
            }
            if !mention_id_ok(id) {
                return Err(bad("an id can't be written"));
            }
            marks.push((from..to, id));
        }
        marks.sort_by_key(|(r, _)| r.start);
        let mut out = String::with_capacity(text.len());
        let mut done = 0;
        for (r, id) in marks {
            if r.start < done {
                return Err(bad("two overlap"));
            }
            out.push_str(text.get(done..r.start).unwrap_or_default());
            out.push_str("@\"");
            out.push_str(id);
            out.push('"');
            done = r.end;
        }
        out.push_str(text.get(done..).unwrap_or_default());
        Ok(out)
    }
}
