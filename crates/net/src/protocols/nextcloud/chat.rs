// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Talk's chat over OCS (API v1 for the chat, v4 for the rooms): the rooms, their messages
//! (read by long polling), a message sent and found again, the read marker, a public room made,
//! and the invitations of other servers.
//!
//! Everything the server says is hostile: counts and dates are clamped, names and texts are
//! brought to one line and capped, a token out of Talk's pattern ([`valid_token`]) is never put
//! in a path, and what can't be read is left out, never a panic. Reading never moves the read
//! marker (`setReadMarker=0`, `markNotificationsAsRead=0`): only [`Nextcloud::talk_mark_read`] does.

use quatrelle_model::NextcloudError;
use quatrelle_model::pim::talk::valid_token;
use quatrelle_model::pim::teams::{Sender, one_line};
use rand_core::Rng as _;
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::*;

mod federation;
mod files;
mod gestures;
mod messages;
mod notes;
mod noticing;
mod outbox;
mod reading;
mod requests;
mod rooms;
mod store;
pub(crate) mod worker;
#[cfg(test)]
mod worker_tests;

pub use federation::invitations_of;
pub use files::{avatar_emoji_of, overview_of, preview_kind, shared_of};
pub use gestures::{poll_begun, poll_of, reactors_of};
pub use messages::{Ask, Page, changes_of, messages_of};
pub use notes::{NoteMessage, NotesAnswer, note_message_of, notes_of, suggestions_of};
pub use outbox::laters_of;
pub use requests::{ThreadSaid, hits_of, threads_of};
pub use rooms::{Rooms, found_of, listed_of, members_begun, members_of, own_of, people_of, pinned_of, predefined_of, rooms_of};

/// The latest second kept of a date (the end of the year 9999): a stranger's date can't overflow
/// a sum or a product made with it.
const MAX_SECS: i64 = 253_402_300_799;
/// The longest name, id or word of a server kept, in characters.
const MAX_WORD: usize = 2_048;

/// The path of a room's chat (API v1), for a token of Talk's pattern only.
fn chat_path(token: &str) -> Result<String, NextcloudError> {
    if !valid_token(token) {
        return Err(NextcloudError::Failed("not a Talk conversation".into()));
    }
    Ok(format!("apps/spreed/api/v1/chat/{token}"))
}

/// A whole number out of JSON, 0 when it isn't one (a float, a string, a number too big).
fn int(v: Option<&Value>) -> i64 {
    match v {
        Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_u64().map(|n| i64::try_from(n).unwrap_or(i64::MAX))).unwrap_or(0),
        _ => 0,
    }
}

/// A date in seconds out of JSON, kept within 0 and [`MAX_SECS`].
fn secs(v: Option<&Value>) -> i64 {
    int(v).clamp(0, MAX_SECS)
}

/// A date in seconds out of JSON, in milliseconds.
fn millis(v: Option<&Value>) -> i64 {
    secs(v).saturating_mul(1000)
}

/// A count out of JSON, saturated into a `u32`.
fn count(v: Option<&Value>) -> u32 {
    u32::try_from(int(v).max(0)).unwrap_or(u32::MAX)
}

/// A flag out of JSON: `true`, or a number that isn't 0.
fn flag(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(_)) => int(v) != 0,
        _ => false,
    }
}

/// A text out of JSON, `""` when it isn't one.
fn text(v: Option<&Value>) -> &str {
    v.and_then(Value::as_str).unwrap_or_default()
}

/// A word of the server's on one line, at most `max` characters (an id, a link, a path).
fn word(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(max).collect::<String>().trim().to_string()
}

/// Who a message comes from, by Talk's `actorType`.
fn sender_of(actor_type: &str, id: &str, name: &str) -> Sender {
    let (id, name) = (word(id, MAX_WORD), one_line(name));
    match actor_type {
        "users" => Sender::User { id, name, identity_type: None, tenant_id: None },
        "guests" | "emails" => Sender::Guest { id, name },
        "federated_users" => {
            let server = id.rsplit_once('@').map(|(_, server)| one_line(server)).unwrap_or_default();
            Sender::Federated { id, name, server }
        }
        "bots" | "bridged" => Sender::App { id, name },
        "deleted_users" => Sender::Deleted,
        _ => Sender::Nobody,
    }
}

/// A new reference for a message about to be sent: the SHA-256, in hex, of 32 random bytes. The
/// server gives it back with the message, so a send whose answer was lost can be found again.
pub fn talk_reference() -> String {
    let mut random = [0u8; 32];
    rand_core::UnwrapErr(getrandom::SysRng).fill_bytes(&mut random);
    Sha256::digest(random).iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod notes_tests;
#[cfg(test)]
mod noticing_tests;
#[cfg(test)]
mod tests;
