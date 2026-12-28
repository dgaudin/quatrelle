// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An account's worker: whom meeting messages were received for, asked of its Exchange server, and
//! the answers given there in someone else's name. The log says how many, never whose.
//!
//! On Microsoft 365, Graph says only that a message came to a delegate (`isDelegated`), not whose:
//! nothing is answered from here.

use std::collections::BTreeMap;

use quatrelle_model::MessageKey;
use quatrelle_model::ical::CalEvent;
use quatrelle_model::job::{AnswerFor, AnsweredFor, MAX_ASKED_FOR, ReceivedFor, Whose};

use super::*;

/// Why a message named here isn't asked about.
const NOT_THERE: &str = "the message is no longer on the server";

impl Worker {
    /// Whom `messages` were received for, each with the other mailbox it's in; and, with `look`,
    /// how the meeting the first shows is in the calendar of the person it came for.
    pub(in crate::worker::changes) fn received_for(&mut self, ask: u64, messages: Vec<(MessageKey, Option<String>)>, look: Option<Box<CalEvent>>) {
        let account = self.id();
        let told = match self.meeting_ids(&messages) {
            Ok(there) => self.whose(there, look.as_deref()),
            Err(e) => {
                let why = self.broken(e);
                messages.into_iter().take(MAX_ASKED_FOR).map(|(key, _)| (key, Err(why.clone()))).collect()
            }
        };
        let others = told.iter().filter(|(_, r)| matches!(r, Ok(r) if r.whose != Whose::Own)).count();
        log::info!("{account}: {} meeting messages asked about, {others} received for someone else", told.len());
        self.sink.emit(Event::ReceivedFor { account, ask, told });
    }

    /// The meeting in message `key` answered in the name of the person it was received for.
    pub(in crate::worker::changes) fn answer_for(&mut self, ask: u64, key: MessageKey, mailbox: Option<String>, answer: &AnswerFor) {
        let account = self.id();
        let there = self.meeting_ids(&[(key.clone(), mailbox)]);
        let (outcome, now) = match (there, self.conn.as_ref()) {
            (Err(e), _) => (AnsweredFor::Refused(self.broken(e)), None),
            (Ok(there), Some(Conn::Ews(c))) => match there.as_slice() {
                [(_, Some(id), mailbox)] => c.answer_for(id, mailbox.as_deref(), answer),
                _ => (AnsweredFor::Refused(NOT_THERE.into()), None),
            },
            (Ok(_), _) => (AnsweredFor::Refused("only an Exchange server takes an answer in someone else's name".into()), None),
        };
        let said = match &outcome {
            AnsweredFor::Given { kept: true } => "given",
            AnsweredFor::Given { kept: false } => "given, not in their calendar",
            AnsweredFor::Already => "there already, nothing sent",
            AnsweredFor::Changed => "not as it was shown, nothing sent",
            AnsweredFor::Refused(_) => "refused",
            AnsweredFor::Untold(_) => "in their calendar, then refused",
            AnsweredFor::Unsure(_) => "not confirmed",
        };
        log::info!("{account}: an answer in someone else's name: {said}");
        self.sink.emit(Event::AnsweredFor { account, ask, key, outcome, now });
    }

    /// The messages' ids on the server (`None`: not found there), connected first.
    #[allow(clippy::type_complexity)]
    fn meeting_ids(&mut self, messages: &[(MessageKey, Option<String>)]) -> Result<Vec<(MessageKey, Option<String>, Option<String>)>> {
        if self.conn.is_none() {
            self.connect()?;
        }
        let store = self.store.clone();
        let numbered = self.jstate.len();
        let mut out = Vec::new();
        for (key, mailbox) in messages.iter().take(MAX_ASKED_FOR) {
            let id = match self.conn.as_ref() {
                Some(Conn::Ews(c)) => crate::ews::server_id(c, &mut self.jstate, &store, key)?,
                _ => self.jstate.id(key.uid),
            };
            out.push((key.clone(), id, mailbox.clone()));
        }
        if self.jstate.len() != numbered {
            self.save_jstate();
        }
        Ok(out)
    }

    /// Whom each was received for, in their order: on EWS, one request for those of each mailbox.
    /// With `look`, the first is asked about by itself, with the meeting it shows.
    #[allow(clippy::type_complexity)]
    fn whose(
        &mut self,
        there: Vec<(MessageKey, Option<String>, Option<String>)>,
        look: Option<&CalEvent>,
    ) -> Vec<(MessageKey, std::result::Result<ReceivedFor, String>)> {
        let mut said: Vec<Option<std::result::Result<ReceivedFor, String>>> = there.iter().map(|_| None).collect();
        let mut asked: BTreeMap<(bool, Option<&str>), Vec<(usize, &str)>> = BTreeMap::new();
        for (n, (_, id, mailbox)) in there.iter().enumerate() {
            if let Some(id) = id {
                let with_the_rest = n > 0 || look.is_none();
                asked.entry((with_the_rest, mailbox.as_deref())).or_default().push((n, id));
            }
        }
        // The connection lost on the way, the others aren't asked about: for the same reason.
        let mut lost: Option<String> = None;
        for ((with_the_rest, mailbox), these) in &asked {
            if lost.is_some() {
                break;
            }
            let ids: Vec<&str> = these.iter().map(|(_, id)| *id).collect();
            let of = |whose: Whose| ReceivedFor { whose, meeting: None };
            let answers = match self.conn.as_ref() {
                Some(Conn::Ews(c)) if !with_the_rest => Ok(ids.iter().map(|id| c.received_for(id, *mailbox, look)).collect()),
                Some(Conn::Ews(c)) => c.whose_each(&ids, *mailbox).map(|each| each.into_iter().map(|r| r.map(of)).collect()),
                Some(Conn::Graph(c)) => Ok(these
                    .iter()
                    .map(|(n, id)| {
                        let owner = there.get(*n).and_then(|(key, ..)| self.jstate.owner(&key.folder));
                        crate::graph_pim::received_as_delegate(c, id, owner).map(|d| of(if d { Whose::Unnamed } else { Whose::Own }))
                    })
                    .collect::<Vec<_>>()),
                _ => Err(NetError::Refused("only an Exchange server says whom a meeting's message came for".into())),
            };
            match answers {
                Ok(answers) => {
                    for ((n, _), answer) in these.iter().zip(answers) {
                        let answer = answer.map_err(|e| self.broken(e));
                        if let Err(why) = &answer
                            && self.conn.is_none()
                        {
                            lost = Some(why.clone());
                        }
                        if let Some(at) = said.get_mut(*n) {
                            *at = Some(answer);
                        }
                    }
                }
                Err(e) => lost = Some(self.broken(e)),
            }
        }
        let why = |id: &Option<String>| lost.clone().filter(|_| id.is_some()).unwrap_or_else(|| NOT_THERE.to_string());
        there.iter().zip(said).map(|((key, id, _), r)| (key.clone(), r.unwrap_or_else(|| Err(why(id))))).collect()
    }
}
