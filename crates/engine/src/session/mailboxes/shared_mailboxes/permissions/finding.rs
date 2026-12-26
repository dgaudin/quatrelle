// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Sharing on a CalDAV or CardDAV server: which of the account's calendars, task lists and
//! address books are its own there, and whom they're shared with — by address, or, on a server
//! that shares with its own people and groups alone (Nextcloud), one its search found while the
//! window was open. Nobody is added there by a name or id a command makes up: what's shown and
//! written is what the server gave.

use quatrelle_model::job::{NO_SHARING, PermissionSet, SHAREE_TEXT_CHARS};
use quatrelle_model::pim::{Pim, is_local_book, is_local_task_list, is_web_calendar};

use super::*;

/// The folder's id, when it's a web address: a collection of a CalDAV or CardDAV server.
fn address(folder: &PermissionFolder) -> Option<&str> {
    let id = match folder {
        PermissionFolder::Calendar { id } | PermissionFolder::Contacts { id } | PermissionFolder::Tasks { id } => id,
        PermissionFolder::Mail { .. } => return None,
    };
    let web = |scheme: &str| id.get(..scheme.len()).is_some_and(|s| s.eq_ignore_ascii_case(scheme));
    (web("https://") || web("http://")).then_some(id)
}

pub(super) fn on_dav(folder: &PermissionFolder) -> bool {
    address(folder).is_some()
}

/// The most people a window remembers its searches found.
const KNOWN_MAX: usize = 2000;

/// Google's servers: its calendars and contacts are shared on its own pages alone.
const GOOGLE: [&str; 3] = ["google.com", "googleapis.com", "googleusercontent.com"];

/// The server `folder` is on, and whether it's its address books' side: what a server says of
/// sharing holds for all it keeps of that kind.
pub(super) fn server_of(folder: &PermissionFolder) -> Option<(String, bool)> {
    let host = quatrelle_model::addr::trust::url_host(address(folder)?)?.to_ascii_lowercase();
    Some((host, matches!(folder, PermissionFolder::Contacts { .. })))
}

/// What else of the collection goes with a folder shared: one that holds appointments and tasks
/// is shared whole, from either side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AlsoShared {
    /// A task list's: the appointments of this calendar.
    Appointments(String),
    /// A calendar's: the tasks of this list.
    Tasks(String),
}

impl AlsoShared {
    pub(super) fn said(&self) -> serde_json::Value {
        let (what, of) = match self {
            AlsoShared::Appointments(of) => ("appointments", of),
            AlsoShared::Tasks(of) => ("tasks", of),
        };
        serde_json::json!({"what": what, "of": of, "why": "the server keeps both in one collection, shared whole"})
    }
}

/// Whether the collection `folder` names is the account's own to share, as its last sync listed
/// it (one it can't write to isn't, nor a list that's someone else's); `None` when it lists none.
pub(super) fn dav_collection(pim: Option<&Pim>, folder: &PermissionFolder) -> Option<bool> {
    let pim = pim?;
    match folder {
        PermissionFolder::Calendar { id } => pim.calendars.iter().find(|c| c.id == *id && !is_web_calendar(id)).map(|c| !c.read_only && !c.not_own),
        PermissionFolder::Contacts { id } => pim.books.iter().find(|b| b.id == *id && !is_local_book(id)).map(|b| !b.read_only),
        PermissionFolder::Tasks { id } => pim.task_lists.iter().find(|l| l.id == *id && !is_local_task_list(id)).map(|l| !l.read_only && !l.foreign),
        PermissionFolder::Mail { .. } => None,
    }
}

/// The one person or group `text` names, by their address or what the server names them with,
/// among those the window's searches found and those listed already.
pub(super) fn one_found(v: &PermissionsView, read: &PermissionSet, text: &str) -> Result<Who, CmdError> {
    let text = text.trim();
    let named = |w: &&Who| match w {
        Who::Principal { href, address, .. } => href == text || (!address.is_empty() && address.eq_ignore_ascii_case(text)),
        _ => false,
    };
    let all = v.known.iter().chain(read.entries.iter().map(|e| &e.who));
    let mut one: Option<&Who> = None;
    for w in all.filter(named) {
        match one {
            Some(o) if o.key() != w.key() => return Err(CmdError::Params("several people have that address there: name one by its href".into())),
            Some(_) => {}
            None => one = Some(w),
        }
    }
    one.cloned().ok_or_else(|| CmdError::Params("nobody the server found: look for them first (folder.findPeople)".into()))
}

