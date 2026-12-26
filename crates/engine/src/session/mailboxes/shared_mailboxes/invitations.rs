// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Calendars shared with the account's owner that a CalDAV server holds until they answer: read
//! when the person asks, never on their own, kept only while their window is open; an answer goes
//! to one of those shown, and the calendars are read again after it.

use std::sync::atomic::{AtomicU64, Ordering};

use quatrelle_model::job::{ShareAnswer, ShareInvitation, ShareInvitations};

use super::*;

static ASKED: AtomicU64 = AtomicU64::new(1);

/// The invitations of an account, as its server listed them last.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvitationsView {
    pub account: String,
    pub ask: u64,
    pub read: Option<ShareInvitations>,
    pub loading: bool,
    /// The answer on its way.
    pub answering: Option<ShareAnswer>,
    /// The last answer the server took.
    pub answered: Option<ShareAnswer>,
    pub error: Option<String>,
}

impl InvitationsView {
    /// The invitation `uid`, among those shown.
    pub fn waiting(&self, uid: &str) -> Option<&ShareInvitation> {
        self.read.as_ref()?.waiting.iter().find(|i| i.uid == uid)
    }
}

impl Session {
    /// Why an account's invitations can't be read now, or `None` when they can.
    pub fn invitations_refused(&self, account: &str) -> Option<&'static str> {
        match self.account(account) {
            None => Some("no such account"),
            Some(_) if !self.dav_lists_rooms(account) => Some("this account's calendars aren't on a CalDAV server"),
            Some(a) if self.prefs.work_offline || !a.status.is_online() => Some("connect first: the server holds the invitations"),
            Some(_) => None,
        }
    }

    /// The first account whose invitations can be read, else the first on a CalDAV server.
    pub fn invited_account(&self) -> Option<&str> {
        let ids = || self.accounts.iter().map(|a| a.config.id.as_str());
        ids().find(|id| self.invitations_refused(id).is_none()).or_else(|| ids().find(|id| self.dav_lists_rooms(id)))
    }

    /// Ask the account's server for the calendars shared with its owner that wait for an answer.
    pub fn share_invitations(&mut self, account: Option<&str>) -> CmdResult {
        let account = account.or_else(|| self.invited_account()).unwrap_or("").to_string();
        if let Some(why) = self.invitations_refused(&account) {
            return Err(CmdError::Disabled(why.into()));
        }
        if self.invitations.as_ref().is_some_and(|v| v.account == account && (v.loading || v.answering.is_some())) {
            return Ok(serde_json::json!({"account": account, "asked": false}));
        }
        let ask = ASKED.fetch_add(1, Ordering::Relaxed);
        self.invitations =
            Some(InvitationsView { account: account.clone(), ask, read: None, loading: true, answering: None, answered: None, error: None });
        self.jobs.push(Job::ShareInvitations { account: account.clone(), ask, answer: None });
        Ok(serde_json::json!({"account": account, "asked": true}))
    }

    /// Accept or decline the invitation `uid`, one of those shown.
    pub fn answer_share_invitation(&mut self, uid: &str, accept: bool) -> CmdResult {
        let v = self.invitations.as_ref().ok_or_else(|| CmdError::Disabled("read the invitations first (calendar.invitations)".into()))?;
        if let Some(why) = self.invitations_refused(&v.account) {
            return Err(CmdError::Disabled(why.into()));
        }
        if v.loading || v.answering.is_some() {
            return Err(CmdError::Disabled("wait for the server's answer".into()));
        }
        let to = v.waiting(uid).cloned().ok_or_else(|| CmdError::Params("no such invitation".into()))?;
        let answer = ShareAnswer { to, accept };
        let said = serde_json::json!({"calendar": answer.to.calendar, "from": answer.to.address, "accept": accept});
        if let Some(v) = self.invitations.as_mut() {
            (v.answering, v.answered, v.error) = (Some(answer.clone()), None, None);
            self.jobs.push(Job::ShareInvitations { account: v.account.clone(), ask: v.ask, answer: Some(answer) });
        }
        Ok(said)
    }

    pub fn close_invitations(&mut self) -> CmdResult {
        self.invitations = None;
        Ok(serde_json::json!({}))
    }

    /// The server's answer; the calendars are read again whenever one may have been added, the
    /// window closed since or not.
    pub(in crate::session) fn invitations_read(
        &mut self,
        account: &str,
        ask: u64,
        read: Option<ShareInvitations>,
        done: bool,
        error: Option<String>,
    ) {
        let mut accepted = done;
        if let Some(v) = self.invitations.as_mut().filter(|v| v.account == account && v.ask == ask) {
            v.loading = false;
            if let Some(answer) = v.answering.take() {
                accepted |= answer.accept;
                v.answered = done.then_some(answer);
            }
            if read.is_some() || done {
                v.read = read;
            }
            v.error = error;
        }
        if accepted && self.account(account).is_some() {
            self.ask_pim_sync(account);
        }
    }
}
