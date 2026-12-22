// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The session: the work going on in each account, as Send / Receive › Show progress lists it,
//! from what the engine knows of it (the connection's state, the Outbox, the changes waiting
//! for the server, Download all, a search of the servers, a data file's import or compaction,
//! a folder copy, mail going from one account to another); and Cancel all, which stops only what stops with nothing lost: Download all,
//! the servers' search, an import (gone on with later from where it stopped) a folder copy
//! (what was copied stays) and mail going to another account (what isn't handed over yet stays). The changes waiting for a server, the Outbox and the drafts are
//! never stopped; a sync and a compaction aren't, the engine having no way to stop them: the
//! window says so for each.

use super::*;

/// The work the engine drives itself, followed for the progress window.
#[derive(Debug, Default)]
pub(crate) struct Work {
    /// Folder copies on their way, one per account at most.
    pub(crate) copies: Vec<mailboxes::FolderCopy>,
    /// Mail on its way from one account to another.
    pub(crate) transfers: mailboxes::Transfers,
    /// The number of the last step asked for (each step has its own).
    pub(crate) asks: u64,
}

/// A kind of work going on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkKind {
    /// The account connecting to its server.
    Connecting,
    /// A folder read from the server (`what`: its path).
    Sync,
    /// Messages waiting in the Outbox (`done`: how many).
    Outbox,
    /// Changes made here waiting for the server (`done`: how many).
    Changes,
    /// Download all (`done` of `total` messages).
    Download,
    /// The servers searched (`what`: the words).
    ServerSearch,
    /// A data file coming in (`what`: its folder; `done` of `total` messages).
    Import,
    /// A data file compacted.
    Compact,
    /// A folder copied (`what`: its path; `done` of `total` messages).
    CopyFolder,
    /// Mail moved or copied from other accounts (`what`: the folder it goes to; `done` of `total`
    /// messages; `copy`: the originals stay).
    Transfer { copy: bool },
}

/// Whether Cancel all stops a kind of work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cancel {
    /// It stops, keeping what's done.
    Yes,
    /// Never: stopping it would drop or hold back what the user did.
    Never,
    /// The engine has no way to stop it midway.
    Cannot,
}

impl WorkKind {
    /// Its code, for `work.list`.
    pub fn code(self) -> &'static str {
        match self {
            WorkKind::Connecting => "connecting",
            WorkKind::Sync => "sync",
            WorkKind::Outbox => "outbox",
            WorkKind::Changes => "changes",
            WorkKind::Download => "download",
            WorkKind::ServerSearch => "serverSearch",
            WorkKind::Import => "import",
            WorkKind::Compact => "compact",
            WorkKind::CopyFolder => "copyFolder",
            WorkKind::Transfer { .. } => "transfer",
        }
    }

    /// Whether Cancel all stops it, and why not when it doesn't (for `work.list`; the window says
    /// it in its own words).
    pub fn cancel(self) -> (Cancel, &'static str) {
        match self {
            WorkKind::Download | WorkKind::ServerSearch | WorkKind::Import | WorkKind::CopyFolder | WorkKind::Transfer { .. } => (Cancel::Yes, ""),
            WorkKind::Outbox => (Cancel::Never, "mail waiting to be sent is never dropped"),
            WorkKind::Changes => (Cancel::Never, "changes waiting for the server are never dropped"),
            WorkKind::Connecting | WorkKind::Sync => (Cancel::Cannot, "a sync can't be stopped midway; Work offline closes the connections"),
            WorkKind::Compact => (Cancel::Cannot, "a data file being compacted is finished first"),
        }
    }
}

/// A line of the progress window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkLine {
    /// The account (none: every account, as Download all of all of them).
    pub account: Option<String>,
    pub kind: WorkKind,
    /// What it's at, as the engine has it: a folder's path, a search's words.
    pub what: String,
    pub done: Option<u64>,
    pub total: Option<u64>,
}

impl WorkLine {
    fn new(account: Option<&str>, kind: WorkKind, what: &str, done: Option<u64>, total: Option<u64>) -> WorkLine {
        WorkLine { account: account.map(str::to_string), kind, what: what.to_string(), done, total }
    }

    /// As `work.list` and `work.cancelAll` give it.
    pub fn to_json(&self) -> Value {
        let (cancel, why) = self.kind.cancel();
        let cancel = match cancel {
            Cancel::Yes => "yes",
            Cancel::Never => "never",
            Cancel::Cannot => "cannot",
        };
        serde_json::json!({
            "account": self.account, "kind": self.kind.code(), "what": self.what,
            "done": self.done, "total": self.total, "cancel": cancel, "why": why,
        })
    }
}

