// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A request a fake server holds unanswered until the test lets it go: a client stopped at a
//! known point of its work while the test does something else (the idea of the origin's
//! `fake/holding.rs`). Unlike `stall_on`, the test hears when it has come.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

/// How long a test waits for a held request to come.
const COMES_WITHIN: Duration = Duration::from_secs(30);

/// The server's side: the first request holding `text` waits on it.
pub(crate) struct Hold {
    text: String,
    came: Sender<()>,
    go: Receiver<()>,
}

/// The test's side.
pub(crate) struct Holding {
    came: Receiver<()>,
    go: Sender<()>,
}

impl Hold {
    /// Hold the first request holding `text`.
    pub(crate) fn on(text: &str) -> (Hold, Holding) {
        let (came, came_rx) = channel();
        let (go_tx, go) = channel();
        (Hold { text: text.to_string(), came, go }, Holding { came: came_rx, go: go_tx })
    }

    /// Whether `request` is the one held.
    pub(crate) fn holds(&self, request: &str) -> bool {
        request.contains(self.text.as_str())
    }

    /// Say the held request has come, and wait until the test lets it go (or drops its side).
    pub(crate) fn wait(self) {
        let _ = self.came.send(());
        let _ = self.go.recv();
    }
}

impl Holding {
    /// Wait until the held request has come.
    pub(crate) fn came(&self) {
        assert!(self.came.recv_timeout(COMES_WITHIN).is_ok(), "the request held never came");
    }

    /// Let it go: it's answered.
    pub(crate) fn go(self) {
        let _ = self.go.send(());
    }
}
