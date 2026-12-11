// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake Nextcloud's files: the user's folders and files over WebDAV
//! (`/remote.php/dav/files/ana/…`: `PROPFIND` of one name, or of a folder's entries with
//! `Depth: 1` (`cloud.rs`), `MKCOL`, `PUT` that never replaces, `GET`), and the share of a file in
//! a Talk conversation (`shareType=10`) or a public link (`shareType=3`, `cloud.rs`). Contents are text (the fake answers in strings). Every
//! request is in the log like any other.

use std::collections::{BTreeMap, BTreeSet};

use super::*;

/// The user's files.
#[derive(Debug, Default)]
pub struct Files {
    /// The folders, by path (`/Talk`), the root implied.
    pub folders: BTreeSet<String>,
    /// The files, by path, with their content.
    pub files: BTreeMap<String, String>,
    /// The shares made, as their form said: (`shareWith`, `path`, `referenceId`).
    pub shares: Vec<(String, String, String)>,
    /// The next `PUT` is answered with this status, nothing kept.
    pub refuse_put: Option<u16>,
    /// The permissions of a folder or file (`oc:permissions`), by path; `RGDNVW` when not set.
    pub perms: BTreeMap<String, String>,
    /// The public links made (and other shares a test puts there), taken off ones kept as gone.
    pub public: Vec<Share>,
    /// How long a `GET` of a file waits before it is answered, in milliseconds: a transfer
    /// still going when the next comes.
    pub wait_ms: u64,
}

/// The path every call to the user's files starts with.
const FILES: &str = "/remote.php/dav/files/";

impl Data {
    /// Whether this path is the user's files.
    pub(super) fn is_files(path: &str) -> bool {
        path.starts_with(FILES)
    }

    /// A call to the user's files: `rest` is the path after `/remote.php/dav/files/ana`, decoded;
    /// `depth` the request's `Depth`.
    pub(super) fn files_call(&mut self, method: &str, path: &str, depth: Option<&str>, body: &[u8]) -> (u16, Value) {
        let Some(rest) = path.strip_prefix(FILES).and_then(|r| r.split_once('/')) else {
            return (404, Value::Null);
        };
        if rest.0 != self.user_id.as_deref().unwrap_or(LOGIN) {
            return (404, Value::Null);
        }
        let place = format!("/{}", unpct(rest.1));
        let place = place.trim_end_matches('/').to_string();
        let parent = place.rsplit_once('/').map_or("", |(p, _)| p).to_string();
        let parent_there = parent.is_empty() || self.dav.folders.contains(&parent);
        match method {
            "PROPFIND" if depth == Some("1") => self.entries(&place),
            "PROPFIND" => {
                if self.dav.folders.contains(&place) || self.dav.files.contains_key(&place) {
                    (207, Value::String("<?xml version=\"1.0\"?><d:multistatus xmlns:d=\"DAV:\"/>".into()))
                } else {
                    (404, Value::Null)
                }
            }
            "MKCOL" if self.dav.folders.contains(&place) || self.dav.files.contains_key(&place) => (405, Value::Null),
            "MKCOL" if !parent_there => (409, Value::Null),
            "MKCOL" => {
                self.dav.folders.insert(place);
                (201, Value::Null)
            }
            "PUT" => {
                if let Some(status) = self.dav.refuse_put.take() {
                    return (status, Value::Null);
                }
                if self.dav.files.contains_key(&place) {
                    return (412, Value::Null);
                }
                if !parent_there {
                    return (409, Value::Null);
                }
                self.dav.files.insert(place, String::from_utf8_lossy(body).into_owned());
                (201, Value::Null)
            }
            "GET" => {
                std::thread::sleep(std::time::Duration::from_millis(self.dav.wait_ms));
                match self.dav.files.get(&place) {
                    Some(content) => (200, Value::String(content.clone())),
                    None => (404, Value::Null),
                }
            }
            _ => (405, Value::Null),
        }
    }

    /// `POST …/files_sharing/api/v1/shares`: a share of a file with a conversation, or a public
    /// link (`cloud.rs`).
    pub(super) fn share(&mut self, body: &[u8]) -> (u16, Value) {
        let sent = talk::form_pairs(body);
        let get = |name: &str| sent.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone()).unwrap_or_default();
        if get("shareType") == "3" {
            return self.link_post(&sent);
        }
        if get("shareType") != "10" {
            return ocs(400, json!({}));
        }
        let (with, path) = (get("shareWith"), get("path"));
        if !self.chat.rooms.iter().any(|r| r.token == with && !r.gone) {
            return ocs(404, json!({}));
        }
        if !self.dav.files.contains_key(&path) {
            return ocs(404, json!({}));
        }
        self.dav.shares.push((with, path, get("referenceId")));
        ocs(200, json!({"id": self.dav.shares.len(), "share_type": 10}))
    }
}
