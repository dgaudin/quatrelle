// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Files in Talk's conversations, as the engine keeps them: a file shared in the open room asked
//! of the worker (`talk.download`) to be opened with the system's app or saved where the user
//! says, and a local file put on the user's Nextcloud and shared in the open room
//! (`talk.attach`). The worker does the transfers; the engine only checks and remembers what it
//! asked, and hands the window what was saved ([`Session::take_talk_saved`]).
//!
//! What is hostile here: the message's file (its name, its path on the server, its size) is a
//! stranger's: a file with no path on the user's server is never asked for (only its link opens,
//! in the window, on a click); the name is only said (made one line) and used by the worker under
//! `sanitize_filename`; a path saved is taken only if it is where the engine asked: the user's own
//! folder of files handed to other apps for an Open (not deeper, under a name that is its own
//! `sanitize_filename`), or exactly the place the user chose. A name that could run code, or of a
//! kind Quatrelle doesn't know, is never opened: its folder is shown ([`teams_open`]). The worker's
//! words are on one line, cut. What is kept is bounded: at most [`DOWNLOADS_MAX`] downloads and
//! [`ATTACHES_MAX`] uploads waiting for an answer, [`SAVED_MAX`] saved files waiting for the
//! window; an answer to nothing asked is dropped.

use std::path::Path;

use quatrelle_mime::sanitize_filename;
use quatrelle_model::pim::talk::{FILE_MAX_UPLOAD, FILES_FEDERATED};
use quatrelle_model::pim::teams::Attachment;

use super::*;
use crate::session::pim::chats::teams::{TeamsOpen, teams_open};

mod parcel;
mod shared;
mod voice;

pub(super) use parcel::Parcels;
pub use parcel::{TalkParcel, TalkParcelLeft};
pub use shared::{TalkShared, TalkSharedList};
pub use voice::{Sounds, TalkHeard, TalkVoiceSent};

/// The most downloads waiting for an answer.
const DOWNLOADS_MAX: usize = 8;
/// The most uploads waiting for an answer.
const ATTACHES_MAX: usize = 8;
/// The most saved files waiting for the window.
const SAVED_MAX: usize = 16;
/// The longest place the user chose that is taken, in bytes.
const PLACE_MAX: usize = 4096;
/// The most characters of the worker's word on a failed transfer kept.
const WHY_MAX: usize = 300;

/// A file saved, for the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TalkSaved {
    pub path: String,
    pub name: String,
    pub how: TalkSavedHow,
}

/// What the window does with a saved file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TalkSavedHow {
    /// Opened with the system's app.
    Open,
    /// Its folder shown: its name could run code ([`TeamsOpen::CouldRun`]) or its kind is unknown.
    Folder(TeamsOpen),
    /// Saved where the user chose: said, nothing opened.
    SavedAs,
}

/// A download asked and not answered yet.
struct Asked {
    account: String,
    /// The message and its file, as the window knows them.
    message: String,
    attachment: String,
    name: String,
    /// The place the user chose, when they did.
    to: Option<String>,
}

/// The files of Talk the engine keeps.
#[derive(Default)]
pub(super) struct Files {
    downloads: HashMap<u64, Asked>,
    attaches: HashMap<u64, String>,
    saved: VecDeque<TalkSaved>,
    /// What the last transfer that failed said, once.
    error: Option<String>,
}

/// Whether `place` is a full path the user could have chosen: absolute, bounded, one line.
fn place_ok(place: &str) -> bool {
    !place.is_empty() && place.len() <= PLACE_MAX && !place.chars().any(char::is_control) && Path::new(place).is_absolute()
}

/// The worker's word on a failure, on one line and cut.
fn said(why: &str) -> String {
    one_line(why).chars().take(WHY_MAX).collect()
}

