// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A folder's permissions on its server (Exchange's; [`terms`] has what the others do otherwise), as EWS reads and writes them (`PermissionSet`,
//! a calendar's `CalendarPermissionSet`): who may do what in it, person by person, and Exchange's
//! named levels. Read on the server each time, never kept: what's shown is what the server said
//! last. What's written is the set read, with only the changes the user made, after a summary of
//! them ([`permission_changes`]); what the server kept is then read again and compared with what
//! was asked ([`permission_gaps`]).

use serde::{Deserialize, Serialize};

mod answering;
mod delegates;
mod invitations;
mod terms;
pub use answering::{AnswerFor, AnsweredFor, MAX_ASKED_FOR, NOT_AS_SHOWN, Principal, ReceivedFor, TheirMeeting, Whose, shows_the_same};
pub use delegates::{
    DELEGATES_CHANGED, Delegate, DelegateChange, DelegateDoing, DelegateFolder, DelegateGap, DelegateLevel, DelegateLevels, DelegateRefusal,
    DelegateStill, Delegates, DelegatesAnswer, DelegatesWrite, MAX_DELEGATES, MeetingDelivery, delegate_changes, delegate_gaps,
};
pub use invitations::{INVITATION_CHANGED, MAX_SHARE_INVITATIONS, ShareAnswer, ShareInvitation, ShareInvitations};
pub use terms::{MAX_SHAREES, Role, SHAREE_TEXT_CHARS, ShareReply, Sharees, Terms, permission_steps};

/// The most entries a set is read with (more: the set is `cut`, and can't be written back), and
/// the most entries the server can't name that are kept.
pub const MAX_PERMISSIONS: usize = 256;
pub const MAX_UNKNOWN_ENTRIES: usize = 256;

/// The longest name shown (characters), address, Windows SID and outside identity (bytes) of an
/// entry; longer, it's cut (a name) or left out (the others, which can't be cut and still mean
/// the same).
pub const PERMISSION_NAME_CHARS: usize = 256;
pub const PERMISSION_ADDRESS_BYTES: usize = 320;
pub const PERMISSION_SID_BYTES: usize = 256;
pub const PERMISSION_EXTERNAL_BYTES: usize = 512;

/// Which items someone may change or delete: none, their own, or all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ItemAccess {
    #[default]
    None,
    Owned,
    All,
}

impl ItemAccess {
    pub const ALL: [ItemAccess; 3] = [ItemAccess::None, ItemAccess::Owned, ItemAccess::All];

    /// As EWS names it (`EditItems`, `DeleteItems`).
    pub fn ews(self) -> &'static str {
        match self {
            ItemAccess::None => "None",
            ItemAccess::Owned => "Owned",
            ItemAccess::All => "All",
        }
    }

    pub fn from_ews(s: &str) -> Option<ItemAccess> {
        ItemAccess::ALL.into_iter().find(|a| a.ews() == s.trim())
    }
}

/// What someone may read of the items: nothing, all of them, or (a calendar) only when its owner
/// is busy, or that with each appointment's subject and place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReadAccess {
    #[default]
    None,
    TimeOnly,
    TimeAndSubjectAndLocation,
    FullDetails,
}

impl ReadAccess {
    pub const ALL: [ReadAccess; 4] = [ReadAccess::None, ReadAccess::TimeOnly, ReadAccess::TimeAndSubjectAndLocation, ReadAccess::FullDetails];

    /// As EWS names it (`ReadItems`).
    pub fn ews(self) -> &'static str {
        match self {
            ReadAccess::None => "None",
            ReadAccess::TimeOnly => "TimeOnly",
            ReadAccess::TimeAndSubjectAndLocation => "TimeAndSubjectAndLocation",
            ReadAccess::FullDetails => "FullDetails",
        }
    }

    pub fn from_ews(s: &str) -> Option<ReadAccess> {
        ReadAccess::ALL.into_iter().find(|a| a.ews() == s.trim())
    }

    /// Whether only a calendar has it (when its owner is busy, and what and where).
    pub fn calendar_only(self) -> bool {
        matches!(self, ReadAccess::TimeOnly | ReadAccess::TimeAndSubjectAndLocation)
    }
}

