// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! How an answer to an invitation is told to the meeting's organizer: with a few words of the
//! user's, as it is, or not at all, as Outlook offers for each answer. Whatever the account, the
//! calendar has the answer; what goes to the organizer depends on it:
//! - IMAP, CalDAV, a calendar kept here: the answer mailed (iTIP's `REPLY`) has the words in its
//!   text and in its `COMMENT`; not told, nothing is mailed.
//! - Exchange and Microsoft 365, which tell the organizer themselves, are handed the words, or
//!   asked to keep the answer unsent ([`AnswerReply`], given with the answer at the next sync).
//! - A CalDAV server that schedules (RFC 6638) tells the organizer of any answer in a copy it put
//!   in the calendar. Not to, the copy becomes the user's own (`SCHEDULE-AGENT=CLIENT`,
//!   [`ical::GUEST_COPY`]): the server leaves it to Quatrelle from then on, and the answers sent
//!   later are mailed. No server carries words: they're mailed besides the server's own message.
//!
//! What's hostile: the words, typed by the user or given by an agent, go into XML, JSON and
//! iCalendar: bounded ([`MAX_ANSWER_NOTE`]; refused past it, never cut), stripped of what no
//! format carries ([`plain_note`]), and escaped by each. Words that can't go anywhere (an answer
//! that isn't sent, an account that can't send, no organizer to write to) are refused before
//! anything changes.

use quatrelle_model::pim::{AnswerReply, MAX_ANSWER_NOTE, plain_note};
use serde_json::Value;

use super::*;

/// How an answer is told to the organizer.
#[derive(Clone, Debug, Default)]
pub struct Telling {
    /// The new time proposed instead ([`Session::propose_time`]).
    pub(super) proposed: Option<Proposed>,
    /// The user's words.
    pub(super) note: String,
    /// Not told.
    pub(super) quiet: bool,
}

impl Telling {
    /// As a command's `send` (true when left out) and `note` say.
    pub(crate) fn from_params(v: &Value) -> Result<Telling, CmdError> {
        let given = |k: &str| v.get(k).filter(|x| !x.is_null());
        let send = match given("send") {
            Some(x) => x.as_bool().ok_or_else(|| CmdError::Params("`send` is true or false".into()))?,
            None => true,
        };
        let note = match given("note") {
            Some(x) => plain_note(x.as_str().ok_or_else(|| CmdError::Params("`note` is a text".into()))?),
            None => String::new(),
        };
        if note.chars().count() > MAX_ANSWER_NOTE {
            return Err(CmdError::Params(format!("the message is too long: {MAX_ANSWER_NOTE} characters at most")));
        }
        if !send && !note.is_empty() {
            return Err(CmdError::Params("a message goes only with an answer that is sent".into()));
        }
        Ok(Telling { proposed: None, note, quiet: !send })
    }

    /// A new time proposed: the organizer hears of it rather than of the answer.
    pub(super) fn proposing(proposed: Proposed) -> Telling {
        Telling { proposed: Some(proposed), ..Default::default() }
    }

    /// What the server is handed with the answer `stat` to `was`, the meeting as it was before
    /// it. The answer it had already is sent all the same (it may have been kept quiet, there or
    /// on its way there), but the very one still waiting isn't asked for twice.
    pub(super) fn reply(&self, was: Option<&StoredEvent>, mine: &Mine, stat: &str) -> AnswerReply {
        if self.proposed.is_some() {
            return AnswerReply::default();
        }
        if self.quiet {
            return AnswerReply { quiet: true, ..Default::default() };
        }
        if let Some(w) = was.filter(|w| w.respond.as_deref() == Some(stat) && w.proposed.is_none() && !w.reply.quiet && w.reply.note == self.note) {
            return w.reply.clone();
        }
        let had = |e: &CalEvent| {
            if e.my_answer.is_empty() {
                e.attendees.iter().any(|a| mine.has(e, &a.email) && a.partstat.eq_ignore_ascii_case(stat))
            } else {
                e.my_answer.eq_ignore_ascii_case(stat)
            }
        };
        AnswerReply { note: self.note.clone(), again: was.is_some_and(|w| had(&w.event)), ..Default::default() }
    }
}

/// Whether the user has answered `e` anew, or had the answer told otherwise, since the sync that
/// brings `sync` left with the one before: the new one still waits.
pub(super) fn answered_since(e: &StoredEvent, sync: &quatrelle_model::pim::DavSync) -> bool {
    let Some(waiting) = e.respond.as_deref() else { return false };
    let mut given = sync.answers_given.iter().filter(|g| answer_for(&e.event.uid, &g.uid) && g.at == e.event.recurrence_id).peekable();
    given.peek().is_some() && !given.any(|g| g.answer == waiting && g.reply == e.reply && g.proposed == e.proposed)
}

impl Session {
    /// Why an answer to `event` can't be mailed to its organizer from `account`, if it can't.
    fn answer_unsendable(&self, account: &str, event: Option<&CalEvent>) -> Option<&'static str> {
        if let Some(b) = self.send_block(account) {
            return Some(b.reason());
        }
        let mine = self.mine(account);
        let reached = event.is_some_and(|e| e.organizer.as_ref().is_some_and(|o| addr::is_valid_email(&o.email)) && !mine.organizes(e));
        (!reached).then_some("the meeting's organizer has no address to send an answer to")
    }

    /// Whether the answer to `event` is sent, or why its words can't go: refused before anything
    /// changes. An account whose server tells the organizer itself takes them all.
    pub(super) fn answer_goes(&self, account: &str, event: Option<&CalEvent>, how: &Telling) -> Result<bool, CmdError> {
        if how.quiet || self.server_answers(account) {
            return Ok(!how.quiet);
        }
        match self.answer_unsendable(account, event) {
            Some(why) if !how.note.is_empty() => Err(CmdError::Disabled(why.into())),
            why => Ok(why.is_none()),
        }
    }

    /// The answer `stat` to `event` (the meeting, or one occurrence) kept from its organizer: one
    /// still waiting to be told isn't any more, and a calendar server that schedules is to leave
    /// the user's copy to Quatrelle (`before`: the copy as it was, when the answer took it out).
    pub(super) fn keep_answer_quiet(&mut self, account: &str, before: &[StoredEvent], event: &CalEvent, stat: &str) {
        let uid = event.uid.as_str();
        let p = self.pim_mut(account);
        p.notices.retain(|n| {
            let same = n.uid == uid && n.method == "REPLY" && (event.recurrence_id.is_none() || n.event.recurrence_id == event.recurrence_id);
            !same
        });
        let on_server = |e: &StoredEvent| e.event.uid == uid && e.calendar != LOCAL && owned(&p.calendars, &e.calendar);
        let mut kept = false;
        for e in p.events.iter_mut().filter(|e| on_server(e)) {
            kept = true;
            if e.dirty {
                e.reply = AnswerReply { quiet: true, answer: stat.to_string(), ..Default::default() };
            }
        }
        for t in p.deleted.iter_mut().filter(|t| before.iter().any(|b| b.href == t.href)) {
            t.quiet = true;
        }
        if kept {
            if !p.guest_copies.iter().any(|u| u == uid) {
                p.guest_copies.push(uid.to_string());
            }
            // Another occurrence's answer, still to be told: by mail, as the server won't.
            for n in p.notices.iter_mut().filter(|n| n.uid == uid && n.method == "REPLY") {
                n.by_mail = true;
            }
        }
        self.write_pim(account);
    }
}
