// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake Nextcloud's files: the user's folders and files over WebDAV
//! (`/remote.php/dav/files/ana/…`: `PROPFIND` of one name, or of a folder's entries with
//! `Depth: 1` (`cloud.rs`), `MKCOL`, `PUT` that never replaces, `GET`, `DELETE` of a file), and the
//! share of a file in
//! a Talk conversation (`shareType=10`, which makes its message: a voice message when
//! `talkMetaData` says so and the name ends as one Talk keeps) or a public link (`shareType=3`,
//! `cloud.rs`), or in the folder of the conversation itself (`webdav/attachment.rs`); and what is
//! found across all the folders (`webdav/finding.rs`). Contents are text, or bytes for those that
//! aren't ([`Files::raw`]). Every request is in the log like any other.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Condvar;

use super::*;

mod attachment;
mod finding;

pub use attachment::Attachments;

/// The user's files.
#[derive(Debug, Default)]
pub struct Files {
    /// The folders, by path (`/Talk`), the root implied.
    pub folders: BTreeSet<String>,
    /// The files, by path, with their content.
    pub files: BTreeMap<String, String>,
    /// The bytes of the files whose content isn't text, by path: what a `GET` answers, in place
    /// of the text `files` has for them.
    pub raw: BTreeMap<String, Vec<u8>>,
    /// The shares made, as their form said: (`shareWith`, `path`, `referenceId`).
    pub shares: Vec<(String, String, String)>,
    /// The next `PUT` is answered with this status, nothing kept.
    pub refuse_put: Option<u16>,
    /// The next `PUT`s are answered with these statuses, nothing kept: 0 closes the connection, 200
    /// keeps the file as usual.
    pub refuse_puts: VecDeque<u16>,
    /// The next `PUT` is kept but its answer is lost: the connection closes.
    pub lose_next_put: bool,
    /// The next share in a conversation is answered with this status, nothing made.
    pub refuse_share: Option<u16>,
    /// The next share in a conversation is made but its answer is lost: the connection closes.
    pub lose_next_share: bool,
    /// A `GET` of a file waits here once it has come, until the test lets it go.
    pub hold: Option<Arc<Hold>>,
    /// The same for a `PUT`, before anything of it is kept.
    pub hold_put: Option<Arc<Hold>>,
    /// The permissions of a folder or file (`oc:permissions`), by path; `RGDNVW` when not set.
    pub perms: BTreeMap<String, String>,
    /// The public links made (and other shares a test puts there), taken off ones kept as gone.
    pub public: Vec<Share>,
    /// How long a `GET` of a file waits before it is answered, in milliseconds: a transfer
    /// still going when the next comes.
    pub wait_ms: u64,
    /// What `/index.php/core/preview` answers, by file number: a file with none is a 404.
    pub previews: BTreeMap<String, FakePreview>,
    /// The files put in a conversation's own folder.
    pub attachments: Attachments,
    /// When a file or folder was last changed, by path, in seconds since 1970 (11 December 2026
    /// when not set).
    pub changed: BTreeMap<String, i64>,
    /// The files and folders with a star.
    pub starred: BTreeSet<String>,
    /// The queries across all the folders, as they came (`webdav/finding.rs`).
    pub queries: Vec<String>,
    /// Every one of them is answered with this status.
    pub refuse_queries: Option<u16>,
    /// They don't know `\\` as an escape: it is a letter like any other.
    pub no_escape: bool,
    /// They wait here once come, until the test lets them go.
    pub hold_queries: Option<Arc<Hold>>,
}

/// Where a request waits for the test: it says it has come, and goes on once let go. The server
/// answers nothing else meanwhile, and its data is locked.
#[derive(Debug, Default)]
pub struct Hold {
    /// Whether a request has come, and whether it can go on.
    at: Mutex<(bool, bool)>,
    changed: Condvar,
}

impl Hold {
    /// The longest anything waits here: a test that went wrong ends.
    const LONGEST: std::time::Duration = std::time::Duration::from_secs(60);

    fn wait(&self) {
        let mut at = self.at.lock().unwrap();
        at.0 = true;
        self.changed.notify_all();
        let _at = self.changed.wait_timeout_while(at, Self::LONGEST, |at| !at.1).unwrap();
    }

    /// Wait for a request to be here.
    pub fn come(&self) {
        let (at, _) = self.changed.wait_timeout_while(self.at.lock().unwrap(), Self::LONGEST, |at| !at.0).unwrap();
        assert!(at.0, "no request came");
    }

    /// Let it, and those after it, go on.
    pub fn let_go(&self) {
        self.at.lock().unwrap().1 = true;
        self.changed.notify_all();
    }
}

/// What the preview of a file is answered with: the status, the content type, the bytes, and
/// where a redirect sends (the status is then a 3xx).
#[derive(Clone, Debug)]
pub struct FakePreview {
    pub status: u16,
    pub content_type: String,
    pub bytes: Vec<u8>,
    pub location: Option<String>,
}

impl FakePreview {
    /// A preview that is found: `bytes` of `content_type`.
    pub fn found(content_type: &str, bytes: Vec<u8>) -> FakePreview {
        FakePreview { status: 200, content_type: content_type.into(), bytes, location: None }
    }