/// What someone may do in a folder, right by right, as Exchange applies them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rights {
    #[serde(default)]
    pub create_items: bool,
    #[serde(default)]
    pub create_subfolders: bool,
    #[serde(default)]
    pub folder_owner: bool,
    #[serde(default)]
    pub folder_contact: bool,
    #[serde(default)]
    pub folder_visible: bool,
    #[serde(default)]
    pub edit: ItemAccess,
    #[serde(default)]
    pub delete: ItemAccess,
    #[serde(default)]
    pub read: ReadAccess,
    /// What Microsoft 365 grants beyond these (a delegate): always plain on Exchange.
    #[serde(default, skip_serializing_if = "Role::is_plain")]
    pub role: Role,
}

impl Rights {
    /// Whether these give more than the least that's usual for everyone: seeing when the owner is
    /// busy, for a calendar; nothing, for any other folder. What Default and Anonymous are warned
    /// about past.
    pub fn beyond_the_usual(&self, calendar: bool) -> bool {
        let usual = if calendar { ReadAccess::TimeOnly } else { ReadAccess::None };
        self.create_items
            || self.create_subfolders
            || self.folder_owner
            || self.folder_contact
            || self.folder_visible
            || self.edit != ItemAccess::None
            || self.delete != ItemAccess::None
            || self.read > usual
    }
}

/// Exchange's named levels (`PermissionLevel`, a calendar's `CalendarPermissionLevel`), and
/// Custom for any other set of rights.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Level {
    Owner,
    PublishingEditor,
    Editor,
    PublishingAuthor,
    Author,
    NoneditingAuthor,
    Reviewer,
    Contributor,
    FreeBusyTimeAndSubjectAndLocation,
    FreeBusyTimeOnly,
    #[default]
    None,
    /// Microsoft 365's: an editor who also has the owner's meeting requests, and one who sees
    /// their private appointments too. Read, never given from here.
    Delegate,
    DelegateWithPrivate,
    Custom,
}

impl Level {
    /// The levels of any folder, from the most to the least.
    pub const FOLDER: [Level; 9] = [
        Level::Owner,
        Level::PublishingEditor,
        Level::Editor,
        Level::PublishingAuthor,
        Level::Author,
        Level::NoneditingAuthor,
        Level::Reviewer,
        Level::Contributor,
        Level::None,
    ];

    /// A calendar's: those, with its two of availability.
    pub const CALENDAR: [Level; 11] = [
        Level::Owner,
        Level::PublishingEditor,
        Level::Editor,
        Level::PublishingAuthor,
        Level::Author,
        Level::NoneditingAuthor,
        Level::Reviewer,
        Level::Contributor,
        Level::FreeBusyTimeAndSubjectAndLocation,
        Level::FreeBusyTimeOnly,
        Level::None,
    ];

