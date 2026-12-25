// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a folder holds of a message, by its Message-ID, on each transport: how a message filed
//! or copied whose answer was lost is told from the copies there before.

use quatrelle_model::job::transfer::{TRANSFER_BEFORE_MAX, plain_message_id};

use super::*;
use crate::sync::SearchArg;

/// A Message-ID as it can be searched for on every transport (no angle brackets): plain ASCII,
/// within a header's limits.
pub(in crate::worker::changes) fn searched(mid: &str) -> Option<&str> {
    plain_message_id(mid).filter(|m| m.is_ascii())
}

impl Worker {
    /// The messages of `folder` with the Message-ID `mid` ([`searched`]), each its id there and its
    /// size (0: this server doesn't keep a message byte for byte): the newest
    /// [`TRANSFER_BEFORE_MAX`]. On IMAP the id is the message's UID.
    pub(in crate::worker::changes) fn copies_now(&mut self, folder: &str, mid: &str) -> Result<Vec<(String, u64)>> {
        let unsized_ids = |ids: Vec<String>| ids.into_iter().take(TRANSFER_BEFORE_MAX).map(|id| (id, 0)).collect();
        match self.conn.as_mut() {
            Some(Conn::Imap(c)) => {
                c.select(folder, true)?;
                let args = [SearchArg::Atom("HEADER".into()), SearchArg::Atom("Message-ID".into()), SearchArg::Str(format!("<{mid}>"))];
                let mut uids = c.uid_search_args(&args)?;
                uids.sort_unstable();
                let newest = uids.split_off(uids.len().saturating_sub(TRANSFER_BEFORE_MAX));
                let sizes = c.uid_fetch(&crate::imap::uid_set(&newest), "UID RFC822.SIZE", "")?;
                Ok(newest.into_iter().map(|u| (u.to_string(), sizes.iter().find(|f| f.uid == u).map_or(0, |f| u64::from(f.size)))).collect())
            }
            Some(Conn::Jmap(c)) => Ok(jmap::by_message_id(c, &self.jstate, folder, mid)?.into_iter().map(|m| (m.id, m.size)).collect()),
            Some(Conn::Graph(c)) => crate::graph::like(c, &self.jstate, folder, mid).map(|l| unsized_ids(l.into_iter().map(|m| m.id).collect())),
            Some(Conn::Ews(c)) => crate::ews::like(c, &self.jstate, folder, mid).map(unsized_ids),
            Some(Conn::Pop) | None => Err(NetError::Closed("not connected".into())),
        }
    }
}