impl Session {
    /// Someone added to a share on a server that writes them one by one: whom, and at one of its
    /// levels.
    pub(super) fn sharee(&self, v: &PermissionsView, read: &PermissionSet, w: Permission, own: &str) -> Result<Permission, CmdError> {
        let find = read.terms.as_ref().is_some_and(|t| t.find);
        let who = match &w.who {
            Who::Principal { href, .. } if find => one_found(v, read, href)?,
            Who::User { address, sid, name } if !find && sid.is_empty() => {
                let address = one_address(address).ok_or_else(|| CmdError::Params(format!("not an email address: {address}")))?;
                Who::User { address, name: quatrelle_model::pim::plain_name(name).chars().take(PERMISSION_NAME_CHARS).collect(), sid: String::new() }
            }
            _ if find => return Err(CmdError::Params("only someone the server found can be added (folder.findPeople)".into())),
            _ => return Err(CmdError::Params("only a person can be added, by their address".into())),
        };
        if who.address().is_some_and(|a| a.eq_ignore_ascii_case(own)) {
            return Err(CmdError::Params("that's this account itself: it has every right".into()));
        }
        if !read.levels_for(&who).contains(&w.level(read.calendar)) {
            return Err(CmdError::Params("not a level this server gives".into()));
        }
        Ok(Permission { who, rights: w.rights, said: None, unreadable: false })
    }

    /// Ask the server for its people and groups that `text` finds, to share the open folder with.
    pub fn find_sharees(&mut self, text: &str) -> CmdResult {
        let v = self.permissions.as_mut().ok_or_else(|| CmdError::Disabled("open the folder's permissions first".into()))?;
        if !v.read.as_ref().and_then(|r| r.terms.as_ref()).is_some_and(|t| t.find) {
            return Err(CmdError::Disabled("this server's people are named by their address".into()));
        }
        let text: String = quatrelle_model::pim::plain_name(text).chars().take(SHAREE_TEXT_CHARS).collect();
        if text.is_empty() {
            return Err(CmdError::Params("part of a name or address is needed".into()));
        }
        if v.finding || v.writing {
            return Err(CmdError::Disabled("wait for the server's answer".into()));
        }
        v.finding = true;
        v.error = None;
        self.jobs.push(Job::FindSharees { account: v.account.clone(), ask: v.ask, folder: v.folder.clone(), text });
        Ok(serde_json::json!({"asked": true}))
    }

    /// Whom the server found; a late answer to another window is dropped.
    pub(in crate::session) fn sharees_found(&mut self, account: &str, ask: u64, found: Sharees, error: Option<String>) {
        let Some(v) = self.permissions.as_mut().filter(|v| v.ask == ask && v.account == account && v.finding) else { return };
        v.finding = false;
        match error {
            Some(e) => v.error = Some(e),
            None => {
                // Each as the server names them now.
                let now: std::collections::HashSet<String> = found.people.iter().map(Who::key).collect();
                v.known.retain(|w| !now.contains(&w.key()));
                v.known.extend(found.people.iter().cloned());
                v.known.drain(..v.known.len().saturating_sub(KNOWN_MAX));
                v.found = Some(found);
            }
        }
    }

    /// What else is shared when `folder` is: the appointments kept with a task list, the tasks kept
    /// with a calendar.
    pub fn also_shared(&self, account: &str, folder: &PermissionFolder) -> Option<AlsoShared> {
        let id = address(folder)?;
        let p = self.pim.get(account)?;
        let calendar = p.calendars.iter().find(|c| c.id == id);
        let list = p.task_lists.iter().find(|l| l.id == id);
        match folder {
            PermissionFolder::Tasks { .. } => {
                let list = list.filter(|l| l.shared_kind || calendar.is_some())?;
                Some(AlsoShared::Appointments(calendar.map_or(&list.name, |c| &c.name).clone()))
            }
            PermissionFolder::Calendar { .. } => list.map(|l| AlsoShared::Tasks(l.name.clone())),
            _ => None,
        }
    }

    /// Whether the server `folder` is on is known not to share: Google's, or one that said so when
    /// it was last asked, since the program started.
    pub(super) fn shares_nothing(&self, account: &str, folder: &PermissionFolder) -> bool {
        let Some((host, contacts)) = server_of(folder) else { return false };
        let google = GOOGLE.iter().any(|g| host.strip_suffix(g).is_some_and(|h| h.is_empty() || h.ends_with('.')));
        google || self.unshared.contains(&(account.to_string(), host, contacts))
    }

    /// What the server's answer says of whether it shares: kept until it answers otherwise.
    pub(super) fn note_sharing(&mut self, account: &str, folder: &PermissionFolder, read: bool, error: Option<&str>) {
        let Some((host, contacts)) = server_of(folder) else { return };
        let key = (account.to_string(), host, contacts);
        if read {
            self.unshared.remove(&key);
        } else if error.is_some_and(|e| e.ends_with(NO_SHARING)) {
            self.unshared.insert(key);
        }
    }
}
