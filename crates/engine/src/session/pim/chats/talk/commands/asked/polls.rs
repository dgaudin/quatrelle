// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the commands about a poll would do: the poll by its question, the answers as they are
//! written.

use quatrelle_model::pim::talk::{NewPoll, POLL_ANSWER, POLL_OPTIONS_MAX, POLL_QUESTION, TalkPoll, poll_number};

use super::*;

impl<'a> Asked<'a> {
    /// The poll the `poll` param numbers, by its question.
    fn poll(&mut self) -> Option<&'a TalkPoll> {
        self.params.push("poll");
        let given = self.needed("poll")?;
        let Some(poll) = poll_number(given).and_then(|n| self.s.talk_chats.polls.known.get(&n)) else {
            self.unknown(given);
            return None;
        };
        self.field(Field::Question, &poll.question, POLL_QUESTION);
        if poll.closed {
            self.does(Does::PollEnded);
        }
        self.stamp.push(format!("{:?}", (poll.id, &poll.options, poll.cut, poll.closed, poll.anonymous, poll.max_votes)));
        Some(poll)
    }

    pub(super) fn of_a_poll(&mut self, verb: &str) {
        let chat = self.open_room();
        match verb {
            "createPoll" => {
                self.in_thread(chat, false);
                let given = self.v.get("options").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
                let options: Vec<String> = given.iter().take(LISTED).filter_map(Value::as_str).map(str::to_string).collect();
                let all = options.len() == given.len();
                let question = p::str(self.v, "question").unwrap_or_default().to_string();
                let poll = NewPoll { question, options, ..NewPoll::default() }.trimmed();
                self.field(Field::Question, &poll.question, POLL_QUESTION);
                for (n, answer) in poll.options.iter().enumerate().take(POLL_OPTIONS_MAX) {
                    self.field(Field::Answer(n + 1), answer, POLL_ANSWER);
                }
                if !all || poll.check().is_err() {
                    self.unknown("`question`, `options`");
                }
                for (k, what) in [("anonymous", Does::Anonymous), ("multiple", Does::Multiple)] {
                    if p::bool(self.v, k) == Some(true) {
                        self.does(what);
                    }
                }
                self.params.extend(["question", "options", "anonymous", "multiple"]);
            }
            "vote" => {
                let Some(poll) = self.poll() else { return };
                self.params.push("options");
                match self.v.get("options").and_then(Value::as_array) {
                    Some(given) if given.is_empty() => self.does(Does::VoteBack),
                    Some(given) => {
                        for n in given.iter().take(LISTED) {
                            match n.as_u64().and_then(|n| usize::try_from(n).ok()).and_then(|n| poll.options.get(n)) {
                                Some(answer) => self.field(Field::Vote, answer, POLL_ANSWER),
                                None => self.unknown(&n.to_string()),
                            }
                        }
                        if given.len() > LISTED {
                            self.unknown("`options`");
                        }
                    }
                    None => self.unknown("`options`"),
                }
            }
            _ => {
                if self.poll().is_some_and(|p| !p.closed) {
                    self.does(Does::PollEnds);
                }
            }
        }
    }
}
