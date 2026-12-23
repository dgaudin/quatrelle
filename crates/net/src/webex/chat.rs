// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Webex's spaces and messages: the only code that asks Webex about them, and that holds their copy on
//! this computer. One thread, `worker`, asks for one thing at a time; the rest is what it does.
//!
//! * [`api`]: the requests, over the client everything that asks Webex shares, and why one failed.
//! * [`pace`]: how often Webex may be asked.
//! * [`store`]: the copy kept for whoever is signed in.
//! * [`read`]: Webex's answers read into the common types, as hostile text.
//! * [`sync`]: the list, the open space, what moved while nobody looked.
//! * [`outbox`]: what is written here, sent once and no more.
//! * [`files`]: the names of the files shared, one fetched, one sent.
//! * [`people`]: who the directory finds, and the names of those who wrote.
//!
//! What is only supposed of Webex is in [`quatrelle_model::pim::webex::assumed`], and nowhere here.

mod api;
mod files;
mod outbox;
mod pace;
mod people;
mod read;
mod store;
mod sync;
pub(crate) mod worker;

pub use read::fuzz_answers;
pub use store::fuzz_copy;

#[cfg(test)]
pub(crate) use store::account_name as store_name;
#[cfg(test)]
pub(crate) mod tests;
