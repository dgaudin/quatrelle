// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The changes to a mailbox the user makes ([`Op`]): applied to the cache at once, replayed on
//! the server when it can be reached.

use serde::{Deserialize, Serialize};

use super::PolicyKind;
use crate::{Flag, MessageKey};
/// What a change names for one of a follow-up's fields: set to a value, or taken off. A field
/// the change doesn't name (`None` at the [`Op::SetFollowUp`] field) is left as the server has
/// it, so a partial change doesn't erase what the cache didn't know.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum FieldChange {
    Set(i64),
    Clear,
}

impl FieldChange {
    /// The value the field is left with (none for `Clear`), for the cache.
    pub fn value(self) -> Option<i64> {
        match self {
            FieldChange::Set(v) => Some(v),
            FieldChange::Clear => None,
        }
    }
}

/// A change to the mailbox the user makes, applied to the local cache at once and replayed on
/// the server when it can be reached (RFC 4549's "pending actions").
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Op {
    SetFlag {
        keys: Vec<MessageKey>,
        flag: Flag,
        on: bool,
        /// A reply to all (with `Flag::Answered` on): what Exchange keeps as its own verb, and IMAP
        /// and JMAP as `$RepliedAll`.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        all: bool,
    },
    /// Add or remove a keyword (a category, `$Pinned`).
    SetKeyword {
        keys: Vec<MessageKey>,
        keyword: String,
        on: bool,
        /// A category's name, for the servers that keep categories by name (Exchange); with
        /// [`crate::OTHER`], the sender whose mail to come goes the same way; none for other
        /// keywords.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// A flagged message's follow-up dates and reminder, as Exchange and Graph keep them
    /// (MS-OXOFLAG 2.2.1). `start` and `due` are the day's floating midnight (`day * 86_400`,
    /// as `PidLidTask*Date` holds it), `reminder` Unix seconds. Each field the change names
    /// ([`FieldChange`]): a field left `None` is untouched on the server, so a partial change
    /// (Follow Up › Tomorrow, Add Reminder…) doesn't erase what this computer didn't know.
    /// A server with nowhere for them leaves the change to the preferences (the network layer
    /// passes it over).
    SetFollowUp {
        keys: Vec<MessageKey>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start: Option<FieldChange>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        due: Option<FieldChange>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reminder: Option<FieldChange>,
        /// The task's title (`PidLidToDoTitle` on Exchange), set with the flag as Outlook does
        /// (`Some(Some(…))` set, `Some(None)` taken off, `None` untouched).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<Option<String>>,
    },
    /// Change a message's subject (issue #392), from `was` to `subject`. Exchange and Microsoft
    /// 365 change it in place; IMAP and JMAP keep a message as it came, so a copy with the new
    /// subject is put beside it, marked and dated as it is, checked on the server, and only then
    /// is it deleted; a message kept on this computer (POP, a data file) is rewritten here.
    SetSubject {
        key: MessageKey,
        subject: String,
        #[serde(default)]
        was: String,
    },
    /// Move to another folder of the same account.
    Move { keys: Vec<MessageKey>, to: String },
    /// Copy to a folder of the same account, by the server itself; the copies come into the cache
    /// with that folder's next sync.
    Copy {
        keys: Vec<MessageKey>,
        to: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ahead: Option<CopyAhead>,
    },
    /// Delete permanently (`\Deleted` + `UID EXPUNGE`).
    Expunge {
        keys: Vec<MessageKey>,
        /// Quatrelle's own tidying, not the user's deleting: a draft's earlier copies, and the
        /// copy of one sent or discarded. Exchange purges these (`HardDelete`), where what the
        /// user deletes for good stays recoverable (`SoftDelete`). Left out when false, so a
        /// change written before it reads back as the user's.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        tidy: bool,
    },
    /// Delete to Deleted Items in the messages' own mailbox, which the server finds (EWS
    /// `MoveToDeletedItems`): mail of another mailbox opened here whose Deleted Items isn't listed
    /// (not shared with the account). Refused, nothing goes: the user is asked before it's
    /// deleted for good ([`Op::Expunge`]). Exchange only (EWS); other servers refuse it.
    MoveToDeletedItems { keys: Vec<MessageKey> },
    /// Create a folder (`CREATE`, then `SUBSCRIBE`). `path` is the server's name for it.
    CreateFolder { path: String },
    /// Rename or move a folder; folders inside it move with it (`RENAME`).
    RenameFolder { from: String, to: String },
    /// Delete a folder and the mail in it (`DELETE`). The engine deletes subfolders first.
    DeleteFolder { path: String },
    /// Delete every message in a folder for good (Deleted Items, Junk Email), including those
    /// not downloaded.
    EmptyFolder { path: String },
    /// Give messages (`keys`) or a folder's mail (`folder`) one of the server's policy tags of
    /// `kind` (archive or retention), or take theirs off (`tag` none: the folder's applies
    /// again). Exchange only. A change kept without `kind` is an archive one.
    SetArchiveTag {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        keys: Vec<MessageKey>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        folder: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
        #[serde(default, skip_serializing_if = "PolicyKind::is_archive")]
        kind: PolicyKind,
    },
    /// Make a calendar called `name` in the account's own mailbox; the calendars are read again
    /// after, which brings it in.
    CreateCalendar { name: String },
    /// Rename one of the account's calendars (`calendar`: its id, as the server gave it).
    RenameCalendar { calendar: String, name: String },
    /// Delete one of the account's calendars and its events (into Deleted Items, where the
    /// server keeps one).
    DeleteCalendar { calendar: String },

    /// Make a calendar group called `name` in the account's Calendar pane, as Outlook keeps its
    /// groups on the server (Exchange's navigation shortcuts, Microsoft 365's calendar groups).
    CreateCalendarGroup { name: String },
    /// Rename a calendar group (`group`: its name, as the server keeps it).
    RenameCalendarGroup { group: String, name: String },
    /// Delete a calendar group; the account's own calendars go back to My Calendars, and other
    /// people's calendars leave the list.
    DeleteCalendarGroup { group: String },
    /// Move a calendar group up (`up`) or down among the groups, as the server orders them.
    MoveCalendarGroup { group: String, up: bool },
    /// Put a calendar in a group (`group`: its name; empty: My Calendars), as Outlook's Calendar
    /// pane does, kept on the server.
    MoveCalendarToGroup {
        calendar: String,
        /// The calendar's name as the account lists it (for an own calendar's shortcut).
        name: String,
        group: String,
    },
}

/// Where the folder a copy goes to stood before the copy was asked ([`Op::Copy`]), written in the
/// journal first: with the server's answer lost, only what is missing since is asked again.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopyAhead {
    /// The UID it would give next (IMAP).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid_next: Option<u32>,
    /// Each message's Message-ID, in the order of the change's keys (empty: none that can be
    /// searched for).
    #[serde(default)]
    pub ids: Vec<String>,
    /// The copies of those messages the folder had already.
    #[serde(default)]
    pub before: Vec<String>,
}

