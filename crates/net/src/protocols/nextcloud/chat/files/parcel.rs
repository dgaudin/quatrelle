// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Files shared together in a room ([`Job::Parcel`]): all put on the server first, then shared one
//! after the other, the words with the last of them.
//!
//! Not written yet: every file is said not to have gone, and nothing is asked of the server.
//!
//! [`Job::Parcel`]: quatrelle_model::pim::talk::Job::Parcel

use quatrelle_model::pim::talk::{NOT_YET, NewParcel, ParcelLeft};

use super::*;

/// The parcels waiting for their turn, in memory only.
#[derive(Default)]
pub(in super::super) struct Parcels {
    /// How many are on their way or wait.
    going: usize,
}

/// What a parcel's thread tells the worker as it ends.
pub(crate) struct ParcelNews {
    ask: u64,
    left: Vec<ParcelLeft>,
    caption_left: bool,
}

impl Worker {
    /// The files of `parcel` shared in `room` (a token or a row's id).
    pub(in super::super) fn parcel_job(&mut self, _room: &str, ask: u64, parcel: NewParcel) {
        let left = (0u32..).zip(&parcel.files).map(|(file, _)| ParcelLeft { file, why: NOT_YET.into() }).collect();
        self.parcels.going = self.parcels.going.saturating_add(1);
        let _ = self.tx.send(Msg::Parcel(ParcelNews { ask, left, caption_left: parcel.words().is_some() }));
    }

    /// A parcel ended: how it went is told.
    pub(in super::super) fn parcel_news(&mut self, news: ParcelNews) {
        let ParcelNews { ask, left, caption_left } = news;
        self.parcels.going = self.parcels.going.saturating_sub(1);
        self.emit(Event::ParcelDone { account: self.account.clone(), ask, left, caption_left });
    }

    /// The next parcel waiting started, when a place among the transfers is free; at every turn of
    /// the worker, whether or not the server can be asked, and as soon as a transfer ends.
    pub(in super::super) fn parcels_turn(&mut self) {}
}