/// `path`, when it is a file of the user's own folder of files handed to other apps (not deeper)
/// under a name that is its own `sanitize_filename`.
fn in_open_folder(path: &str) -> Option<String> {
    let dir = crate::store::scratch_dir("open")?;
    let given = Path::new(path);
    let name = given.file_name()?.to_str()?;
    if given.parent() != Some(dir.as_path()) || sanitize_filename(name) != name {
        return None;
    }
    dir.join(name).into_os_string().into_string().ok()
}

impl Session {
    /// The room open and its account, token and whether it is on another server.
    pub(super) fn talk_files_room(&self) -> Result<(String, String, bool), CmdError> {
        let open = self.talk_chats.open.as_deref().ok_or_else(|| CmdError::Disabled("open a conversation first".into()))?;
        let (account, token) = talk::split_row_id(open).ok_or_else(|| CmdError::Disabled("open a conversation first".into()))?;
        if !self.talk_chats.running.contains_key(account) {
            return Err(CmdError::Disabled("this conversation's account isn't running Talk".into()));
        }
        let federated = self.talk_chats.room(open).is_some_and(|r| r.federated);
        Ok((account.to_string(), token.to_string(), federated))
    }

    /// Whether `account`'s server lets files be shared with a room of another server.
    fn talk_federated_files(&self, account: &str) -> bool {
        self.nextcloud.accounts.get(account).and_then(|n| n.caps.as_ref()).is_some_and(|c| c.federated_files)
    }

    /// The open room's message `message` file `attachment` asked of the worker: to be saved at
    /// `to` (a full path the user chose), or, without it, in the folder for other apps, to be
    /// opened. Only a file of a message that is here (in the window, or among what was shared) and
    /// that is on the user's own server (it has a path); its ask's number, or `None` when that one
    /// is being downloaded already.
    pub(crate) fn talk_download(&mut self, message: &str, attachment: &str, to: Option<&str>) -> Result<Option<u64>, CmdError> {
        let (account, room, federated) = self.talk_files_room()?;
        if to.is_some_and(|t| !place_ok(t)) {
            return Err(CmdError::Params(format!("`to` is a full path of at most {PLACE_MAX} bytes, without a control character")));
        }
        let m = self.talk_chats.message_here(message).filter(|m| m.deleted.is_none());
        let m = m.ok_or_else(|| CmdError::Disabled("that message isn't in the open conversation".into()))?;
        let found = m.attachments.iter().find_map(|a| match a {
            Attachment::Shared { id, name, path, size, .. } if id == attachment => Some((name.clone(), path.clone(), *size)),
            _ => None,
        });
        let (name, path, size) = found.ok_or_else(|| CmdError::Disabled("that isn't a file of the message".into()))?;
        let path = path.filter(|p| !p.is_empty()).ok_or_else(|| CmdError::Disabled("this file can only be opened through its link".into()))?;
        if federated && !self.talk_federated_files(&account) {
            return Err(CmdError::Disabled(FILES_FEDERATED.into()));
        }
        let name = one_line(&name).chars().take(MAX_NAME).collect::<String>();
        let f = &self.talk_chats.files;
        if f.downloads.values().any(|a| a.account == account && a.message == message && a.attachment == attachment && a.to.as_deref() == to) {
            return Ok(None);
        }
        if f.downloads.len() >= DOWNLOADS_MAX {
            return Err(CmdError::Disabled("too many files are being downloaded: wait for one to end".into()));
        }
        let ask = self.fresh_id();
        self.talk_chats.files.downloads.insert(
            ask,
            Asked {
                account: account.clone(),
                message: message.into(),
                attachment: attachment.into(),
                name: name.clone(),
                to: to.map(str::to_string),
            },
        );
        let job = talk::Job::Download { account, ask, room, path, name, to: to.map(str::to_string), size };
        self.push_job(Job::Talk { job });
        Ok(Some(ask))
    }