    /// The named levels of a folder of this kind.
    pub fn named(calendar: bool) -> &'static [Level] {
        if calendar { &Level::CALENDAR } else { &Level::FOLDER }
    }

    /// As EWS names it.
    pub fn ews(self) -> &'static str {
        match self {
            Level::Owner => "Owner",
            Level::PublishingEditor => "PublishingEditor",
            Level::Editor => "Editor",
            Level::PublishingAuthor => "PublishingAuthor",
            Level::Author => "Author",
            Level::NoneditingAuthor => "NoneditingAuthor",
            Level::Reviewer => "Reviewer",
            Level::Contributor => "Contributor",
            Level::FreeBusyTimeAndSubjectAndLocation => "FreeBusyTimeAndSubjectAndLocation",
            Level::FreeBusyTimeOnly => "FreeBusyTimeOnly",
            Level::None => "None",
            // Not Exchange's words: nothing sends them there.
            Level::Delegate | Level::DelegateWithPrivate | Level::Custom => "Custom",
        }
    }

    pub fn from_ews(s: &str) -> Option<Level> {
        Level::CALENDAR.into_iter().chain([Level::Custom]).find(|l| l.ews() == s.trim())
    }

    /// As commands name it (`publishingEditor`).
    pub fn from_name(s: &str) -> Option<Level> {
        serde_json::from_value(serde_json::Value::String(s.trim().to_string())).ok()
    }

    /// Its name in the interface (a key of its catalogs).
    pub fn label(self) -> &'static str {
        match self {
            Level::Owner => "Owner",
            Level::PublishingEditor => "Publishing editor",
            Level::Editor => "Editor",
            Level::PublishingAuthor => "Publishing author",
            Level::Author => "Author",
            Level::NoneditingAuthor => "Nonediting author",
            Level::Reviewer => "Reviewer",
            Level::Contributor => "Contributor",
            Level::FreeBusyTimeAndSubjectAndLocation => "Availability, subject and location",
            Level::FreeBusyTimeOnly => "Availability only",
            Level::None => "None",
            Level::Delegate => "Delegate",
            Level::DelegateWithPrivate => "Delegate, private appointments too",
            Level::Custom => "Custom",
        }
    }

    /// The rights it gives; none for Custom (any other set).
    pub fn rights(self) -> Option<Rights> {
        let r = |create_items, create_subfolders, edit, delete, read| Rights {
            create_items,
            create_subfolders,
            folder_owner: false,
            folder_contact: false,
            folder_visible: read == ReadAccess::FullDetails || create_items,
            edit,
            delete,
            read,
            role: Role::Plain,
        };
        use ItemAccess::{All, None as Nothing, Owned};
        use ReadAccess::{FullDetails, TimeAndSubjectAndLocation, TimeOnly};
        Some(match self {
            Level::Owner => Rights { folder_owner: true, folder_contact: true, ..r(true, true, All, All, FullDetails) },
            Level::PublishingEditor => r(true, true, All, All, FullDetails),
            Level::Editor => r(true, false, All, All, FullDetails),
            Level::PublishingAuthor => r(true, true, Owned, Owned, FullDetails),
            Level::Author => r(true, false, Owned, Owned, FullDetails),
            Level::NoneditingAuthor => r(true, false, Nothing, Owned, FullDetails),
            Level::Reviewer => r(false, false, Nothing, Nothing, FullDetails),
            Level::Contributor => r(true, false, Nothing, Nothing, ReadAccess::None),
            Level::FreeBusyTimeAndSubjectAndLocation => r(false, false, Nothing, Nothing, TimeAndSubjectAndLocation),
            Level::FreeBusyTimeOnly => r(false, false, Nothing, Nothing, TimeOnly),
            Level::None => Rights::default(),
            Level::Delegate => Rights { role: Role::Delegate, ..r(true, false, All, All, FullDetails) },
            Level::DelegateWithPrivate => Rights { role: Role::DelegateWithPrivate, ..r(true, false, All, All, FullDetails) },
            Level::Custom => return None,
        })
    }

    /// The named level these rights are exactly, among a folder of this kind's; else Custom.
    pub fn of(rights: &Rights, calendar: bool) -> Level {
        let delegates = [Level::Delegate, Level::DelegateWithPrivate];
        Level::named(calendar).iter().copied().chain(delegates).find(|l| l.rights().as_ref() == Some(rights)).unwrap_or(Level::Custom)
    }
}

/// Whom an entry is for.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Who {
    /// Everyone in the organisation not named in the set (Exchange's `Default`).
    Default,
    /// Anyone not signed in (Exchange's `Anonymous`).
    Anonymous,
    /// A person or a group of the directory, by any of its address, name and Windows SID (not
    /// all empty).
    User {
        #[serde(default)]
        address: String,
        #[serde(default)]
        name: String,
        #[serde(default)]
        sid: String,
    },
    /// Someone outside the organisation (`ExternalUserIdentity`).
    External { identity: String },
    /// A person or a group of a CalDAV or CardDAV server, by what that server names them with
    /// (`principal:principals/users/ana`), the address it gives them when it does.
    Principal {
        href: String,
        #[serde(default)]
        name: String,
        #[serde(default)]
        address: String,
        #[serde(default)]
        group: bool,
    },
}

