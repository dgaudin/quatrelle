// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An account's worker: a calendar, task list or address book shared on a server that takes
//! people one by one (CalDAV and CardDAV; Microsoft 365's calendars). Read, then only what
//! changes is asked, once; read again after, whatever the answer was: an answer that got lost is
//! settled by what the server lists, never by asking twice.

use quatrelle_model::job::{PUBLIC_LINK_APPEARED, Sharees, permission_gaps, permission_steps};

use super::*;

/// What a read, or a write read again, came to: what the server lists, whether it was written,
/// and what went wrong.
pub(super) type Outcome = (Option<PermissionSet>, bool, Option<NetError>);

/// `set` in place of `seen` where `read` says how it's shared and `write` asks for what changes
/// from what `read` just said.
pub(super) fn exchanged<S>(
    read: impl Fn() -> Result<S>,
    listed: impl Fn(&S) -> &PermissionSet,
    write: impl Fn(&S, &[Permission], &[quatrelle_model::job::Who]) -> Result<()>,
    set: Option<Vec<Permission>>,
    seen: Option<PermissionSet>,
) -> Outcome {
    let now = match read() {
        Ok(now) => now,
        Err(e) => return (None, false, Some(e)),
    };
    let before = listed(&now).clone();
    let Some(set) = set else { return (Some(before), false, None) };
    // Never written but against what the person was shown.
    if !seen.as_ref().is_some_and(|seen| seen.same_as(&before)) {
        let link = before.is_public() && seen.is_some_and(|seen| !seen.is_public());
        let why = if link { PUBLIC_LINK_APPEARED } else { PERMISSIONS_CHANGED };
        return (Some(before), false, Some(NetError::Refused(why.into())));
    }
    let (given, off) = permission_steps(&before, &set);
    let written = write(&now, &given, &off);
    match (written, read()) {
        (Ok(()), Ok(after)) => (Some(listed(&after).clone()), true, None),
        // Said to have failed (its answer lost, mostly): done all the same, when that's what the
        // server has.
        (Err(why), Ok(after)) => {
            let after = listed(&after);
            let done = permission_gaps(&set, &before, after).is_empty();
            (Some(after.clone()), done, (!done).then_some(why))
        }
        (Ok(()), Err(e)) => (None, true, Some(e)),
        (Err(why), Err(_)) => (None, false, Some(why)),
    }
}

/// The address of `folder` on a CalDAV or CardDAV server, when that's where it is.
pub(super) fn dav_address(folder: &PermissionFolder) -> Option<&str> {
    let id = match folder {
        PermissionFolder::Calendar { id } | PermissionFolder::Contacts { id } | PermissionFolder::Tasks { id } => id,
        PermissionFolder::Mail { .. } => return None,
    };
    let web = |scheme: &str| id.get(..scheme.len()).is_some_and(|s| s.eq_ignore_ascii_case(scheme));
    (web("https://") || web("http://")).then_some(id.as_str())
}

/// [`exchanged`] for one of a Microsoft 365 account's calendars; its other folders aren't shared
/// through Graph.
pub(super) fn graph_permissions(
    c: &crate::graph::Client,
    folder: &PermissionFolder,
    set: Option<Vec<Permission>>,
    seen: Option<PermissionSet>,
) -> Outcome {
    use crate::graph_pim::sharing;
    let PermissionFolder::Calendar { id } = folder else {
        return (None, false, Some(NetError::No(GRAPH_CALENDARS_ONLY.into())));
    };
    exchanged(|| sharing::permissions(c, id), |s| &s.set, |now, given, off| sharing::share(c, id, now, given, off), set, seen)
}

/// Said of a Microsoft 365 folder that isn't a calendar.
const GRAPH_CALENDARS_ONLY: &str = "Microsoft 365 lets another program share calendars only: share this one in Outlook";

impl Worker {
    /// A session with the account's calendar server, for `url`: one of the account's own
    /// collections, as its last sync listed them.
    fn dav_for(&self, url: &str) -> Result<crate::dav::Dav> {
        let pim = self.load_pim();
        let kept = pim.calendars.iter().map(|c| &c.id).chain(pim.task_lists.iter().map(|l| &l.id)).chain(pim.books.iter().map(|b| &b.id));
        if self.acc.ews.is_some() || self.acc.graph.is_some() || !kept.into_iter().any(|id| id == url) {
            return Err(NetError::No("not one of this account's calendars or address books".into()));
        }
        self.dav_signed_in(&pim)
    }

    pub(super) fn dav_permissions(&self, url: &str, calendar: bool, set: Option<Vec<Permission>>, seen: Option<PermissionSet>) -> Outcome {
        let dav = match self.dav_for(url) {
            Ok(dav) => dav,
            Err(e) => return (None, false, Some(e)),
        };
        exchanged(|| dav.sharing(url, calendar), |s| &s.set, |how, given, off| dav.share(url, how, given, off), set, seen)
    }

    /// The people of the account's calendar server that `text` finds.
    pub(in crate::worker) fn find_sharees(&mut self, ask: u64, folder: &PermissionFolder, text: &str) {
        let found = match dav_address(folder) {
            Some(url) => self.dav_for(url).and_then(|dav| dav.sharees(url, text)),
            None => Err(NetError::No("this server's people are named by their address".into())),
        };
        let (found, error) = match found {
            Ok(found) => (found, None),
            Err(e) => (Sharees::default(), Some(e.to_string())),
        };
        log::info!("{}: people to share with: {} found", self.acc.id, found.people.len());
        self.sink.emit(Event::Sharees { account: self.id(), ask, found, error });
    }
}

#[cfg(test)]
mod tests;
