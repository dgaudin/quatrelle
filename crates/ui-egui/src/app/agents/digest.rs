// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The message an AI agent's Send sends, digested off the window's thread (adapted from upstream
//! 9d94ce4f, GHSA-j6hp-9m89-5m2c): Allow sends the message the user was asked about and no other,
//! compared by [`Compose::send_digest`], its files and pictures by their bytes. Digested in the
//! window, those bytes took its thread at the question and again at Allow, a frame and more for
//! tens of megabytes. Now a copy of the message (made once, here, as a draft's copy is) is
//! digested on the writing lane, and Allow waits for it: allowed, the message as it is then is
//! digested the same way, and it goes once both digests are there and the same, the message
//! still as it was digested. Changed, it's asked about again. With no lane (the browser), the
//! digest is made here, as before.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use quatrelle_engine::Compose;

use super::*;

/// A message's digest ([`Compose::send_digest`]), made on a lane: there once it's made.
#[derive(Clone, Debug, Default)]
pub(crate) struct SendDigest {
    made: Arc<OnceLock<String>>,
    /// Set once it's no longer wanted: the work, if it hasn't started, does nothing.
    cancelled: Arc<AtomicBool>,
}

impl SendDigest {
    /// The digest, once it's made.
    fn made(&self) -> Option<&str> {
        self.made.get().map(String::as_str)
    }

    /// No longer wanted.
    pub(super) fn stop(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

/// A Send allowed, waiting for the message as it was then to be digested, and compared with the
/// one asked about.
#[derive(Clone)]
pub(crate) struct Allowing {
    /// With Always allow.
    always: bool,
    /// The message as it was at Allow: what its digest is of.
    message: Arc<Compose>,
    /// Its digest, being made.
    digest: SendDigest,
}

impl Allowing {
    pub(super) fn stop(&self) {
        self.digest.stop();
    }
}

impl std::fmt::Debug for Allowing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Not the message: its files' bytes.
        f.debug_struct("Allowing").field("always", &self.always).field("digest", &self.digest).finish_non_exhaustive()
    }
}

impl MailApp {
    /// The digest of `message`, made on the writing lane (here, with no lane), ahead of the work
    /// waiting there: a question waits for it.
    fn digest_of(&mut self, message: Arc<Compose>) -> SendDigest {
        let digest = SendDigest::default();
        let (made, cancelled) = (digest.made.clone(), digest.cancelled.clone());
        let run = Box::new(move || {
            if !cancelled.load(Ordering::Relaxed) {
                let _ = made.set(message.send_digest());
            }
        });
        let work = crate::Work { run, cancelled: digest.cancelled.clone(), first: true };
        if let Err(work) = self.services.background(crate::Lane::Writing, work) {
            (work.run)();
        }
        digest
    }

    /// For a Send, the digest of the message being written, as it is now: what the question is
    /// about. `None` for another command, or with no message being written.
    pub(super) fn sent_digest(&mut self, command: &str) -> Option<SendDigest> {
        if command != "compose.send" {
            return None;
        }
        let message = Arc::new(self.session.compose.clone()?);
        Some(self.digest_of(message))
    }

    /// Allow (`always`: Always allow) on the Send asked about at `i`: the message as it is now
    /// digested on the lane, sent once that's compared with what the question was about
    /// ([`MailApp::agents_allowed`]).
    pub(super) fn allow_send(&mut self, i: usize, always: bool) {
        let Some(message) = self.session.compose.clone().map(Arc::new) else { return };
        let digest = self.digest_of(message.clone());
        if let Some(ask) = self.ui.agents.asks.get_mut(i) {
            ask.allowing = Some(Allowing { always, message, digest });
        }
        self.agents_allowed();
    }

    /// The Sends allowed whose digests have come, each run when the message is the one asked
    /// about (the same digest, the message not changed since Allow, the question's words and
    /// what it acts on as they were), else asked about again as it is now, said changed. Each
    /// frame, and as Allow is given.
    pub(crate) fn agents_allowed(&mut self) {
        let ready =
            |a: &AgentAsk| a.allowing.as_ref().is_some_and(|w| w.digest.made().is_some()) && a.sent.as_ref().is_some_and(|d| d.made().is_some());
        while let Some(i) = self.ui.agents.asks.iter().position(ready) {
            let mut ask = self.ui.agents.asks.remove(i);
            let Some(allowing) = ask.allowing.take() else { continue };
            let (now, acts) = (self.told(&ask.command, &ask.params, None), self.acts_on(&ask.command, &ask.params));
            let same = ask.sent.as_ref().and_then(SendDigest::made) == allowing.digest.made()
                && self.session.compose.as_ref().is_some_and(|c| c.sends_as(&allowing.message))
                && ask.says(&now)
                && acts == ask.acts;
            if same {
                self.agent_allowed(ask, allowing.always);
            } else {
                self.ask_again(&mut ask);
                self.ui.agents.asks.insert(i, ask);
            }
        }
    }

    /// `ask` asked again, as things are now, said changed: its words, what it acts on, and, for a
    /// Send, the message's digest made anew.
    pub(super) fn ask_again(&mut self, ask: &mut AgentAsk) {
        // A sound copied is still the one that would go; one that isn't there any more is copied again.
        let held = ask.held.take().filter(|h| h.made().is_none_or(|m| m.is_ok()));
        ask.stop();
        ask.held = held.or_else(|| self.held_sound(&ask.command, &ask.params));
        let (now, acts) = (self.told(&ask.command, &ask.params, ask.held.as_ref()), self.acts_on(&ask.command, &ask.params));
        ask.tell(now);
        let sent = self.sent_digest(&ask.command);
        (ask.acts, ask.sent, ask.allowing, ask.changed) = (acts, sent, None, true);
    }

    /// Whether a Send allowed is being compared with what it asked about: the window waits.
    pub(super) fn agents_comparing(&self) -> bool {
        self.ui.agents.asks.iter().any(|a| a.allowing.is_some())
    }
}
