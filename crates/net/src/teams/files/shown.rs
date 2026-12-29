// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The image of a file shared, for the window to show with its message: fetched on a lane of its own
//! (`teams-shown`), so that neither a slow server nor a big image holds the messages or a file the user
//! opens. One at a time: the next one's address is asked of Graph once this one is said.
//!
//! What is hostile here: the server's answer. It is fetched as a file to save is (`download.rs`): from an
//! address [`transfer_url`](crate::teams::graph::transfer_url) took, on the internet only, without the
//! token, watched for the cancel and the floor, no redirect followed; its bytes are counted as they come,
//! whatever its length says, and held in memory alone. Nothing of the address is ever said.

use super::*;
use crate::http::{self, Request, Response};
use crate::teams::graph::address;

/// Why an image didn't come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Missed {
    /// The network, or a server that asks to wait: it may come later.
    Later,
    /// Refused, not there, too big, too slow, or redirected.
    No,
}

/// What the images' lane is handed.
pub(super) struct Look {
    ticket: u64,
    picture: Picture,
    tries: u8,
    from: Url,
    max: usize,
    base: String,
    floor: (u64, Duration),
    cancel: Arc<AtomicBool>,
}

impl Task for Look {
    fn ticket(&self) -> u64 {
        self.ticket
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    fn broken(&self) -> Done {
        Done::Shown { picture: self.picture.clone(), tries: self.tries, got: Err(Missed::No) }
    }

    fn run(self, _: &Sender<Word>) -> Done {
        let got = fetch_image(&self.from, &self.base, &self.cancel, self.floor, self.max);
        Done::Shown { picture: self.picture, tries: self.tries, got }
    }
}

impl Transfers {
    /// Whether an image is under way: the next one waits.
    pub(crate) fn showing(&self) -> bool {
        self.shown.is_some()
    }

    /// Whether it is `picture`.
    pub(crate) fn shows(&self, picture: &Picture) -> bool {
        self.shown.as_ref().is_some_and(|f| f.key.0 == *picture)
    }

    /// `picture` fetched from `from` (an address [`transfer_url`](super::super::graph::transfer_url)
    /// took), at most `max` bytes, for a client whose API is at `base`: false when one is under way
    /// already, or the lane can't be had.
    pub(crate) fn show(&mut self, picture: Picture, tries: u8, from: Url, max: usize, base: &str, floor: (u64, Duration)) -> bool {
        if self.showing() {
            return false;
        }
        if self.look.is_none() {
            self.look = lane("teams-shown", self.words.0.clone());
        }
        let flight = self.flight((picture.clone(), tries));
        let task = Look { ticket: flight.ticket, picture, tries, from, max, base: base.to_string(), floor, cancel: flight.cancel.clone() };
        let handed = self.look.as_ref().is_some_and(|lane| lane.send(task).is_ok());
        if handed {
            self.shown = Some(flight);
        } else {
            self.look = None;
        }
        handed
    }

    /// The image under way cancelled and let go, if there is one: which, and the tries it had. Nothing of
    /// it is heard after.
    pub(super) fn let_go_shown(&mut self) -> Option<(Picture, u8)> {
        let flight = self.shown.take()?;
        flight.cancel.store(true, Ordering::SeqCst);
        Some(flight.key)
    }
}

/// The bytes at `from`, `max` at most, on a connection as a download's ([`connected`]). Anything but a 200 is
/// a refusal, a redirect too; past `max` nothing is kept, and nothing is read when its length says so.
pub(crate) fn fetch_image(from: &Url, base: &str, cancel: &Arc<AtomicBool>, floor: (u64, Duration), max: usize) -> Result<Vec<u8>, Missed> {
    let tail = host_tail(&from.host);
    let mut bytes = Vec::new();
    let out = &mut bytes;
    let got = connected(base, from, cancel, floor).and_then(|mut s| {
        http::exchange_into(&mut s, &Request::get(&address(from), max), from, move |head: &Response| {
            let said = head.header("Content-Length").and_then(|l| l.trim().parse::<u64>().ok());
            if said.is_some_and(|n| n > u64::try_from(max).unwrap_or(u64::MAX)) {
                return Err(NetError::Protocol("an image past its cap".into()));
            }
            Ok((head.status == 200).then_some(out))
        })
    });
    match got {
        Ok(head) if head.status == 200 => {
            log::info!("teams: the image of a file from {tail}: {} bytes", bytes.len());
            Ok(bytes)
        }
        Ok(head) => {
            log::info!("teams: the image of a file from {tail} wasn't given (HTTP {})", head.status);
            Err(if matches!(head.status, 429 | 500 | 502..=504) { Missed::Later } else { Missed::No })
        }
        Err(e) => {
            log::info!("teams: the image of a file from {tail} didn't come: {}", kind(&e));
            Err(match e {
                // The floor; a server that doesn't answer may later.
                NetError::Io(io) if io.to_string() == watched::TOO_SLOW => Missed::No,
                NetError::Io(_) | NetError::Tls(_) | NetError::Closed(_) => Missed::Later,
                _ => Missed::No,
            })
        }
    }
}
