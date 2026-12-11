// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The user's own Nextcloud files, as the engine keeps them for the messages being written: the
//! folders listed for the window, the jobs asked and not answered, the links to take off that
//! couldn't be ([`CLOUD_UNSHARES`], tried again when the server is back), and the words of the
//! block of links.
//!
//! What is hostile here: the worker's answers are taken only for a job asked, of the same
//! account; a link made for a message gone is taken off as it comes. What is kept is bounded:
//! [`LISTINGS_MAX`] listings, [`ASKS_MAX`] jobs waiting, [`UNSHARES_MAX`] links to take off (for
//! at most [`UNSHARE_DAYS`] days). The links to take off hold no secret: an account, the share's
//! id, its token and its path, read again before anything is deleted.

use quatrelle_model::NextcloudError;
use quatrelle_model::job::cloud::{self, LinkId, LinkPolicy, LinkRights, Listing};

use super::*;

/// The file of the links to take off that couldn't be ([`PendingUnshare`]).
pub const CLOUD_UNSHARES: &str = "cloud-unshares.json";
/// The most links to take off kept: past it, the oldest go.
const UNSHARES_MAX: usize = 500;
/// The days a link to take off is tried again, then given up.
const UNSHARE_DAYS: i64 = 30;
/// The most listings kept for the window: past it, the oldest goes.
pub const LISTINGS_MAX: usize = 8;
/// The most jobs on Nextcloud's files waiting for an answer.
pub(super) const ASKS_MAX: usize = 256;
/// The most characters of the server's word on a failure kept.
const WHY_MAX: usize = 300;
/// The largest [`CLOUD_UNSHARES`] read.
const UNSHARES_FILE_MAX: u64 = 4 << 20;

/// A folder listed for the window, by the number of its ask: `listing` and `error` both empty
/// while it's on its way.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listed {
    pub account: String,
    pub path: String,
    pub listing: Option<Listing>,
    pub error: Option<String>,
}

/// A link to take off that couldn't be (the server was away or busy).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingUnshare {
    pub account: String,
    pub link: LinkId,
    /// When it was first tried, by the session's clock.
    pub since: i64,
}

/// A password to send apart, for the links that share it (never written anywhere).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PasswordReminder {
    /// The files' names.
    pub names: Vec<String>,
    pub password: Secret,
}

/// A job on Nextcloud's files asked and not answered yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Asked {
    /// A folder listed ([`CloudState::listings`]).
    List { account: String },
    /// A link made, read again or changed: the piece with this ask.
    Link { account: String },
    /// A copy fetched for the message `compose`.
    Fetch { account: String, compose: u64, path: String },
}

impl Asked {
    fn account(&self) -> &str {
        match self {
            Asked::List { account } | Asked::Link { account } | Asked::Fetch { account, .. } => account,
        }
    }
}

/// What the engine keeps of the user's Nextcloud files.
#[derive(Default)]
pub struct CloudState {
    /// The folders listed, by ask, oldest first (at most [`LISTINGS_MAX`]).
    pub listings: BTreeMap<u64, Listed>,
    pub(crate) asks: HashMap<u64, Asked>,
    /// The links to take off when the server is back ([`CLOUD_UNSHARES`]).
    pub unshares: Vec<PendingUnshare>,
    /// The passwords to send apart, once sent.
    pub reminders: Vec<PasswordReminder>,
    /// The words of the block of links, in the interface's language (the app sets them).
    pub words: mime::LinkWords,
}

/// The server's word on a failure, on one line and cut.
fn said(e: &NextcloudError) -> String {
    quatrelle_model::pim::teams::one_line(&e.to_string()).chars().take(WHY_MAX).collect()
}

/// Whether a link that couldn't be taken off is tried again: the server was away or busy.
fn try_again(e: &NextcloudError) -> bool {
    match e {
        NextcloudError::Network(_) | NextcloudError::Busy { .. } | NextcloudError::SignIn => true,
        NextcloudError::Refused { status, .. } => *status == 429 || *status >= 500,
        _ => false,
    }
}

impl Session {
    /// The accounts signed in to their Nextcloud (and told what it offers), `first` first, then
    /// in the accounts' order.
    pub fn cloud_accounts(&self, first: &str) -> Vec<String> {
        let mut ids: Vec<String> = self.accounts.iter().map(|a| a.config.id.clone()).filter(|id| self.cloud_account(id).is_ok()).collect();
        if let Some(at) = ids.iter().position(|id| id == first) {
            let id = ids.remove(at);
            ids.insert(0, id);
        }
        ids
    }

    /// What `account`'s Nextcloud lets links be, once it said.
    pub fn cloud_policy(&self, account: &str) -> Option<&LinkPolicy> {
        self.nextcloud_of(account)?.caps.as_ref().map(|c| &c.links)
    }

