// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The user's own files on their Nextcloud, to be attached to a message: what a folder holds
//! ([`Nextcloud::dav_list`], read by [`listing_of`]).
//!
//! What is hostile here: everything in a listing comes from the server. An entry is kept only
//! when its address is under the user's own files and its path is made of plain segments; its name
//! loses its control and direction characters; the entries and the answer are capped. The log
//! names the request and the status, never a path or a name.

use quatrelle_model::job::cloud::{CloudEntry, Listing, MAX_ENTRIES};

use super::*;

mod listing;

pub use listing::listing_of;

#[cfg(test)]
mod tests;
