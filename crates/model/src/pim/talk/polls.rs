// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Polls in Talk's conversations: one as its server says it ([`TalkPoll`]), one the user is about
//! to make ([`NewPoll`], checked before anything is asked), and what is said when one can't be
//! made, voted in or ended. Pure, so it builds for wasm.
//!
//! An answer's number is its place in the poll's list, from 0: what a vote sends and what the
//! server says of the votes are these numbers.
//!
//! What is hostile here: a poll is a stranger's (its question, its answers, its counts, the names
//! of those who voted). Whoever reads one keeps it within the bounds below, each text on one line;
//! what doesn't fit is said ([`TalkPoll::cut`]) and such a poll takes no vote from here, as a
//! vote replaces the one before, a choice that isn't shown among it.

use serde::{Deserialize, Serialize};

use super::super::teams::Sender;

/// The most answers read of a poll.
pub const POLL_OPTIONS_READ: usize = 100;
/// The most characters of a question, read or written.
pub const POLL_QUESTION: usize = 1_000;
/// The most characters of an answer, read or written.
pub const POLL_ANSWER: usize = 500;
/// The most names kept of who voted for what: a large conversation's, and about as many as an
/// answer of [`POLL_BODY`] holds.
pub const POLL_NAMES: usize = 5_000;
/// The fewest and the most answers of a poll made from here.
pub const POLL_OPTIONS_MIN: usize = 2;
pub const POLL_OPTIONS_MAX: usize = 20;
/// The most polls kept of the open conversation.
pub const POLLS_KEPT: usize = 50;
/// The most bytes a poll's answer is read for: 1 MiB.
pub const POLL_BODY: usize = 1 << 20;
/// The most bytes the server takes of a question, and of the answers written as JSON.
const QUESTION_BYTES: usize = 32_000;
const OPTIONS_BYTES: usize = 60_000;

/// The answer to the making of a poll was lost: it is never asked again on its own.
pub const POLL_MAYBE: &str = "The poll may have been created: look at the conversation before trying again";
/// The server took neither the question nor the answers.
pub const POLL_REFUSED: &str = "The server refused this poll: the question or an answer may be too long";
/// Why the user can't vote in a poll that was cut.
pub const POLL_CUT: &str = "This poll has more answers than Quatrelle shows: vote in Talk";
/// A poll, a vote and an end are asked now or never.
pub const POLL_OFFLINE: &str = "Talk can't be reached: polls need the network";
/// The poll is no longer on the server (it expired, or its conversation was cleared).
pub const POLL_GONE: &str = "This poll is no longer there";
/// The vote came after the end.
pub const POLL_ENDED: &str = "This poll has ended";
/// Only its author and a moderator end a poll.
pub const POLL_NOT_YOURS: &str = "Only its author or a moderator can end this poll";
/// The server refused the vote.
pub const POLL_NO_VOTE: &str = "Talk didn't take this vote";
/// Nothing can be written in the conversation now (read-only, a waiting room, no right to).
pub const POLL_CLOSED_ROOM: &str = "Nothing can be written in this conversation now";
/// A conversation of two and the notes to oneself have no polls.
pub const POLL_NOT_HERE: &str = "This conversation can't have polls";

/// Every sentence said of a poll that isn't one of [`PollProblem`]'s, for the interface to
/// translate.
pub const POLL_SAID: [&str; 10] =
    [POLL_MAYBE, POLL_REFUSED, POLL_CUT, POLL_OFFLINE, POLL_GONE, POLL_ENDED, POLL_NOT_YOURS, POLL_NO_VOTE, POLL_CLOSED_ROOM, POLL_NOT_HERE];

