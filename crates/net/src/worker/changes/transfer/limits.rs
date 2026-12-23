// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The largest message the account's server takes, asked of it and kept with the account
//! ([`SizeLimits`]): for all its folders when it says one at the connection, else folder by
//! folder, at the full sync and again before mail is filed in one.

use std::collections::BTreeMap;

use quatrelle_model::job::transfer::{SIZE_LIMITS_DOC, SIZE_LIMITS_FOLDERS, SIZE_LIMITS_MAX_BYTES, SizeLimits, target_server};

use super::*;

/// The most folders asked for their own limit in one full sync; the next asks for the rest.
const ASKED_MAX: usize = 200;

/// What the server of `to` said; nothing when it can't be read, or another server said it.
pub(super) fn kept(store: &Store, to: &str) -> SizeLimits {
    store.load_account_doc_within(to, SIZE_LIMITS_DOC, SIZE_LIMITS_MAX_BYTES).unwrap_or_else(|e| {
        log::warn!("{to}: the largest message its server takes can't be read: {e}");
        SizeLimits::default()
    })
}

impl Worker {
    fn keep_limits(&self, was: &SizeLimits, now: &SizeLimits) {
        if was == now {
            return;
        }
        let saved = self.store.while_kept(&self.acc.id, self.removals, || self.store.save_account_doc(&self.acc.id, SIZE_LIMITS_DOC, now));
        if let Some(Err(e)) = saved {
            log::warn!("{}: the largest message its server takes wasn't kept: {e}", self.acc.id);
        }
    }

    /// What the server says as it is connected to. Those of its folders are asked again at the
    /// next full sync: one that went up isn't held against it.
    pub(in crate::worker) fn note_limits(&self) {
        let all = match &self.conn {
            Some(Conn::Imap(c)) => c.append_limit(),
            Some(Conn::Jmap(c)) => c.max_upload(),
            _ => return,
        };
        self.keep_limits(&kept(&self.store, &self.acc.id), &SizeLimits { server: target_server(&self.acc), all, folders: BTreeMap::new() });
    }

    /// Ask an IMAP server that has a limit for each folder for those not known yet.
    pub(in crate::worker) fn ask_folder_limits(&mut self) {
        if !matches!(&self.conn, Some(Conn::Imap(c)) if c.has("APPENDLIMIT")) {
            return;
        }
        let was = kept(&self.store, &self.acc.id);
        let mut now = was.clone();
        now.folders.retain(|path, _| self.folders.iter().any(|f| f.path == *path));
        let room = SIZE_LIMITS_FOLDERS.saturating_sub(now.folders.len()).min(ASKED_MAX);
        let unknown = self.folders.iter().filter(|f| f.selectable && !now.folders.contains_key(&f.path));
        let unknown: Vec<String> = unknown.take(room).map(|f| f.path.clone()).collect();
        for path in unknown {
            if !self.ask_limit(&path, &mut now) {
                break;
            }
        }
        self.keep_limits(&was, &now);
    }

    /// Ask for one folder's again, before mail is filed in it.
    pub(super) fn ask_folder_limit(&mut self, path: &str) {
        if !matches!(&self.conn, Some(Conn::Imap(c)) if c.has("APPENDLIMIT")) {
            return;
        }
        let was = kept(&self.store, &self.acc.id);
        let mut now = was.clone();
        self.ask_limit(path, &mut now);
        self.keep_limits(&was, &now);
    }

    /// One folder's limit asked and noted; whether the server can be asked for more.
    fn ask_limit(&mut self, path: &str, limits: &mut SizeLimits) -> bool {
        let Some(Conn::Imap(c)) = self.conn.as_mut() else { return false };
        match c.append_limit_of(path) {
            Ok(said) => {
                // Said nothing of it: as one without a limit, and not asked at each sync.
                limits.folders.insert(path.to_string(), said.flatten());
                true
            }
            Err(e) if e.is_fatal() => {
                self.failed(e);
                false
            }
            Err(e) => {
                log::debug!("{}: a folder's largest message isn't said: {e}", self.acc.id);
                true
            }
        }
    }
}