    /// The local file at `path` put on the user's server and shared in the open room, `chat`,
    /// the one it was picked for: never in another opened while the system's dialog was up, whose
    /// people aren't those the file was meant for. `place`: [`Session::talk_place`]. Its ask.
    pub(crate) fn talk_attach_file(&mut self, chat: &str, path: &str, place: talk::Place) -> Result<u64, CmdError> {
        self.talk_still_open(chat)?;
        let (account, room, federated) = self.talk_files_room()?;
        if self.talk_chats.read_only {
            return Err(CmdError::Disabled("this conversation is read-only".into()));
        }
        if !place_ok(path) {
            return Err(CmdError::Params(format!("`path` is a full path of at most {PLACE_MAX} bytes, without a control character")));
        }
        let meta = std::fs::metadata(path).map_err(|_| CmdError::Failed("that file can't be read".into()))?;
        if !meta.is_file() {
            return Err(CmdError::Params("`path` isn't a file".into()));
        }
        if meta.len() > FILE_MAX_UPLOAD {
            return Err(CmdError::Failed("files shared in a conversation are limited to 100 MB".into()));
        }
        if federated && !self.talk_federated_files(&account) {
            return Err(CmdError::Disabled(FILES_FEDERATED.into()));
        }
        if self.talk_chats.files.attaches.len() >= ATTACHES_MAX {
            return Err(CmdError::Disabled("too many files are being sent: wait for one to end".into()));
        }
        let ask = self.fresh_id();
        self.talk_chats.files.attaches.insert(ask, account.clone());
        self.push_job(Job::Talk { job: talk::Job::Attach { account, room, ask, file: path.to_string(), place } });
        Ok(ask)
    }

    /// The worker's word on a download. Taken only for one asked, of that account.
    pub(super) fn talk_downloaded(&mut self, account: &str, ask: u64, result: Result<String, String>) {
        let f = &mut self.talk_chats.files;
        if f.downloads.get(&ask).is_none_or(|a| a.account != account) {
            return;
        }
        let Some(asked) = f.downloads.remove(&ask) else { return };
        match result {
            Err(why) => f.error = Some(said(&why)),
            Ok(path) => match (&asked.to, in_open_folder(&path)) {
                (Some(to), _) if *to == path => {
                    f.saved.push_back(TalkSaved { path, name: asked.name, how: TalkSavedHow::SavedAs });
                }
                (None, Some(path)) => {
                    let how = match teams_open(&asked.name) {
                        TeamsOpen::Opened => TalkSavedHow::Open,
                        other => TalkSavedHow::Folder(other),
                    };
                    f.saved.push_back(TalkSaved { path, name: asked.name, how });
                }
                _ => {
                    log::warn!("talk: a file said saved somewhere it wasn't asked to was passed over");
                    f.error = Some("The file couldn't be saved".into());
                }
            },
        }
        while f.saved.len() > SAVED_MAX {
            f.saved.pop_front();
        }
    }

    /// The worker's word on a file put and shared. Taken only for one asked, of that account.
    pub(super) fn talk_attached(&mut self, account: &str, ask: u64, error: Option<String>) {
        let f = &mut self.talk_chats.files;
        if f.attaches.get(&ask).is_none_or(|a| a != account) {
            return;
        }
        f.attaches.remove(&ask);
        if let Some(why) = error {
            f.error = Some(said(&why));
        }
    }

    /// The next saved file for the window to open, show or say, once each, oldest first.
    pub fn take_talk_saved(&mut self) -> Option<TalkSaved> {
        self.talk_chats.files.saved.pop_front()
    }

    /// What went wrong with the last file sent or saved, once.
    pub fn take_talk_file_error(&mut self) -> Option<String> {
        self.talk_chats.files.error.take()
    }

    /// The message's file `attachment` is being downloaded: the window says so on its card.
    pub fn talk_downloading(&self, message: &str, attachment: &str) -> bool {
        self.talk_chats.files.downloads.values().any(|a| a.message == message && a.attachment == attachment)
    }
}
