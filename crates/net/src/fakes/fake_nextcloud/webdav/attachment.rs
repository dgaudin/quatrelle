// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The files of a fake Nextcloud's conversation put in a folder of its own, in Talk's two calls:
//! `POST …/chat/<token>/attachment/folder` says where they wait (`Talk/<room>-<token>/Draft`, made
//! then), a `PUT` puts the file there (`webdav.rs`), and `POST …/chat/<token>/attachment` moves it
//! beside, numbered when its name is taken, and writes its message. A file that isn't there is a
//! 404, one elsewhere a 422. A server set otherwise ([`Chat::no_subfolders`]) answers 501 to both,
//! as Talk does.

use super::*;

/// How the fake takes the files of a conversation's own folder.
#[derive(Debug, Default)]
pub struct Attachments {
    /// The next of the two calls is answered with this status, nothing done.
    pub refuse_next: Option<u16>,
    /// The next files published are answered with these statuses, nothing done: 0 closes the
    /// connection, 200 publishes as usual.
    pub refuse_publish: VecDeque<u16>,
    /// The next file is published but its answer is lost: the connection closes.
    pub lose_next: bool,
    /// The next file is moved, no message is written and no answer comes: the server is still at it
    /// ([`Data::attachment_ends`]).
    pub stuck_next: bool,
    /// The next one asked for was just moved so by the call before: a 404.
    pub moved_next: bool,
    /// What is moved so: its room, where it is now, its reference and what is said of it.
    pub stuck: Option<(usize, String, String, String)>,
    /// The first asked to be published once so many were waits here, until the test lets it go.
    pub hold_publish: Option<(usize, Arc<Hold>)>,
    /// Where the files are said to wait, in place of where they do.
    pub folder: Option<String>,
    /// The files published: their conversation, where they are now, their reference.
    pub published: Vec<(String, String, String)>,
}

impl Data {
    /// A `POST` to `…/chat/<token>/attachment` of the room at `at` (`folder`: to
    /// `…/attachment/folder`), its body in JSON.
    pub(in super::super) fn attachment_call(&mut self, at: usize, folder: bool, body: &[u8]) -> (u16, Value) {
        let Some(room) = self.chat.rooms.get(at).filter(|r| !r.read_only) else { return ocs(403, json!({})) };
        let (token, own) = (room.token.clone(), format!("/Talk/{}-{}", room.name, room.token));
        if let Some(status) = self.dav.attachments.refuse_next.take() {
            return ocs(status, json!({}));
        }
        if self.chat.no_subfolders {
            return ocs(501, json!({}));
        }
        let sent: Value = serde_json::from_slice(body).unwrap_or_default();
        if folder {
            self.dav.folders.extend(["/Talk".to_string(), own.clone(), format!("{own}/Draft")]);
            let names = sent["fileNames"].as_array().into_iter().flatten().filter_map(Value::as_str);
            let renames: Vec<Value> = names.map(|n| json!({n: self.numbered_in(&own, n)})).collect();
            let said = self.dav.attachments.folder.clone().unwrap_or_else(|| format!("{}/Draft", own.trim_start_matches('/')));
            return ocs(200, json!({"folder": said, "renames": renames}));
        }
        let many = self.dav.attachments.published.len();
        if let Some((_, hold)) = self.dav.attachments.hold_publish.take_if(|(after, _)| *after <= many) {
            hold.wait();
        }
        match self.dav.attachments.refuse_publish.pop_front() {
            Some(0) => return (0, Value::Null),
            Some(status) if status != 200 => return ocs(status, json!({"error": "refused"})),
            _ => {}
        }
        let text = |name: &str| sent[name].as_str().unwrap_or_default().to_string();
        let from = format!("/{}", text("filePath"));
        if from.strip_prefix(&format!("{own}/Draft/")).is_none_or(|name| name.is_empty() || name.contains('/')) {
            return ocs(422, json!({"error": "path"}));
        }
        let Some(content) = self.dav.files.remove(&from) else { return ocs(404, json!({"error": "file"})) };
        let to = format!("{own}/{}", self.numbered_in(&own, &text("fileName")));
        if let Some(bytes) = self.dav.raw.remove(&from) {
            self.dav.raw.insert(to.clone(), bytes);
        }
        self.dav.files.insert(to.clone(), content);
        let moved = std::mem::take(&mut self.dav.attachments.moved_next);
        if std::mem::take(&mut self.dav.attachments.stuck_next) || moved {
            self.dav.attachments.stuck = Some((at, to, text("referenceId"), text("talkMetaData")));
            return if moved { ocs(404, json!({"error": "file"})) } else { (0, Value::Null) };
        }
        self.share_said(at, &to, &text("referenceId"), &text("talkMetaData"));
        self.dav.attachments.published.push((token, to, text("referenceId")));
        if std::mem::take(&mut self.dav.attachments.lose_next) {
            return (0, Value::Null);
        }
        ocs(200, json!({"renames": []}))
    }

    /// The server ends what it was still at: the message of the file it moved is there.
    pub fn attachment_ends(&mut self) {
        let (at, to, reference, meta) = self.dav.attachments.stuck.take().expect("a file moved without its message");
        self.share_said(at, &to, &reference, &meta);
    }

    /// `name`, with ` (1)`, ` (2)`… before its extension when `folder` has one, as Talk numbers.
    fn numbered_in(&self, folder: &str, name: &str) -> String {
        let (stem, ext) = name.rsplit_once('.').map_or((name, String::new()), |(s, e)| (s, format!(".{e}")));
        (0..)
            .map(|n| if n == 0 { name.to_string() } else { format!("{stem} ({n}){ext}") })
            .find(|n| !self.dav.files.contains_key(&format!("{folder}/{n}")))
            .unwrap_or_default()
    }
}
