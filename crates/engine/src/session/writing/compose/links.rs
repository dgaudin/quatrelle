// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A file of the user's own Nextcloud attached to the message being written as a public link
//! ([`LinkAttachment`]): attached (a link asked of the server, or a copy fetched), and removed
//! (its link taken off).
//!
//! What is hostile here: the paths and rights an agent or the window gives (checked: a path from
//! the user's root, one line, bounded, without `.` or `..`; at most [`MAX_LINKS`] links a
//! message, [`PATHS_MAX`] files a call). A link's password is kept in memory only, with its piece
//! ([`LinkAttachment::password`]): never serialized.

use quatrelle_mime::{mime_from_name, sanitize_filename};
use quatrelle_model::job::cloud::{self, COPY_MAX, LinkRights, MAX_LINK_NOTE, MAX_LINKS, SharedLink};
use serde_json::json;

use super::cloud::{ASKS_MAX, Asked};
use super::*;

/// The most files attached from Nextcloud in one call.
pub const PATHS_MAX: usize = 20;
/// The longest path taken, in bytes.
const PATH_MAX: usize = 4096;
/// The longest label of a link, in characters.
const LABEL_MAX: usize = 255;
/// The longest password of a link taken, in bytes.
const PASSWORD_MAX: usize = 1024;

/// Where a link attached is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LinkState {
    /// Asked of the server, not answered yet: Send waits.
    #[default]
    Making,
    Ready,
    /// Taken from a draft and not read on the server again (it couldn't be reached).
    Unverified,
    /// The server refused it, or it couldn't be made: why.
    Failed(String),
}

/// A file of the user's Nextcloud attached as a public link.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkAttachment {
    /// Its number in the session, for the commands (`compose.removeLink`).
    pub local: u64,
    /// The account whose Nextcloud has the file (not always the message's).
    pub account: String,
    /// The file's path from the user's root.
    pub path: String,
    pub name: String,
    pub size: Option<u64>,
    /// The user may change the file: the link may let others change it.
    pub writable: bool,
    /// The link as the server keeps it, once made.
    pub shared: Option<SharedLink>,
    pub state: LinkState,
    /// A copy saved in Drafts carries it: closed without saving, the link stays.
    #[serde(default)]
    pub saved: bool,
    /// The links made together (one call) share it, and their password.
    pub group: u64,
    /// Its password, in memory only, to remind the user to send it apart.
    #[serde(skip)]
    pub password: Option<Secret>,
    /// The job asked for it and not answered yet.
    #[serde(skip)]
    pub ask: Option<u64>,
}

/// Whether `p` is a path from the user's root: `/` then names, none empty, `.` or `..`, one line,
/// at most [`PATH_MAX`] bytes (`root` allows `/` itself).
pub(super) fn valid_cloud_path(p: &str, root: bool) -> bool {
    let Some(rest) = p.strip_prefix('/') else { return false };
    if p.len() > PATH_MAX || p.chars().any(|c| c.is_control() || c == '\\') {
        return false;
    }
    let rest = if root { rest.trim_end_matches('/') } else { rest };
    (root && rest.is_empty()) || rest.split('/').all(|s| !s.is_empty() && s != "." && s != "..")
}

impl Session {
    /// The account's Nextcloud, signed in and asked what it offers, or why not.
    pub(super) fn cloud_account(&self, account: &str) -> Result<AccountConfig, CmdError> {
        let a = self.account(account).ok_or_else(|| CmdError::Params(format!("no account `{account}`")))?;
        let ready = a.config.nextcloud.is_some() && a.config.nextcloud_user.is_some() && self.nextcloud_of(account).is_some_and(|n| n.caps.is_some());
        if !ready {
            return Err(CmdError::Disabled("this account isn't signed in to a Nextcloud server".into()));
        }
        Ok(a.config.clone())
    }

    /// What the newest listing of `account` that has the file `path` says of it.
    fn cloud_entry(&self, account: &str, path: &str) -> Option<&cloud::CloudEntry> {
        self.cloud
            .listings
            .values()
            .rev()
            .filter(|l| l.account == account)
            .find_map(|l| l.listing.as_ref().and_then(|x| x.entries.iter().find(|e| e.path == path)))
    }