impl Op {
    /// The messages a change touches (none for folder changes).
    pub fn keys(&self) -> &[MessageKey] {
        match self {
            Op::SetFlag { keys, .. }
            | Op::SetKeyword { keys, .. }
            | Op::SetFollowUp { keys, .. }
            | Op::Move { keys, .. }
            | Op::Copy { keys, .. }
            | Op::Expunge { keys, .. }
            | Op::MoveToDeletedItems { keys }
            | Op::SetArchiveTag { keys, .. } => keys,
            Op::SetSubject { key, .. } => std::slice::from_ref(key),
            Op::CreateFolder { .. } | Op::RenameFolder { .. } | Op::DeleteFolder { .. } | Op::EmptyFolder { .. } => &[],
            Op::CreateCalendar { .. } | Op::RenameCalendar { .. } | Op::DeleteCalendar { .. } => &[],
            Op::CreateCalendarGroup { .. }
            | Op::RenameCalendarGroup { .. }
            | Op::DeleteCalendarGroup { .. }
            | Op::MoveCalendarGroup { .. }
            | Op::MoveCalendarToGroup { .. } => &[],
        }
    }

    /// Name message `to` wherever this change names `from`: the server gave it a new key (its
    /// subject changed, issue #392).
    pub fn rekey(&mut self, from: &MessageKey, to: &MessageKey) {
        match self {
            Op::SetFlag { keys, .. }
            | Op::SetKeyword { keys, .. }
            | Op::SetFollowUp { keys, .. }
            | Op::Move { keys, .. }
            | Op::Copy { keys, .. }
            | Op::Expunge { keys, .. }
            | Op::MoveToDeletedItems { keys }
            | Op::SetArchiveTag { keys, .. } => {
                for k in keys.iter_mut().filter(|k| *k == from) {
                    *k = to.clone();
                }
            }
            Op::SetSubject { key, .. } => {
                if key == from {
                    *key = to.clone();
                }
            }
            Op::CreateFolder { .. } | Op::RenameFolder { .. } | Op::DeleteFolder { .. } | Op::EmptyFolder { .. } => {}
            Op::CreateCalendar { .. } | Op::RenameCalendar { .. } | Op::DeleteCalendar { .. } => {}
            Op::CreateCalendarGroup { .. }
            | Op::RenameCalendarGroup { .. }
            | Op::DeleteCalendarGroup { .. }
            | Op::MoveCalendarGroup { .. }
            | Op::MoveCalendarToGroup { .. } => {}
        }
    }

