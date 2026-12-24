// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Mail deleted for good from a folder, and moved out of it on another device before the server
//! was told (a change made offline, or as Quatrelle quit; put back from Deleted Items, say): it's
//! left where it was put. IMAP and Exchange give a message moved another number; JMAP and
//! Microsoft Graph keep its id, and deleting by it destroyed the message put back.

use super::*;

impl Worker {
    /// Takes out of `op`, a deletion for good, the messages that left the folder they were listed
    /// in, and those the server no longer has. The folders of the first are read again then
    /// (`to_read`). An error: the server didn't say where each one is, and nothing goes.
    pub(super) fn leave_what_was_put_back(&mut self, op: &mut Op, to_read: &mut Vec<String>) -> Result<()> {
        let Op::Expunge { keys, tidy: false } = op else { return Ok(()) };
        if !matches!(self.conn, Some(Conn::Jmap(_) | Conn::Graph(_))) {
            return Ok(());
        }
        let folders: std::collections::BTreeSet<String> = keys.iter().map(|k| k.folder.clone()).collect();
        // A folder the listing hasn't (renamed here just before, say): asked for again, since a
        // message can't be said to have left a folder that isn't known.
        if folders.iter().any(|f| self.jstate.mailbox(f).is_err()) && !self.relist() {
            return Err(NetError::Later("the folders couldn't be listed".into()));
        }
        // The messages, as `keys` has them, not to delete: elsewhere now, or gone.
        let (mut elsewhere, mut gone) = (HashSet::new(), HashSet::new());
        for folder in &folders {
            let ids: HashMap<String, u32> =
                keys.iter().filter(|k| k.folder == *folder).filter_map(|k| Some((self.jstate.id(k.uid)?, k.uid))).collect();
            let asked: Vec<String> = ids.keys().cloned().collect();
            // Still not listed: no message is in it any more.
            let at = self.jstate.mailbox(folder).unwrap_or_default().to_string();
            // Each message said: in the folder (`Some(true)`), elsewhere, or gone.
            let said: HashMap<String, Option<bool>> = match self.conn.as_ref() {
                _ if asked.is_empty() => continue,
                Some(Conn::Jmap(c)) => jmap::whereabouts(c, &asked)?.into_iter().map(|(id, m)| (id, m.map(|m| m.contains(&at)))).collect(),
                Some(Conn::Graph(c)) => {
                    let said = crate::graph::whereabouts(c, &at, &asked, self.jstate.owner(folder))?;
                    said.into_iter().map(|(id, m)| (id, m.map(|m| m == at))).collect()
                }
                _ => return Err(NetError::Closed("not connected".into())),
            };
            for (id, uid) in ids {
                match said.get(&id) {
                    Some(Some(true)) => {}
                    Some(Some(false)) => drop(elsewhere.insert((folder.clone(), uid))),
                    Some(None) => drop(gone.insert((folder.clone(), uid))),
                    None => return Err(NetError::Later(jmap::UNSAID.into())),
                }
            }
        }
        if !elsewhere.is_empty() {
            log::info!("{}: {} messages left their folder before they were deleted for good: they stay", self.acc.id, elsewhere.len());
            let left: Vec<String> = folders.into_iter().filter(|f| elsewhere.iter().any(|(at, _)| at == f)).collect();
            self.mark_to_read_in_full(&left);
            to_read.extend(left);
        }
        keys.retain(|k| {
            let k = (k.folder.clone(), k.uid);
            !elsewhere.contains(&k) && !gone.contains(&k)
        });
        Ok(())
    }
}
