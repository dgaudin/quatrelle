// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the files shared, over the fake server: their names, one fetched, one sent. A test waits for
//! what a file's thread says, never for a time.

use std::path::{Path, PathBuf};

use quatrelle_model::pim::teams::Attachment;

use super::reading::{account, changed, message, message_id, space_id};
use super::*;
use crate::fake_webex::chat::Got;

mod download;
mod names;
mod pictures;
mod upload;

/// A folder of the test's own, empty.
pub(super) fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quatrelle-webex-files-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// What is in a folder.
pub(super) fn within(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

pub(super) fn file_id(name: &str) -> String {
    id("CONTENT", name)
}

impl Harness {
    /// Karim shares in the space s0 the files at `addresses`, in the message `name`: `{api}` stands for the
    /// API's address.
    pub(super) fn shares(&self, name: &str, addresses: &[&str]) {
        let files: Vec<String> = addresses.iter().map(|a| a.replace("{api}", &self.server.base)).collect();
        let at = self.ms() - 30_000;
        self.fake(|c| {
            let mut m = message(name, "karim", at, "Here is the plan");
            m["files"] = json!(files);
            let s = c.spaces.iter_mut().find(|s| s.id == space_id("s0")).unwrap();
            (s.at, _) = (at, s.messages.insert(0, m));
        });
    }

    /// What the next thread to end says.
    pub(super) fn hears(&mut self) -> Msg {
        self.rx.recv_timeout(Duration::from_secs(60)).expect("a file's thread never ended")
    }

    fn asked_of_files(&self) -> Vec<String> {
        self.calls().into_iter().filter(|c| c.contains("/contents/")).collect()
    }
}

/// An account read, whose space s0 has a file `plan` in the message `roof`; what is opened goes in `dir`.
fn sharing(dir: &Path) -> Harness {
    let mut h = harness(account(1));
    h.shares("roof", &[&format!("{{api}}/contents/{}", file_id("plan"))]);
    h.read_first();
    h.w.d.files_dir = Some(dir.to_path_buf());
    h
}

/// The shared files of a message, as told last: name, size, type.
fn told_files(told: &[Event], name: &str) -> Vec<(String, Option<u64>, Option<String>)> {
    let m = changed(told).into_iter().rfind(|m| m.id == message_id(name));
    let shared = |a: Attachment| if let Attachment::Shared { name, size, mime, .. } = a { Some((name, size, mime)) } else { None };
    m.into_iter().flat_map(|m| m.attachments).filter_map(shared).collect()
}