    /// The messages of this change that `keep` keeps; the one of a subject change stays.
    pub fn retain_keys(&mut self, keep: impl Fn(&MessageKey) -> bool) {
        match self {
            Op::SetFlag { keys, .. }
            | Op::SetKeyword { keys, .. }
            | Op::SetFollowUp { keys, .. }
            | Op::Move { keys, .. }
            | Op::Copy { keys, .. }
            | Op::Expunge { keys, .. }
            | Op::MoveToDeletedItems { keys }
            | Op::SetArchiveTag { keys, .. } => keys.retain(keep),
            Op::SetSubject { .. } => {}
            Op::CreateFolder { .. } | Op::RenameFolder { .. } | Op::DeleteFolder { .. } | Op::EmptyFolder { .. } => {}
            Op::CreateCalendar { .. } | Op::RenameCalendar { .. } | Op::DeleteCalendar { .. } => {}
            Op::CreateCalendarGroup { .. }
            | Op::RenameCalendarGroup { .. }
            | Op::DeleteCalendarGroup { .. }
            | Op::MoveCalendarGroup { .. }
            | Op::MoveCalendarToGroup { .. } => {}
        }
    }

    /// This change, queued after `refused`, which the server refused: a subject change made from
    /// the subject `refused` gave (issue #392) is made from the one before it, the one the server
    /// still has. Two refused in a row put back the first one's.
    pub fn after_refused(&mut self, refused: &Op) {
        if let (Op::SetSubject { key, was, .. }, Op::SetSubject { key: k, subject: given, was: had }) = (self, refused)
            && key == k
            && was == given
        {
            *was = had.clone();
        }
    }

    /// The folders whose mail this change moves or removes in the cache: those of its messages, where
    /// a move goes, a folder emptied, and the one a policy tag is set on. Folder changes (made,
    /// renamed, deleted) are the folder list's, read again after.
    pub fn mail_folders(&self) -> Vec<String> {
        let mut folders: Vec<String> = self.keys().iter().map(|k| k.folder.clone()).collect();
        match self {
            Op::Move { to, .. } => folders.push(to.clone()),
            // What it copies stays as it is: only where the copies go changes.
            Op::Copy { to, .. } => return vec![to.clone()],
            Op::EmptyFolder { path } => folders.push(path.clone()),
            Op::SetArchiveTag { folder: Some(f), .. } => folders.push(f.clone()),
            _ => {}
        }
        folders.sort();
        folders.dedup();
        folders
    }

