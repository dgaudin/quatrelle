// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Where a file shared in a conversation is put on the user's server, and how it gets there: the
//! attachments folder the server says (`attachments.folder`), with a folder of the conversation in
//! it when Talk keeps them apart, a name that is free, then the share in the conversation.

use quatrelle_model::NextcloudCaps;

use super::*;

/// The longest part of a conversation's name in the folder made for it, in characters.
const NAME_PART: usize = 60;

/// The folder a conversation's files go to: the server's attachments folder, and, when it keeps
/// them apart (`caps.subfolders`), `<name made safe>-<token>` in it. The name is the room's own
/// words, so it is made a plain name first (no slash can make it a path).
pub fn attachment_folder(caps: &NextcloudCaps, room_name: &str, token: &str) -> Result<String, NextcloudError> {
    let base = format!("/{}", dav_segments(&caps.attachments_folder)?.join("/"));
    if !caps.subfolders {
        return Ok(base);
    }
    let plain: String = room_name.replace(['/', '\\'], "_").chars().take(NAME_PART).collect();
    let name = sanitize_filename(&plain);
    Ok(format!("{base}/{name}-{token}"))
}

impl Nextcloud {
    /// The file `from` put in the conversation `token` (called `room_name`; `federated`: it is on
    /// another server): in the attachments folder (made, with the conversation's own, when
    /// missing), under its own name made safe and numbered when taken (up to [`NUMBERED_MAX`]),
    /// then shared in the conversation. A conversation of another server takes files only when
    /// Talk says so (`caps.federated_files`).
    pub fn talk_attach(&self, caps: &NextcloudCaps, token: &str, room_name: &str, federated: bool, from: &Path) -> Result<(), NextcloudError> {
        if federated && !caps.federated_files {
            return Err(NextcloudError::Failed(FEDERATED_FILES.into()));
        }
        if !valid_token(token) {
            return Err(NextcloudError::Failed("not a Talk conversation".into()));
        }
        let folder = attachment_folder(caps, room_name, token)?;
        // A file too big is said before anything is made on the server.
        let size = std::fs::metadata(from).map(|m| m.len()).map_err(|_| NextcloudError::Failed("The file couldn't be read".into()))?;
        if size > MAX_UPLOAD {
            return Err(NextcloudError::TooBig);
        }
        let mut made = String::new();
        for segment in dav_segments(&folder)? {
            made.push('/');
            made.push_str(segment);
            if !self.dav_exists(&made)? {
                self.dav_mkcol(&made)?;
            }
        }
        let name = sanitize_filename(&from.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        let mut free = None;
        for n in 1..=NUMBERED_MAX {
            let at = format!("{folder}/{}", numbered(&name, n));
            if !self.dav_exists(&at)? {
                free = Some(at);
                break;
            }
        }
        let at = free.ok_or_else(|| NextcloudError::Failed("Every numbered name of this file is taken on the server".into()))?;
        self.dav_put(&at, from, MAX_UPLOAD)?;
        self.talk_share(token, &at, &talk_reference())
    }
}

/// What is said of a conversation of another server whose files can't be shared from here.
pub const FEDERATED_FILES: &str = quatrelle_model::pim::talk::FILES_FEDERATED;
