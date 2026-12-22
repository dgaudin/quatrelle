// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake EWS server's moves between two mailboxes (the account's and another's, or two
//! others'): refused as grommunio refuses them (`ErrorCrossMailboxMoveCopy`, "move/copy between
//! stores is not supported"), as an Exchange server may too; and the ways the copy a client
//! files in their place can go wrong, for its tests.

use super::*;

/// How the fake takes mail moved between mailboxes, and the copies filed in their place.
#[derive(Clone, Debug, Default)]
pub struct Between {
    /// `MoveItem` into another mailbox's folder is refused (`ErrorCrossMailboxMoveCopy`), as an
    /// Exchange server may refuse it; grommunio always does ([`Grommunio::refuses_moves_between_mailboxes`]).
    pub refused: bool,
    /// Folders `CreateItem` won't file a message in (`ErrorAccessDenied`), by id.
    pub create_refused: Vec<String>,
    /// `CreateItem` says a message is filed, and keeps nothing.
    pub creates_dropped: bool,
    /// A message filed is kept without the last part of its `multipart/mixed`, and said filed.
    pub files_dropped: bool,
    /// A message filed is kept read when asked unread and unread when asked read, and the
    /// `UpdateItem`s of its read state are let go.
    pub creates_wrong_read: bool,
    /// The messages filed so ([`Between::creates_wrong_read`]), by id.
    pub stuck_read: Vec<String>,
    /// The next messages filed (`CreateItem` `SaveOnly`) or copied (`CopyItem`) are filed, then the connection closed
    /// before the answer (a laptop asleep, a VPN gone), this many times.
    pub creates_cut: usize,
    /// That many of them are answered before those that are cut.
    pub cut_skips: usize,
    /// The next messages filed are lost on the way, this many: none is made, the connection
    /// closes, and the server is [`Between::down`] from there on.
    pub creates_lost: usize,
    /// Every request is closed on, unanswered and not done (the network gone), until put back.
    pub down: bool,
    /// The next message filed is, and the answer names this item instead.
    pub create_lies: Option<String>,
    /// Once this many more messages are filed, the others are refused (`ErrorQuotaExceeded`).
    pub quota_after: Option<usize>,
    /// The next connections opened are closed before anything is read on them (the network gone
    /// as a copy is to be filed), this many.
    pub connections_closed: usize,
}

impl Data {
    /// The mailbox a folder is in: its owner's address, empty for the account's own.
    fn mailbox_of(&self, folder: &str) -> &str {
        self.folders.iter().find(|f| f.id == folder).map(|f| f.owner.as_str()).unwrap_or_default()
    }

    /// Whether `MoveItem` of the item `id` into the folder `to` is refused: it would go into
    /// another mailbox than its own.
    pub(super) fn refuses_move_between(&self, id: &str, to: &str) -> bool {
        if !self.between.refused && !self.grommunio.refuses_moves_between_mailboxes {
            return false;
        }
        let Some(from) = self.items.iter().find(|i| i.id == id).map(|i| i.folder.as_str()) else { return false };
        !self.mailbox_of(from).eq_ignore_ascii_case(self.mailbox_of(to))
    }
}

/// A source without the last part of its outer multipart.
pub(super) fn short_of_a_file(raw: &[u8]) -> Vec<u8> {
    let s = String::from_utf8_lossy(raw).into_owned();
    let boundary = s.split("boundary=\"").nth(1).and_then(|b| b.split('"').next()).unwrap_or_default();
    let last = s.rfind(&format!("\r\n--{boundary}\r\n")).filter(|_| !boundary.is_empty());
    last.map_or_else(|| raw.to_vec(), |at| format!("{}\r\n--{boundary}--\r\n", &s[..at]).into_bytes())
}

/// A message's state as `CreateItem` files it: read unless its flags (`PidTagMessageFlags`,
/// 0x0E07) say unread (a draft is kept read, as the fake always kept it), and received when
/// `PidTagMessageDeliveryTime` (0x0E06) says.
pub(super) fn filed_state(m: &El) -> (bool, Option<String>) {
    let prop = |tag: &str| {
        m.children("ExtendedProperty")
            .find(|p| p.child("ExtendedFieldURI").and_then(|u| u.attr("PropertyTag")).is_some_and(|t| t.eq_ignore_ascii_case(tag)))
            .and_then(|p| p.text_of("Value"))
            .map(str::trim)
    };
    let flags = prop("0x0E07").and_then(|v| v.parse::<i64>().ok());
    let read = flags.is_none_or(|f| f & 1 != 0 || f & 8 != 0);
    (read, prop("0x0E06").filter(|v| !v.is_empty()).map(str::to_string))
}

/// A copy's categories and marks as `CreateItem` files them (`item:Categories`, and its follow-up
/// flag, dates and title, and its last verb, by the properties [`fields::take_flag_update`] takes),
/// as Exchange and grommunio take them beside the message's source.
pub(super) fn filed_marks(m: &El, it: &mut It) {
    if let Some(c) = m.child("Categories") {
        it.categories = c.children("String").map(|s| s.text.clone()).collect();
    }
    for p in m.children("ExtendedProperty") {
        let set = El { name: "SetItemField".into(), attrs: Vec::new(), kids: p.kids.clone(), text: String::new() };
        super::fields::take_flag_update(it, &set);
    }
}
