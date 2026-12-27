// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A mailbox's delegates on its Exchange server (Outlook's Delegate Access), as EWS reads and
//! writes them (`GetDelegate`, `AddDelegate`, `UpdateDelegate`, `RemoveDelegate`): who acts for
//! the owner, at which level in each of six folders, whether they receive copies of the owner's
//! meeting requests and see what's private, and where those requests go, for all of them at once.
//!
//! Read on the server each time, never kept. A delegate reads the owner's mail and writes in
//! their name, so nothing is written but what the user changed, person by person, after a
//! summary of it ([`delegate_changes`]); then the server is read again and what it didn't keep is
//! said ([`delegate_gaps`]): a server may take a setting it doesn't have without a word.

use serde::{Deserialize, Serialize};

use super::Level;

/// The most delegates a list is read with (more: the list is `cut`, and can't be changed here).
pub const MAX_DELEGATES: usize = 50;

/// Why nothing was written: read again just before, the server lists the delegates otherwise than
/// when the changes were shown (someone changed them meanwhile, in Outlook or elsewhere).
pub const DELEGATES_CHANGED: &str =
    "the delegates changed on the server since they were read, so nothing was written: look at the changes again, then confirm";

/// The folders a delegate has a level in, in the order EWS's schema has them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DelegateFolder {
    Calendar,
    Tasks,
    Inbox,
    Contacts,
    Notes,
    Journal,
}

impl DelegateFolder {
    pub const ALL: [DelegateFolder; 6] = [
        DelegateFolder::Calendar,
        DelegateFolder::Tasks,
        DelegateFolder::Inbox,
        DelegateFolder::Contacts,
        DelegateFolder::Notes,
        DelegateFolder::Journal,
    ];

    /// The element a level is written in (`DelegatePermissions`' children).
    pub fn ews(self) -> &'static str {
        match self {
            DelegateFolder::Calendar => "CalendarFolderPermissionLevel",
            DelegateFolder::Tasks => "TasksFolderPermissionLevel",
            DelegateFolder::Inbox => "InboxFolderPermissionLevel",
            DelegateFolder::Contacts => "ContactsFolderPermissionLevel",
            DelegateFolder::Notes => "NotesFolderPermissionLevel",
            DelegateFolder::Journal => "JournalFolderPermissionLevel",
        }
    }

    /// The folder's own id (`DistinguishedFolderId`), and its name in a command's params.
    pub fn id(self) -> &'static str {
        match self {
            DelegateFolder::Calendar => "calendar",
            DelegateFolder::Tasks => "tasks",
            DelegateFolder::Inbox => "inbox",
            DelegateFolder::Contacts => "contacts",
            DelegateFolder::Notes => "notes",
            DelegateFolder::Journal => "journal",
        }
    }

    /// Its name in the interface (a key of its catalogs).
    pub fn label(self) -> &'static str {
        match self {
            DelegateFolder::Calendar => "Calendar",
            DelegateFolder::Tasks => "Tasks",
            DelegateFolder::Inbox => "Inbox",
            DelegateFolder::Contacts => "Contacts",
            DelegateFolder::Notes => "Notes",
            DelegateFolder::Journal => "Journal",
        }
    }
}

/// What a delegate may do in a folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DelegateLevel {
    #[default]
    None,
    Reviewer,
    Author,
    Editor,
    /// Any other set of rights (given on the folder itself): shown, kept while it isn't touched,
    /// never written.
    Custom,
}

impl DelegateLevel {
    pub const ALL: [DelegateLevel; 5] =
        [DelegateLevel::None, DelegateLevel::Reviewer, DelegateLevel::Author, DelegateLevel::Editor, DelegateLevel::Custom];

    /// Those that can be given.
    pub const GIVEN: [DelegateLevel; 4] = [DelegateLevel::None, DelegateLevel::Reviewer, DelegateLevel::Author, DelegateLevel::Editor];

