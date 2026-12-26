// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The session: an IMAP server's folders and which are subscribed to, read each time their window
//! opens and changed only on the user's word. The server is told first; the account keeps what
//! it took ([`AccountConfig::folders_subscribed`]), and the next listing shows the folders so. A
//! folder unsubscribed from stays on the server, with its mail.

use std::sync::atomic::{AtomicU64, Ordering};

use quatrelle_model::addr::subscriptions::ServerFolder;

use super::*;

/// Numbers the requests, so a late answer to an earlier window is told from the current one's.
static ASKED: AtomicU64 = AtomicU64::new(1);

/// The most changes one request carries.
const CHANGES_MAX: usize = 1000;

/// The window on a server's folders.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SubscriptionsView {
    pub account: String,
    pub ask: u64,
    /// What the server listed last; `None` before, or when it couldn't.
    pub folders: Option<Vec<ServerFolder>>,
    pub loading: bool,
    pub error: Option<String>,
    /// Counts the server's answers: the window takes its boxes again at each.
    pub revision: u64,
}

impl Session {
    /// Why the account's subscriptions can't be read or changed now; `None` when they can.
    pub fn subscriptions_refused(&self, account: &str) -> Option<&'static str> {
        let Some(a) = self.account(account) else { return Some("no such account") };
        if !a.config.is_imap() {
            return Some("only an IMAP server keeps subscriptions to folders");
        }
        (self.prefs.work_offline || !a.status.is_online()).then_some("connect first: the server keeps these subscriptions")
    }

    fn subscriptions_open(&self, account: &str) -> Result<(), CmdError> {
        match self.subscriptions_refused(account) {
            Some(why) => Err(CmdError::Disabled(why.into())),
            None => Ok(()),
        }
    }

    /// Opens the window on the server's folders and asks for them.
    pub fn open_subscriptions(&mut self, account: &str) -> CmdResult {
        self.subscriptions_open(account)?;
        self.subscriptions = Some(SubscriptionsView { account: account.to_string(), ..Default::default() });
        Ok(self.ask_subscriptions(account, Vec::new(), None))
    }

    pub fn close_subscriptions(&mut self) -> CmdResult {
        self.subscriptions = None;
        Ok(serde_json::json!({}))
    }

    /// Subscribes to folders or no longer (`true`: subscribe), and sets whether the subscribed
    /// ones alone are shown.
    pub fn set_subscriptions(&mut self, account: &str, set: Vec<(String, bool)>, only: Option<bool>) -> CmdResult {
        self.subscriptions_open(account)?;
        if set.len() > CHANGES_MAX {
            return Err(CmdError::Params(format!("at most {CHANGES_MAX} folders at once")));
        }
        let listed = self.subscriptions.as_ref().filter(|v| v.account == account);
        if listed.is_some_and(|v| v.loading) {
            return Err(CmdError::Disabled("wait for the server's answer".into()));
        }
        for (path, on) in &set {
            // One the server listed, or shown here: a name made up isn't sent.
            let role = listed
                .and_then(|v| v.folders.as_ref()?.iter().find(|f| f.path == *path).map(|f| f.role))
                .or_else(|| self.folder(account, path).map(|f| f.role))
                .ok_or_else(|| CmdError::Params(format!("no folder `{path}`")))?;
            if !on && role != FolderRole::Other {
                return Err(CmdError::Failed(format!("{path} is used for this account's mail: it's always shown")));
            }
        }
        if set.is_empty() && only.is_none() {
            return Ok(serde_json::json!({ "asked": false }));
        }
        Ok(self.ask_subscriptions(account, set, only))
    }

    fn ask_subscriptions(&mut self, account: &str, set: Vec<(String, bool)>, only: Option<bool>) -> serde_json::Value {
        let ask = ASKED.fetch_add(1, Ordering::Relaxed);
        if let Some(v) = self.subscriptions.as_mut().filter(|v| v.account == account) {
            (v.ask, v.loading, v.error) = (ask, true, None);
        }
        self.jobs.push(Job::Subscriptions { account: account.to_string(), ask, set, only });
        serde_json::json!({ "asked": true })
    }

    /// The server's answer: what it took is kept with the account whether or not the window is
    /// still open, and the folders are listed again.
    pub(in crate::session) fn subscriptions_read(
        &mut self,
        account: &str,
        ask: u64,
        folders: Option<Vec<ServerFolder>>,
        done: Vec<(String, bool)>,
        only: Option<bool>,
        error: Option<String>,
    ) {
        let Some(a) = self.account_mut(account) else { return };
        let gone: Vec<String> = done.iter().filter(|(_, on)| !on).map(|(p, _)| p.clone()).collect();
        // Its name as shown, while it's still among the folders.
        let name = match gone.as_slice() {
            [one] => a.folders.iter().find(|f| f.path == *one).map(Folder::display_name),
            _ => None,
        };
        if !done.is_empty() || only.is_some() {
            a.config.folders_subscribed(&done);
            if let Some(only) = only {
                a.config.subscribed_only = only;
            }
            if let Err(e) = self.save_accounts() {
                self.notice(e.to_string(), true);
            }
            // By itself (`ask` 0), as it listed them, the worker lets go of hidden folders gone from the
            // server: nothing to list again.
            if ask != 0 {
                self.jobs.push(Job::SyncAll { account: account.to_string() });
            }
        }
        match self.subscriptions.as_mut().filter(|v| v.account == account) {
            Some(v) if v.ask == ask => {
                v.loading = false;
                v.revision = v.revision.wrapping_add(1);
                v.error = error;
                if folders.is_some() {
                    v.folders = folders;
                }
            }
            Some(_) => {}
            None => {
                if let Some(e) = error {
                    self.notice_with("The subscriptions weren't changed: {error}", &[("error", e.as_str())], true);
                } else if let Some(name) = name {
                    self.notice_with(
                        "{folder} is no longer shown here. It's still on the server: IMAP folders brings it back.",
                        &[("folder", name.as_str())],
                        false,
                    );
                }
            }
        }
    }
}