impl Who {
    /// What tells one entry from another: the address (any case), else the SID, the outside
    /// identity, the name.
    pub fn key(&self) -> String {
        match self {
            Who::Default => "default".into(),
            Who::Anonymous => "anonymous".into(),
            Who::User { address, sid, name } if address.is_empty() && sid.is_empty() => format!("name:{}", name.to_lowercase()),
            Who::User { address, sid, .. } if address.is_empty() => format!("sid:{sid}"),
            Who::User { address, .. } => format!("address:{}", address.to_ascii_lowercase()),
            Who::External { identity } => format!("external:{}", identity.to_ascii_lowercase()),
            Who::Principal { href, .. } => format!("principal:{}", href.trim_end_matches('/')),
        }
    }

    /// Default or Anonymous: always in the set, never taken off.
    pub fn is_everyone(&self) -> bool {
        matches!(self, Who::Default | Who::Anonymous)
    }

    /// Whether the server can be told who this is in a write (an address, a SID or an outside
    /// identity; a name alone can't).
    pub fn writable(&self) -> bool {
        match self {
            Who::Default | Who::Anonymous => true,
            Who::User { address, sid, .. } => !address.is_empty() || !sid.is_empty(),
            Who::External { identity } => !identity.is_empty(),
            Who::Principal { href, .. } => !href.is_empty(),
        }
    }

    /// How a person is shown: their name, else their address, SID or identity (Default and
    /// Anonymous are the interface's own words).
    pub fn shown(&self) -> &str {
        match self {
            Who::Default => "Default",
            Who::Anonymous => "Anonymous",
            Who::User { name, .. } if !name.is_empty() => name,
            Who::User { address, .. } if !address.is_empty() => address,
            Who::User { sid, .. } => sid,
            Who::External { identity } => identity,
            Who::Principal { name, .. } if !name.is_empty() => name,
            Who::Principal { .. } => self.server_id().unwrap_or_default(),
        }
    }

    /// The last part of what a CalDAV server names them with (`ana` for
    /// `principal:principals/users/ana`): what tells two people of one name apart.
    pub fn server_id(&self) -> Option<&str> {
        match self {
            Who::Principal { href, .. } => href.trim_end_matches('/').rsplit(['/', ':']).next(),
            _ => None,
        }
    }

    /// The address, when there is one.
    pub fn address(&self) -> Option<&str> {
        match self {
            Who::User { address, .. } | Who::Principal { address, .. } if !address.is_empty() => Some(address),
            _ => None,
        }
    }
}

/// One entry of a folder's permissions: whom, and their rights.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Permission {
    pub who: Who,
    #[serde(default)]
    pub rights: Rights,
    /// The level the server's label said, when it isn't what its own rights are (they're what
    /// Exchange applies: the level shown is worked out from them).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<Level>,
    /// One of its rights came as a value Quatrelle doesn't know: read as the least, so it can't
    /// be written back as it is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unreadable: bool,
}

impl Permission {
    /// The level its rights are, in a folder of this kind.
    pub fn level(&self, calendar: bool) -> Level {
        Level::of(&self.rights, calendar)
    }
}

/// A folder's permissions, as the server listed them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionSet {
    /// A calendar's (with its levels of availability).
    #[serde(default)]
    pub calendar: bool,
    #[serde(default)]
    pub entries: Vec<Permission>,
    /// Entries the server can't name (`UnknownEntries`: accounts removed, mostly), as it gives
    /// them. EWS can't be given them back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unknown: Vec<String>,
    /// The server listed more than [`MAX_PERMISSIONS`]: what's here isn't all of it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cut: bool,
    /// How the server shares, when it isn't Exchange: people are written one by one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terms: Option<Terms>,
}

