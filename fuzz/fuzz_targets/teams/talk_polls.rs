// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a Nextcloud server says of a poll: never a panic, within the model's bounds. Its number is
//! above 0, its question and answers are on one line within their lengths, the counts are one for
//! each answer; the user's votes are numbers of its answers, each once, and those of the names too,
//! none of them for an anonymous poll. One that isn't whole takes no vote from here: the beginning
//! of an answer too long to be read is one, and as well bounded.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::pim::talk::{POLL_ANSWER, POLL_NAMES, POLL_OPTIONS_READ, POLL_QUESTION, TalkPoll};
use quatrelle_model::pim::teams::{Sender, short_line};
use quatrelle_net::nextcloud::{poll_begun, poll_of};

fuzz_target!(|data: &[u8]| {
    if let Ok(p) = poll_of(data) {
        bounded(&p);
    }
    if let Ok(p) = poll_begun(data) {
        assert!(p.cut);
        bounded(&p);
    }
});

fn bounded(p: &TalkPoll) {
    assert!(p.id > 0, "{}", p.id);
    assert!(!p.question.is_empty() && p.question.chars().count() <= POLL_QUESTION && short_line(&p.question, POLL_QUESTION) == p.question);
    assert!(!p.options.is_empty() && p.options.len() <= POLL_OPTIONS_READ);
    assert!(p.options.iter().all(|o| o.chars().count() <= POLL_ANSWER && short_line(o, POLL_ANSWER) == *o));
    assert!(p.votes.as_ref().is_none_or(|v| v.len() == p.options.len()));
    let here = |n: u32| usize::try_from(n).is_ok_and(|n| n < p.options.len());
    assert!(p.mine.iter().all(|n| here(*n)) && p.mine.windows(2).all(|w| w[0] < w[1]), "{:?}", p.mine);
    assert!(p.details.len() <= POLL_NAMES && (!p.anonymous || p.details.is_empty()));
    assert!(p.details.iter().all(|(n, who)| here(*n) && *who != Sender::Nobody));
    assert!(!(p.votable() && (p.cut || p.closed)));
}