/// A poll as its server says it, within the bounds of this file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TalkPoll {
    /// Its number on the server, above 0 ([`poll_number`]).
    pub id: i64,
    /// On one line, at most [`POLL_QUESTION`] characters.
    pub question: String,
    /// Each on one line, at most [`POLL_ANSWER`] characters, at most [`POLL_OPTIONS_READ`].
    pub options: Vec<String>,
    /// Not all of it is here: more answers than are read, or a vote of the user's for one of them.
    pub cut: bool,
    /// How many voted for each of `options`, in their order; none while the server hides it.
    pub votes: Option<Vec<u32>>,
    /// How many people voted; none when the server doesn't say.
    pub voters: Option<u32>,
    pub author: Sender,
    /// It has ended: no more votes.
    pub closed: bool,
    /// Nobody is told who voted for what.
    pub anonymous: bool,
    /// The most answers a vote can hold; 0: no limit.
    pub max_votes: u32,
    /// What the user voted for: numbers of `options`, ascending, each once.
    pub mine: Vec<u32>,
    /// Who voted for which, as far as the server says: at most [`POLL_NAMES`].
    pub details: Vec<(u32, Sender)>,
}

impl TalkPoll {
    /// Whether the user can vote in it from here: not ended, and shown whole.
    pub fn votable(&self) -> bool {
        !self.closed && !self.cut
    }

    /// Whether a vote for `options` is one this poll takes: numbers of its answers, each once, no
    /// more than it lets be chosen. None at all takes the user's vote back.
    pub fn choice_ok(&self, options: &[u32]) -> bool {
        let known = |n: &u32| usize::try_from(*n).is_ok_and(|n| n < self.options.len());
        let once = options.iter().enumerate().all(|(i, n)| options.iter().take(i).all(|m| m != n));
        let few = self.max_votes == 0 || options.len() <= usize::try_from(self.max_votes).unwrap_or(usize::MAX);
        options.iter().all(known) && once && few
    }

    /// How many voted for answer `n`; none while the server hides it.
    pub fn votes_of(&self, n: usize) -> Option<u32> {
        self.votes.as_ref().map(|v| v.get(n).copied().unwrap_or(0))
    }
}

/// The share of the voters who chose an answer, as a whole percentage: of the people, not of the
/// votes (with several answers allowed, 100 % says "everyone"). None without a voter.
pub fn share_of(votes: u32, voters: u32) -> Option<u8> {
    if voters == 0 {
        return None;
    }
    let (votes, voters) = (u64::from(votes.min(voters)), u64::from(voters));
    let nearest = votes.saturating_mul(200).saturating_add(voters) / voters.saturating_mul(2);
    Some(u8::try_from(nearest.min(100)).unwrap_or(100))
}

/// A poll's number as a message names it: 1 to 19 digits, written plainly, above 0 (it goes into
/// an address).
pub fn poll_number(id: &str) -> Option<i64> {
    if id.len() > 19 || !id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    id.parse::<i64>().ok().filter(|n| *n > 0 && n.to_string() == id)
}

/// A poll the user is about to make.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewPoll {
    pub question: String,
    pub options: Vec<String>,
    /// Nobody sees who voted for what, and the counts only once it ends.
    pub anonymous: bool,
    /// Several answers can be chosen; else one.
    pub multiple: bool,
}

/// Why a poll can't be made as it is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PollProblem {
    NoQuestion,
    QuestionTooLong,
    TooFewAnswers,
    TooManyAnswers,
    EmptyAnswer,
    AnswerTooLong,
    SameAnswerTwice,
    /// The answers together are more than the server takes.
    AnswersTooLong,
}

impl PollProblem {
    pub const ALL: [PollProblem; 8] = [
        PollProblem::NoQuestion,
        PollProblem::QuestionTooLong,
        PollProblem::TooFewAnswers,
        PollProblem::TooManyAnswers,
        PollProblem::EmptyAnswer,
        PollProblem::AnswerTooLong,
        PollProblem::SameAnswerTwice,
        PollProblem::AnswersTooLong,
    ];

    /// The sentence said of it, in English (the interface translates it).
    pub fn said(self) -> &'static str {
        match self {
            PollProblem::NoQuestion => "A poll needs a question",
            PollProblem::QuestionTooLong => "The question is at most 1,000 characters",
            PollProblem::TooFewAnswers => "A poll needs at least two answers",
            PollProblem::TooManyAnswers => "A poll has at most 20 answers",
            PollProblem::EmptyAnswer => "An answer is empty",
            PollProblem::AnswerTooLong => "An answer is at most 500 characters",
            PollProblem::SameAnswerTwice => "Two answers are the same",
            PollProblem::AnswersTooLong => "The answers are too long together",
        }
    }
}

