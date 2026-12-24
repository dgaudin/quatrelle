// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The messages going out. Each is kept in the copy (`outbox/<seq>.json`) before anything is sent,
//! and goes one at a time, in the order they were made. A message is posted with a reference of
//! its own; if the answer is lost (the connection cut, a server that took long), the room is
//! looked through for that reference before the message is sent again, so it never comes twice.
//! The message is marked as posted before the request goes: a worker that ended in between (the
//! computer shut down) looks for it first when it starts again. One the server breaks on each time holds the
//! rest for a while only ([`stalled`]).

use quatrelle_model::NextcloudError;
use quatrelle_model::pim::talk::{Event, MAX_TEXT, Place, row_id, valid_token};
use quatrelle_model::pim::teams::{Block, BlockKind, ChatText, OutKind, OutState, Outgoing, Run, Unsent};
use serde::{Deserialize, Serialize};

use super::files::Look;
use super::store::Copy;
use super::talk_reference;
use super::worker::{Worker, token_of};

mod changes;
mod later;
#[cfg(test)]
mod later_tests;
mod stalled;
mod threads;
#[cfg(test)]
mod threads_tests;

pub(super) use later::Laters;
pub use later::laters_of;
pub(super) use stalled::Stalls;
pub(super) use threads::unplaced;

/// The most messages waiting to go out.
pub(super) const MAX_OUTBOX: usize = 100;
/// The most messages and gestures not taken that are told, the last ones.
const NOT_TAKEN_MAX: usize = 100;
/// The longest id the engine gives a message.
pub(super) const MAX_LOCAL: usize = 256;
/// The most sends tried in a turn.
const BURST: usize = 20;

/// A message going out, as the copy keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct OutRecord {
    pub(crate) seq: u64,
    /// The room's token.
    pub(crate) token: String,
    pub(crate) local: String,
    pub(crate) text: String,
    /// What the server gives back with the message, to find it again.
    pub(crate) reference: String,
    /// The newest message the copy had when it was made: those after it are looked at.
    pub(crate) since: i64,
    pub(crate) state: OutState,
    /// A request to send it went out (or may have): its answer may have been lost.
    pub(crate) posted: bool,
    /// What it does: a message sent (`text` is it), or a gesture on one (an edit's `text` is the
    /// new one).
    #[serde(default)]
    pub(crate) what: OutKind,
    /// What a sent one answers, and whether anyone is notified: beside the other fields, where
    /// `reply_to` was alone before.
    #[serde(flatten)]
    pub(crate) place: Place,
}

impl OutRecord {
    pub(super) fn going(&self) -> bool {
        !matches!(self.state, OutState::NotSent { .. })
    }
}

fn key(seq: u64) -> String {
    format!("outbox/{seq:020}.json")
}

impl Copy {
    /// The outbox, in order: at most [`MAX_OUTBOX`], those that make sense.
    pub(crate) fn outbox(&self) -> Vec<OutRecord> {
        let mut names = self.names("outbox");
        names.sort();
        let mut all: Vec<OutRecord> = names
            .iter()
            .filter_map(|n| n.strip_suffix(".json").filter(|s| s.len() == 20 && s.bytes().all(|b| b.is_ascii_digit())))
            .filter_map(|s| {
                let r: OutRecord = serde_json::from_slice(&self.read(&format!("outbox/{s}.json"))?).ok()?;
                let ok = format!("{:020}", r.seq) == s
                    && valid_token(&r.token)
                    && r.text.chars().count() <= MAX_TEXT
                    && r.local.chars().count() <= MAX_LOCAL
                    && r.reference.len() <= 64
                    && changes::sound(&r.what)
                    && r.place.sound();
                ok.then_some(r)
            })
            .take(MAX_OUTBOX)
            .collect();
        all.sort_by_key(|r| r.seq);
        all
    }

    pub(crate) fn put_out(&self, r: &OutRecord) -> quatrelle_store::Result<()> {
        let bytes = serde_json::to_vec(r).map_err(|source| quatrelle_store::StoreError::Json { path: "outbox".into(), source })?;
        self.write(&[(key(r.seq), bytes)])
    }

    pub(crate) fn remove_out(&self, seq: u64) -> quatrelle_store::Result<()> {
        self.remove(&key(seq))
    }
}

/// A line as the pending message shows it: each mention `@"id"` as `@id`, without the quotes the
/// server wants (a name isn't kept with the message, the id is what the server takes).
fn unquoted(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find("@\"") {
        let (head, tail) = rest.split_at(at);
        out.push_str(head);
        match tail.get(2..).and_then(|t| t.split_once('"')) {
            Some((id, after)) => {
                out.push('@');
                out.push_str(id);
                rest = after;
            }
            None => {
                rest = tail;
                break;
            }
        }
    }
    out.push_str(rest);
    out
}