    /// What the change is, for the log: its kind, the folders and the number of messages, never a
    /// subject or an address (`Move of 2 messages in INBOX`).
    pub fn summary(&self) -> String {
        let (kind, folder) = match self {
            Op::SetFlag { .. } => ("SetFlag", None),
            Op::SetKeyword { .. } => ("SetKeyword", None),
            Op::SetFollowUp { .. } => ("SetFollowUp", None),
            // The subject is the user's words or a stranger's: never in the log.
            Op::SetSubject { .. } => ("SetSubject", None),
            Op::Move { .. } => ("Move", None),
            Op::Copy { .. } => ("Copy", None),
            Op::Expunge { .. } => ("Expunge", None),
            Op::MoveToDeletedItems { .. } => ("MoveToDeletedItems", None),
            Op::CreateFolder { path } => ("CreateFolder", Some(path.as_str())),
            Op::RenameFolder { from, .. } => ("RenameFolder", Some(from.as_str())),
            Op::DeleteFolder { path } => ("DeleteFolder", Some(path.as_str())),
            Op::EmptyFolder { path } => ("EmptyFolder", Some(path.as_str())),
            Op::SetArchiveTag { folder, kind, .. } => (if kind.is_archive() { "SetArchiveTag" } else { "SetRetentionTag" }, folder.as_deref()),
            // A calendar's name is the user's own words: never in the log.
            Op::CreateCalendar { .. } => return "CreateCalendar".into(),
            Op::RenameCalendar { .. } => return "RenameCalendar".into(),
            Op::DeleteCalendar { .. } => return "DeleteCalendar".into(),
            Op::CreateCalendarGroup { .. } => return "CreateCalendarGroup".into(),
            Op::RenameCalendarGroup { .. } => return "RenameCalendarGroup".into(),
            Op::DeleteCalendarGroup { .. } => return "DeleteCalendarGroup".into(),
            Op::MoveCalendarGroup { .. } => return "MoveCalendarGroup".into(),
            Op::MoveCalendarToGroup { .. } => return "MoveCalendarToGroup".into(),
        };
        if let Some(folder) = folder {
            return format!("{kind} of {folder}");
        }
        let keys = self.keys();
        let mut folders: Vec<&str> = keys.iter().map(|k| k.folder.as_str()).collect();
        folders.sort_unstable();
        folders.dedup();
        let n = keys.len();
        format!("{kind} of {n} message{} in {}", if n == 1 { "" } else { "s" }, folders.join(", "))
    }

    /// Whether this changes the folder list rather than messages.
    pub fn is_folder_op(&self) -> bool {
        matches!(self, Op::CreateFolder { .. } | Op::RenameFolder { .. } | Op::DeleteFolder { .. })
    }

    /// Whether this is Quatrelle's own tidying (a draft's copies done with): nobody's change, so its failure is
    /// for the log alone.
    pub fn is_tidying(&self) -> bool {
        matches!(self, Op::Expunge { tidy: true, .. })
    }

    /// Whether this changes the account's calendars (their list is read again after).
    pub fn is_calendar_op(&self) -> bool {
        matches!(
            self,
            Op::CreateCalendar { .. }
                | Op::RenameCalendar { .. }
                | Op::DeleteCalendar { .. }
                | Op::CreateCalendarGroup { .. }
                | Op::RenameCalendarGroup { .. }
                | Op::DeleteCalendarGroup { .. }
                | Op::MoveCalendarGroup { .. }
                | Op::MoveCalendarToGroup { .. }
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(uid: u32) -> MessageKey {
        MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid }
    }

    #[test]
    fn op_copy_reads_without_ahead() {
        let written = r#"{"op":"copy","keys":[{"account":"a1","folder":"INBOX","validity":1,"uid":3}],"to":"Work"}"#;
        let op: Op = serde_json::from_str(written).unwrap();
        assert_eq!(op, Op::Copy { keys: vec![key(3)], to: "Work".into(), ahead: None });
        assert_eq!(serde_json::to_string(&op).unwrap(), written);
        assert_eq!(op.summary(), "Copy of 1 message in INBOX");
        assert_eq!(op.mail_folders(), ["Work"], "the folder copied from doesn't change");
    }

    #[test]
    fn op_copy_keys_rekey() {
        let mut op = Op::Copy { keys: vec![key(3), key(4)], to: "Work".into(), ahead: Some(CopyAhead::default()) };
        op.rekey(&key(3), &key(9));
        assert_eq!(op.keys(), [key(9), key(4)]);
    }
}
