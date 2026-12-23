// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The files of a conversation, both ways ([`Job::Download`], [`Job::Attach`]): a file shared in
//! the room fetched from the user's own Nextcloud (WebDAV) and saved, or a local file put on it and
//! shared in the room. Each runs on a thread of its own (a big file never holds the room's chat),
//! at most [`MAX_TRANSFERS`] at a time, and ends with one event naming the engine's ask.
//!
//! What is hostile here: the path, the name and the size of a shared file come from the server
//! and the sender. The path is checked by the client ([`super::webdav`]), the name is made safe
//! when saved, the size is a hint only (the cap is counted as the bytes come). Without a place
//! given by the user a file is saved in the user's own folder of files handed to other apps; a place
//! the user chose must be a full path. A conversation of another server takes and gives files
//! only when Talk allows it. The log says counts and statuses, never a name or a path.

use std::path::{Path, PathBuf};

use quatrelle_model::NextcloudError;
use quatrelle_model::pim::talk::{Event, Place};

mod avatars;
#[cfg(test)]
mod avatars_tests;
mod parcel;
#[cfg(test)]
mod parcel_tests;
mod previews;
mod shared;
#[cfg(test)]
mod shared_tests;
mod tries;
#[cfg(test)]
mod tries_tests;
mod voice;
#[cfg(test)]
mod voice_tests;

pub(super) use avatars::Avatars;
pub use avatars::avatar_emoji_of;
pub(crate) use parcel::ParcelNews;
pub(super) use parcel::Parcels;
pub(super) use previews::Previews;
pub use previews::preview_kind;
pub use shared::{overview_of, shared_of};
pub(crate) use tries::Tries;
pub(super) use voice::Listening;

use super::worker::{Msg, Worker, token_of};
use super::{FEDERATED_FILES, MAX_DOWNLOAD, Nextcloud, NextcloudCaps};
use crate::worker::connect::fenced;

/// The most transfers running at once for an account.
pub(super) const MAX_TRANSFERS: usize = 4;
/// The longest place the user chose that is taken, in bytes.
const MAX_PLACE: usize = 4096;

/// What a download is about, as the engine asked.
pub(super) struct Wanted {
    pub(super) ask: u64,
    pub(super) room: String,
    pub(super) path: String,
    pub(super) name: String,
    pub(super) to: Option<String>,
    pub(super) size: Option<u64>,
}

impl Worker {
    /// A transfer started on its own thread: `work` makes its answer, which is emitted (none: it
    /// tells the worker itself, as `refuse` does then).
    fn transfer<E: Into<Option<Event>>>(&mut self, what: &'static str, work: impl FnOnce() -> E + Send + 'static, refuse: impl FnOnce(String) -> E) {
        if self.transfers.load(std::sync::atomic::Ordering::SeqCst) >= MAX_TRANSFERS {
            return self.emit_some(refuse("Too many files are going up or down: wait for one to end".into()).into());
        }
        let (emit, transfers, tx) = (self.d.emit.clone(), self.transfers.clone(), self.tx.clone());
        transfers.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let done = transfers.clone();
        let started = std::thread::Builder::new().name(format!("talk-{what}")).spawn(move || {
            // A panic of a parser is the transfer's failure, never the worker's.
            let event = fenced(work);
            done.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
            match event {
                Some(event) => {
                    if let Some(event) = event.into() {
                        emit(event);
                    }
                }
                None => log::warn!("talk: a file transfer stopped unexpectedly"),
            }
            // Its place is free: what waits for one goes at once.
            let _ = tx.send(Msg::Transferred);
        });
        if let Err(e) = started {
            transfers.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
            log::warn!("{}: talk: no thread for a file: {e}", self.account);
            self.emit_some(refuse("The file couldn't be started; try again".into()).into());
        }
    }

    fn emit_some(&self, event: Option<Event>) {
        if let Some(event) = event {
            self.emit(event);
        }
    }

