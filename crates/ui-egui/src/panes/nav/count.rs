// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The number at the end of a folder's row: its unread mail, or all it holds.

use quatrelle_engine::model::{Folder, FolderRole};

/// What a folder's row counts: the unread of the mail you receive, the items of Drafts, or all a
/// folder holds when the user chose so (its name stays bold while some are unread).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Count {
    Unread(u32),
    Items(u32),
    Total { items: u32, unread: u32 },
}

impl From<u32> for Count {
    fn from(n: u32) -> Count {
        Count::Unread(n)
    }
}

impl Count {
    pub(super) fn unread(self) -> u32 {
        match self {
            Count::Unread(n) | Count::Total { unread: n, .. } => n,
            Count::Items(_) => 0,
        }
    }

    pub(super) fn shown(self) -> u32 {
        match self {
            Count::Unread(n) | Count::Items(n) | Count::Total { items: n, .. } => n,
        }
    }

    /// The row as a screen reader says it: its folder's name, and what it counts.
    pub(super) fn spoken(self, label: &str) -> String {
        let (items, unread) = match self {
            Count::Unread(n) => (0, n),
            Count::Items(n) => (n, 0),
            Count::Total { items, unread } => (items, unread),
        };
        let mut said = label.to_string();
        if items > 0 {
            said = format!("{said}, {}", tf!("Items: {n}", n = items));
        }
        if unread > 0 {
            said = format!("{said}, {}", tf!("Unread: {n}", n = unread));
        }
        said
    }

    /// Items go between brackets, as Outlook's Drafts.
    pub(super) fn text(self) -> String {
        match self {
            Count::Unread(n) => n.to_string(),
            Count::Items(n) | Count::Total { items: n, .. } => format!("[{n}]"),
        }
    }
}

/// Unread counts matter for mail you receive, not for Sent, Trash or the archive; Drafts and the
/// server's Outbox show how many items they hold, as does a folder set to (`all`).
pub(super) fn folder_count(f: &Folder, all: bool) -> Count {
    match f.look() {
        FolderRole::Drafts | FolderRole::Outbox => Count::Items(f.total),
        _ if all => Count::Total { items: f.total, unread: if folder_count(f, false).shown() > 0 { f.unread } else { 0 } },
        FolderRole::Sent | FolderRole::Trash | FolderRole::Archive => Count::Unread(0),
        _ => Count::Unread(f.unread),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Upstream issue #52: Drafts shows how many items it holds, between brackets, even read
    /// ones; the other folders keep their unread.
    #[test]
    fn drafts_counts_its_items_and_the_others_their_unread() {
        let drafts = Folder { role: FolderRole::Drafts, unread: 0, total: 3, ..Folder::default() };
        assert_eq!(folder_count(&drafts, false), Count::Items(3));
        assert_eq!(folder_count(&drafts, false).text(), "[3]");
        let inbox = Folder { role: FolderRole::Inbox, unread: 2, total: 40, ..Folder::default() };
        assert_eq!(folder_count(&inbox, false), Count::Unread(2));
        assert_eq!(folder_count(&inbox, false).text(), "2");
        let sent = Folder { role: FolderRole::Sent, unread: 1, total: 9, ..Folder::default() };
        assert_eq!(folder_count(&sent, false).shown(), 0);
        // Set to count all it holds: between brackets, bold only where unread mail matters.
        assert_eq!(folder_count(&inbox, true), Count::Total { items: 40, unread: 2 });
        assert_eq!((folder_count(&inbox, true).text().as_str(), folder_count(&inbox, true).unread()), ("[40]", 2));
        assert_eq!((folder_count(&sent, true).text().as_str(), folder_count(&sent, true).unread()), ("[9]", 0));
        assert_eq!(folder_count(&drafts, true), Count::Items(3));
    }
}