    /// A redirect to `location`.
    pub fn redirect(location: &str) -> FakePreview {
        FakePreview { status: 302, content_type: "text/plain".into(), bytes: Vec::new(), location: Some(location.into()) }
    }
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
                    (207, Value::String(self.itself(&place)))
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
                if let Some(hold) = self.dav.hold_put.clone() {
                    hold.wait();
                }
                if let Some(status) = self.dav.refuse_put.take() {
                    return (status, Value::Null);
                }
                if let Some(status) = self.dav.refuse_puts.pop_front().filter(|s| *s != 200) {
                    return (status, Value::Null);
                }
                if self.dav.files.contains_key(&place) {
                    return (412, Value::Null);
                }
                if !parent_there {
                    return (409, Value::Null);
                }
                if std::str::from_utf8(body).is_err() {
                    self.dav.raw.insert(place.clone(), body.to_vec());
                }
                self.dav.files.insert(place, String::from_utf8_lossy(body).into_owned());
                if std::mem::take(&mut self.dav.lose_next_put) {
                    return (0, Value::Null);
                }
                (201, Value::Null)
            }
            "DELETE" => match self.dav.files.remove(&place) {
                Some(_) => {
                    self.dav.raw.remove(&place);
                    (204, Value::Null)
                }
                None => (404, Value::Null),
            },
            "GET" => {
                std::thread::sleep(std::time::Duration::from_millis(self.dav.wait_ms));
                if let Some(hold) = self.dav.hold.clone() {
                    hold.wait();
                }
                if let Some(bytes) = self.dav.raw.get(&place) {
                    self.raw_out = Some(("application/octet-stream".into(), bytes.clone()));
                    return (200, Value::Null);
                }
                match self.dav.files.get(&place) {
                    Some(content) => (200, Value::String(content.clone())),
                    None => (404, Value::Null),
                }
            }
            _ => (405, Value::Null),
        }
    }

    /// `GET /index.php/core/preview?fileId=…`: the preview a test put there, as raw bytes (in
    /// `raw_out`), for a sign-in with the app password or the token; 404 for a file with none.
    pub(super) fn preview_call(&mut self, target: &str, signed: bool) -> (u16, Value) {
        if !signed {
            return (401, Value::Null);
        }
        let id = talk::params(target, b"").into_iter().find(|(k, _)| k == "fileId").map(|(_, v)| v).unwrap_or_default();
        let Some(found) = self.dav.previews.get(&id).cloned() else { return (404, Value::Null) };
        if let Some(location) = &found.location {
            self.headers_out.push(("Location".into(), location.clone()));
        }
        self.raw_out = Some((found.content_type, found.bytes));
        (found.status, Value::Null)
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
        let Some(room) = self.chat.rooms.iter().position(|r| r.token == with && !r.gone) else { return ocs(404, json!({})) };
        if !self.dav.files.contains_key(&path) {
            return ocs(404, json!({}));
        }
        // What takes no message takes no file.
        let r = &self.chat.rooms[room];
        match (r.lobby && !r.moderated(), r.read_only) {
            (true, _) => return ocs(412, json!({})),
            (_, true) => return ocs(403, json!({})),
            _ => {}
        }
        if let Some(status) = self.dav.refuse_share.take() {
            return ocs(status, json!({}));
        }
        self.share_said(room, &path, &get("referenceId"), &get("talkMetaData"));
        self.dav.shares.push((with, path, get("referenceId")));
        if std::mem::take(&mut self.dav.lose_next_share) {
            return (0, Value::Null);
        }
        ocs(200, json!({"id": self.dav.shares.len(), "share_type": 10}))
    }

    /// The message a share makes in the room at `at`, with what its `talkMetaData` says. A voice
    /// message stays one only for a name that ends in `.mp3` or `.wav`, as Talk has it. It goes in the
    /// thread named, or begins one.
    fn share_said(&mut self, at: usize, path: &str, reference: &str, meta: &str) {
        let meta: Value = serde_json::from_str(meta).unwrap_or_default();
        let name = path.rsplit('/').next().unwrap_or_default();
        self.chat.next_message += 1;
        let author = self.user_id.as_deref().unwrap_or(LOGIN);
        let mut message = Message::said(self.chat.next_message, author, meta["caption"].as_str().unwrap_or("{file}"));
        message.reference = reference.into();
        message.parameters = json!({"file": {
            "type": "file", "id": (9_000 + self.chat.next_message).to_string(), "name": name, "path": path.trim_start_matches('/'),
            "size": self.dav.raw.get(path).map_or_else(|| self.dav.files[path].len(), Vec::len).to_string(),
            "mimetype": quatrelle_mime::mime_from_name(name),
        }});
        message.voice = meta["messageType"] == "voice-message" && (name.ends_with(".mp3") || name.ends_with(".wav"));
        message.silent = meta["silent"] == true;
        let number = |k: &str| meta[k].as_i64().filter(|n| *n > 0);
        let mut aim = talk::Aim { reply_to: number("replyTo"), thread: number("threadId"), title: meta["threadTitle"].as_str().map(str::to_string) };
        let room = &self.chat.rooms[at];
        if let Some(parent) = aim.reply_to.filter(|id| room.messages.iter().any(|m| m.id == *id)) {
            message.parent = json!({"id": parent});
        }
        // A share says nothing of a thread that isn't there: the file is in the conversation.
        aim.thread.take_if(|id| !room.threads.iter().any(|t| t.id == *id));
        self.chat.put_message(at, message, &aim).expect("a thread of the room");
    }
}
