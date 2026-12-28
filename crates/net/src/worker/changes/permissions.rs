// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An account's worker: a folder's permissions on its server, read, or written and read again
//! (whole on Exchange; person by person elsewhere, `by_person`), answered with [`Event::FolderPermissions`]. Read on the server each time; nothing
//! of it is kept, and the log says how many entries, never whose.

use quatrelle_model::job::{PERMISSIONS_CHANGED, Permission, PermissionFolder, PermissionSet};

use super::*;
use crate::ews_sharing;

mod answering;
mod by_person;
mod delegates;
mod invitations;

impl Worker {
    /// `folder`'s permissions, after writing `set` in place of them when given. A write that fails
    /// is still followed by a read: what's shown is what the server has. Before writing, the
    /// permissions are read again: unless they're `seen`, the set the person was shown the changes
    /// against, nothing is written, and what the server has now comes back with why
    /// ([`PERMISSIONS_CHANGED`]).
    pub(super) fn folder_permissions(&mut self, ask: u64, folder: PermissionFolder, set: Option<Vec<Permission>>, seen: Option<PermissionSet>) {
        let account = self.id();
        let kind = folder.kind();
        // A calendar server's needs no mail connection, and says nothing of it.
        if let Some(url) = by_person::dav_address(&folder) {
            let (read, wrote, error) = self.dav_permissions(url, folder.is_calendar(), set, seen);
            let entries = read.as_ref().map_or(0, |r| r.entries.len());
            log::info!("{account}: {kind} shared with {entries}{}", if wrote { ", after a write" } else { "" });
            let error = error.map(|e| e.to_string());
            return self.sink.emit(Event::FolderPermissions { account, ask, read, wrote, error });
        }
        let connected = if self.conn.is_none() { self.connect().err() } else { None };
        let (read, wrote, error) = match (connected, self.conn.as_ref()) {
            (Some(e), _) => (None, false, Some(e)),
            (None, Some(Conn::Ews(c))) => {
                let target = ews_sharing::target(&folder, |path| self.jstate.mailbox(path).ok().map(str::to_string));
                match target {
                    Err(e) => (None, false, Some(e)),
                    Ok(t) if set.is_some() => match c.folder_permissions(&t) {
                        Ok(now) if seen.as_ref().is_some_and(|seen| seen.same_as(&now)) => {
                            let written = set.as_deref().map(|s| c.set_folder_permissions(&t, s));
                            let read = c.folder_permissions(&t);
                            let wrote = matches!(written, Some(Ok(())));
                            match (written, read) {
                                (Some(Err(w)), Ok(r)) => (Some(r), false, Some(w)),
                                (Some(Err(w)), Err(_)) => (None, false, Some(w)),
                                (_, Ok(r)) => (Some(r), wrote, None),
                                (_, Err(e)) => (None, wrote, Some(e)),
                            }
                        }
                        Ok(now) => (Some(now), false, Some(NetError::Refused(PERMISSIONS_CHANGED.into()))),
                        Err(e) => (None, false, Some(e)),
                    },
                    Ok(t) => {
                        let written = set.as_deref().map(|s| c.set_folder_permissions(&t, s));
                        let read = c.folder_permissions(&t);
                        let wrote = matches!(written, Some(Ok(())));
                        match (written, read) {
                            (Some(Err(w)), Ok(r)) => (Some(r), false, Some(w)),
                            (Some(Err(w)), Err(_)) => (None, false, Some(w)),
                            (_, Ok(r)) => (Some(r), wrote, None),
                            (_, Err(e)) => (None, wrote, Some(e)),
                        }
                    }
                }
            }
            (None, Some(Conn::Graph(c))) => by_person::graph_permissions(c, &folder, set, seen),
            (None, _) => (None, false, Some(NetError::No("only an Exchange server keeps permissions on folders".into()))),
        };
        let entries = read.as_ref().map_or(0, |r| r.entries.len());
        log::info!("{account}: {kind} folder permissions: {entries} entries{}", if wrote { ", after a write" } else { "" });
        let error = error.map(|e| self.broken(e));
        self.sink.emit(Event::FolderPermissions { account, ask, read, wrote, error });
    }
}