/// A text as paragraphs, a line each.
fn chat_text(text: &str) -> ChatText {
    ChatText {
        blocks: text
            .split('\n')
            .take(MAX_TEXT)
            .map(|l| Block { kind: BlockKind::Paragraph, runs: vec![Run { text: unquoted(l), ..Run::default() }] })
            .collect(),
    }
}

impl Worker {
    pub(super) fn load_outbox(&mut self) {
        self.outbox = self.copy.outbox();
        self.next_seq = self.outbox.iter().map(|r| r.seq).max().unwrap_or(0).saturating_add(1);
        if !self.outbox.is_empty() {
            self.emit_outbox();
        }
    }

    fn outgoing(&self, r: &OutRecord) -> Outgoing {
        Outgoing {
            seq: r.seq,
            local: r.local.clone(),
            chat: row_id(&self.account, &r.token),
            body: chat_text(&r.text),
            mentions: Vec::new(),
            what: r.what.clone(),
            parts: Vec::new(),
            state: r.state.clone(),
            thread: r.place.thread.map(|t| t.to_string()),
            title: r.place.title_sent().map(str::to_string),
            page: None,
            refused: Vec::new(),
        }
    }

    /// Where the messages going out stand, those not taken last.
    pub(super) fn emit_outbox(&self) {
        let outgoing: Vec<Outgoing> = self.outbox.iter().chain(&self.not_taken).map(|r| self.outgoing(r)).collect();
        self.emit(Event::Outbox { account: self.account.clone(), outgoing });
    }

    fn save_out(&self, r: &OutRecord) {
        if let Err(e) = self.copy.put_out(r) {
            log::warn!("{}: talk: the outbox couldn't be written: {e}", self.account);
        }
    }

    /// One refused as it came, told as not sent until its user takes it back or sends it again: it has
    /// no place in the outbox, and is kept in memory only, at most [`NOT_TAKEN_MAX`] of them.
    fn turn_away(&mut self, r: OutRecord) {
        self.not_taken.retain(|o| o.local != r.local);
        self.not_taken.push(r);
        let over = self.not_taken.len().saturating_sub(NOT_TAKEN_MAX);
        self.not_taken.drain(..over);
        self.emit_outbox();
    }

    /// A message to send: kept, then sent in its turn. One that can't be is told as not sent.
    pub(super) fn send_job(&mut self, room: &str, local: String, text: String, place: Place) {
        if self.outbox.iter().any(|r| r.local == local) {
            return;
        }
        let token = token_of(room);
        let refuse = |reason: Unsent| OutRecord {
            seq: 0,
            token: token.clone().unwrap_or_default(),
            local: local.chars().take(MAX_LOCAL).collect(),
            text: text.clone(),
            reference: String::new(),
            since: 0,
            state: OutState::NotSent { reason, code: None },
            posted: false,
            what: OutKind::Send,
            // It is still that of its thread.
            place: place.clone().kept(),
        };
        let refused = if text.trim().is_empty() || token.is_none() || unplaced(&place).is_some() {
            Some(Unsent::Refused)
        } else if text.chars().count() > MAX_TEXT {
            Some(Unsent::TooLong)
        } else if self.outbox.len() >= MAX_OUTBOX {
            Some(Unsent::TooMany)
        } else {
            None
        };
        if let Some(reason) = refused {
            let r = refuse(reason);
            return self.turn_away(r);
        }
        let Some(token) = token else { return };
        let since = self.rooms.get(&token).map_or(0, |r| r.newest);
        let r = OutRecord {
            seq: self.next_seq,
            token,
            local,
            text,
            reference: talk_reference(),
            since,
            state: OutState::Waiting,
            posted: false,
            what: OutKind::Send,
            place: place.kept(),
        };
        self.next_seq = self.next_seq.saturating_add(1);
        self.save_out(&r);
        self.outbox.push(r);
        self.emit_outbox();
    }

    /// Send again what wasn't sent: it goes in its place in the order.
    pub(super) fn retry_job(&mut self, local: &str) {
        if let Some(i) = self.not_taken.iter().position(|r| r.local == local) {
            let r = self.not_taken.remove(i);
            return match r.what {
                OutKind::Send => self.send_job(&r.token, r.local, r.text, r.place),
                what => self.change_job(&r.token, r.local, what, r.text),
            };
        }
        let Some(i) = self.outbox.iter().position(|r| r.local == local && matches!(r.state, OutState::NotSent { .. })) else { return };
        self.outbox[i].state = OutState::Waiting;
        let r = self.outbox[i].clone();
        self.save_out(&r);
        self.emit_outbox();
    }

    /// What wasn't sent, deleted.
    pub(super) fn discard_job(&mut self, local: &str) {
        if let Some(i) = self.not_taken.iter().position(|r| r.local == local) {
            self.not_taken.remove(i);
            return self.emit_outbox();
        }
        let Some(i) = self.outbox.iter().position(|r| r.local == local && matches!(r.state, OutState::NotSent { .. })) else { return };
        let r = self.outbox.remove(i);
        if let Err(e) = self.copy.remove_out(r.seq) {
            log::warn!("{}: talk: the outbox couldn't be written: {e}", self.account);
        }
        self.retarget(&r, None);
        self.emit_outbox();
    }