    /// Attach the files `paths` of `account`'s Nextcloud to the message being written: as links
    /// (`as_link`: each asked of the server, with `rights`, the server's defaults without them,
    /// and `password`, the same for all), or as copies fetched. Answers the links' numbers, or
    /// the copies asked.
    pub(crate) fn cloud_attach(
        &mut self,
        account: &str,
        paths: &[String],
        as_link: bool,
        rights: Option<LinkRights>,
        password: Option<Secret>,
    ) -> CmdResult {
        let config = self.cloud_account(account)?;
        let c = self.compose.as_ref().ok_or_else(|| CmdError::Disabled("no message is being written".into()))?;
        let (compose_id, subject, links) = (c.id, c.subject.trim().to_string(), c.links.len());
        if paths.is_empty() || paths.len() > PATHS_MAX {
            return Err(CmdError::Params(format!("`paths` holds 1 to {PATHS_MAX} files")));
        }
        if let Some(bad) = paths.iter().find(|p| !valid_cloud_path(p, false)) {
            let shown: String = one_line(bad).chars().take(80).collect();
            return Err(CmdError::Params(format!("`{shown}` isn't a file's path from the root (`/Folder/file.pdf`)")));
        }
        if paths.iter().any(|p| self.cloud_entry(account, p).is_some_and(|e| e.folder)) {
            return Err(CmdError::Params("only files can be attached, not folders".into()));
        }
        if self.cloud.asks.len().saturating_add(paths.len()) > ASKS_MAX {
            return Err(CmdError::Disabled("too much is waiting for Nextcloud: wait for it to answer".into()));
        }
        if !as_link {
            for path in paths {
                let ask = self.fresh_id();
                self.cloud.asks.insert(ask, Asked::Fetch { account: account.to_string(), compose: compose_id, path: path.clone() });
                self.push_job(Job::Cloud { job: cloud::Job::Fetch { ask, account: config.clone(), path: path.clone() } });
            }
            return Ok(json!({ "copies": paths.len() }));
        }
        let policy = self.cloud_policy(account).cloned().unwrap_or_default();
        if !policy.allowed {
            return Err(CmdError::Disabled("this Nextcloud server doesn't allow public links: attach a copy".into()));
        }
        if links.saturating_add(paths.len()) > MAX_LINKS {
            return Err(CmdError::Disabled(format!("a message holds at most {MAX_LINKS} links")));
        }
        if paths.iter().any(|p| self.cloud_entry(account, p).is_some_and(|e| !e.shareable)) {
            return Err(CmdError::Disabled("this file can't be shared by a link: attach a copy".into()));
        }
        let password = password.filter(|p| !p.0.is_empty());
        if password.as_ref().is_some_and(|p| p.0.len() > PASSWORD_MAX) {
            return Err(CmdError::Params(format!("a link's password is at most {PASSWORD_MAX} bytes")));
        }
        if policy.password_enforced && password.is_none() {
            return Err(CmdError::Params("this Nextcloud server requires a password for links".into()));
        }
        let rights = rights.unwrap_or_else(|| self.cloud_default_rights(account));
        if rights.note.chars().count() > MAX_LINK_NOTE || rights.expires.as_deref().is_some_and(|d| !cloud::valid_date(d)) {
            return Err(CmdError::Params(format!("a link's end is a day (`YYYY-MM-DD`) and its note at most {MAX_LINK_NOTE} characters")));
        }
        let group = self.fresh_id();
        let mut made = Vec::new();
        for path in paths {
            let (name, size, writable) = match self.cloud_entry(account, path) {
                Some(e) => (e.name.clone(), e.size, e.writable),
                None => (path.rsplit('/').next().unwrap_or_default().to_string(), None, true),
            };
            let name: String = one_line(&name).chars().take(255).collect();
            let label: String = if subject.is_empty() { name.clone() } else { one_line(&subject).chars().take(LABEL_MAX).collect() };
            let (local, ask) = (self.fresh_id(), self.fresh_id());
            let piece = LinkAttachment {
                local,
                account: account.to_string(),
                path: path.clone(),
                name,
                size,
                writable,
                shared: None,
                state: LinkState::Making,
                saved: false,
                group,
                password: password.clone(),
                ask: Some(ask),
            };
            let Some(c) = self.compose.as_mut() else { break };
            c.links.push(piece);
            self.cloud.asks.insert(ask, Asked::Link { account: account.to_string() });
            let job =
                cloud::Job::Share { ask, account: config.clone(), path: path.clone(), label, rights: rights.clone(), password: password.clone() };
            self.push_job(Job::Cloud { job });
            made.push(local);
        }
        Ok(json!({ "links": made }))
    }

    /// Remove the link `local` from the message being written: its link is taken off the server
    /// (one still being made is taken off when it comes).
    pub(crate) fn cloud_remove_link(&mut self, local: u64) -> CmdResult {
        let c = self.compose.as_mut().ok_or_else(|| CmdError::Disabled("no message is being written".into()))?;
        let at = c.links.iter().position(|l| l.local == local).ok_or_else(|| CmdError::Params(format!("no link {local} in this message")))?;
        let l = c.links.remove(at);
        if let Some(shared) = &l.shared {
            self.cloud_unshare(&l.account, shared.at.clone());
        }
        Ok(json!({ "removed": l.name }))
    }

    /// A copy fetched for the message `compose`: attached, unless the message would then carry
    /// more than [`ATTACH_MAX`](crate::ATTACH_MAX) (said).
    pub(super) fn cloud_fetched(&mut self, account: &str, compose: u64, path: &str, name: &str, data: Vec<u8>) {
        let mut name = sanitize_filename(name);
        if name.trim().is_empty() {
            name = sanitize_filename(path.rsplit('/').next().unwrap_or_default());
        }
        let Some(c) = self.all_composes_mut().find(|c| c.id == compose) else { return };
        if c.sending {
            return;
        }
        let total = crate::cmd::compose_size(c).saturating_add(data.len());
        if data.len() as u64 > COPY_MAX || total > crate::ATTACH_MAX {
            self.notice_with("{name} wasn't attached: a message carries at most 25 MB", &[("name", &name)], true);
            return;
        }
        let mime = mime_from_name(&name).to_string();
        c.attachments.push(OutAttachment { name: name.clone(), mime, data, ..Default::default() });
        c.from_cloud.push((name, account.to_string(), path.to_string()));
        let over = c.from_cloud.len().saturating_sub(FROM_CLOUD_MAX);
        c.from_cloud.drain(..over);
    }
}

/// The most copies a message remembers came from Nextcloud.
const FROM_CLOUD_MAX: usize = 64;

/// `text` on one line.
fn one_line(text: &str) -> String {
    quatrelle_model::pim::teams::one_line(text)
}