impl PermissionSet {
    /// Why the set can't be written back whole (each entry as it is), or `None`: one written
    /// without an entry it couldn't carry would take that person's rights away unasked.
    pub fn unwritable(&self) -> Option<&'static str> {
        if self.terms.is_some() {
            // Only what changes is sent: someone who couldn't be is left alone, not taken off.
            let mut seen = std::collections::HashSet::new();
            let twice = self.entries.iter().any(|p| !seen.insert(p.who.key()));
            return (self.cut || twice).then_some("the server lists more people than Quatrelle can tell apart: change this on the server's own page");
        }
        if self.cut {
            return Some("the server lists more people than Quatrelle reads: change these permissions in Outlook");
        }
        let mut seen = std::collections::HashSet::new();
        if self.entries.iter().any(|p| !seen.insert(p.who.key())) {
            return Some("the server lists someone twice: change these permissions in Outlook");
        }
        if self.entries.iter().any(|p| !p.who.writable()) {
            return Some("the server lists someone it gives no address or id for: change these permissions in Outlook");
        }
        None
    }

    /// The entry for `who`.
    pub fn get(&self, who: &Who) -> Option<&Permission> {
        let key = who.key();
        self.entries.iter().find(|p| p.who.key() == key)
    }

    /// Whether `other` lists the same people with the same rights, in any order, and the same
    /// entries it can't name, a public link in both or in neither, and the same people who can't be
    /// taken off: a summary made on this set still holds for it.
    pub fn same_as(&self, other: &PermissionSet) -> bool {
        let people = |s: &PermissionSet| {
            let mut v: Vec<(String, Rights, bool)> = s.entries.iter().map(|p| (p.who.key(), p.rights, p.unreadable)).collect();
            v.sort_by(|a, b| a.0.cmp(&b.0));
            v
        };
        let unknown = |s: &PermissionSet| {
            let mut v = s.unknown.clone();
            v.sort();
            v
        };
        let fixed = |s: &PermissionSet| s.terms.as_ref().map(|t| t.fixed.clone()).unwrap_or_default();
        self.calendar == other.calendar
            && self.cut == other.cut
            && self.is_public() == other.is_public()
            && fixed(self) == fixed(other)
            && unknown(self) == unknown(other)
            && people(self) == people(other)
    }
}

/// Why a write of a folder's permissions wasn't done: read again just before writing, the server
/// lists them otherwise than the set the summary was made on (someone changed them meanwhile, in
/// Outlook or elsewhere). Written anyway, the set would take away what was given since, unseen.
pub const PERMISSIONS_CHANGED: &str =
    "the permissions changed on the server since they were read, so nothing was written: look at them again, then confirm";

/// The same, a public link made on the server since: whoever has it reads everything in the
/// folder, which the summary didn't say.
pub const PUBLIC_LINK_APPEARED: &str = "a public link to this one was made on the server since it was read, so nothing was written: anyone who has it can read everything in it. Look at it again, then confirm";

/// What a server with no way of sharing Quatrelle knows is said to be.
pub const NO_SHARING: &str = "this server doesn't offer sharing in a way Quatrelle knows";

/// Which folder's permissions: one of the mailbox's mail folders (by its path), a calendar, an
/// address book or a task list (by the ids the account keeps them under; a task list's empty
/// for the account's own Tasks).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PermissionFolder {
    Mail { path: String },
    Calendar { id: String },
    Contacts { id: String },
    Tasks { id: String },
}

impl PermissionFolder {
    pub fn is_calendar(&self) -> bool {
        matches!(self, PermissionFolder::Calendar { .. })
    }

    /// Its kind, for the log (never its name).
    pub fn kind(&self) -> &'static str {
        match self {
            PermissionFolder::Mail { .. } => "mail",
            PermissionFolder::Calendar { .. } => "calendar",
            PermissionFolder::Contacts { .. } => "contacts",
            PermissionFolder::Tasks { .. } => "tasks",
        }
    }
}

