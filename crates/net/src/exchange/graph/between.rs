// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Mail moved between two mailboxes of one Microsoft 365 account (its own and a shared one, or
//! two shared ones) is refused. Graph moves within one mailbox only: asked to move a message
//! into another mailbox's folder, it finds no such folder in the message's. And no copy it files
//! in the other mailbox is the message: made from its MIME source, it's a draft received when
//! it's made (`isDraft` and `receivedDateTime` can't be changed after); made from its fields, it
//! loses all the fields don't carry (its Bcc, Reply-To and thread, an invitation, a signature,
//! its date of arrival). So the original is never removed on such a copy: the move is refused
//! before anything is asked of the server, in Quatrelle's words
//! ([`quatrelle_model::job::GRAPH_MOVE_BETWEEN_REFUSED`]), and the mail stays where it was. A
//! whole copy needs Microsoft's mailbox import and export API, whose permission an
//! administrator grants (`docs/gaps.md`). The engine refuses the move first; this refuses one
//! queued before it did.

use super::*;

/// Whether two folders' owners (`None`: the account's own mailbox) are one mailbox.
pub(super) fn one_mailbox(a: Option<&str>, b: Option<&str>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        _ => false,
    }
}

/// Why mail isn't copied into another mailbox: no copy Graph files there is the message.
pub(super) const COPY_BETWEEN_REFUSED: &str = "Microsoft 365 doesn't let Quatrelle copy mail into another mailbox as it is";

/// Refuse a move when any of its messages (each its id, with its folder here) would go into
/// another mailbox than theirs: for good (it isn't tried again), nothing asked of the server.
pub(super) fn refuse_between(between: &[(String, String)]) -> Result<()> {
    if between.is_empty() { Ok(()) } else { Err(NetError::Refused(quatrelle_model::job::GRAPH_MOVE_BETWEEN_REFUSED.into())) }
}
