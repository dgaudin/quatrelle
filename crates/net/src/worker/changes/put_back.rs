// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Mail deleted for good from Deleted Items, and put back from it on another device before the
//! server was told (a change made offline, or as Quatrelle quit): it's left where it was put. IMAP
//! and Exchange give a message moved another number; JMAP and Microsoft Graph keep its id, and
//! deleting by it destroyed the message put back.

use super::*;

impl Worker {
    /// Takes out of `op`, a deletion for good, the messages that left Deleted Items since they were
    /// listed there. The folder is read again then (`to_read`). An error: the server couldn't be
    /// asked, and nothing goes.
    pub(super) fn leave_what_was_put_back(&mut self, op: &mut Op, to_read: &mut Vec<String>) -> Result<()> {
        let Op::Expunge { keys, tidy: false } = op else { return Ok(()) };
        let own = self.folders.iter().find(|f| f.role == FolderRole::Trash && f.mailbox.is_none()).map(|f| f.path.clone());
        let Some(trash) = own.filter(|t| keys.iter().any(|k| k.folder == *t)) else { return Ok(()) };
        let there: Vec<String> = keys.iter().filter(|k| k.folder == trash).filter_map(|k| self.jstate.id(k.uid)).collect();
        let still: HashSet<String> = match self.conn.as_ref() {
            _ if there.is_empty() => return Ok(()),
            Some(Conn::Jmap(c)) => jmap::still_in(c, &self.jstate, &trash, &there)?.into_iter().map(|(id, _)| id).collect(),
            Some(Conn::Graph(c)) => c.still_in(self.jstate.mailbox(&trash)?, &there)?.into_iter().map(|(id, _)| id).collect(),
            _ => return Ok(()),
        };
        let asked = keys.len();
        keys.retain(|k| k.folder != trash || self.jstate.id(k.uid).is_none_or(|id| still.contains(&id)));
        if keys.len() < asked {
            log::info!("{}: {} messages left Deleted Items before they were deleted for good: they stay", self.acc.id, asked - keys.len());
            self.mark_to_read_in_full(std::slice::from_ref(&trash));
            to_read.push(trash);
        }
        Ok(())
    }
}
