// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Where the copies a transfer made are now, for Undo to take them back: each by the id its
//! server gave it, never by what it looks like. The folder is read again first, so a message
//! moved or deleted since is not among them.

use quatrelle_model::job::transfer::Event;

use super::*;
use crate::sync::SearchArg;

/// The numbers messages have in an account's lists, from the ids its server gave.
type Numbers<'a> = &'a dyn Fn(&str) -> Option<u32>;

/// Those of `ids` that `folder`'s list has, each with its message.
fn listed(store: &Store, account: &str, folder: &str, ids: &[String], number: Numbers) -> Vec<(String, MessageKey)> {
    let list = match store.load_folder(account, folder) {
        Ok(list) => list,
        Err(e) => {
            log::warn!("{account}: a folder's list wasn't read: {e}");
            return Vec::new();
        }
    };
    ids.iter().filter_map(|id| Some((id.clone(), list.find(number(id)?)?.key.clone()))).collect()
}

/// The copies as this computer knows them: an account without a server, or one that can't be
/// reached now.
pub(super) fn in_the_cache(store: &Store, account: &str, folder: &str, undo: u64, ids: &[String]) -> Event {
    let all = store.load_accounts().unwrap_or_default();
    let of = all.iter().find(|a| a.id == account);
    let state = of.filter(|a| a.is_api()).and_then(|_| jmap::State::load(store, account).ok());
    let number = |id: &str| if of.is_some_and(AccountConfig::is_api) { state.as_ref()?.known(id) } else { id.parse().ok() };
    let read = of.is_some_and(|a| a.is_local() || a.pop.is_some());
    let found = listed(store, account, folder, ids, &number);
    Event::Found { account: account.into(), folder: folder.into(), undo, asked: ids.to_vec(), found, read }
}

/// The originals `keys` as this computer's list of `folder` has them, `read` or not.
pub(super) fn originals(store: &Store, account: &str, folder: &str, undo: u64, keys: &[MessageKey], read: bool) -> Event {
    let list = store.load_folder(account, folder).inspect_err(|e| log::warn!("{account}: a folder's list wasn't read: {e}"));
    let there = list.map(|l| keys.iter().filter(|k| l.find(k.uid).is_some_and(|m| m.key == **k)).cloned().collect()).unwrap_or_default();
    Event::Checked { account: account.into(), folder: folder.into(), undo, asked: keys.to_vec(), there, read }
}

impl Worker {
    /// Whether the originals `keys` are still on the server, `folder` read again now.
    pub(super) fn check_originals(&mut self, folder: &str, undo: u64, keys: &[MessageKey]) -> Event {
        let read = self.acc.pop.is_some() || self.read_again(folder);
        if !read && self.is_gone(folder) {
            return Event::Checked { account: self.id(), folder: folder.into(), undo, asked: keys.to_vec(), there: Vec::new(), read: true };
        }
        originals(&self.store, &self.acc.id, folder, undo, keys, read)
    }

    /// Whether the server, asked again now, doesn't list `folder` any more.
    fn is_gone(&mut self, folder: &str) -> bool {
        self.conn.is_some() && self.relist() && self.conn.is_some() && !self.folders.iter().any(|f| f.path == folder)
    }

    /// `folder` read again now, the account connected first when it isn't.
    fn read_again(&mut self, folder: &str) -> bool {
        if self.conn.is_none()
            && !self.auth_failed
            && let Err(e) = self.connect()
        {
            self.connect_failed(e);
        }
        self.conn.is_some() && self.sync_one_read(folder)
    }

    pub(super) fn find_copies(&mut self, folder: &str, undo: u64, ids: &[String]) -> Event {
        let (store, account) = (self.store.clone(), self.id());
        if self.acc.pop.is_some() {
            return in_the_cache(&store, &account, folder, undo, ids);
        }
        let mut read = self.read_again(folder);
        // Not there to be read: nothing is left in it, unless it can't be said.
        if !read && self.is_gone(folder) {
            return Event::Found { account, folder: folder.into(), undo, asked: ids.to_vec(), found: Vec::new(), read: true };
        }
        if read && let Err(e) = self.bring_copies(folder, ids) {
            log::info!("{account}: copies made here can't be looked for: {e}");
            read = false;
            if e.is_fatal() || e.is_refused_sign_in() {
                self.failed(e);
            }
        }
        let (api, jstate) = (self.acc.is_api(), &self.jstate);
        let number = |id: &str| if api { jstate.known(id) } else { id.parse().ok() };
        let found = listed(&store, &account, folder, ids, &number);
        Event::Found { account, folder: folder.into(), undo, asked: ids.to_vec(), found, read }
    }

    /// Those of `ids` still in `folder` that its list leaves out (received before the time kept
    /// here), brought into it.
    fn bring_copies(&mut self, folder: &str, ids: &[String]) -> Result<()> {
        let (store, account) = (self.store.clone(), self.id());
        let list = store.load_folder(&account, folder)?;
        let (api, jstate) = (self.acc.is_api(), &self.jstate);
        let number = |id: &str| if api { jstate.known(id) } else { id.parse().ok() };
        let out: Vec<String> = ids.iter().filter(|id| number(id).is_none_or(|n| list.find(n).is_none())).take(jmap::FOUND_MAX).cloned().collect();
        if out.is_empty() {
            return Ok(());
        }
        match self.conn.as_mut() {
            Some(Conn::Imap(c)) => {
                let uids: Vec<u32> = out.iter().filter_map(|id| id.parse().ok()).collect();
                let which = [SearchArg::Atom("UID".into()), SearchArg::Atom(crate::imap::uid_set(&uids))];
                crate::sync::find_on_server(c, &store, &account, folder, &which, jmap::FOUND_MAX, &mut |_, _| true)?;
            }
            Some(Conn::Jmap(c)) => drop(jmap::bring_still_in(c, &mut self.jstate, &store, &account, folder, &out)?),
            Some(Conn::Ews(c)) => drop(crate::ews::bring_still_in(c, &mut self.jstate, &store, &account, folder, &out)?),
            Some(Conn::Graph(c)) => drop(crate::graph::bring_still_in(c, &mut self.jstate, &store, &account, folder, &out)?),
            Some(Conn::Pop) | None => return Err(NetError::Closed("not connected".into())),
        }
        self.save_jstate();
        self.sink.emit(super::Event::FolderChanged { account, folder: folder.into() });
        Ok(())
    }
}
