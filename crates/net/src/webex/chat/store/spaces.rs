// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The records of the copy that aren't messages: a space and how far its copy has come
//! ([`SpaceRecord`]), its members, the names of the people met, and how far the list was read
//! ([`ListRecord`]).

use std::collections::BTreeMap;

use quatrelle_model::pim::teams::{ChatKind, LocalChat, Member, NotifyLevel, Sender, one_line};
use quatrelle_model::pim::webex::{MAX_NAMES, MAX_SPACE_MEMBERS, MAX_SPACES, Space, is_internal, webex_id_ok};
use quatrelle_store::Result;
use serde::{Deserialize, Serialize};

use super::pages::MAX_PAGES;
use super::{Copy, SPACES, hashed, json};
use crate::webex::chat::read::MODERATOR;

const MEMBERS: &str = "members";
const NAMES: &str = "names.json";
const LIST: &str = "list.json";

/// Where a message is in its space: when it was created, then its id for those of the same moment.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(default)]
pub(in crate::webex::chat) struct Key {
    pub(in crate::webex::chat) at: i64,
    pub(in crate::webex::chat) id: String,
}

/// Where a page of a space's messages is kept, and what it holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::webex::chat) struct PageRef {
    pub(super) key: u32,
    /// Its first (oldest) message.
    pub(super) first: Key,
    pub(super) count: u32,
}

/// Messages Webex has and the copy hasn't, between `below` and `above`, both of which it has: while it
/// was closed, more came than a page holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::webex::chat) struct Gap {
    pub(in crate::webex::chat) below: Key,
    pub(in crate::webex::chat) above: Key,
}

/// The other person of a one-to-one conversation; their name is empty while the members aren't read: a
/// message gave their address.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(in crate::webex::chat) struct Other {
    pub(in crate::webex::chat) id: String,
    pub(in crate::webex::chat) name: String,
    pub(in crate::webex::chat) address: String,
}

/// What the members of a space come to, kept with it: the list shows it without reading them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(in crate::webex::chat) struct Known {
    /// When they were last read, in Unix seconds (0: never).
    pub(in crate::webex::chat) asked: i64,
    /// How many were read (0: none yet).
    pub(in crate::webex::chat) count: u32,
    /// Webex has more than are kept.
    pub(in crate::webex::chat) more: bool,
    /// One is from outside the organisation.
    pub(in crate::webex::chat) external: bool,
    /// The user is one of its moderators.
    pub(in crate::webex::chat) moderator: bool,
    /// In a one-to-one conversation.
    pub(in crate::webex::chat) other: Option<Other>,
}

/// The last message, as the list shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(in crate::webex::chat) struct Last {
    pub(in crate::webex::chat) at: i64,
    pub(in crate::webex::chat) sender: Sender,
    pub(in crate::webex::chat) text: String,
    pub(in crate::webex::chat) external: bool,
}

/// A space in the copy, how far its copy has come, and what this computer alone knows of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(in crate::webex::chat) struct SpaceRecord {
    pub(in crate::webex::chat) space: Space,
    /// Its messages are read up to this activity of the list.
    pub(in crate::webex::chat) seen: i64,
    /// When its newest messages were last read, in Unix seconds (0: never).
    pub(in crate::webex::chat) read_at: i64,
    /// The newest message a page of Webex's gave: from it, without a hole, to [`Gap::above`] or to the
    /// oldest of the copy.
    pub(in crate::webex::chat) newest: Key,
    pub(in crate::webex::chat) gap: Option<Gap>,
    /// Webex has messages older than the copy's oldest.
    pub(in crate::webex::chat) more_before: bool,
    /// The pages of its messages, oldest first.
    pub(super) pages: Vec<PageRef>,
    pub(super) next_key: u32,
    pub(in crate::webex::chat) known: Known,
    /// The last message seen by the user: what others wrote after it is unread.
    pub(in crate::webex::chat) mark: Key,
    pub(in crate::webex::chat) unread: u32,
    pub(in crate::webex::chat) last: Option<Last>,
    /// Webex refused its messages: not asked for again before then, in Unix seconds.
    pub(in crate::webex::chat) refused_until: i64,
    pub(in crate::webex::chat) favorite: bool,
    pub(in crate::webex::chat) level: NotifyLevel,
    /// Unix seconds; 0: not muted.
    pub(in crate::webex::chat) muted_until: i64,
}

