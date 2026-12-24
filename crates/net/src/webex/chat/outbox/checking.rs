// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message that may have gone: its answer was lost, or Quatrelle ended before it came; or the copy it was
//! read back from says that it waits, and may be older than what became of it. Its space is read again, two
//! pages of it at most, for it.
//!
//! * Found: a message of the user's that isn't one of those known before, nor another one sent since;
//!   created once this one was sent, by Webex's clock; an answer to the same message, with as many files
//!   and the same words. It went.
//! * Not there, in a time read whole, Webex's own: a listing may be behind what was just done ([`LAG_MS`]),
//!   so it is looked for once more after that long. Then its writer decides; it is sent again by itself,
//!   [`TRIES`] times in all, only once a real Webex showed that this proves it isn't there
//!   ([`ABSENCE_IS_PROOF`](quatrelle_model::pim::webex::assumed::ABSENCE_IS_PROOF)). One that never went,
//!   as the copy says as well, goes.
//! * Anything else is a doubt, and its writer decides whatever is proven: more came since than was read; a
//!   message that is nearly this one (other words, or created just before by a clock that may differ); a
//!   file.

use std::time::Duration;

use quatrelle_mime::rich::webex::{WebexBody, webex_text, webex_write};
use quatrelle_model::pim::teams::{Attachment, ChatMessage, ChatText, Mention, OutState, Sender, Unsent};
use quatrelle_model::pim::webex::assumed::{EVERYONE, LAG_MS};

use super::*;
use crate::webex::chat::store::spaces::Key;

/// How far Webex's clocks may be from one another, in milliseconds.
pub(super) const MARGIN: i64 = 60_000;
/// The pages of the space read.
const PAGES: usize = 2;
/// How many looks may fail in a row, Webex being there.
const FAILS: u32 = 5;

/// What a look came to.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Look {
    Found(Box<ChatMessage>),
    /// One of them may be it.
    Doubt,
    Absent,
}

/// The message `r`, which may have gone, is looked for.
pub(super) fn look(w: &mut Worker, r: &OutRecord) -> Turn {
    let r = &OutRecord { since: first_sent(w, r), ..r.clone() };
    let page = match sync::fresh_page(w, &r.chat, PAGES) {
        Ok(page) => page,
        Err(e) => {
            failed(w, r, &e);
            return Turn::Worked;
        }
    };
    let from = r.since.saturating_sub(MARGIN);
    // The copy has the page, and what was read since it was sent.
    let there = match w.sync.spaces.get(&r.chat) {
        Some(space) => w.copy.between(space, &Key { at: from.saturating_sub(1), id: "~".into() }, &Key { at: i64::MAX, id: String::new() }),
        None => page,
    };
    let whole = sync::reaches(w, &r.chat, from) && sync::sound(w);
    // By this computer's clock alone, it may be there under a time that seems to be before.
    let whole = whole && w.timed();
    let since = w.server_ms().saturating_sub(r.posted);
    match judged(r, &w.me.id, &there) {
        Look::Found(m) => sent(w, r, *m),
        _ if r.again => afresh(w, r.seq),
        Look::Absent if whole && r.tries == 0 => {
            w.outbox.read_back.remove(&r.seq);
            // It waits for its turn, whatever it was said to be: left as going, it would be looked for again.
            if r.may_be_there() {
                change(w, r.seq, |r| r.state = OutState::Waiting);
                told(w);
            }
        }
        // Else its times are of no use: it was sent at a time that hasn't come, by a clock that moved since,
        // or the copy lies. What is there may seem to be from before it.
        Look::Absent if whole && since >= 0 => match LAG_MS.saturating_sub(since) {
            left @ 1.. => hold(w, r.seq, Duration::from_millis(u64::try_from(left).unwrap_or(0))),
            _ if !w.d.absence_proves || r.file.is_some() || r.tries >= TRIES || !fresh(w, r) => not_sent(w, r.seq, Unsent::Unconfirmed, None),
            _ => {
                log::info!("webex: a message to {} didn't go: it is sent again", hashed(&r.chat));
                w.outbox.read_back.remove(&r.seq);
                change(w, r.seq, |r| r.state = OutState::Waiting);
                told(w);
            }
        },
        _ => not_sent(w, r.seq, Unsent::Unconfirmed, None),
    }
    Turn::Worked
}