    /// The messages of a room that is gone can't be sent.
    pub(super) fn room_left(&mut self, token: &str) {
        let mut any = false;
        for i in 0..self.outbox.len() {
            if self.outbox[i].token == token && !matches!(self.outbox[i].state, OutState::NotSent { .. }) {
                self.outbox[i].state = OutState::NotSent { reason: Unsent::Left, code: None };
                let r = self.outbox[i].clone();
                self.save_out(&r);
                any = true;
            }
        }
        if any {
            self.emit_outbox();
        }
    }

    fn not_sent(&mut self, seq: u64, reason: Unsent, code: Option<String>) {
        let Some(i) = self.outbox.iter().position(|r| r.seq == seq) else { return };
        self.outbox[i].state = OutState::NotSent { reason, code };
        let r = self.outbox[i].clone();
        self.save_out(&r);
        self.emit_outbox();
    }

    /// It is there, with the id the server gave it (if it said): out of the outbox. A message sent
    /// has its room read at once, and the gestures that wait on it go to its id.
    fn delivered(&mut self, seq: u64, id: Option<i64>) {
        let Some(i) = self.outbox.iter().position(|r| r.seq == seq) else { return };
        let r = self.outbox.remove(i);
        if let Err(e) = self.copy.remove_out(r.seq) {
            log::warn!("{}: talk: the outbox couldn't be written: {e}", self.account);
        }
        self.retarget(&r, id);
        if r.what == OutKind::Send {
            self.dirty.insert(r.token);
        }
        self.emit_outbox();
    }

    /// The messages that are due, one at a time in their order, until one has to wait. One the server
    /// breaks on holds those after it in its room alone, whose order is kept.
    pub(super) fn sends(&mut self) {
        for _ in 0..BURST {
            let Some(r) = self.next_out() else { return };
            let seq = r.seq;
            if self.blocked() || (!self.deliver(r) && !self.held_back(seq)) {
                return;
            }
        }
        self.again = true;
    }

    /// Send one; `false` when it goes on waiting (the server asked, can't be reached, or breaks on it).
    fn deliver(&mut self, r: OutRecord) -> bool {
        if r.what != OutKind::Send {
            return self.deliver_change(r);
        }
        let Some(n) = self.client() else { return false };
        if r.posted {
            match threads::sent_before(&n, &r) {
                Ok(Look::There(id)) => {
                    self.succeeded();
                    self.delivered(r.seq, Some(id));
                    return true;
                }
                Ok(Look::NotThere) => self.succeeded(),
                // Sent again it could be there twice, a thread begun twice: the user says.
                Ok(Look::Unsure) => {
                    self.succeeded();
                    self.not_sent(r.seq, Unsent::Unconfirmed, None);
                    return true;
                }
                Err(NextcloudError::Gone) => {
                    self.gone(&r.token);
                    return true;
                }
                Err(e) => return self.stalled(r.seq, &e),
            }
        }
        // Marked before the request goes: if the worker ends in it, the next one looks first.
        if let Some(i) = self.outbox.iter().position(|o| o.seq == r.seq) {
            self.outbox[i].posted = true;
            let changed = self.outbox[i].state != OutState::Sending;
            self.outbox[i].state = OutState::Sending;
            let kept = self.outbox[i].clone();
            self.save_out(&kept);
            if changed {
                self.emit_outbox();
            }
        }
        // An answer names its message alone, which may have gone with its thread.
        let there = match r.place.thread.filter(|_| r.place.reply_to.is_some()) {
            Some(thread) => n.talk_thread_there(&r.token, thread),
            None => Ok(()),
        };
        match there.and_then(|()| n.talk_post(&r.token, &r.text, &r.reference, &r.place)) {
            Ok((id, common)) => {
                self.succeeded();
                self.mark_answered(&r.token, id, common);
                self.delivered(r.seq, id);
            }
            Err(NextcloudError::TooLong) => self.not_sent(r.seq, Unsent::TooLong, None),
            Err(NextcloudError::Gone) => self.gone(&r.token),
            Err(NextcloudError::Refused { status, .. }) if (400..500).contains(&status) => {
                self.not_sent(r.seq, Unsent::Refused, Some(format!("HTTP {status}")));
            }
            // Its thread is gone, not the room: kept there for the user, never sent elsewhere.
            Err(NextcloudError::ThreadGone) => self.not_sent(r.seq, Unsent::ThreadGone, None),
            Err(NextcloudError::Failed(_)) => self.not_sent(r.seq, Unsent::Refused, None),
            Err(e) => return self.stalled(r.seq, &e),
        }
        true
    }
}
