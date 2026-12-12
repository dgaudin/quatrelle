// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Why a shared mailbox added to an Exchange or Microsoft 365 account couldn't be opened, as a
//! reason rather than the server's words: the window says each in Quatrelle's own, translated.

use serde::{Deserialize, Serialize};

/// Why a shared mailbox the account was asked to open didn't open at its last folder listing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SharedRefusal {
    /// The server refused it for want of rights (Exchange's `ErrorAccessDenied`, Microsoft 365's
    /// 403 with the permission already granted), or nothing of it came back: whoever runs the
    /// mailbox can give Full Access to it.
    NoAccess,
    /// Microsoft 365 refused it, and the sign-in hasn't approved reading other people's
    /// mailboxes: signing in again asks for it.
    ToApprove,
    /// No such mailbox (a mistyped address, or one deleted since).
    NotFound,
    /// Anything else (the server's own words go to the log only).
    #[default]
    Unknown,
}

/// Why mail isn't moved between two mailboxes of a Microsoft 365 account (its own and a shared
/// one, or two shared ones): Graph moves mail within one mailbox only, and the copy it can file
/// in another isn't the message (made from its MIME source it's a draft, at the time it's made;
/// made from its fields it loses its other headers, its parts and its date of arrival). The
/// mail stays where it was; the engine refuses the move before anything changes, and the
/// network layer refuses one queued before this was so. The interface's catalogs know it whole.
pub const GRAPH_MOVE_BETWEEN_REFUSED: &str =
    "Microsoft 365 doesn't let Quatrelle move mail into another mailbox as it is, so the mail stays where it was";

/// Why mail deleted in another mailbox opened here (its Deleted Items not listed) wasn't put in
/// that mailbox's own Deleted Items: its server refused it for want of rights (Exchange's
/// `ErrorAccessDenied`). The one failure of that change the engine takes for the refusal (that
/// mailbox's Delete is for good from then on, and the window asks whether to delete for good
/// what came back); any other (a message already moved by someone else is skipped, a lost
/// connection) is a change not kept, said as one. The log keeps it; the window never shows it.
pub const TRASH_REFUSED: &str = "the server wouldn't put the mail in that mailbox's Deleted Items";

/// The most characters of a server's refusal kept for the log.
pub const REFUSAL_LOG_CHARS: usize = 300;

/// A server's refusal as the log keeps it: on one line, without control characters, cut to
/// [`REFUSAL_LOG_CHARS`] characters. Never shown in the window, which says the reason instead.
pub fn refusal_for_log(text: &str) -> String {
    // U+2028/U+2029 (Zl/Zp, not control characters) become a space too: a terminal or an
    // editor may show them as a line break.
    text.chars().map(|c| if c.is_control() || c == '\u{2028}' || c == '\u{2029}' { ' ' } else { c }).take(REFUSAL_LOG_CHARS).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A server's text is bounded and on one line before it reaches the log.
    #[test]
    fn a_refusal_is_logged_on_one_bounded_line() {
        assert_eq!(refusal_for_log("no\r\naccess\u{1b}[31m"), "no  access [31m");
        assert_eq!(refusal_for_log("denied\u{2028}forged\u{2029}again"), "denied forged again");
        assert_eq!(refusal_for_log(&"é".repeat(1000)).chars().count(), REFUSAL_LOG_CHARS);
        assert_eq!(serde_json::to_string(&SharedRefusal::ToApprove).ok().as_deref(), Some("\"toApprove\""));
    }
}