/// The space couldn't be read.
fn failed(w: &mut Worker, r: &OutRecord, e: &ApiError) {
    if w.blocked().is_some() {
        return after_others(w, r.seq);
    }
    let fails = w.outbox.holds.get(&r.seq).map_or(0, |h| h.fails).saturating_add(1);
    if r.again {
        afresh(w, r.seq);
    } else if *e == ApiError::Gone && r.tries == 0 {
        not_sent(w, r.seq, Unsent::Left, Some(404));
    } else if matches!(e, ApiError::Forbidden | ApiError::Gone) || fails >= FAILS {
        not_sent(w, r.seq, Unsent::Unconfirmed, None);
    } else {
        let wait = w.d.timing.back_off.saturating_mul(1 << fails.min(FAILS));
        hold(w, r.seq, wait);
        w.outbox.holds.entry(r.seq).or_default().fails = fails;
    }
}

/// Its writer said to send it whatever became of it: as one never sent.
pub(super) fn afresh(w: &mut Worker, seq: u64) {
    w.outbox.read_back.remove(&seq);
    change(w, seq, |r| {
        (r.tries, r.again, r.state) = (1, false, OutState::Waiting);
        r.unsent_once();
    });
    told(w);
}

/// Whether one of `page`, the oldest first, is `r`, of the user `me`.
pub(super) fn judged(r: &OutRecord, me: &str, page: &[ChatMessage]) -> Look {
    let (words, files) = (words_sent(r), usize::from(r.file.is_some()));
    let mut doubt = false;
    for m in page {
        let mine = match &m.sender {
            Sender::User { id, .. } => id == me,
            // Webex doesn't say whose it is.
            _ => false,
        };
        let anyones = mine || m.sender == Sender::Nobody;
        if !anyones || m.deleted.is_some() || m.created < r.since.saturating_sub(MARGIN) || r.known.contains(&m.id) {
            continue;
        }
        let after = m.created >= r.since;
        if m.unshowable {
            doubt |= after;
            continue;
        }
        if m.attachments.iter().filter(|a| matches!(a, Attachment::Shared { .. })).count() != files {
            continue;
        }
        let place = m.thread.as_ref().map(|t| t.root.as_str()) == r.reply_to.as_deref();
        let same = words.contains(&words_of(&m.body, &m.mentions)) || words.contains(&letters(&m.body.plain()));
        if mine && after && place && same {
            return Look::Found(Box::new(m.clone()));
        }
        doubt |= same || (after && place);
    }
    if doubt { Look::Doubt } else { Look::Absent }
}

/// The words of `r` as they may be read back: as they were written, and as they were sent.
fn words_sent(r: &OutRecord) -> Vec<String> {
    let NewText { body, mentions } = &r.text;
    let people: Vec<String> = mentions.iter().filter_map(|m| m.user_id.clone()).collect();
    let read = webex_write(body, mentions).ok().map(|out| {
        let (markdown, text) = if out.markdown { (Some(out.words.as_str()), None) } else { (None, Some(out.words.as_str())) };
        webex_text(&WebexBody { html: None, markdown, text, people: &people, everyone: people.iter().any(|p| p == EVERYONE) })
    });
    let read = read.map(|t| words_of(&t.body, &t.mentions));
    [words_of(body, mentions), letters(&body.plain())].into_iter().chain(read).collect()
}

/// The letters of a text, each mention by whose it is: Webex says their name its own way.
fn words_of(body: &ChatText, mentions: &[Mention]) -> String {
    let mut out = String::new();
    for run in body.blocks.iter().flat_map(|b| &b.runs) {
        match run.mention.and_then(|id| mentions.iter().find(|m| m.id == id)).and_then(|m| m.user_id.as_deref()) {
            Some(who) => out.extend(["<@", who, ">"]),
            None => out.push_str(&letters(&run.text)),
        }
    }
    out
}

/// `text` without its white space, which a server lays out its own way.
fn letters(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace() && !c.is_control()).collect()
}