    /// A link's rights unless the user chooses others: read only, downloads allowed, ending
    /// after the server's days when it has some.
    pub fn cloud_default_rights(&self, account: &str) -> LinkRights {
        let days = self.cloud_policy(account).and_then(|p| p.expire_days);
        let today = quatrelle_model::dates::today(&self.clock);
        let expires = days.map(|d| quatrelle_model::dates::day_string(today.saturating_add(i64::from(d))));
        LinkRights { edit: false, no_download: false, expires, note: String::new() }
    }

    /// List the folder `path` of `account`'s Nextcloud: its ask, whose [`Listed`] the window
    /// reads.
    pub(crate) fn cloud_list(&mut self, account: &str, path: &str) -> Result<u64, CmdError> {
        let config = self.cloud_account(account)?;
        if !links::valid_cloud_path(path, true) {
            return Err(CmdError::Params("`path` is a folder's path from the root (`/` or `/Folder`)".into()));
        }
        let ask = self.fresh_id();
        while self.cloud.listings.len() >= LISTINGS_MAX {
            let Some((old, _)) = self.cloud.listings.pop_first() else { break };
            self.cloud.asks.remove(&old);
        }
        if self.cloud.asks.len() >= ASKS_MAX {
            return Err(CmdError::Disabled("too much is waiting for Nextcloud: wait for it to answer".into()));
        }
        self.cloud.listings.insert(ask, Listed { account: account.to_string(), path: path.to_string(), listing: None, error: None });
        self.cloud.asks.insert(ask, Asked::List { account: account.to_string() });
        self.push_job(Job::Cloud { job: cloud::Job::List { ask, account: config, path: path.to_string() } });
        Ok(ask)
    }

