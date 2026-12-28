// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The user's own files on their Nextcloud, to be attached to a message: what a folder holds
//! ([`Nextcloud::dav_list`], read by [`listing_of`]), what is found across them all by its name, by
//! its date or by its star ([`Nextcloud::dav_find`], read by [`files_found_of`]), and public links to a file with the rights
//! the server keeps ([`Nextcloud::link_create`], read by [`link_of`]; what the server lets links
//! be: [`link_policy_of`]).
//!
//! What is hostile here: everything in a listing comes from the server. An entry is kept only
//! when its address is under the user's own files and its path is made of plain segments; its name
//! loses its control and direction characters; the entries and the answer are capped. A share's
//! answer is read in bounded fields, its token checked; a link the server made more open than
//! asked is taken off. The log names the request and the status, never a path, a name or a
//! link's password, nor what is looked for.

use quatrelle_model::job::cloud::{CloudEntry, Listing, MAX_ENTRIES};

use super::*;

mod finding;
mod links;
mod listing;

pub use finding::files_found_of;
pub use links::{link_of, link_policy_of};
pub use listing::listing_of;

#[cfg(test)]
mod finding_tests;
#[cfg(test)]
mod tests;
