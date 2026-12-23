// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Where a file shared in a conversation is put on the user's server, and how it gets there: the
//! attachments folder the server says (`attachments.folder`), a name that is free, then the share
//! in the conversation: what Talk takes on every server, those that keep the conversations' files
//! apart (`caps.subfolders`) too. Their own way is another one, two calls of Talk's
//! (`attachment/folder`, then `attachment`), and not a folder made from here. A big file attached
//! to a message by a link goes up the same way, in a folder of the user's choosing
//! ([`Nextcloud::cloud_upload`]).

use quatrelle_model::NextcloudCaps;

use super::*;

impl Nextcloud {
    /// The file `from` put in the conversation `token` (`federated`: it is on another server): in
    /// the attachments folder (made when missing), under its own name made safe and numbered when
    /// taken (up to [`NUMBERED_MAX`]), then shared in the conversation. A conversation of another
    /// server takes files only when Talk says so (`caps.federated_files`). `place`: what it
    /// answers, and whether anyone is notified.
    pub fn talk_attach(&self, caps: &NextcloudCaps, token: &str, federated: bool, from: &Path, place: Place) -> Result<(), NextcloudError> {
        if federated && !caps.federated_files {
            return Err(NextcloudError::Failed(FEDERATED_FILES.into()));
        }
        if !valid_token(token) {
            return Err(NextcloudError::Failed("not a Talk conversation".into()));
        }
        let at = self.cloud_upload(from, &caps.attachments_folder)?;
        self.talk_share(token, &at, &talk_reference(), &ShareMeta { place, ..ShareMeta::default() })
    }

    /// The local file `from` put in the folder `folder` of the user's files (made when missing),
    /// under its own name made safe and numbered when taken (up to [`NUMBERED_MAX`]), never over a
    /// file: where it is on the server. At most [`MAX_UPLOAD`] bytes, said before anything is made.
    pub fn cloud_upload(&self, from: &Path, folder: &str) -> Result<String, NextcloudError> {
        let folder = format!("/{}", dav_segments(folder)?.join("/"));
        self.put_made(&folder, from)
    }

    /// [`put_free`](Self::put_free) in `folder`, made first when missing; a file too big is said
    /// before anything is made on the server.
    fn put_made(&self, folder: &str, from: &Path) -> Result<String, NextcloudError> {
        let size = std::fs::metadata(from).map(|m| m.len()).map_err(|_| NextcloudError::Failed("The file couldn't be read".into()))?;
        if size > MAX_UPLOAD {
            return Err(NextcloudError::TooBig);
        }
        self.folder_made(folder)?;
        self.put_free(folder, from)
    }

    /// The folder `folder` of the user's files, each part of its path made when missing; as a
    /// path from the root.
    pub(in super::super) fn folder_made(&self, folder: &str) -> Result<String, NextcloudError> {
        let mut made = String::new();
        for segment in dav_segments(folder)? {
            made.push('/');
            made.push_str(segment);
            if !self.dav_exists(&made)? {
                self.dav_mkcol(&made)?;
            }
        }
        Ok(made)
    }

    /// The local file `from` put in the folder `folder` (which is there), under its own name made
    /// safe and numbered when taken (up to [`NUMBERED_MAX`]), at most [`MAX_UPLOAD`] bytes: where
    /// it is on the server.
    pub(crate) fn put_free(&self, folder: &str, from: &Path) -> Result<String, NextcloudError> {
        let folder = format!("/{}", dav_segments(folder)?.join("/"));
        let name = sanitize_filename(&from.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        let at = self.free_place(&folder, &name)?;
        self.dav_put(&at, from, MAX_UPLOAD)?;
        Ok(at)
    }

    /// Where `name` (a safe one) can be put in `folder`, a path from the root: numbered when it is
    /// taken, up to [`NUMBERED_MAX`].
    pub(in super::super) fn free_place(&self, folder: &str, name: &str) -> Result<String, NextcloudError> {
        for n in 1..=NUMBERED_MAX {
            let at = format!("{folder}/{}", numbered(name, n));
            if !self.dav_exists(&at)? {
                return Ok(at);
            }
        }
        Err(NextcloudError::Failed("Every numbered name of this file is taken on the server".into()))
    }
}

/// What is said of a conversation of another server whose files can't be shared from here.
pub const FEDERATED_FILES: &str = quatrelle_model::pim::talk::FILES_FEDERATED;