    /// Why the message `c` can't go yet: a link or a copy from Nextcloud is on its way.
    pub fn cloud_busy(&self, c: &Compose) -> Option<&'static str> {
        if c.links.iter().any(|l| l.state == LinkState::Making) {
            return Some("links are being made");
        }
        let copying = self.cloud.asks.values().any(|a| matches!(a, Asked::Fetch { compose, .. } if *compose == c.id));
        copying.then_some("files from Nextcloud are being attached")
    }

    /// The message `c` goes: its links are taken off, but, when its copies in Drafts stay
    /// (`copies_kept`), those a copy saved carries. A link still being made is taken off when it
    /// comes (its piece is gone).
    pub(crate) fn cloud_let_go(&mut self, c: &Compose, copies_kept: bool) {
        for l in &c.links {
            if let Some(shared) = &l.shared
                && !(copies_kept && l.saved)
            {
                self.cloud_unshare(&l.account, shared.at.clone());
            }
        }
    }

    /// Take the link `link` of `account`'s Nextcloud off.
    pub(super) fn cloud_unshare(&mut self, account: &str, link: LinkId) {
        match self.account(account).map(|a| a.config.clone()) {
            Some(config) => self.push_job(Job::Cloud { job: cloud::Job::Unshare { account: config, link } }),
            None => log::warn!("cloud: a link of an account gone can't be taken off"),
        }
    }

    /// The piece whose job `ask` is, among the messages being written and set aside.
    fn cloud_piece(&mut self, ask: u64) -> Option<&mut LinkAttachment> {
        let mut all = self.compose.iter_mut().chain(self.composes.iter_mut()).chain(self.set_aside.iter_mut());
        all.find_map(|c| c.links.iter_mut().find(|l| l.ask == Some(ask)))
    }

    /// The worker's word on a job on Nextcloud's files. Taken only for one asked, of that account.
    pub(crate) fn cloud_apply(&mut self, e: cloud::Event) {
        match e {
            cloud::Event::Listed { ask, account, result } => {
                if !self.cloud_answer(ask, &account) {
                    return;
                }
                if let Some(l) = self.cloud.listings.get_mut(&ask).filter(|l| l.account == account) {
                    match result {
                        Ok(listing) => l.listing = Some(listing),
                        Err(e) => l.error = Some(said(&e)),
                    }
                }
            }
            cloud::Event::Shared { ask, account, result } => {
                if !self.cloud_answer(ask, &account) {
                    return;
                }
                let found = self.cloud_piece(ask).is_some();
                match (found, result) {
                    (true, result) => self.cloud_link_answer(ask, result),
                    // The message went while its link was made: it is taken off.
                    (false, Ok(shared)) => self.cloud_unshare(&account, shared.at),
                    (false, Err(_)) => {}
                }
            }
            cloud::Event::Checked { ask, account, result } | cloud::Event::Set { ask, account, result } => {
                if self.cloud_answer(ask, &account) {
                    self.cloud_link_answer(ask, result);
                }
            }
            cloud::Event::Unshared { account, link, result } => self.cloud_unshared(account, link, result),
            cloud::Event::Fetched { ask, account, result } => {
                let Some(Asked::Fetch { compose, path, .. }) = self.cloud.asks.get(&ask).filter(|a| a.account() == account).cloned() else {
                    return;
                };
                self.cloud.asks.remove(&ask);
                match result {
                    Ok((name, data)) => self.cloud_fetched(&account, compose, &path, &name, data),
                    Err(e) => {
                        let name = path.rsplit('/').next().unwrap_or_default().to_string();
                        let why = said(&e);
                        self.notice_with("{name} couldn't be copied from Nextcloud: {why}", &[("name", &name), ("why", &why)], true);
                    }
                }
            }
            cloud::Event::Uploaded { ask, account, .. } => {
                self.cloud_answer(ask, &account);
            }
        }
    }

    /// Whether `ask` was asked of `account`: then it is answered (no longer waited for).
    fn cloud_answer(&mut self, ask: u64, account: &str) -> bool {
        if self.cloud.asks.get(&ask).is_none_or(|a| a.account() != account) {
            return false;
        }
        self.cloud.asks.remove(&ask);
        true
    }

    /// The link `ask` made, read again or changed: ready as the server keeps it, or failed.
    fn cloud_link_answer(&mut self, ask: u64, result: Result<cloud::SharedLink, NextcloudError>) {
        let Some(l) = self.cloud_piece(ask) else { return };
        l.ask = None;
        match result {
            Ok(shared) => {
                l.shared = Some(shared);
                l.state = LinkState::Ready;
            }
            Err(e) => l.state = LinkState::Failed(said(&e)),
        }
    }

    /// The worker's word on a link taken off: one the server was away or busy for is kept to try
    /// again; one done (or refused for good) is no longer.
    fn cloud_unshared(&mut self, account: String, link: LinkId, result: Result<(), NextcloudError>) {
        let at = self.cloud.unshares.iter().position(|u| u.account == account && u.link == link);
        match (result, at) {
            (Err(e), None) if try_again(&e) => {
                if self.account(&account).is_none() {
                    return;
                }
                self.cloud.unshares.push(PendingUnshare { account, link, since: self.clock.now });
                let over = self.cloud.unshares.len().saturating_sub(UNSHARES_MAX);
                self.cloud.unshares.drain(..over);
            }
            (Err(e), Some(_)) if try_again(&e) => return,
            (result, at) => {
                // Gone already (404) is as good as taken off.
                if let Err(e) = &result
                    && !matches!(e, NextcloudError::Gone | NextcloudError::Refused { status: 404, .. })
                {
                    log::warn!("cloud: a link couldn't be taken off: {e}");
                    self.notice_with(
                        "A link couldn't be taken off Nextcloud: {why}. Take it off in Nextcloud's sharing page",
                        &[("why", &said(e))],
                        true,
                    );
                }
                let Some(at) = at else { return };
                self.cloud.unshares.remove(at);
            }
        }
        self.save_cloud_unshares();
    }

    /// `account`'s Nextcloud is back: its links to take off are tried again, and those tried for
    /// more than [`UNSHARE_DAYS`] days given up.
    pub(crate) fn cloud_retry_unshares(&mut self, account: &str) {
        let now = self.clock.now;
        let before = self.cloud.unshares.len();
        self.cloud.unshares.retain(|u| now.saturating_sub(u.since) <= UNSHARE_DAYS * 86_400);
        if self.cloud.unshares.len() != before {
            log::info!("cloud: {} link(s) not taken off in {UNSHARE_DAYS} days are given up", before - self.cloud.unshares.len());
            self.save_cloud_unshares();
        }
        let due: Vec<LinkId> = self.cloud.unshares.iter().filter(|u| u.account == account).map(|u| u.link.clone()).collect();
        for link in due {
            self.cloud_unshare(account, link);
        }
    }

    /// Reads [`CLOUD_UNSHARES`] as the session opens: a damaged one is read as none and never
    /// saved over (its links stay on the server, as they would have).
    pub(in crate::session) fn load_cloud_unshares(&mut self) {
        let Some(store) = &self.store else { return };
        match store.load_doc_within::<Vec<PendingUnshare>>(CLOUD_UNSHARES, UNSHARES_FILE_MAX) {
            Ok(mut list) => {
                list.retain(|u| cloud::valid_share_token(&u.link.token) && links::valid_cloud_path(&u.link.path, false));
                let over = list.len().saturating_sub(UNSHARES_MAX);
                list.drain(..over);
                self.cloud.unshares = list;
            }
            Err(e) => {
                log::warn!("{CLOUD_UNSHARES}: {e}");
                self.docs_unread.insert(CLOUD_UNSHARES);
            }
        }
    }

    fn save_cloud_unshares(&self) {
        if self.docs_unread.contains(CLOUD_UNSHARES) {
            return;
        }
        let Some(store) = &self.store else { return };
        if let Err(e) = store.save_doc(CLOUD_UNSHARES, &self.cloud.unshares) {
            log::warn!("{CLOUD_UNSHARES}: {e}");
        }
    }
}
