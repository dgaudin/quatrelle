// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Where a file shared in a conversation is put on the user's server, and how it gets there.
//!
//! * On every server: the attachments folder it says (`attachments.folder`), a name that is free,
//!   then the share in the conversation ([`Nextcloud::talk_share`]). A big file attached to a
//!   message by a link goes up the same way, in a folder of the user's choosing
//!   ([`Nextcloud::cloud_upload`]).
//! * On one that keeps each conversation's files apart (`caps.subfolders`), two calls of Talk's:
//!   where they wait, unseen by the others ([`Nextcloud::talk_draft`]); then, once a file is there
//!   under a name made at random, its move and its message ([`Nextcloud::talk_publish`]). Which of
//!   the two ways a file goes, and what is done when one of them fails, is `chat/files/parcel`'s.
//!
//! What is hostile here: where the server says the files wait. The answer is short, the folder is
//! made of plain segments as any path, the names it foresees aren't read, and what is taken away
//! is only ever a file under a name of our making ([`Nextcloud::talk_draft_dropped`]).

use quatrelle_model::NextcloudCaps;
use quatrelle_model::pim::talk::PARCEL_BODY;
use serde_json::json;

use super::*;

/// How long the server may take to move a file to its place and write its message.
const PUBLISH_WITHIN: Duration = Duration::from_secs(60);
/// How many characters a name made at random has, before its extension.
const DRAFT_NAME: usize = 32;

/// A name made at random for a file that waits to be shared, with the extension of `name`, so
/// that the server sees what it is.
pub(in super::super) fn draft_name(name: &str) -> String {
    let stem: String = talk_reference().chars().take(DRAFT_NAME).collect();
    match name.rsplit_once('.') {
        Some((_, ext)) if (1..=16).contains(&ext.len()) && ext.bytes().all(|b| b.is_ascii_alphanumeric()) => format!("{stem}.{ext}"),
        _ => stem,
    }
}

/// Whether the last segment of `path` is a name [`draft_name`] could have made.
fn is_draft(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or_default();
    let stem = name.split_once('.').map_or(name, |(stem, _)| stem);
    stem.len() == DRAFT_NAME && stem.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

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

    /// One of the two calls that keep the files of the conversation `token` apart, `body` in JSON:
    /// its answer when the server did it. 429 and 503: a server that asks to wait.
    fn talk_attachment(&self, token: &str, what: &str, body: Value, within: Duration) -> Result<Response, NextcloudError> {
        if !valid_token(token) {
            return Err(NextcloudError::Failed("not a Talk conversation".into()));
        }
        let mut req = self.ocs_json("POST", &format!("apps/spreed/api/v1/chat/{token}/attachment{what}"), Some(body))?;
        req.max = PARCEL_BODY;
        let r = self.send_in(&req, "talk files", within)?;
        match r.status {
            200..=299 => Ok(r),
            413 => Err(NextcloudError::TooBig),
            429 | 503 => Err(NextcloudError::Busy { retry_after: r.header("Retry-After").and_then(|v| v.trim().parse().ok()) }),
            _ => Err(refusal(&r)),
        }
    }

    /// The folder where files to be called `names` wait before they are shared in the conversation
    /// `token`: one the others don't see, as a path from the root. Nothing is shared by this.
    pub(in super::super) fn talk_draft(&self, token: &str, names: &[String]) -> Result<String, NextcloudError> {
        let r = self.talk_attachment(token, "/folder", json!({"fileNames": names, "allowUpdate": false}), WITHIN)?;
        let data = ocs_data(&r.body)?;
        let folder = data.get("folder").and_then(Value::as_str).unwrap_or_default();
        Ok(format!("/{}", dav_segments(folder.strip_suffix('/').unwrap_or(folder))?.join("/")))
    }

    /// The file that waits at `path` moved to the conversation `token`'s own folder as `name` (the
    /// server numbers it when that is taken) and said there, with `reference` so that its message
    /// can be found again, and what `meta` says of it.
    pub(in super::super) fn talk_publish(
        &self,
        token: &str,
        path: &str,
        name: &str,
        reference: &str,
        meta: &ShareMeta,
    ) -> Result<(), NextcloudError> {
        let mut body = json!({
            "filePath": dav_segments(path)?.join("/"), "fileName": name, "referenceId": reference, "allowUpdate": false,
        });
        if let (Some(fields), Some(meta)) = (body.as_object_mut(), meta.written()) {
            fields.insert("talkMetaData".into(), meta.into());
        }
        self.talk_attachment(token, "", body, PUBLISH_WITHIN).map(|_| ())
    }

    /// The file at `path` taken away, one that was put there to be shared and won't be: only under
    /// a name [`draft_name`] made. What can't be taken away stays: nobody else sees it.
    pub(in super::super) fn talk_draft_dropped(&self, path: &str) {
        if !is_draft(path) {
            return;
        }
        let gone =
            self.dav_url(path).and_then(|url| self.dav_request("DELETE", &url, MAX_DAV_ANSWER)).and_then(|req| self.send(&req, "webdav draft"));
        if let Err(e) = gone {
            log::info!(
                "nextcloud: a file that waited to be shared couldn't be taken away ({})",
                if matches!(e, NextcloudError::Network(_)) { "network" } else { "refused" }
            );
        }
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