/// How many is a count as the window shows it.
fn count(n: usize) -> Option<u64> {
    Some(u64::try_from(n).unwrap_or(u64::MAX))
}

impl Session {
    /// The work going on, account by account (the work of every account last).
    pub fn work_lines(&self) -> Vec<WorkLine> {
        let mut out = Vec::new();
        for a in &self.accounts {
            let id = a.config.id.as_str();
            match &a.status {
                SyncStatus::Connecting if !a.is_local() => out.push(WorkLine::new(Some(id), WorkKind::Connecting, "", None, None)),
                SyncStatus::Syncing { folder } if !a.is_local() => out.push(WorkLine::new(Some(id), WorkKind::Sync, folder, None, None)),
                _ => {}
            }
            let waiting = self.outbox.iter().filter(|(acc, _)| acc == id).count();
            if waiting > 0 {
                out.push(WorkLine::new(Some(id), WorkKind::Outbox, "", count(waiting), None));
            }
            // A journal that can't be read counts none here: the account's thread says so.
            let changes = if a.is_local() { 0 } else { self.store.as_ref().and_then(|s| s.load_ops(id).ok()).map_or(0, |ops| ops.len()) };
            if changes > 0 {
                out.push(WorkLine::new(Some(id), WorkKind::Changes, "", count(changes), None));
            }
            if let Some(i) = self.importing.get(id).filter(|i| !i.stopping) {
                out.push(WorkLine::new(Some(id), WorkKind::Import, &i.folder, count(i.done), i.total.and_then(count)));
            }
            if self.compacting.as_deref() == Some(id) {
                out.push(WorkLine::new(Some(id), WorkKind::Compact, "", None, None));
            }
            for c in self.work.copies.iter().filter(|c| c.account == id) {
                out.push(WorkLine::new(Some(id), WorkKind::CopyFolder, &c.from, Some(c.copied), Some(c.total.max(c.copied))));
            }
            for (copy, folder, done, total) in self.work.transfers.lines(id) {
                out.push(WorkLine::new(Some(id), WorkKind::Transfer { copy }, folder, count(done), count(total)));
            }
        }
        if let Some(d) = &self.download_all {
            let (done, total, _) = self.download_progress().unwrap_or_default();
            out.push(WorkLine::new(d.account.as_deref(), WorkKind::Download, "", count(done), count(total)));
        }
        if let Some(ss) = self.server_search.as_ref().filter(|ss| ss.pending > 0) {
            out.push(WorkLine::new(None, WorkKind::ServerSearch, &ss.query, None, None));
        }
        out
    }

    /// Whether Cancel all has something to stop.
    pub(crate) fn can_cancel_work(&self) -> bool {
        self.download_all.is_some()
            || self.server_search.as_ref().is_some_and(|ss| ss.pending > 0)
            || self.importing.values().any(|i| !i.stopping)
            || self.work.copies.iter().any(|c| self.account(&c.account).is_some())
            || self.work.transfers.going()
    }

    /// Cancel all: stop what stops with nothing lost, each saying so; what can't or mustn't be
    /// stopped is left as it is. Gives both.
    pub fn cancel_all_work(&mut self) -> CmdResult {
        let before = self.work_lines();
        let (stopped, kept): (Vec<&WorkLine>, Vec<&WorkLine>) = before.iter().partition(|l| l.kind.cancel().0 == Cancel::Yes);
        if let Some((done, total, _)) = self.download_progress() {
            self.download_all = None;
            let (done, total) = (done.to_string(), total.to_string());
            self.notice_with("Download all cancelled: {done} of {total} messages came", &[("done", &done), ("total", &total)], false);
        }
        // What the servers found so far stays in the results.
        if let Some(ss) = self.server_search.as_mut().filter(|ss| ss.pending > 0) {
            ss.pending = 0;
            self.jobs.push(Job::StopSearch);
            self.notice("The search of the servers was cancelled", false);
        }
        let importing: Vec<String> = self.importing.iter().filter(|(_, i)| !i.stopping).map(|(a, _)| a.clone()).collect();
        for account in importing {
            if self.stop_import(&account).is_ok() {
                let file = self.account(&account).map(|a| a.config.email.clone()).unwrap_or_default();
                self.notice_with("The import of {file} stops at its next message; it can be gone on with later", &[("file", &file)], false);
            }
        }
        let copying: Vec<String> = self.work.copies.iter().map(|c| c.account.clone()).collect();
        for account in copying {
            self.stop_copy(&account);
        }
        self.stop_transfers();
        Ok(serde_json::json!({
            "cancelled": stopped.iter().map(|l| l.to_json()).collect::<Vec<_>>(),
            "kept": kept.iter().map(|l| l.to_json()).collect::<Vec<_>>(),
        }))
    }
}
