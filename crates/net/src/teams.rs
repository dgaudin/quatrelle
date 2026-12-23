// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Microsoft Teams chats, read and written through Microsoft Graph: the first brick of the
//! Teams worker.
//!
//! * [`graph`]: the client for Graph's chat API — the signed-in user, chats, their members and
//!   messages, reactions, soft deletes, marking a chat read, files shared in a chat, hosted
//!   images, photos, presence — and its answers read into the model (`chat_of`, `message_of`…),
//!   each message behind a guard of its own.
//! * [`check`]: the step 0 check a user runs on their own account (`quatrelle-cli teams
//!   check`): counts and yes/no answers only, its test messages deleted on the way out; and,
//!   apart, the teams and channels (`--channels`), read only, and what Graph allows with
//!   someone of another organisation (`--outside`).
//! * `store`: the local copy of the chats (`Teams.quatrelle`), bound to the identity it was made
//!   for, its messages in pages.
//! * `local`: the settings Graph doesn't keep (a favourite, the notifications, a mute, archived,
//!   reminders), kept on this computer only, in a file of their own for each identity.
//! * `limits`: the limiter (Microsoft's per-second limits), the approved cadences and the
//!   slow-down after a 429.
//! * `worker`: the Teams worker, the one thread that talks to Teams: sign-in, the tokens (the
//!   refresh token in the keychain only, [`keyring`]), the account's identity, and the loop the
//!   synchronisation runs in.
//! * `sync`: the synchronisation: the approved cadences, each chat's incremental read, read
//!   state, and the chats Graph refuses or the user left.
//! * `backfill`: the first copy and the history: each chat's older messages read backwards once
//!   the cadences are served, resumed where they stopped, under a disk guard.
//! * `pictures`: hosted images, photos and outside images (on the user's click only), and
//!   presence, fetched for what is on screen; the copy keeps the pictures by their bytes' hash.
//! * `search`: the search of the local copy: an index of its messages' words, kept as the copy
//!   is written and read back in slices, and the chats by their names.
//! * `outbox`: the messages the user sends, kept in the copy and posted in order, a lost answer
//!   checked rather than posted again, what wasn't sent said; and the chats to mark read.
//! * `files`: a file someone shared, downloaded and saved for the user alone, and a file's bytes
//!   sent up to OneDrive, each on a lane of its own without the token.
//! * `meetings`: the Teams meetings of the calendar's appointments, made, changed and deleted one
//!   request at a time, each ask answered once.

pub(crate) mod backfill;
pub mod check;
pub(crate) mod files;
pub mod graph;
pub(crate) mod limits;
pub(crate) mod local;
pub(crate) mod meetings;
pub(crate) mod outbox;
pub(crate) mod people;
pub(crate) mod pictures;
pub(crate) mod search;
pub(crate) mod store;
pub(crate) mod sync;
pub(crate) mod worker;

pub use check::{ChannelCheck, CheckOptions, OutsideCheck, run_channel_check, run_check, run_outside_check};
pub use graph::{Me, OutsideAddress, Page, Range, Stats, TeamsClient, chat_of, member_of, message_of, outside_address, outside_file, presence_of};
#[doc(hidden)]
pub use local::fuzz_teams_local;
#[doc(hidden)]
pub use search::fuzz_teams_index;
#[doc(hidden)]
pub use store::fuzz_teams_copy;
pub use worker::{REFRESH_KEY, keyring};

#[cfg(test)]
mod tests;
