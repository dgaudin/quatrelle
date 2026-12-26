// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An account's worker: an IMAP server's subscriptions, changed and listed for the window
//! ([`Job::Subscriptions`]), and the folders listed without those not shown here: the rest of the
//! sync takes them for not on the server, so nothing of them is read nor kept.

use quatrelle_model::addr::subscriptions::{SERVER_FOLDERS_MAX, ServerFolder, is_subscribed};

use super::*;
use crate::imap::Client;

/// The folders shown here: all the server lists, unless the account hides some (its subscriptions
/// are asked for then, and only then). A server that refuses to say them is no reason to fail.
pub(super) fn list<S: std::io::Read + std::io::Write>(c: &mut Client<S>, acc: &AccountConfig) -> Result<Vec<Folder>> {
    let folders = c.list(&acc.id)?;
    if !acc.hides_folders() {
        return Ok(folders);
    }
    let subscribed = match c.subscribed() {
        Ok(s) => Some(s),
        Err(e @ (NetError::No(_) | NetError::Bad(_))) => {
            log::info!("{}: the server doesn't say which folders are subscribed to: {e}", acc.id);
            None
        }
        Err(e) => return Err(e),
    };
    Ok(acc.shown_folders(folders, subscribed.as_ref()))
}

/// Every folder of the server, and whether it's subscribed to.
fn server_folders<S: std::io::Read + std::io::Write>(c: &mut Client<S>, account: &str) -> Result<Vec<ServerFolder>> {
    let folders = c.list(account)?;
    let subscribed = c.subscribed()?;
    Ok(folders
        .into_iter()
        .take(SERVER_FOLDERS_MAX)
        .map(|f| ServerFolder { subscribed: is_subscribed(&subscribed, &f.path), path: f.path, delimiter: f.delimiter, role: f.role })
        .collect())
}

impl Worker {
    /// Changes the subscriptions asked for, one after the other (one refused stops none; the
    /// connection lost stops all), and lists them again: what's shown is what the server has.
    pub(in crate::worker) fn subscriptions(&mut self, ask: u64, set: Vec<(String, bool)>, only: Option<bool>) {
        let account = self.id();
        let connected = if self.conn.is_none() { self.connect().err() } else { None };
        let (mut folders, mut done, mut error) = (None, Vec::new(), connected);
        match self.conn.as_mut() {
            _ if error.is_some() => {}
            Some(Conn::Imap(c)) => {
                for (path, on) in set {
                    match c.subscribe(&path, on) {
                        Ok(()) => done.push((path, on)),
                        Err(e) => {
                            let refused = matches!(e, NetError::No(_) | NetError::Bad(_));
                            error.get_or_insert(e);
                            if !refused {
                                break;
                            }
                        }
                    }
                }
                if error.as_ref().is_none_or(|e| matches!(e, NetError::No(_) | NetError::Bad(_))) {
                    match server_folders(c, &account) {
                        Ok(f) => folders = Some(f),
                        Err(e) => {
                            error.get_or_insert(e);
                        }
                    }
                }
            }
            _ => error = Some(NetError::No("only an IMAP server keeps subscriptions to folders".into())),
        }
        log::info!("{account}: subscriptions: {} changed, {} folders listed", done.len(), folders.as_ref().map_or(0, Vec::len));
        // The next listing goes by them: the session keeps the same from what it's told here.
        self.acc.folders_subscribed(&done);
        let only = only.filter(|_| folders.is_some());
        if let Some(only) = only {
            self.acc.subscribed_only = only;
        }
        let error = error.map(|e| self.broken(e));
        self.sink.emit(Event::Subscriptions { account, ask, folders, done, only, error });
    }
}