impl SpaceRecord {
    /// A space new to the copy, read up to `mark`.
    pub(in crate::webex::chat) fn new(space: Space, mark: i64) -> SpaceRecord {
        SpaceRecord { space, mark: Key { at: mark, id: String::new() }, ..SpaceRecord::default() }
    }

    /// The settings of its kept on this computer.
    pub(in crate::webex::chat) fn local(&self) -> LocalChat {
        LocalChat { chat: self.space.id.clone(), favorite: self.favorite, level: self.level, muted_until: self.muted_until, ..LocalChat::default() }
    }

    /// While the members of a one-to-one conversation aren't read, the first of `messages`' senders who isn't
    /// `me` is the other person, by the address the message gives.
    pub(in crate::webex::chat) fn meet<'a>(&mut self, me: &str, mut senders: impl Iterator<Item = &'a Sender>) {
        if self.known.asked == 0 && self.direct() {
            let other = |s: &Sender| match s {
                Sender::User { id, name, .. } if id != me => Some(Other { id: id.clone(), name: String::new(), address: name.clone() }),
                _ => None,
            };
            self.known.other = senders.find_map(other).or(self.known.other.take());
        }
    }

    /// Whether someone in it may be from outside and isn't known to be: its members aren't read, or not all
    /// of them, or the other person of two isn't among them any more.
    pub(in crate::webex::chat) fn unchecked(&self) -> bool {
        !self.known.external && (self.known.asked == 0 || self.known.more || (self.direct() && self.known.other.is_none()))
    }

    fn direct(&self) -> bool {
        self.space.kind == ChatKind::OneOnOne
    }

    /// The oldest message the copy has; none: it has none.
    pub(in crate::webex::chat) fn oldest(&self) -> Option<&Key> {
        self.pages.first().map(|p| &p.first)
    }

    /// What `members`, asked for at `asked`, come to for the user `me` of the organisation `org`.
    pub(in crate::webex::chat) fn know(&mut self, members: &[Member], more: bool, asked: i64, me: &str, org: &str) {
        let others = || members.iter().filter(|m| m.user_id != me);
        let direct = self.direct();
        self.known = Known {
            asked,
            count: u32::try_from(members.len()).unwrap_or(u32::MAX),
            more,
            external: others().any(|m| !is_internal(m, org)),
            moderator: members.iter().any(|m| m.user_id == me && m.roles.iter().any(|r| r == MODERATOR)),
            other: others().next().filter(|_| direct).map(|m| Other { id: m.user_id.clone(), name: m.name.clone(), address: m.address.clone() }),
        };
    }
}

/// How far the list was read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(in crate::webex::chat) struct ListRecord {
    /// When it was last read in full or as far as was needed, by Webex's time in milliseconds (0: never).
    pub(in crate::webex::chat) at: i64,
    /// The latest activity it gave then.
    pub(in crate::webex::chat) upto: i64,
    /// The first copy is over.
    pub(in crate::webex::chat) copied: bool,
}

/// Someone met, by their id.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(in crate::webex::chat) struct Named {
    pub(in crate::webex::chat) name: String,
    pub(in crate::webex::chat) address: String,
}

/// The members of one space, as they are kept.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct MembersRecord {
    chat: String,
    members: Vec<Member>,
}

fn space_key(id: &str) -> String {
    format!("{SPACES}/{}.json", hashed(id))
}

fn members_key(id: &str) -> String {
    format!("{MEMBERS}/{}.json", hashed(id))
}

/// A space's record as it is written.
pub(super) fn space_file(r: &SpaceRecord) -> Result<(String, Vec<u8>)> {
    Ok((space_key(&r.space.id), json("space", r)?))
}

