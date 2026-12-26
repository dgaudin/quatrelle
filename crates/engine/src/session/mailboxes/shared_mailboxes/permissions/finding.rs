// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Sharing on a CalDAV or CardDAV server: which of the account's calendars, task lists and
//! address books are its own there, and whom they're shared with — by address, or, on a server
//! that shares with its own people and groups alone (Nextcloud), one its search found while the
//! window was open. Nobody is added there by a name or id a command makes up: what's shown and
//! written is what the server gave.

use quatrelle_model::job::{PermissionSet, SHAREE_TEXT_CHARS};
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

/// Whether the collection `folder` names is the account's own to share, as its last sync listed
/// it (one it can't write to isn't); `None` when it lists none.
pub(super) fn dav_collection(pim: Option<&Pim>, folder: &PermissionFolder) -> Option<bool> {
    let pim = pim?;
    match folder {
        PermissionFolder::Calendar { id } => pim.calendars.iter().find(|c| c.id == *id && !is_web_calendar(id)).map(|c| !c.read_only && !c.not_own),
        PermissionFolder::Contacts { id } => pim.books.iter().find(|b| b.id == *id && !is_local_book(id)).map(|b| !b.read_only),
        PermissionFolder::Tasks { id } => pim.task_lists.iter().find(|l| l.id == *id && !is_local_task_list(id)).map(|_| true),
        PermissionFolder::Mail { .. } => None,
    }
}

/// The one person or group `text` names, by their address or what the server names them with,
/// among those the search found and those listed already.
pub(super) fn one_found(v: &PermissionsView, read: &PermissionSet, text: &str) -> Result<Who, CmdError> {
    let text = text.trim();
    let named = |w: &&Who| match w {
        Who::Principal { href, address, .. } => href == text || (!address.is_empty() && address.eq_ignore_ascii_case(text)),
        _ => false,
    };
    let all = v.found.iter().flat_map(|f| f.people.iter()).chain(read.entries.iter().map(|e| &e.who));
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
            None => v.found = Some(found),
        }
    }
}