/// One line of the summary shown before a set is written.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "change", rename_all = "camelCase")]
pub enum PermissionChange {
    Added {
        who: Who,
        level: Level,
    },
    Changed {
        who: Who,
        from: Level,
        to: Level,
    },
    Removed {
        who: Who,
        level: Level,
    },
    /// Entries the server can't name, which it may drop when the set is written again.
    Unknown {
        count: usize,
    },
}

/// What writing `wanted` in place of `read` changes, in its order then what's taken off; empty
/// when nothing does.
pub fn permission_changes(read: &PermissionSet, wanted: &[Permission]) -> Vec<PermissionChange> {
    let calendar = read.calendar;
    let mut out = Vec::new();
    for w in wanted {
        match read.get(&w.who) {
            Some(r) if r.rights == w.rights => {}
            Some(r) => out.push(PermissionChange::Changed { who: w.who.clone(), from: r.level(calendar), to: w.level(calendar) }),
            None => out.push(PermissionChange::Added { who: w.who.clone(), level: w.level(calendar) }),
        }
    }
    let kept: std::collections::HashSet<String> = wanted.iter().map(|w| w.who.key()).collect();
    for r in read.entries.iter().filter(|r| !kept.contains(&r.who.key())) {
        out.push(PermissionChange::Removed { who: r.who.clone(), level: r.level(calendar) });
    }
    // A server that takes people one by one keeps those it can't name.
    if !out.is_empty() && !read.unknown.is_empty() && read.terms.is_none() {
        out.push(PermissionChange::Unknown { count: read.unknown.len() });
    }
    out
}

/// Who among `wanted` is everyone (Default, Anonymous) given more than the usual least
/// ([`Rights::beyond_the_usual`]): what the summary warns about.
pub fn everyone_widened(calendar: bool, wanted: &[Permission]) -> Vec<Who> {
    wanted.iter().filter(|p| p.who.is_everyone() && p.rights.beyond_the_usual(calendar)).map(|p| p.who.clone()).collect()
}

/// Where what the server has after a write isn't what was asked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "gap", rename_all = "camelCase")]
pub enum PermissionGap {
    /// Asked for at `asked`, the server gives `got`.
    Other { who: Who, asked: Level, got: Level },
    /// Asked for, the server doesn't list them.
    Missing { who: Who, asked: Level },
    /// Taken off, the server still lists them.
    Kept { who: Who, level: Level },
    /// Not asked for, the server lists them (another address of someone just added, mostly).
    Extra { who: Who, level: Level },
}

/// What the server's set `got` doesn't do of what was `asked` in place of `before`.
pub fn permission_gaps(asked: &[Permission], before: &PermissionSet, got: &PermissionSet) -> Vec<PermissionGap> {
    let calendar = got.calendar;
    let mut out = Vec::new();
    for a in asked {
        match got.get(&a.who) {
            Some(g) if g.rights == a.rights => {}
            Some(g) => out.push(PermissionGap::Other { who: a.who.clone(), asked: a.level(calendar), got: g.level(calendar) }),
            // Someone given no rights at all may well be left out: they have none.
            None if a.rights == Rights::default() && !a.who.is_everyone() => {}
            None => out.push(PermissionGap::Missing { who: a.who.clone(), asked: a.level(calendar) }),
        }
    }
    let asked_keys: std::collections::HashSet<String> = asked.iter().map(|a| a.who.key()).collect();
    for g in got.entries.iter().filter(|g| !asked_keys.contains(&g.who.key())) {
        let level = g.level(calendar);
        if before.get(&g.who).is_some() {
            out.push(PermissionGap::Kept { who: g.who.clone(), level });
        } else {
            out.push(PermissionGap::Extra { who: g.who.clone(), level });
        }
    }
    out
}

#[cfg(test)]
mod tests;
