// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The images shared in an open conversation, as the engine keeps them: asked of the service's worker
//! for what the window shows, answered into a queue the window empties every frame, and those the worker
//! said can't be had. Talk's (`talk/previews.rs`) and Webex's (`webex/pictures.rs`), each deciding what
//! may be asked for; in memory only, and gone with the conversation.
//!
//! * Each is asked once: at most [`FLIGHT_MAX`] at a time, one past it isn't asked yet (the window
//!   asks again). A refusal is remembered: it is not asked again, and shown as nothing. A "later"
//!   (nothing could be asked now) is asked again when the service is back up.
//! * The answers wait for the window within [`PICTURES_MAX`] pictures and [`PICTURE_BYTES_MAX`]
//!   bytes, each at most what its service allows; an answer to nothing asked is dropped.

use std::collections::{HashSet, VecDeque};

use quatrelle_model::pim::talk::PreviewAnswer;
use quatrelle_model::pim::teams::Picture;

use super::teams::{PICTURE_BYTES_MAX, PICTURES_MAX};

/// The most images asked of the worker and not answered, for the open conversation.
const FLIGHT_MAX: usize = 16;
/// The most images remembered as asked: past it the memory is made anew.
const ASKED_MAX: usize = 5_000;
/// The most images waiting to be asked again once the service is back up.
const LATER_MAX: usize = 200;

/// What the engine holds of an open conversation's images.
#[derive(Default)]
pub(super) struct Previews {
    /// Asked and not answered, answered and not taken, or refused (never asked again).
    asked: HashSet<Picture>,
    /// Asked of the worker, and not answered.
    flight: HashSet<Picture>,
    /// Said "later" by the worker: asked again when the service is up.
    later: Vec<Picture>,
    /// Answered, for the window to take.
    pictures: VecDeque<(Picture, Vec<u8>)>,
    /// Said to be had no more, for the window to take.
    refused: VecDeque<Picture>,
}

impl Previews {
    /// Whether `picture` was asked for and not answered yet, answered and not taken, or refused.
    pub(super) fn asked(&self, picture: &Picture) -> bool {
        self.asked.contains(picture)
    }

    /// Whether `picture` is to be asked of the worker now: noted as asked.
    pub(super) fn ask(&mut self, picture: Picture) -> bool {
        if self.flight.len() >= FLIGHT_MAX || self.asked.contains(&picture) {
            return false;
        }
        if self.asked.len() >= ASKED_MAX {
            self.asked.clear();
        }
        self.asked.insert(picture.clone());
        self.flight.insert(picture);
        true
    }

    /// Those answered. One taken may be asked again.
    pub(super) fn take(&mut self) -> Vec<(Picture, Vec<u8>)> {
        let taken: Vec<(Picture, Vec<u8>)> = self.pictures.drain(..).collect();
        for (p, _) in &taken {
            self.asked.remove(p);
        }
        taken
    }

    /// Those that can't be had. They stay asked.
    pub(super) fn take_refused(&mut self) -> Vec<Picture> {
        self.refused.drain(..).collect()
    }

    /// What the worker says of `picture`, `max` bytes at most. Taken only for one asked and not
    /// answered yet.
    pub(super) fn answered(&mut self, picture: Picture, answer: PreviewAnswer, max: usize) {
        if !self.flight.remove(&picture) {
            return;
        }
        match answer {
            PreviewAnswer::Bytes { bytes } if bytes.len() <= max => {
                self.pictures.push_back((picture, bytes));
                let mut held: usize = self.pictures.iter().map(|(_, b)| b.len()).sum();
                while self.pictures.len() > PICTURES_MAX || held > PICTURE_BYTES_MAX {
                    let Some((dropped, b)) = self.pictures.pop_front() else { break };
                    held = held.saturating_sub(b.len());
                    // Never seen by the window: it may be asked again.
                    self.asked.remove(&dropped);
                }
            }
            PreviewAnswer::Bytes { .. } | PreviewAnswer::Refused => {
                if !self.refused.contains(&picture) {
                    self.refused.push_back(picture);
                }
                while self.refused.len() > PICTURES_MAX {
                    // Never seen by the window: it may be asked again (the worker answers at once).
                    if let Some(dropped) = self.refused.pop_front() {
                        self.asked.remove(&dropped);
                    }
                }
            }
            PreviewAnswer::Later => {
                if self.later.len() >= LATER_MAX {
                    let dropped = self.later.remove(0);
                    self.asked.remove(&dropped);
                }
                self.later.push(picture);
            }
        }
    }

    /// Those of `mine` that couldn't be asked are let go, to be asked again by the window.
    pub(super) fn again(&mut self, mine: impl Fn(&Picture) -> bool) {
        let (mine, others): (Vec<Picture>, Vec<Picture>) = std::mem::take(&mut self.later).into_iter().partition(mine);
        self.later = others;
        for picture in mine {
            self.asked.remove(&picture);
        }
    }
}
