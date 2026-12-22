// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Messages filed in another folder of their account on this computer (a local account's, or a
//! POP one's), copied there or the first half of a move.

use std::collections::HashMap;

use quatrelle_model::{MessageKey, Summary, sort_newest_first};

use super::{FolderState, Result, Store};

/// Sources written together: this many, or this many bytes.
const TOGETHER: usize = 1000;
const TOGETHER_BYTES: usize = 16 << 20;

impl Store {
    /// The messages `keys` filed in `to` too, under new numbers, their sources with them (one
    /// never downloaded goes without it); those the lists don't have are passed over. Every list
    /// is read before anything is written, and any error but a source that isn't here stops it
    /// (a list read as empty was saved over the destination's mail).
    pub fn copy_messages(&self, account: &str, keys: &[MessageKey], to: &str) -> Result<()> {
        if keys.is_empty() {
            return Ok(());
        }
        let mut dest = self.load_folder(account, to)?;
        if dest.validity == 0 {
            dest.validity = 1;
        }
        // Each source folder read once, its messages found by number; the bodies written
        // together (a folder's every message may go at once: per message, all of this was
        // read again, and each body was a write of its own).
        let mut sources: HashMap<&str, HashMap<u32, Summary>> = HashMap::new();
        for k in keys {
            if !sources.contains_key(k.folder.as_str()) {
                let st = self.load_folder(account, &k.folder)?;
                sources.insert(&k.folder, st.messages.into_iter().map(|m| (m.key.uid, m)).collect());
            }
        }
        let mut uid = dest.free_uid(account, to)?;
        let mut bodies: Vec<(MessageKey, Vec<u8>)> = Vec::new();
        let mut pending = 0usize;
        for k in keys {
            let Some(m) = sources.get(k.folder.as_str()).and_then(|src| src.get(&k.uid)) else { continue };
            let mut filed = m.clone();
            filed.key = MessageKey {
                account: account.to_string(),
                folder: to.to_string(),
                validity: dest.validity,
                uid: FolderState::take_uid(&mut uid, account, to)?,
            };
            if let Some(raw) = self.load_body(k)? {
                pending = pending.saturating_add(raw.len());
                bodies.push((filed.key.clone(), raw));
            }
            if bodies.len() >= TOGETHER || pending >= TOGETHER_BYTES {
                self.write_bodies(&std::mem::take(&mut bodies))?;
                pending = 0;
            }
            dest.messages.push(filed);
        }
        if !bodies.is_empty() {
            self.write_bodies(&bodies)?;
        }
        dest.uid_next = uid;
        sort_newest_first(&mut dest.messages);
        self.save_folder(account, to, &dest)
    }
}