    /// [`Job::Download`]: the file saved, and where.
    pub(super) fn download_job(&mut self, want: Wanted) {
        let (account, ask) = (self.account.clone(), want.ask);
        let said = |result: Result<String, String>| Event::Downloaded { account: account.clone(), ask, result };
        let Some(token) = token_of(&want.room) else { return self.emit(said(Err("That conversation can't be used".into()))) };
        let Some(federated) = self.rooms.get(&token).map(|r| r.room.federated) else {
            return self.emit(said(Err(NextcloudError::Gone.to_string())));
        };
        if want.size.is_some_and(|s| s > MAX_DOWNLOAD) {
            return self.emit(said(Err(NextcloudError::TooBig.to_string())));
        }
        if let Some(to) = &want.to
            && (to.len() > MAX_PLACE || to.chars().any(char::is_control) || !Path::new(to).is_absolute())
        {
            return self.emit(said(Err("Choose a full path to save the file in".into())));
        }
        let n = match self.asking() {
            Ok(n) => n,
            Err(why) => return self.emit(said(Err(why))),
        };
        let dir = self.files_dir();
        let (account, name) = (self.account.clone(), want.name);
        let (path, to) = (want.path, want.to);
        let work = move || {
            let result = save(&n, federated, &path, &name, to.as_deref(), dir).map_err(|e| e.to_string());
            if let Err(why) = &result {
                log::info!("{account}: talk: a file wasn't saved: {why}");
            }
            Event::Downloaded { account, ask, result }
        };
        let refused = self.account.clone();
        self.transfer("download", work, |why| Event::Downloaded { account: refused, ask, result: Err(why) });
    }

    /// [`Job::Attach`]: the local file `file` put on the server and shared in `room`, at `place`.
    pub(super) fn attach_job(&mut self, room: &str, ask: u64, file: String, place: Place) {
        let account = self.account.clone();
        let said = |error: Option<String>| Event::Attached { account: account.clone(), ask, error };
        let Some(token) = token_of(room) else { return self.emit(said(Some("That conversation can't be used".into()))) };
        let Some(federated) = self.rooms.get(&token).map(|r| r.room.federated) else {
            return self.emit(said(Some(NextcloudError::Gone.to_string())));
        };
        let n = match self.asking() {
            Ok(n) => n,
            Err(why) => return self.emit(said(Some(why))),
        };
        let account = self.account.clone();
        let work = move || {
            let sent = attach(&n, &token, federated, Path::new(&file), place);
            if let Err(e) = &sent {
                log::info!("{account}: talk: a file wasn't shared: {e}");
            }
            Event::Attached { account, ask, error: sent.err().map(|e| e.to_string()) }
        };
        let refused = self.account.clone();
        self.transfer("attach", work, |why| Event::Attached { account: refused, ask, error: Some(why) });
    }

    /// Where a file opened without a place chosen goes: a test's folder, else the user's own
    /// folder of files handed to other apps.
    fn files_dir(&self) -> Option<PathBuf> {
        self.d.files_dir.clone().or_else(|| quatrelle_store::scratch_dir("open"))
    }
}

/// A file saved: at `to` when the user chose, else in `dir` under its own name made safe. Where.
fn save(n: &Nextcloud, federated: bool, path: &str, name: &str, to: Option<&str>, dir: Option<PathBuf>) -> Result<String, NextcloudError> {
    if federated && !n.capabilities()?.federated_files {
        return Err(NextcloudError::Failed(FEDERATED_FILES.into()));
    }
    let at = match to {
        Some(to) => {
            n.dav_get(path, Path::new(to), MAX_DOWNLOAD)?;
            PathBuf::from(to)
        }
        None => {
            let dir = dir.ok_or_else(|| NextcloudError::Failed("There's no folder to put the file in".into()))?;
            n.dav_get_in(path, &dir, name, MAX_DOWNLOAD)?
        }
    };
    at.into_os_string().into_string().map_err(|_| NextcloudError::Failed("The file's place can't be written".into()))
}

/// A file put on the server and shared in a room.
fn attach(n: &Nextcloud, token: &str, federated: bool, file: &Path, place: Place) -> Result<(), NextcloudError> {
    let caps = n.capabilities()?;
    n.talk_attach(&caps, token, federated, file, place)
}
