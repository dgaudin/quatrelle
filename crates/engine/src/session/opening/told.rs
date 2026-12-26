// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The message a desktop notification showed, acted on from it (`mail.fromNotification`).
//!
//! What's done is done to that message, found by its key in its own folder, whatever the window
//! shows or has selected since: pressed an hour later, a button never falls on another one.
//! Moved or deleted meanwhile, nothing is done and it's said. Delete puts it in Deleted Items,
//! never past them (the list's Delete, in Deleted Items, deletes for good), and Undo takes it
//! back; the flag is set, not switched; its conversation is left alone.
//!
//! The key alone isn't enough: an account taken off gives its id to the next one added, whose
//! folders can number their mail the same way. A notification keeps what the message is as well
//! ([`Told`]), and another one found under its key is left alone.

use super::*;
use crate::MailButton;

/// Said when a notification's message has left the folder it was told of in.
pub const TOLD_IS_GONE: &str = "That message isn't where its notification showed it any more, so nothing was done.";
/// Said when Delete is pressed for a message that is in Deleted Items.
pub const TOLD_IN_TRASH: &str = "That message is in Deleted Items already, so nothing was done.";
/// Said when Delete would be for good.
pub const TOLD_HAS_NO_TRASH: &str = "This mailbox has no Deleted Items, so the message wasn't deleted. Open it to delete it for good.";

/// The message a notification is about: where it is, and which it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Told {
    pub key: MessageKey,
    pub message_id: String,
    /// Its own date; not when it was received, which can be learnt later than the message.
    pub date: i64,
}

impl Told {
    pub fn of(m: &Summary) -> Told {
        Told { key: m.key.clone(), message_id: m.message_id.clone(), date: m.date }
    }

    /// What names it to a command, `more` with it.
    pub fn params(&self, more: serde_json::Value) -> serde_json::Value {
        let mut v = serde_json::json!({ "key": self.key.to_id(), "messageId": self.message_id, "date": self.date });
        if let (Some(v), serde_json::Value::Object(more)) = (v.as_object_mut(), more) {
            v.extend(more);
        }
        v
    }

    fn is(&self, m: &Summary) -> bool {
        self.key == m.key && self.message_id == m.message_id && self.date == m.date
    }
}

impl Session {
    /// The message told of, as its folder has it now.
    fn told_message(&mut self, told: &Told) -> Option<Arc<Summary>> {
        self.folder(&told.key.account, &told.key.folder)?;
        self.folder_state(&told.key.account, &told.key.folder).messages.iter().find(|m| m.key == told.key && !m.flags.deleted && told.is(m)).cloned()
    }

    /// Whether another message goes by the key of the one told of.
    pub(crate) fn told_is_another(&mut self, told: &Told) -> bool {
        self.folder(&told.key.account, &told.key.folder).is_some()
            && self.folder_state(&told.key.account, &told.key.folder).messages.iter().any(|m| m.key == told.key && !told.is(m))
    }

    /// The buttons a notification of this message can have, of those the user chose: none when it
    /// isn't where its key says (a rule filed it elsewhere as it came), no Delete where that would
    /// be for good.
    pub fn told_buttons(&mut self, told: &Told) -> Vec<MailButton> {
        let chosen = self.prefs.notifying.mail_buttons.clone();
        if chosen.is_empty() || self.told_message(told).is_none() {
            return Vec::new();
        }
        chosen.into_iter().filter(|b| *b != MailButton::Delete || self.told_trash(&told.key).is_ok()).collect()
    }

    /// Whether Delete puts mail of that folder in Deleted Items, or why it wouldn't.
    fn told_trash(&self, key: &MessageKey) -> Result<(), &'static str> {
        let a = self.account(&key.account).ok_or(TOLD_IS_GONE)?;
        match a.folder_beside(&key.folder, FolderRole::Trash) {
            Some(trash) if trash.path == key.folder => Err(TOLD_IN_TRASH),
            Some(_) => Ok(()),
            None if a.folder_mailbox(&key.folder).is_some_and(|owner| a.server_trashes(&owner)) => Ok(()),
            None => Err(TOLD_HAS_NO_TRASH),
        }
    }

    /// Do `what` to the message a notification showed.
    pub(crate) fn act_on_told(&mut self, told: &Told, what: MailButton) -> CmdResult {
        let m = self.told_message(told).ok_or_else(|| CmdError::Failed(TOLD_IS_GONE.into()))?;
        let key = &told.key;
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
                self.told_trash(key).map_err(|why| CmdError::Failed(why.into()))?;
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