/// The bytes `text` takes in JSON written in ASCII alone, as the server may keep it: an accented
/// letter is `\u00e9` (6), an emoji two of these (12).
fn json_bytes(text: &str) -> usize {
    let of = |c: char| match c {
        '"' | '\\' | '/' => 2,
        c if c.is_control() => 6,
        c if c.is_ascii() => 1,
        c if u32::from(c) > 0xFFFF => 12,
        _ => 6,
    };
    text.chars().map(of).fold(2, usize::saturating_add)
}

impl NewPoll {
    /// What is typed as it would be asked: the spaces around each text gone, the answers left
    /// empty at the end too (the form always shows one more to fill in).
    pub fn trimmed(&self) -> NewPoll {
        let mut options: Vec<String> = self.options.iter().map(|o| o.trim().to_string()).collect();
        while options.last().is_some_and(String::is_empty) {
            options.pop();
        }
        NewPoll { question: self.question.trim().to_string(), options, ..self.clone() }
    }

    /// Whether the server would take it, checked before it is asked: a question and
    /// [`POLL_OPTIONS_MIN`] to [`POLL_OPTIONS_MAX`] answers, none empty nor the same as another
    /// (spaces around aside), each within its length and all of them within what the server counts,
    /// in bytes and at the widest.
    pub fn check(&self) -> Result<(), PollProblem> {
        let question = self.question.trim();
        if question.is_empty() {
            return Err(PollProblem::NoQuestion);
        }
        if question.chars().count() > POLL_QUESTION || question.len() > QUESTION_BYTES {
            return Err(PollProblem::QuestionTooLong);
        }
        if self.options.len() < POLL_OPTIONS_MIN {
            return Err(PollProblem::TooFewAnswers);
        }
        if self.options.len() > POLL_OPTIONS_MAX {
            return Err(PollProblem::TooManyAnswers);
        }
        let options: Vec<&str> = self.options.iter().map(|o| o.trim()).collect();
        if options.iter().any(|o| o.is_empty()) {
            return Err(PollProblem::EmptyAnswer);
        }
        if options.iter().any(|o| o.chars().count() > POLL_ANSWER) {
            return Err(PollProblem::AnswerTooLong);
        }
        if options.iter().enumerate().any(|(i, o)| options.iter().take(i).any(|p| p == o)) {
            return Err(PollProblem::SameAnswerTwice);
        }
        // The brackets, then each answer with its comma.
        let bytes = options.iter().fold(2usize, |n, o| n.saturating_add(json_bytes(o)).saturating_add(1));
        if bytes > OPTIONS_BYTES {
            return Err(PollProblem::AnswersTooLong);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn poll(options: &[&str]) -> NewPoll {
        NewPoll { question: "Which day?".into(), options: options.iter().map(|o| o.to_string()).collect(), ..NewPoll::default() }
    }

    #[test]
    fn a_poll_is_checked_before_it_is_asked() {
        assert_eq!(poll(&["Monday", "Tuesday"]).check(), Ok(()));
        assert_eq!(NewPoll { question: "  ".into(), ..poll(&["a", "b"]) }.check(), Err(PollProblem::NoQuestion));
        assert_eq!(NewPoll { question: "é".repeat(POLL_QUESTION), ..poll(&["a", "b"]) }.check(), Ok(()));
        assert_eq!(NewPoll { question: "é".repeat(POLL_QUESTION + 1), ..poll(&["a", "b"]) }.check(), Err(PollProblem::QuestionTooLong));
        assert_eq!(poll(&["Monday"]).check(), Err(PollProblem::TooFewAnswers));
        assert_eq!(poll(&["Monday", " "]).check(), Err(PollProblem::EmptyAnswer));
        assert_eq!(poll(&["Monday", " Monday "]).check(), Err(PollProblem::SameAnswerTwice));
        assert_eq!(poll(&["a", &"b".repeat(POLL_ANSWER)]).check(), Ok(()));
        assert_eq!(poll(&["a", &"b".repeat(POLL_ANSWER + 1)]).check(), Err(PollProblem::AnswerTooLong));
        let many: Vec<String> = (0..=POLL_OPTIONS_MAX).map(|i| i.to_string()).collect();
        assert_eq!(NewPoll { options: many.clone(), ..poll(&[]) }.check(), Err(PollProblem::TooManyAnswers));
        assert_eq!(NewPoll { options: many.into_iter().take(POLL_OPTIONS_MAX).collect(), ..poll(&[]) }.check(), Ok(()));
    }

    /// The server counts bytes of JSON, not characters: twenty answers of 500 emojis are within
    /// every count of characters and refused here, where the user is told, not by the server.
    #[test]
    fn answers_are_counted_as_the_server_does() {
        let filled =
            |c: &str, n: usize| NewPoll { options: (0..POLL_OPTIONS_MAX).map(|i| format!("{i:02}{}", c.repeat(n - 2))).collect(), ..poll(&[]) };
        assert_eq!(filled("a", POLL_ANSWER).check(), Ok(()));
        assert_eq!(filled("\u{1F600}", POLL_ANSWER).check(), Err(PollProblem::AnswersTooLong));
        // Twenty of 500 accented letters are just within it.
        assert_eq!(filled("é", POLL_ANSWER).check(), Ok(()));
        assert_eq!(json_bytes("é"), 2 + 6);
        assert_eq!(json_bytes("\u{1F600}/\"\n"), 2 + 12 + 2 + 2 + 6);
    }

    #[test]
    fn what_is_typed_is_trimmed_and_the_empty_end_let_go() {
        let typed =
            NewPoll { question: " Which day? ".into(), options: vec![" Monday".into(), "".into(), "Tuesday ".into(), " ".into()], ..poll(&[]) };
        let asked = typed.trimmed();
        assert_eq!(
            (asked.question.as_str(), asked.options.as_slice()),
            ("Which day?", ["Monday".to_string(), "".into(), "Tuesday".into()].as_slice())
        );
        assert_eq!(asked.check(), Err(PollProblem::EmptyAnswer), "one left empty between two isn't let go");
    }

    #[test]
    fn a_share_is_of_the_voters_and_never_divides_by_zero() {
        assert_eq!((share_of(2, 7), share_of(5, 7)), (Some(29), Some(71)));
        assert_eq!(share_of(0, 0), None);
        assert_eq!(share_of(3, 0), None);
        assert_eq!(share_of(9, 7), Some(100), "a count past the voters");
        assert_eq!(share_of(u32::MAX, u32::MAX), Some(100));
        assert_eq!(share_of(1, 3), Some(33));
    }

    #[test]
    fn a_vote_names_answers_there_are_each_once_and_no_more_than_allowed() {
        let p = TalkPoll { id: 7, options: vec!["a".into(), "b".into(), "c".into()], max_votes: 1, ..TalkPoll::default() };
        assert!(p.choice_ok(&[0]) && p.choice_ok(&[2]) && p.choice_ok(&[]));
        assert!(!p.choice_ok(&[3]) && !p.choice_ok(&[u32::MAX]) && !p.choice_ok(&[0, 1]));
        let any = TalkPoll { max_votes: 0, ..p.clone() };
        assert!(any.choice_ok(&[0, 1, 2]) && !any.choice_ok(&[1, 1]));
        assert!(p.votable());
        assert!(!TalkPoll { closed: true, ..p.clone() }.votable() && !TalkPoll { cut: true, ..p.clone() }.votable());
        assert_eq!((p.votes_of(0), TalkPoll { votes: Some(vec![4]), ..p }.votes_of(2)), (None, Some(0)));
    }

    #[test]
    fn a_polls_number_is_plain_digits_above_zero() {
        assert_eq!(poll_number("42"), Some(42));
        assert_eq!(poll_number("9223372036854775807"), Some(i64::MAX));
        for bad in ["", "0", "007", "-1", "+1", " 1", "1/2", "../1", "9223372036854775808", "12345678901234567890", "١٢"] {
            assert_eq!(poll_number(bad), None, "{bad:?}");
        }
    }
}