impl Copy {
    /// Every space of the copy, at most [`MAX_SPACES`].
    pub(in crate::webex::chat) fn spaces(&self) -> Vec<SpaceRecord> {
        let names = self.names(SPACES);
        names.iter().take(MAX_SPACES.saturating_mul(2)).filter_map(|name| self.space_named(name)).take(MAX_SPACES).collect()
    }

    /// The space whose record is called `name`, when it is that space's.
    fn space_named(&self, name: &str) -> Option<SpaceRecord> {
        let key = format!("{SPACES}/{name}");
        let mut r: SpaceRecord = serde_json::from_slice(&self.read(&key)?).ok()?;
        if !webex_id_ok(&r.space.id) || space_key(&r.space.id) != key {
            return None;
        }
        let extra = r.pages.len().saturating_sub(MAX_PAGES);
        r.pages.drain(..extra);
        r.pages.sort_by(|a, b| a.first.cmp(&b.first));
        r.space.title = r.space.title.map(|t| one_line(&t)).filter(|t| !t.is_empty());
        if let Some(last) = &mut r.last {
            last.text = one_line(&last.text);
        }
        if let Some(other) = r.known.other.take_if(|o| !webex_id_ok(&o.id)) {
            log::debug!("webex copy: a person without an id, of {} letters", other.name.len());
        }
        Some(r)
    }

    /// Spaces' records written, all of them or none.
    pub(in crate::webex::chat) fn put_spaces<'a>(&self, records: impl IntoIterator<Item = &'a SpaceRecord>) -> Result<()> {
        let files = records.into_iter().filter(|r| webex_id_ok(&r.space.id)).map(space_file).collect::<Result<Vec<_>>>()?;
        self.write(&files)
    }

    pub(in crate::webex::chat) fn put_space(&self, r: &SpaceRecord) -> Result<()> {
        self.put_spaces([r])
    }

    /// A space's record, members and messages deleted.
    pub(in crate::webex::chat) fn remove_space(&self, id: &str) -> Result<()> {
        self.remove(&space_key(id))?;
        self.remove(&members_key(id))?;
        self.remove(&super::pages::folder(id))
    }

    /// The members of the space `id`, at most [`MAX_SPACE_MEMBERS`]; empty: not read yet.
    pub(in crate::webex::chat) fn members(&self, id: &str) -> Vec<Member> {
        let kept = self.read(&members_key(id)).and_then(|b| serde_json::from_slice::<MembersRecord>(&b).ok()).filter(|r| r.chat == id);
        let mut members = kept.map(|r| r.members).unwrap_or_default();
        members.truncate(MAX_SPACE_MEMBERS);
        members.retain(|m| webex_id_ok(&m.user_id));
        for m in &mut members {
            (m.name, m.address) = (one_line(&m.name), one_line(&m.address));
            m.roles.truncate(1);
        }
        members
    }

    /// The members of a space kept, with its record.
    pub(in crate::webex::chat) fn put_members(&self, r: &SpaceRecord, members: &[Member]) -> Result<()> {
        let kept = MembersRecord { chat: r.space.id.clone(), members: members.to_vec() };
        self.write(&[(members_key(&r.space.id), json(MEMBERS, &kept)?), space_file(r)?])
    }

    /// The names of the people met, by their ids, at most [`MAX_NAMES`].
    pub(in crate::webex::chat) fn people(&self) -> BTreeMap<String, Named> {
        let kept: BTreeMap<String, Named> = self.read(NAMES).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let named = |n: Named| Named { name: one_line(&n.name), address: one_line(&n.address) };
        kept.into_iter().filter(|(id, _)| webex_id_ok(id)).take(MAX_NAMES).map(|(id, n)| (id, named(n))).collect()
    }

    pub(in crate::webex::chat) fn put_people(&self, people: &BTreeMap<String, Named>) -> Result<()> {
        self.write(&[(NAMES.to_string(), json(NAMES, people)?)])
    }

    pub(in crate::webex::chat) fn list(&self) -> ListRecord {
        self.read(LIST).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub(in crate::webex::chat) fn put_list(&self, list: &ListRecord) -> Result<()> {
        self.write(&[(LIST.to_string(), json(LIST, list)?)])
    }
}
