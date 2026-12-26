// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The message a desktop notification showed, acted on from it (`mail.fromNotification`).
//!
//! What's done is done to that message, found by its key in its own folder, whatever the window
//! shows or has selected since: pressed an hour later, a button never falls on another one.
//! Moved or deleted meanwhile, nothing is done and it's said. Delete puts it in Deleted Items,
//! never past them (the list's Delete, in Deleted Items, deletes for good), and Undo takes it
//! back; the flag is set, not switched; its conversation is left alone.

use super::*;
use crate::MailButton;

/// Said when a notification's message has left the folder it was told of in.
pub const TOLD_IS_GONE: &str = "That message isn't where its notification showed it any more, so nothing was done.";
/// Said when Delete would be for good.
pub const TOLD_HAS_NO_TRASH: &str = "This mailbox has no Deleted Items, so the message wasn't deleted. Open it to delete it for good.";

impl Session {
    /// The message `key` names, as its folder has it now.
    fn told_message(&mut self, key: &MessageKey) -> Option<Arc<Summary>> {
        self.folder(&key.account, &key.folder)?;
        self.folder_state(&key.account, &key.folder).messages.iter().find(|m| m.key == *key && !m.flags.deleted).cloned()
    }

    /// Whether a notification of `key` can have buttons: the message is where the key says (one a
    /// rule filed elsewhere as it came isn't).
    pub fn told_can_be_acted_on(&mut self, key: &MessageKey) -> bool {
        self.told_message(key).is_some()
    }

    /// Do `what` to the message `key` a notification showed.
    pub(crate) fn act_on_told(&mut self, key: &MessageKey, what: MailButton) -> CmdResult {
        let m = self.told_message(key).ok_or_else(|| CmdError::Failed(TOLD_IS_GONE.into()))?;
        let account = key.account.clone();
        let changed = match what {
            MailButton::Read if m.flags.seen => false,
            MailButton::Read => {
                let mark = |on| Op::SetFlag { keys: vec![key.clone()], flag: Flag::Seen, on, all: false };
                self.remember(Undo::Ops { account: account.clone(), ops: vec![mark(false)] });
                self.apply_op(&account, mark(true));
                true
            }
            MailButton::Flag if m.flags.flagged => false,
            MailButton::Flag => {
                let sel = [m];
                let was = self.follow_up_days_of(&sel);
                let undo = self.set_flagged(&sel, true);
                self.remember_follow_up(undo, was);
                true
            }
            MailButton::Delete => {
                if self.account(&account).is_none_or(|a| a.deletes_for_good(&key.folder)) {
                    return Err(CmdError::Failed(TOLD_HAS_NO_TRASH.into()));
                }
                self.delete_told(key, &m)?;
                true
            }
        };
        Ok(serde_json::json!({ "key": key.to_id(), "action": what.code(), "changed": changed }))
    }

    /// Put the message in Deleted Items, what the user has chosen and reads kept (the next one
    /// shown when it was that very message), and say so with Undo beside it.
    fn delete_told(&mut self, key: &MessageKey, m: &Arc<Summary>) -> CmdResult {
        let done = self.on_named(vec![key.clone()], |s| {
            let next = s.successor(std::slice::from_ref(key));
            let moved = s.move_messages(std::slice::from_ref(m), &MoveTarget::Role(FolderRole::Trash))?;
            s.after_removal(next);
            Ok(serde_json::json!({ "moved": moved }))
        })?;
        if m.subject.trim().is_empty() {
            self.notice("The message was deleted from its notification", false);
        } else {
            self.notice_with("Deleted from its notification: {subject}", &[("subject", &m.subject)], false);
        }
        // On offer only for what Undo would take back: this message.
        if matches!(self.undo.last(), Some(Undo::Move { account, back, .. })
            if *account == key.account && back.iter().any(|(id, from)| *id == m.message_id && *from == key.folder))
        {
            self.offer_undo();
        }
        Ok(done)
    }
}
