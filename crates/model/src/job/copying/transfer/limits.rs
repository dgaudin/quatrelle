// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The largest message an account's server takes, as it said itself: kept with the account, so
//! that mail too large for its new folder is refused before it is read anywhere.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{TRANSFER_GRAPH_TOO_BIG, TRANSFER_MAX_BYTES, TRANSFER_TOO_BIG, TRANSFER_TOO_LARGE, target_server};
use crate::AccountConfig;

/// The document kept with an account ([`SizeLimits`]), and the most of it that is read back.
pub const SIZE_LIMITS_DOC: &str = "limits.json";
pub const SIZE_LIMITS_MAX_BYTES: u64 = 4 << 20;
/// The most folders whose own limit is kept.
pub const SIZE_LIMITS_FOLDERS: usize = 5_000;

/// The source past which a message can't go through Microsoft Graph: its 3 MB of files are a
/// little over 4 MB there, and what is left is for the text, which a source may have twice. One
/// under it may still be too large; that is told once it's read.
const GRAPH_SOURCE_BYTES: u64 = 5 << 20;

/// What a server said it takes: IMAP's `APPENDLIMIT` (RFC 7889), JMAP's `maxSizeUpload`
/// (RFC 8620 §2).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SizeLimits {
    /// Which server said it ([`target_server`]): it counts for no other.
    pub server: String,
    /// For every folder that has none of its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub all: Option<u64>,
    /// Folder by folder; `None` for one without a limit.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub folders: BTreeMap<String, Option<u64>>,
}

impl SizeLimits {
    fn of(&self, folder: &str) -> Option<u64> {
        self.folders.get(folder).copied().unwrap_or(self.all)
    }

    /// Why a message of `size` bytes (0: not known) can't go into `folder` of the account `to`,
    /// if it can't.
    pub fn refuse(&self, to: &AccountConfig, folder: &str, size: u64) -> Option<String> {
        if size > TRANSFER_MAX_BYTES {
            return Some(TRANSFER_TOO_BIG.to_string());
        }
        if to.graph.is_some() {
            return (size > GRAPH_SOURCE_BYTES).then(|| TRANSFER_GRAPH_TOO_BIG.to_string());
        }
        let most = self.of(folder).filter(|most| size > *most && self.server == target_server(to))?;
        Some(TRANSFER_TOO_LARGE.replace("{error}", &size_allowed(most)))
    }
}

/// A size as it is said, never more than it is: `25 MB`, `9.5 MB`, `512 KB`.
fn size_allowed(n: u64) -> String {
    const MB: u64 = 1 << 20;
    if n < 1 << 10 {
        return format!("{n} B");
    }
    if n < MB {
        return format!("{} KB", n >> 10);
    }
    match (n % MB).saturating_mul(10) / MB {
        0 => format!("{} MB", n / MB),
        tenths => format!("{}.{tenths} MB", n / MB),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_is_never_said_larger_than_it_is() {
        let said = [0, 1023, 1024, 524_288, 1_048_575, 1_048_576, 10_000_000, 26_214_400, u64::MAX].map(size_allowed);
        assert_eq!(said[..8], ["0 B", "1023 B", "1 KB", "512 KB", "1023 KB", "1 MB", "9.5 MB", "25 MB"]);
        assert!(said[8].ends_with(" MB"));
    }

    #[test]
    fn what_a_server_said_counts_for_it_only() {
        let to = AccountConfig { id: "a2".into(), jmap: Some("https://mail.example.org/jmap".into()), ..Default::default() };
        let folders = BTreeMap::from([("Work".to_string(), Some(100)), ("Large".to_string(), None)]);
        let mut said = SizeLimits { server: target_server(&to), all: Some(1000), folders };
        assert!(said.refuse(&to, "Work", 101).is_some() && said.refuse(&to, "Work", 100).is_none());
        assert!(said.refuse(&to, "INBOX", 1001).is_some() && said.refuse(&to, "INBOX", 0).is_none());
        assert!(said.refuse(&to, "Large", 1 << 20).is_none());
        assert_eq!(said.refuse(&to, "Large", TRANSFER_MAX_BYTES + 1).as_deref(), Some(TRANSFER_TOO_BIG));
        said.server = "jmap https://other.example.org/jmap ".into();
        assert!(said.refuse(&to, "Work", 101).is_none());
    }
}