    /// As EWS names it.
    pub fn ews(self) -> &'static str {
        match self {
            DelegateLevel::None => "None",
            DelegateLevel::Reviewer => "Reviewer",
            DelegateLevel::Author => "Author",
            DelegateLevel::Editor => "Editor",
            DelegateLevel::Custom => "Custom",
        }
    }

    /// The level EWS names so; one Quatrelle doesn't know is Custom (never read as less than it
    /// may be, and never written).
    pub fn from_ews(s: &str) -> DelegateLevel {
        DelegateLevel::ALL.into_iter().find(|l| l.ews() == s.trim()).unwrap_or(DelegateLevel::Custom)
    }

    /// As commands name it (`editor`).
    pub fn from_name(s: &str) -> Option<DelegateLevel> {
        serde_json::from_value(serde_json::Value::String(s.trim().to_string())).ok()
    }

    /// Its name in the interface (a key of its catalogs).
    pub fn label(self) -> &'static str {
        self.ews()
    }
}

/// A delegate's level in each folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DelegateLevels {
    pub calendar: DelegateLevel,
    pub tasks: DelegateLevel,
    pub inbox: DelegateLevel,
    pub contacts: DelegateLevel,
    pub notes: DelegateLevel,
    pub journal: DelegateLevel,
}

impl DelegateLevels {
    pub fn get(&self, folder: DelegateFolder) -> DelegateLevel {
        match folder {
            DelegateFolder::Calendar => self.calendar,
            DelegateFolder::Tasks => self.tasks,
            DelegateFolder::Inbox => self.inbox,
            DelegateFolder::Contacts => self.contacts,
            DelegateFolder::Notes => self.notes,
            DelegateFolder::Journal => self.journal,
        }
    }

    pub fn set(&mut self, folder: DelegateFolder, level: DelegateLevel) {
        *match folder {
            DelegateFolder::Calendar => &mut self.calendar,
            DelegateFolder::Tasks => &mut self.tasks,
            DelegateFolder::Inbox => &mut self.inbox,
            DelegateFolder::Contacts => &mut self.contacts,
            DelegateFolder::Notes => &mut self.notes,
            DelegateFolder::Journal => &mut self.journal,
        } = level;
    }
}

/// Where the owner's meeting requests go, once a delegate receives copies: one choice for the
/// whole mailbox.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MeetingDelivery {
    /// To the delegates, who answer; the owner sees them without having to answer. Outlook's
    /// default.
    DelegatesAndInform,
    DelegatesOnly,
    /// To both: whoever answers first.
    DelegatesAndMe,
    /// Not passed on to anyone: read on a server, never chosen here.
    NoForward,
}

impl MeetingDelivery {
    pub const ALL: [MeetingDelivery; 4] =
        [MeetingDelivery::DelegatesAndInform, MeetingDelivery::DelegatesOnly, MeetingDelivery::DelegatesAndMe, MeetingDelivery::NoForward];

    /// Those that can be chosen.
    pub const GIVEN: [MeetingDelivery; 3] = [MeetingDelivery::DelegatesAndInform, MeetingDelivery::DelegatesOnly, MeetingDelivery::DelegatesAndMe];

    /// As EWS names it (`DeliverMeetingRequests`).
    pub fn ews(self) -> &'static str {
        match self {
            MeetingDelivery::DelegatesAndInform => "DelegatesAndSendInformationToMe",
            MeetingDelivery::DelegatesOnly => "DelegatesOnly",
            MeetingDelivery::DelegatesAndMe => "DelegatesAndMe",
            MeetingDelivery::NoForward => "NoForward",
        }
    }

    pub fn from_ews(s: &str) -> Option<MeetingDelivery> {
        MeetingDelivery::ALL.into_iter().find(|d| d.ews() == s.trim())
    }

    /// As commands name it (`delegatesOnly`).
    pub fn from_name(s: &str) -> Option<MeetingDelivery> {
        serde_json::from_value(serde_json::Value::String(s.trim().to_string())).ok()
    }

    /// Its words in the interface (a key of its catalogs).
    pub fn label(self) -> &'static str {
        match self {
            MeetingDelivery::DelegatesAndInform => "My delegates answer them; I only see them",
            MeetingDelivery::DelegatesOnly => "My delegates only",
            MeetingDelivery::DelegatesAndMe => "My delegates and me",
            MeetingDelivery::NoForward => "Not passed on to my delegates",
        }
    }
}

