// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The session: mail copied to a folder of its own account by its server, and the copies taken
//! back (Undo). The server says nothing of the copies it makes: they are the messages of the
//! same Message-ID the folder has gained since, when there are as many as were made.

use quatrelle_model::job::transfer::TRANSFER_UNDO_CHANGED;

use super::*;

impl Session {
    /// Copy `mail`, all of `account`, to its folder `folder`.
    pub(super) fn copy_here(&mut self, mail: &[Arc<Summary>], account: &str, folder: &str) -> Result<(), CmdError> {
        let mut had: HashMap<String, Vec<MessageKey>> = HashMap::new();
        for m in &self.folder_state(account, folder).messages {
            had.entry(m.message_id.clone()).or_default().push(m.key.clone());
        }
        // One without a Message-ID can't be told from the others: its copy stays.
        let told = mail.iter().filter(|m| !m.message_id.is_empty());
        let made: Vec<(Arc<Summary>, Vec<MessageKey>)> = told.map(|m| (m.clone(), had.get(&m.message_id).cloned().unwrap_or_default())).collect();
        let keys = mail.iter().map(|m| m.key.clone()).collect();
        self.apply_op_checked(account, Op::Copy { keys, to: folder.to_string(), ahead: None })
            .map_err(|e| CmdError::Failed(format!("Your mail couldn't be copied: {e}")))?;
        if !made.is_empty() {
            self.remember(Undo::Copy { account: account.to_string(), to: folder.to_string(), made });
        }
        Ok(())
    }

    /// Undo a copy within an account: the copies go to its Deleted Items.
    pub(in crate::session::mailboxes) fn undo_copy(&mut self, account: String, to: String, made: Vec<(Arc<Summary>, Vec<MessageKey>)>) -> CmdResult {
        let there = self.folder_state(&account, &to).messages.clone();
        let mut asked: HashMap<&str, usize> = HashMap::new();
        for (m, _) in &made {
            let n = asked.entry(m.message_id.as_str()).or_default();
            *n = n.saturating_add(1);
        }
        let (mut copies, mut unsure, mut none) = (Vec::new(), 0usize, 0usize);
        let mut seen = HashSet::new();
        for (m, before) in &made {
            if !seen.insert(m.message_id.as_str()) {
                continue;
            }
            let n = asked.get(m.message_id.as_str()).copied().unwrap_or(1);
            let new: Vec<&Arc<Summary>> = there.iter().filter(|x| x.message_id == m.message_id && !before.contains(&x.key)).collect();
            if new.is_empty() {
                none = none.saturating_add(n);
            } else if new.len() == n && new.iter().all(|x| x.subject == m.subject) {
                copies.extend(new.into_iter().map(|x| (x.clone(), m.key.clone())));
            } else {
                unsure = unsure.saturating_add(n);
            }
        }
        if copies.is_empty() && unsure == 0 {
            // Not there yet (the server is still making them): try again in a moment.
            self.undo.push(Undo::Copy { account, to, made });
            return Err(CmdError::Failed("still being copied; try Undo again in a moment".into()));
        }
        let n = copies.len();
        self.not_taken_back(none.saturating_add(unsure), TRANSFER_UNDO_CHANGED);
        self.drop_copies(&account, &to, copies);
        self.refresh_list();
        Ok(serde_json::json!({ "undone": "copy", "count": n }))
    }
}
