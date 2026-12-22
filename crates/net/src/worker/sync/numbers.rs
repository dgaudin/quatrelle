// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Messages numbered before a number was given only once (`quatrelle_jmap::State::number`): what
//! each is, asked of the server before anything is done with it.

use super::*;

/// How many of a folder's other messages from before are checked when one is found wrong, the
/// nearest by number: numbers were given again in runs. The rest are, as each is acted on.
const AROUND: usize = 1_000;

impl Worker {
    /// Before a change to these messages, or a download: those numbered by a version that could
    /// give a number again are checked with the server, once on this run. When one isn't the
    /// message listed, nothing is done with any of them: refused, and its folder is listed whole
    /// at its next sync, each message there under a number of its own.
    pub(in crate::worker) fn check_old_numbers(&mut self, keys: &[MessageKey]) -> Result<()> {
        let asked = self.jstate.to_check(keys);
        if asked.is_empty() {
            return Ok(());
        }
        let said = self.marks_of(&asked)?;
        let wrong = self.jstate.checked(&self.store, &self.acc.id, &asked, &said)?;
        if wrong.is_empty() {
            return Ok(());
        }
        // Not to hold up what is refused anyway: one not checked now is before it's acted on.
        if let Err(e) = self.check_around(&asked, &wrong) {
            log::warn!("{}: the messages around those weren't checked: {e}", self.acc.id);
        }
        self.mark_to_read_in_full(&wrong);
        self.save_jstate();
        Err(NetError::No("the message is no longer on the server".into()))
    }

    /// The messages listed in the folders `wrong` whose numbers are near those of `asked`.
    fn check_around(&mut self, asked: &[(MessageKey, String)], wrong: &[String]) -> Result<()> {
        for folder in wrong {
            let Some(near) = asked.iter().find(|(k, _)| k.folder == *folder).map(|(k, _)| k.uid) else { continue };
            let mut keys: Vec<MessageKey> = self.store.load_folder(&self.acc.id, folder)?.messages.into_iter().map(|m| m.key).collect();
            keys.sort_unstable_by_key(|k| k.uid.abs_diff(near));
            keys.truncate(AROUND);
            let others = self.jstate.to_check(&keys);
            let said = self.marks_of(&others)?;
            self.jstate.checked(&self.store, &self.acc.id, &others, &said)?;
        }
        Ok(())
    }

    /// What the server says these messages are, by id ([`jmap::mark_of`]).
    fn marks_of(&self, asked: &[(MessageKey, String)]) -> Result<Vec<(String, u64)>> {
        // By mailbox: Graph reads another one's messages under its address.
        let mut boxes: std::collections::BTreeMap<Option<String>, Vec<String>> = std::collections::BTreeMap::new();
        for (key, id) in asked {
            boxes.entry(self.jstate.owner(&key.folder).map(str::to_string)).or_default().push(id.clone());
        }
        let mut said = Vec::new();
        for (owner, ids) in &boxes {
            said.extend(match self.conn.as_ref() {
                Some(Conn::Ews(c)) => crate::ews::marks(c, ids)?,
                Some(Conn::Graph(c)) => crate::graph::marks(c, ids, owner.as_deref())?,
                Some(Conn::Jmap(c)) => jmap::marks(c, ids)?,
                _ => Vec::new(),
            });
        }
        Ok(said)
    }
}

#[cfg(test)]
mod tests;