/// Someone who acts for the mailbox's owner.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Delegate {
    /// Their address as the server lists it, its letters' case kept: some servers look for it so.
    /// Empty when it gives none.
    pub address: String,
    pub name: String,
    /// Their Windows SID, when the server gives one.
    pub sid: String,
    pub levels: DelegateLevels,
    /// They receive copies of the owner's meeting requests.
    pub copies: bool,
    /// They see the owner's private items.
    pub private: bool,
}

impl Delegate {
    /// Someone made a delegate, as Outlook proposes it: an editor of the calendar and the tasks,
    /// nothing else, copies of the meeting requests, nothing private.
    pub fn new(address: impl Into<String>) -> Delegate {
        Delegate {
            address: address.into(),
            levels: DelegateLevels { calendar: DelegateLevel::Editor, tasks: DelegateLevel::Editor, ..Default::default() },
            copies: true,
            ..Default::default()
        }
    }

    /// What tells one from another: the address (any case), else the SID, else the name.
    pub fn key(&self) -> String {
        if !self.address.is_empty() {
            format!("address:{}", self.address.to_ascii_lowercase())
        } else if !self.sid.is_empty() {
            format!("sid:{}", self.sid)
        } else {
            format!("name:{}", self.name.to_lowercase())
        }
    }

    /// Whether the server can be told who this is: a name alone can't.
    pub fn nameable(&self) -> bool {
        !self.address.is_empty() || !self.sid.is_empty()
    }

    /// Whether they have the same rights as `other`, whoever they are.
    pub fn same_rights(&self, other: &Delegate) -> bool {
        self.levels == other.levels && self.copies == other.copies && self.private == other.private
    }

    /// Whether they can receive copies of the meeting requests: an editor of the calendar alone,
    /// who can answer them (Outlook's rule).
    pub fn may_receive_copies(&self) -> bool {
        self.levels.calendar == DelegateLevel::Editor
    }

    /// Give them `level` in `folder`: no longer an editor of the calendar, they receive no copies.
    pub fn set_level(&mut self, folder: DelegateFolder, level: DelegateLevel) {
        self.levels.set(folder, level);
        if folder == DelegateFolder::Calendar && !self.may_receive_copies() {
            self.copies = false;
        }
    }
}

/// A mailbox's delegates, as the server listed them (or as they're wanted).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Delegates {
    pub people: Vec<Delegate>,
    /// `None`: the server doesn't say.
    pub delivery: Option<MeetingDelivery>,
    /// Entries the server couldn't tell about (an account removed, mostly).
    pub unread: usize,
    /// The server listed more than [`MAX_DELEGATES`]: what's here isn't all of it.
    pub cut: bool,
    /// The server said the mailbox's delegate settings aren't there, or not all
    /// (`ErrorDelegateMissingConfiguration`): nobody is listed, and someone may still have been
    /// given the right to write in the owner's name by an administrator.
    pub unset: bool,
}

