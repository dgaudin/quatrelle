// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The sources the rules wait for, read away from the window's thread where it has another one
//! for it: a stranger's message may be long, and take its time to read. The CLI and the tests
//! read them at once, as with the open message (`opening/prepare.rs`).

use mime::Ruled;

use super::running::{READ_BYTES_MAX, READS_MAX, SOURCE_MAX};
use super::*;

/// How long a batch is waited for, in seconds.
const READ_WAIT: i64 = 120;

/// What the rules read of a source; `None` when it's too long, or can't be read (someone else's
/// parser on a stranger's message: a panic in it is a source not read).
pub(super) fn read(raw: &[u8]) -> Option<Ruled> {
    if raw.len() > SOURCE_MAX {
        return None;
    }
    std::panic::catch_unwind(|| mime::ruled(raw)).ok().flatten()
}

/// Some messages whose source is here, to read on any thread.
pub struct RuleWork {
    store: Option<Store>,
    messages: Vec<(MessageKey, Option<Arc<[u8]>>)>,
}

/// What [`RuleWork::run`] read, for [`Session::finish_rules_read`].
pub struct RuleRead {
    done: Vec<Read>,
    /// Those left for the next time.
    left: Vec<MessageKey>,
}

struct Read {
    key: MessageKey,
    /// `None`: not here after all.
    raw: Option<Arc<[u8]>>,
    ruled: Option<Ruled>,
}

impl RuleWork {
    /// Read them, as many as fit in one go.
    pub fn run(self) -> RuleRead {
        let mut out = RuleRead { done: Vec::new(), left: Vec::new() };
        let mut bytes = 0usize;
        for (key, raw) in self.messages {
            if bytes >= READ_BYTES_MAX {
                out.left.push(key);
                continue;
            }
            let raw = raw.or_else(|| self.store.as_ref().and_then(|s| s.read_body(&key)).map(Arc::from));
            bytes = bytes.saturating_add(raw.as_ref().map_or(0, |r| r.len()));
            let ruled = raw.as_deref().and_then(read);
            out.done.push(Read { key, raw, ruled });
        }
        out
    }
}

impl Session {
    /// The sources the rules wait for that are here, to read on another thread and give back to
    /// [`Session::finish_rules_read`]; one batch at a time. `None` when there are none, or when
    /// they're read here.
    pub fn take_rules_work(&mut self) -> Option<RuleWork> {
        if !self.body.defer || self.rules_work.held.is_empty() || self.rules_work.held.iter().any(|h| h.reading) {
            return None;
        }
        let now = self.clock.now;
        let mut messages = Vec::new();
        for i in 0..self.rules_work.held.len() {
            let Some(h) = self.rules_work.held.get(i).filter(|h| !h.fetching && (h.raw.is_some() || h.next <= now)) else { continue };
            let raw = h.raw.clone().or_else(|| self.held_source(&h.key).map(HeldSource::shared));
            // (Looked for by the clock's step, not at every frame.)
            if raw.is_none() && h.here != Some(true) {
                continue;
            }
            messages.push((h.key.clone(), raw));
            if let Some(h) = self.rules_work.held.get_mut(i) {
                h.reading = true;
            }
            if messages.len() >= READS_MAX {
                break;
            }
        }
        (self.rules_work.waited, self.rules_work.counted) = (0, now);
        (!messages.is_empty()).then(|| RuleWork { store: self.store.clone(), messages })
    }

    /// What was read on another thread: the rules run on those messages.
    pub fn finish_rules_read(&mut self, read: RuleRead) {
        for h in self.rules_work.held.iter_mut().filter(|h| read.left.contains(&h.key)) {
            h.reading = false;
        }
        for r in read.done {
            if r.raw.is_none() {
                // Gone from the cache since: asked for again.
                self.rules_unread(&r.key);
                continue;
            }
            while let Some(i) = self.rules_work.held.iter().position(|h| h.key == r.key && h.reading) {
                self.rules_settle_read(i, r.raw.as_deref().zip(r.ruled.as_ref()));
            }
        }
    }

    /// A batch that never comes back (a message that takes for ever to read) holds the rules for
    /// no other: past [`READ_WAIT`], what its messages say isn't known, and that's said.
    pub(super) fn rules_read_late(&mut self) {
        if !self.rules_work.held.iter().any(|h| h.reading) {
            return;
        }
        let now = self.clock.now;
        // A computer that slept in between hasn't waited all that while.
        let passed = now.saturating_sub(self.rules_work.counted).clamp(0, READ_WAIT / 2);
        (self.rules_work.waited, self.rules_work.counted) = (self.rules_work.waited.saturating_add(passed), now);
        if self.rules_work.waited < READ_WAIT {
            return;
        }
        let mut n = 0usize;
        while let Some(i) = self.rules_work.held.iter().position(|h| h.reading) {
            self.rules_settle_read(i, None);
            n = n.saturating_add(1);
        }
        log::warn!("rules: {n} messages took too long to read");
        self.notice_with(
            "Some mail took too long to read ({n}): rules that look at its text or headers did nothing with it",
            &[("n", &n.to_string())],
            true,
        );
    }

    /// No thread reads for the rules any more: what one had is read here.
    pub(in crate::session) fn rules_read_here(&mut self) {
        for h in &mut self.rules_work.held {
            h.reading = false;
        }
    }

    fn rules_unread(&mut self, key: &MessageKey) {
        for h in self.rules_work.held.iter_mut().filter(|h| h.key == *key) {
            h.fetching = true;
        }
        self.rules_body_failed(key);
        for h in self.rules_work.held.iter_mut().filter(|h| h.key == *key) {
            h.reading = false;
        }
    }
}
