// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Copying a folder within an account ([`super::Job::CopyFolder`]): how much one step copies,
//! and how big a copy may be. A copy is the user's own act on their own mailbox, but one click
//! on a folder holding years of mail and hundreds of folders would keep the connection busy for
//! hours: past these it's refused, saying why, before anything is made.

use serde::{Deserialize, Serialize};

pub mod transfer;

/// The most messages one step copies (`UID COPY` of a set of UIDs): a step is short, so the
/// opened messages and the changes waiting go between two of them.
pub const COPY_BATCH: usize = 500;

/// The most folders one copy makes (the folder and every folder in it).
pub const COPY_MAX_FOLDERS: usize = 200;

/// The deepest a copied folder may be below the one copied.
pub const COPY_MAX_DEPTH: usize = 12;

/// The most messages one copy takes along (as the folders count them, and as the server says
/// at each folder's first step).
pub const COPY_MAX_MESSAGES: u64 = 50_000;

/// Where an IMAP folder copy stood when the server last answered a step of it: what the copy's
/// folder held (`held`) and the UID it would give next (`next`), and the folder copied as it was
/// then: how many messages it held (`source`) and the UID it would give next (`source_next`).
/// Zero: not known. A step tried again after its answer was lost holds the server to this: it
/// takes the batch before as copied only when that batch, and nothing else, arrived since, and
/// the folder copied hasn't changed; nothing arrived, it copies the batch; anything else stops
/// the copy, saying so — never a message taken as copied that isn't.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopyMark {
    pub held: u32,
    pub next: u32,
    pub source: u32,
    pub source_next: u32,
}