impl Delegates {
    /// Why nothing can be changed in this list, or `None`.
    pub fn unwritable(&self) -> Option<&'static str> {
        if self.cut {
            return Some("the server lists more delegates than Quatrelle reads: change them in Outlook");
        }
        let mut seen = std::collections::HashSet::new();
        if self.people.iter().filter(|d| d.nameable()).any(|d| !seen.insert(d.key())) {
            return Some("the server lists a delegate twice: change them in Outlook");
        }
        None
    }

    /// The delegate `key` ([`Delegate::key`]) names.
    pub fn get(&self, key: &str) -> Option<&Delegate> {
        self.people.iter().find(|d| d.key() == key)
    }

    /// Whether someone receives copies of the meeting requests: where they go matters then.
    pub fn copied(&self) -> bool {
        self.people.iter().any(|d| d.copies)
    }

    /// Whether `other` lists the same people with the same rights, in any order, and sends the
    /// requests to the same place: a summary made on this list still holds for it.
    pub fn same_as(&self, other: &Delegates) -> bool {
        let people = |s: &Delegates| {
            let mut v: Vec<(String, DelegateLevels, bool, bool)> = s.people.iter().map(|d| (d.key(), d.levels, d.copies, d.private)).collect();
            v.sort_by(|a, b| a.0.cmp(&b.0));
            v
        };
        (self.delivery, self.unread, self.cut, self.unset) == (other.delivery, other.unread, other.cut, other.unset) && people(self) == people(other)
    }

    /// Where the requests go, settled after a change made to `read`: Outlook's choice as the
    /// first delegate starts receiving copies, unless another is made; what the server has while
    /// nobody receives any.
    pub fn settle(&mut self, read: &Delegates) {
        if !self.copied() {
            self.delivery = read.delivery;
        } else if !read.copied() && matches!(self.delivery, None | Some(MeetingDelivery::NoForward)) {
            self.delivery = Some(MeetingDelivery::DelegatesAndInform);
        }
    }

    /// These, wanted in place of `old`, made again on `now`, the list someone else changed
    /// meanwhile: each change made here kept, and each made there. Someone added there stays;
    /// someone taken off there isn't put back by a change to their rights.
    pub fn rebased(&self, old: &Delegates, now: &Delegates) -> Delegates {
        let mut out = Delegates { delivery: if self.delivery == old.delivery { now.delivery } else { self.delivery }, ..now.clone() };
        out.people.retain(|d| self.get(&d.key()).is_some() || old.get(&d.key()).is_none());
        for w in &self.people {
            let key = w.key();
            let was = old.get(&key);
            let Some(d) = out.people.iter_mut().find(|d| d.key() == key) else {
                if was.is_none() {
                    out.people.push(w.clone());
                }
                continue;
            };
            for f in DelegateFolder::ALL {
                if was.is_none_or(|o| o.levels.get(f) != w.levels.get(f)) {
                    d.levels.set(f, w.levels.get(f));
                }
            }
            if was.is_none_or(|o| o.copies != w.copies) {
                d.copies = w.copies && d.may_receive_copies();
            }
            if was.is_none_or(|o| o.private != w.private) {
                d.private = w.private;
            }
        }
        out.settle(now);
        out
    }
}

/// The changes to write, and the list they were shown against.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DelegatesWrite {
    pub wanted: Delegates,
    pub seen: Delegates,
}

/// One line of the summary shown before anything is written.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "change", rename_all = "camelCase")]
pub enum DelegateChange {
    Added { who: Delegate },
    Changed { who: Delegate, was: Delegate },
    Removed { who: Delegate },
    Delivery { from: Option<MeetingDelivery>, to: MeetingDelivery },
}

/// What having `wanted` in place of `read` changes: people in its order, then those taken off,
/// then where the meeting requests go; empty when nothing does. Someone the server can't be told
/// of is left as they are.
pub fn delegate_changes(read: &Delegates, wanted: &Delegates) -> Vec<DelegateChange> {
    let mut out = Vec::new();
    for w in wanted.people.iter().filter(|w| w.nameable()) {
        match read.get(&w.key()) {
            Some(r) if r.same_rights(w) => {}
            Some(r) => out.push(DelegateChange::Changed { who: w.clone(), was: r.clone() }),
            None => out.push(DelegateChange::Added { who: w.clone() }),
        }
    }
    out.extend(read.people.iter().filter(|r| r.nameable() && wanted.get(&r.key()).is_none()).map(|r| DelegateChange::Removed { who: r.clone() }));
    if let Some(to) = wanted.delivery.filter(|to| read.delivery != Some(*to)) {
        out.push(DelegateChange::Delivery { from: read.delivery, to });
    }
    out
}

