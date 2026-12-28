// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An account's worker: whom meeting messages were received for, asked of its Exchange server, and
//! the answers given there in someone else's name. The log says how many, never whose.
//!
//! On Microsoft 365, Graph says only that a message came to a delegate (`isDelegated`), not whose:
//! nothing is answered from here.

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

    #[allow(clippy::type_complexity)]
    fn whose(
        &mut self,
        there: Vec<(MessageKey, Option<String>, Option<String>)>,
        look: Option<&CalEvent>,
    ) -> Vec<(MessageKey, std::result::Result<ReceivedFor, String>)> {
        let mut lost = None;
        let mut out = Vec::new();
        for (n, (key, id, mailbox)) in there.into_iter().enumerate() {
            let r = match (id, self.conn.as_ref()) {
                // The connection went on the way: not asked once for each.
                _ if lost.is_some() => Err(lost.clone().unwrap_or_default()),
                (None, _) => Err(NOT_THERE.to_string()),
                (Some(id), Some(Conn::Ews(c))) => c.received_for(&id, mailbox.as_deref(), look.filter(|_| n == 0)).map_err(|e| {
                    let fatal = e.is_fatal() || e.is_refused_sign_in();
                    let why = self.broken(e);
                    lost = fatal.then(|| why.clone());
                    why
                }),
                (Some(id), Some(Conn::Graph(c))) => match crate::graph_pim::received_as_delegate(c, &id, self.jstate.owner(&key.folder)) {
                    Ok(true) => Ok(ReceivedFor { whose: Whose::Unnamed, meeting: None }),
                    Ok(false) => Ok(ReceivedFor { whose: Whose::Own, meeting: None }),
                    Err(e) => Err(self.broken(e)),
                },
                (Some(_), _) => Err("only an Exchange server says whom a meeting's message came for".to_string()),
            };
            out.push((key, r));
        }
        out
    }
}
