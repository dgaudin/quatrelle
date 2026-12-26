// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Sharing on a server that isn't Exchange: a CalDAV or CardDAV server (Nextcloud's `oc:share`,
//! CalendarServer's `CS:share`) and Microsoft 365 (`calendarPermissions`). There the people are
//! written one by one, each at one of the few levels the server knows, never as a whole set: what
//! nobody touched isn't sent, so nobody loses their access by being left out of an answer.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::{Level, Permission, PermissionSet, Who};

/// The most people a server's search gives back, and the longest text searched for (characters).
pub const MAX_SHAREES: usize = 50;
pub const SHAREE_TEXT_CHARS: usize = 100;

/// What a server grants beyond the rights right by right, as Microsoft 365 names it: someone who
/// also answers the owner's meetings, with their private appointments or not; or rights set
/// somewhere else that this server doesn't detail.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Role {
    #[default]
    Plain,
    Delegate,
    DelegateWithPrivate,
    Unknown,
}

impl Role {
    pub fn is_plain(&self) -> bool {
        *self == Role::Plain
    }
}

/// How the person given a share answered its invitation, on a server that waits for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ShareReply {
    Waiting,
    Declined,
    /// The server doesn't know who that is.
    Invalid,
}

/// How a server that writes its shares person by person shares this folder.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Terms {
    /// The levels it gives someone, from the most to the least.
    pub levels: Vec<Level>,
    /// People and groups are looked for on the server (Nextcloud), not named by an address.
    #[serde(default)]
    pub find: bool,
    /// Anyone who has its link reads it: a public link was made on the server.
    #[serde(default)]
    pub public: bool,
    /// Those of an entry when they aren't `levels`, by [`Who::key`].
    #[serde(default)]
    pub own_levels: BTreeMap<String, Vec<Level>>,
    /// The entries that can't be taken off, by [`Who::key`].
    #[serde(default)]
    pub fixed: BTreeSet<String>,
    /// Those who haven't accepted, by [`Who::key`].
    #[serde(default)]
    pub replies: BTreeMap<String, ShareReply>,
}

impl PermissionSet {
    /// The levels `who` can be given here.
    pub fn levels_for(&self, who: &Who) -> &[Level] {
        match &self.terms {
            None => Level::named(self.calendar),
            Some(t) => t.own_levels.get(&who.key()).unwrap_or(&t.levels),
        }
    }

    /// Whether `who` can be taken off (everyone's entry never is).
    pub fn removable(&self, who: &Who) -> bool {
        !who.is_everyone() && !self.terms.as_ref().is_some_and(|t| t.fixed.contains(&who.key()))
    }

    /// Whether a public link reads this folder.
    pub fn is_public(&self) -> bool {
        self.terms.as_ref().is_some_and(|t| t.public)
    }
}

/// What writing `wanted` in place of `read` asks of a server that takes people one by one: those
/// given a level they don't have (new or changed), and those taken off. Someone as they were is
/// in neither.
pub fn permission_steps(read: &PermissionSet, wanted: &[Permission]) -> (Vec<Permission>, Vec<Who>) {
    let given = wanted.iter().filter(|w| read.get(&w.who).is_none_or(|r| r.rights != w.rights)).cloned().collect();
    let kept: std::collections::HashSet<String> = wanted.iter().map(|w| w.who.key()).collect();
    let off = read.entries.iter().filter(|r| !kept.contains(&r.who.key())).map(|r| r.who.clone()).collect();
    (given, off)
}

/// Whom a server's search found, to share with.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sharees {
    pub people: Vec<Who>,
    /// There were more than [`MAX_SHAREES`].
    #[serde(default)]
    pub more: bool,
}