/// What was being done as the server refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DelegateDoing {
    Add,
    Change,
    Remove,
    /// Where the meeting requests go (nobody's in particular).
    Delivery,
}

/// Something the server refused, for one person, the others done all the same.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DelegateRefusal {
    pub who: Option<Delegate>,
    pub doing: DelegateDoing,
    pub why: String,
}

impl DelegateRefusal {
    /// Whether it still holds for what the server lists after (`got`): one asked twice, its first
    /// answer lost with the connection, is refused the second time and done all the same.
    pub fn stands(&self, got: &Delegates) -> bool {
        let Some(who) = &self.who else { return true };
        let there = got.get(&who.key());
        match self.doing {
            DelegateDoing::Add | DelegateDoing::Change => there.is_none_or(|d| !d.same_rights(who)),
            DelegateDoing::Remove => there.is_some(),
            DelegateDoing::Delivery => true,
        }
    }
}

/// Rights someone taken off still has in a folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DelegateStill {
    pub who: Delegate,
    pub folder: DelegateFolder,
    pub level: Level,
}

/// Where what the server has after a write isn't what was asked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "gap", rename_all = "camelCase")]
pub enum DelegateGap {
    Level {
        who: Delegate,
        folder: DelegateFolder,
        asked: DelegateLevel,
        got: DelegateLevel,
    },
    Copies {
        who: Delegate,
        asked: bool,
    },
    Private {
        who: Delegate,
        asked: bool,
    },
    /// Asked for, the server doesn't list them.
    Missing {
        who: Delegate,
    },
    /// Taken off, the server still lists them.
    Kept {
        who: Delegate,
    },
    /// Not asked for, the server lists them.
    Extra {
        who: Delegate,
    },
    /// Where the meeting requests go (`None`: the server doesn't say).
    Delivery {
        asked: MeetingDelivery,
        got: Option<MeetingDelivery>,
    },
    /// Taken off, they still have rights in this folder.
    Still {
        who: Delegate,
        folder: DelegateFolder,
        level: Level,
    },
    /// Whether those taken off still have rights in the folders couldn't be read.
    Unchecked,
}

/// What the server's list `got` doesn't do of what was `asked` in place of `before`.
pub fn delegate_gaps(asked: &Delegates, before: &Delegates, got: &Delegates) -> Vec<DelegateGap> {
    let mut out = Vec::new();
    for a in asked.people.iter().filter(|a| a.nameable()) {
        let who = || a.clone();
        let Some(g) = got.get(&a.key()) else {
            out.push(DelegateGap::Missing { who: who() });
            continue;
        };
        for folder in DelegateFolder::ALL {
            let (asked, got) = (a.levels.get(folder), g.levels.get(folder));
            if asked != got {
                out.push(DelegateGap::Level { who: who(), folder, asked, got });
            }
        }
        if a.copies != g.copies {
            out.push(DelegateGap::Copies { who: who(), asked: a.copies });
        }
        if a.private != g.private {
            out.push(DelegateGap::Private { who: who(), asked: a.private });
        }
    }
    for g in got.people.iter().filter(|g| g.nameable() && asked.get(&g.key()).is_none()) {
        let who = g.clone();
        out.push(if before.get(&g.key()).is_some() { DelegateGap::Kept { who } } else { DelegateGap::Extra { who } });
    }
    if let Some(to) = asked.delivery.filter(|to| asked.copied() && got.delivery != Some(*to)) {
        out.push(DelegateGap::Delivery { asked: to, got: got.delivery });
    }
    out
}

/// What came of reading a mailbox's delegates, or of changing them then reading them again.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DelegatesAnswer {
    /// What the server lists now; `None` when it isn't known.
    pub read: Option<Delegates>,
    /// Something was written.
    pub wrote: bool,
    pub refused: Vec<DelegateRefusal>,
    /// Rights left to those taken off.
    pub still: Vec<DelegateStill>,
    /// Those couldn't be read.
    pub unchecked: bool,
    pub error: Option<String>,
}

#[cfg(test)]
mod tests;
