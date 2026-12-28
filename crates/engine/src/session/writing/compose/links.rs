// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A file of the user's own Nextcloud attached to the message being written as a public link
//! ([`LinkAttachment`]): attached (a link asked of the server, or a copy fetched), its rights and
//! password changed, made a copy and back, tried again, a big file of the computer put up then
//! linked, and removed (its link taken off).
//!
//! What is hostile here: the paths and rights an agent or the window gives (checked: a path from
//! the user's root, one line, bounded, without `.` or `..`; at most [`MAX_LINKS`] links a
//! message, [`PATHS_MAX`] files a call; rights within the server's rules before anything is
//! asked of it), the folders kept in the settings (checked as paths when used), and the path the
//! server says a file was put at (checked the same). A link's password is kept in memory only,
//! with its piece ([`LinkAttachment::password`]): never serialized.

use quatrelle_mime::{mime_from_name, sanitize_filename};
use quatrelle_model::NextcloudError;
use quatrelle_model::job::cloud::{self, COPY_MAX, LinkRights, MAX_LINK_NOTE, MAX_LINKS, PasswordChange, SharedLink};
use quatrelle_model::pim::talk::FILE_MAX_UPLOAD;
use serde_json::json;

use super::cloud::{ASKS_MAX, Asked, PasswordReminder};
use super::*;

/// The most files attached from Nextcloud in one call.
pub const PATHS_MAX: usize = 50;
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
    /// The file of the computer it is put up from, until it is on the server (`path` empty
    /// till then).
    #[serde(skip)]
    pub upload: Option<String>,
    /// The rights last asked of the server for it: asked again when it is tried again.
    #[serde(skip)]
    pub asked: Option<LinkRights>,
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
        let ready = a.config.nextcloud.is_some() && self.nextcloud_signed_in(account) && self.nextcloud_of(account).is_some_and(|n| n.caps.is_some());
        if !ready {
            return Err(CmdError::Disabled("this account isn't signed in to a Nextcloud server".into()));
        }
        Ok(a.config.clone())
    }

    /// What the newest listing of `account` that has the file `path` says of it, else what was
    /// known of it when it was chosen.
    pub(super) fn cloud_entry(&self, account: &str, path: &str) -> Option<&cloud::CloudEntry> {
        let listed = self.cloud.listings.values().rev().filter(|l| l.account == account);
        let chosen = self.cloud.picked.iter().rev().find(|(a, e)| a == account && e.path == path).map(|(_, e)| e);
        listed.filter_map(|l| l.listing.as_ref()).find_map(|x| x.entries.iter().find(|e| e.path == path)).or(chosen)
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
                self.cloud.asks.insert(ask, Asked::Fetch { account: account.to_string(), compose: compose_id, path: path.clone(), link: None });
                // Past four at a time they wait their turn.
                self.cloud_transfer(account, ask, cloud::Job::Fetch { ask, account: config.clone(), path: path.clone() });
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
        let rights = rights.unwrap_or_else(|| self.cloud_default_rights(account));
        self.cloud_check_rights(account, &rights, password.is_some())?;
        if rights.edit && paths.iter().any(|p| self.cloud_entry(account, p).is_some_and(|e| !e.writable)) {
            return Err(CmdError::Params(NOT_WRITABLE.into()));
        }
        let group = self.fresh_id();
        let mut made = Vec::new();
        for path in paths {
            let (name, size, writable) = match self.cloud_entry(account, path) {
                Some(e) => (e.name.clone(), e.size, e.writable),
                None => (path.rsplit('/').next().unwrap_or_default().to_string(), None, true),
            };
            let name: String = one_line(&name).chars().take(255).collect();
            let label = label_of(&subject, &name);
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
                upload: None,
                asked: Some(rights.clone()),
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
    /// more than [`ATTACH_MAX`](crate::ATTACH_MAX) (said). Whether it is attached.
    pub(super) fn cloud_fetched(&mut self, account: &str, compose: u64, path: &str, name: &str, data: Vec<u8>) -> bool {
        let mut name = sanitize_filename(name);
        if name.trim().is_empty() {
            name = sanitize_filename(path.rsplit('/').next().unwrap_or_default());
        }
        let Some(c) = self.all_composes_mut().find(|c| c.id == compose) else { return false };
        if c.sending {
            return false;
        }
        let total = crate::cmd::compose_size(c).saturating_add(data.len());
        if data.len() as u64 > COPY_MAX || total > crate::ATTACH_MAX {
            self.notice_with("{name} wasn't attached: a message carries at most 25 MB", &[("name", &name)], true);
            return false;
        }
        let mime = mime_from_name(&name).to_string();
        c.attachments.push(OutAttachment { name: name.clone(), mime, data, ..Default::default() });
        c.from_cloud.push((name, account.to_string(), path.to_string()));
        let over = c.from_cloud.len().saturating_sub(FROM_CLOUD_MAX);
        c.from_cloud.drain(..over);
        true
    }
}

/// Why a link can't let others change a file.
const NOT_WRITABLE: &str = "you can't change this file yourself, so its link can't let others change it";

impl Session {
    /// Whether `rights` keep to the rules of `account`'s server, the link with a password or not
    /// (`protected`): a note of at most [`MAX_LINK_NOTE`] characters; an end that is a real day,
    /// not before today, given and within the server's days when it requires one; a password
    /// when it requires one.
    pub(super) fn cloud_check_rights(&self, account: &str, rights: &LinkRights, protected: bool) -> Result<(), CmdError> {
        let policy = self.cloud_policy(account).cloned().unwrap_or_default();
        if rights.note.chars().count() > MAX_LINK_NOTE {
            return Err(CmdError::Params(format!("a link's note is at most {MAX_LINK_NOTE} characters")));
        }
        let today = quatrelle_model::dates::today(&self.clock);
        let first = quatrelle_model::dates::day_string(today);
        let days = policy.expire_days.filter(|_| policy.expire_enforced);
        let last = days.map(|d| quatrelle_model::dates::day_string(today.saturating_add(i64::from(d))));
        match rights.expires.as_deref() {
            None if policy.expire_enforced => return Err(CmdError::Params("this Nextcloud server requires links to end: give a day".into())),
            Some(d) if !cloud::valid_date(d) => return Err(CmdError::Params("a link's end is a day (`YYYY-MM-DD`)".into())),
            // Both `YYYY-MM-DD`: their order as text is their order as days.
            Some(d) if d < first.as_str() => return Err(CmdError::Params("a link can't end before today".into())),
            Some(d) if last.as_deref().is_some_and(|l| d > l) => {
                let (days, last) = (days.unwrap_or_default(), last.unwrap_or_default());
                return Err(CmdError::Params(format!("this Nextcloud server ends links within {days} days: on {last} at the latest")));
            }
            _ => {}
        }
        if policy.password_enforced && !protected {
            return Err(CmdError::Params("this Nextcloud server requires a password for links".into()));
        }
        Ok(())
    }

    /// The link `local` of the message being written, as it is.
    fn cloud_link(&self, local: u64) -> Result<LinkAttachment, CmdError> {
        let c = self.compose.as_ref().ok_or_else(|| CmdError::Disabled("no message is being written".into()))?;
        c.links.iter().find(|l| l.local == local).cloned().ok_or_else(|| CmdError::Params(format!("no link {local} in this message")))
    }

    fn cloud_room(&self, more: usize) -> Result<(), CmdError> {
        if self.cloud.asks.len().saturating_add(more) > ASKS_MAX {
            return Err(CmdError::Disabled("too much is waiting for Nextcloud: wait for it to answer".into()));
        }
        Ok(())
    }

    /// Change the rights of the link `local` and its password (kept, taken off or a new one):
    /// one `Set` asked of the server, checked against its rules first. The link keeps its rights
    /// of before until the server answers; a new password is kept with it then, and it leaves
    /// the links it shared one with.
    pub(crate) fn cloud_set_rights(&mut self, local: u64, rights: LinkRights, password: PasswordChange) -> CmdResult {
        let l = self.cloud_link(local)?;
        let Some(shared) = l.shared.clone().filter(|_| matches!(l.state, LinkState::Ready | LinkState::Unverified)) else {
            return Err(CmdError::Disabled("this link isn't made: try it again first".into()));
        };
        if l.ask.is_some() {
            return Err(CmdError::Disabled("this link is being changed: wait for Nextcloud to answer".into()));
        }
        let config = self.cloud_account(&l.account)?;
        let protected = match &password {
            PasswordChange::Set(p) if p.0.is_empty() => return Err(CmdError::Params("a link's password can't be empty".into())),
            PasswordChange::Set(p) if p.0.len() > PASSWORD_MAX => {
                return Err(CmdError::Params(format!("a link's password is at most {PASSWORD_MAX} bytes")));
            }
            PasswordChange::Set(_) => true,
            PasswordChange::Keep => shared.protected,
            PasswordChange::Remove => false,
        };
        self.cloud_check_rights(&l.account, &rights, protected)?;
        if rights.edit && !l.writable {
            return Err(CmdError::Params(NOT_WRITABLE.into()));
        }
        self.cloud_room(1)?;
        let ask = self.fresh_id();
        let piece = self.compose.as_mut().and_then(|c| c.links.iter_mut().find(|x| x.local == local));
        let Some(piece) = piece else { return Err(CmdError::Params(format!("no link {local} in this message"))) };
        piece.ask = Some(ask);
        let asked = Asked::Set { account: l.account.clone(), rights: rights.clone(), password: password.clone() };
        self.cloud.asks.insert(ask, asked);
        self.push_job(Job::Cloud { job: cloud::Job::Set { ask, account: config, link: shared.at, rights, password } });
        Ok(json!({ "link": local }))
    }

    /// The link `local` becomes a copy: the file is fetched from the same place and attached as
    /// it comes, and the link taken off then; if the copy can't come, the piece stays a link.
    pub(crate) fn cloud_link_to_copy(&mut self, local: u64) -> CmdResult {
        let l = self.cloud_link(local)?;
        if l.path.is_empty() {
            return Err(CmdError::Disabled("this file isn't on Nextcloud yet".into()));
        }
        if l.size.is_some_and(|n| n > COPY_MAX) {
            return Err(CmdError::Disabled("this file is bigger than a message carries (25 MB): it stays a link".into()));
        }
        let config = self.cloud_account(&l.account)?;
        self.cloud_room(1)?;
        let Some(c) = self.compose.as_ref() else { return Err(CmdError::Disabled("no message is being written".into())) };
        let compose = c.id;
        if self.cloud.asks.values().any(|a| matches!(a, Asked::Fetch { link: Some(x), compose: m, .. } if *x == local && *m == compose)) {
            return Err(CmdError::Disabled("this link is becoming a copy: wait for Nextcloud to answer".into()));
        }
        let ask = self.fresh_id();
        self.cloud.asks.insert(ask, Asked::Fetch { account: l.account.clone(), compose, path: l.path.clone(), link: Some(local) });
        self.cloud_transfer(&l.account, ask, cloud::Job::Fetch { ask, account: config, path: l.path });
        Ok(json!({ "copy": l.name }))
    }

    /// The attachment `index`, a copy of a file of Nextcloud, becomes a link to that file, with
    /// the server's default rights (and a password drawn when the server requires or proposes one).
    pub(crate) fn cloud_copy_to_link(&mut self, index: usize) -> CmdResult {
        let c = self.compose.as_ref().ok_or_else(|| CmdError::Disabled("no message is being written".into()))?;
        let a = c.attachments.get(index).ok_or_else(|| CmdError::Params(format!("no attachment {index}")))?;
        let from = c.from_cloud.iter().rposition(|(name, _, _)| *name == a.name);
        let Some((_, account, path)) = from.and_then(|at| c.from_cloud.get(at)).cloned() else {
            return Err(CmdError::Params("this attachment didn't come from Nextcloud".into()));
        };
        let password = self.cloud_drawn_password(&account, true)?;
        let made = self.cloud_attach(&account, &[path], true, None, password)?;
        if let Some(c) = self.compose.as_mut()
            && index < c.attachments.len()
        {
            let a = c.attachments.remove(index);
            if let Some(at) = c.from_cloud.iter().rposition(|(name, _, _)| *name == a.name) {
                c.from_cloud.remove(at);
            }
        }
        Ok(made)
    }

    /// A password drawn for a link of `account` when its server requires one, or, for a link
    /// made without the rights window (`unasked`), when its server proposes one: what the window
    /// would have ticked. The user is reminded of it as the message goes.
    fn cloud_drawn_password(&self, account: &str, unasked: bool) -> Result<Option<Secret>, CmdError> {
        if !self.cloud_policy(account).is_some_and(|p| p.password_enforced || (unasked && p.password_asked)) {
            return Ok(None);
        }
        let drawn = super::cloud::new_link_password().ok_or_else(|| CmdError::Failed("no password could be drawn for the link: give one".into()))?;
        Ok(Some(Secret::from(drawn)))
    }

    /// Try the link `local` again: one not read on the server is read again; a failed one is
    /// put up again (when that failed) or made anew, with the rights last asked, the old link
    /// taken off first when there is one.
    pub(crate) fn cloud_retry(&mut self, local: u64) -> CmdResult {
        let l = self.cloud_link(local)?;
        if l.ask.is_some() {
            return Err(CmdError::Disabled("this link is waiting for Nextcloud".into()));
        }
        let config = self.cloud_account(&l.account)?;
        self.cloud_room(1)?;
        let ask = self.fresh_id();
        let job = match (&l.state, &l.shared, &l.upload) {
            (LinkState::Unverified, Some(shared), _) => {
                self.cloud.asks.insert(ask, Asked::Link { account: l.account.clone() });
                cloud::Job::Check { ask, account: config, link: shared.at.clone() }
            }
            (LinkState::Failed(_), None, Some(file)) if l.path.is_empty() => {
                let folder = self.cloud_upload_folder(&l.account);
                self.cloud.asks.insert(ask, Asked::Upload { account: l.account.clone(), folder: folder.clone() });
                cloud::Job::Upload { ask, account: config, file: file.clone(), folder }
            }
            (LinkState::Failed(_), shared, _) if !l.path.is_empty() => {
                let rights = l.asked.clone().unwrap_or_else(|| self.cloud_default_rights(&l.account));
                let password = match l.password.clone() {
                    Some(p) => Some(p),
                    None => self.cloud_drawn_password(&l.account, l.asked.is_none())?,
                };
                self.cloud_check_rights(&l.account, &rights, password.is_some())?;
                if let Some(shared) = shared {
                    self.cloud_unshare(&l.account, shared.at.clone());
                }
                self.cloud.asks.insert(ask, Asked::Link { account: l.account.clone() });
                let label = label_of(self.compose.as_ref().map_or("", |c| c.subject.trim()), &l.name);
                cloud::Job::Share { ask, account: config, path: l.path.clone(), label, rights, password }
            }
            _ => return Err(CmdError::Disabled("this link has nothing to try again".into())),
        };
        let password = match &job {
            cloud::Job::Share { password, .. } => password.clone(),
            _ => l.password.clone(),
        };
        if let Some(piece) = self.compose.as_mut().and_then(|c| c.links.iter_mut().find(|x| x.local == local)) {
            piece.ask = Some(ask);
            piece.password = password;
            if !matches!(job, cloud::Job::Check { .. }) {
                piece.shared = None;
                piece.state = LinkState::Making;
            }
        }
        if job.is_transfer() {
            self.cloud_transfer(&l.account, ask, job);
        } else {
            self.push_job(Job::Cloud { job });
        }
        Ok(json!({ "link": local }))
    }

    /// The folder of `account`'s Nextcloud big files are put up in: the one kept, else the
    /// words' (in the interface's language).
    fn cloud_upload_folder(&self, account: &str) -> String {
        let kept = self.prefs.cloud_upload_folders.get(account).filter(|f| valid_cloud_path(f, false)).cloned();
        let words = || Some(format!("/{}", one_line(&self.cloud.words.folder).trim())).filter(|f| valid_cloud_path(f, false));
        kept.or_else(words).unwrap_or_else(|| format!("/{}", mime::LinkWords::default().folder))
    }

    /// Put the file `path` of the computer, too big to go with the message, up on the Nextcloud
    /// of the message's account (or the first signed in), then link it: a piece made at once,
    /// its link asked once the file is up.
    pub(crate) fn cloud_upload_and_link(&mut self, path: &str) -> CmdResult {
        let c = self.compose.as_ref().ok_or_else(|| CmdError::Disabled("no message is being written".into()))?;
        let (from, links) = (c.account.clone(), c.links.len());
        let account = self
            .cloud_accounts(&from)
            .into_iter()
            .next()
            .ok_or_else(|| CmdError::Disabled("no account is signed in to a Nextcloud server".into()))?;
        let config = self.cloud_account(&account)?;
        if !self.cloud_policy(&account).is_some_and(|p| p.allowed) {
            return Err(CmdError::Disabled("this Nextcloud server doesn't allow public links".into()));
        }
        if links >= MAX_LINKS {
            return Err(CmdError::Disabled(format!("a message holds at most {MAX_LINKS} links")));
        }
        if path.is_empty() || path.len() > PATH_MAX || path.chars().any(char::is_control) {
            return Err(CmdError::Params("`path` is a file of this computer".into()));
        }
        let name = std::path::Path::new(path).file_name().map(|n| one_line(&n.to_string_lossy())).unwrap_or_default();
        let name: String = name.chars().take(255).collect();
        if name.trim().is_empty() {
            return Err(CmdError::Params("`path` is a file of this computer".into()));
        }
        let size = crate::cmd::plain_file_size(path)?;
        if size > FILE_MAX_UPLOAD {
            return Err(CmdError::Params(format!("{name} is bigger than Quatrelle puts on Nextcloud (100 MB)")));
        }
        self.cloud_room(1)?;
        let rights = self.cloud_default_rights(&account);
        let password = self.cloud_drawn_password(&account, true)?;
        self.cloud_check_rights(&account, &rights, password.is_some())?;
        let folder = self.cloud_upload_folder(&account);
        let (local, ask, group) = (self.fresh_id(), self.fresh_id(), self.fresh_id());
        let piece = LinkAttachment {
            local,
            account: account.clone(),
            path: String::new(),
            name,
            size: Some(size),
            writable: true,
            shared: None,
            state: LinkState::Making,
            saved: false,
            group,
            password,
            ask: Some(ask),
            upload: Some(path.to_string()),
            asked: Some(rights),
        };
        let Some(c) = self.compose.as_mut() else { return Err(CmdError::Disabled("no message is being written".into())) };
        c.links.push(piece);
        self.cloud.asks.insert(ask, Asked::Upload { account: account.clone(), folder: folder.clone() });
        self.cloud_transfer(&account, ask, cloud::Job::Upload { ask, account: config, file: path.to_string(), folder });
        Ok(json!({ "link": local }))
    }

    /// The file of the piece `ask` put up in `folder` (`at` on the server): the folder kept for
    /// the account, and the link asked; or the piece failed.
    pub(super) fn cloud_uploaded(&mut self, ask: u64, account: &str, folder: &str, result: Result<String, NextcloudError>) {
        let all = self.compose.iter().chain(self.composes.iter()).chain(self.set_aside.iter());
        let subject = all.filter(|c| c.links.iter().any(|l| l.ask == Some(ask))).map(|c| c.subject.trim().to_string()).next();
        // The window went while the file went up: it stays in the user's files, unlinked.
        let Some(subject) = subject else { return };
        let config = self.cloud_account(account);
        let next = self.fresh_id();
        let Some(l) = self.cloud_piece(ask) else { return };
        l.ask = None;
        let at = match (result, config) {
            (Ok(at), Ok(config)) if valid_cloud_path(&at, false) && at.starts_with(&format!("{folder}/")) => (at, config),
            (Ok(_), Ok(_)) => {
                l.state = LinkState::Failed("The server put the file where Quatrelle can't link it".into());
                return;
            }
            (Err(e), _) => {
                l.state = LinkState::Failed(super::cloud::said(&e));
                return;
            }
            (Ok(_), Err(e)) => {
                l.state = LinkState::Failed(e.to_string());
                return;
            }
        };
        let (at, config) = at;
        let name: String = one_line(at.rsplit('/').next().unwrap_or_default()).chars().take(255).collect();
        l.path = at.clone();
        l.name = name.clone();
        l.upload = None;
        l.ask = Some(next);
        let rights = l.asked.clone().unwrap_or_default();
        let password = l.password.clone();
        self.prefs.cloud_upload_folders.insert(account.to_string(), folder.to_string());
        self.cloud.asks.insert(next, Asked::Link { account: account.to_string() });
        let label = label_of(&subject, &name);
        self.push_job(Job::Cloud { job: cloud::Job::Share { ask: next, account: config, path: at, label, rights, password } });
    }

    /// The folder of `account`'s Nextcloud last browsed, where the window opens: `/` when none
    /// was kept, or what the settings hold isn't a folder's path.
    pub fn cloud_folder(&self, account: &str) -> String {
        self.prefs.cloud_folders.get(account).filter(|f| valid_cloud_path(f, true)).cloned().unwrap_or_else(|| "/".into())
    }

    /// Keep `path` as the folder of `account`'s Nextcloud last browsed.
    pub(crate) fn cloud_remember_folder(&mut self, account: &str, path: &str) -> CmdResult {
        if self.account(account).is_none() {
            return Err(CmdError::Params(format!("no account `{account}`")));
        }
        if !valid_cloud_path(path, true) {
            return Err(CmdError::Params("`path` is a folder's path from the root (`/` or `/Folder`)".into()));
        }
        self.prefs.cloud_folders.insert(account.to_string(), path.to_string());
        Ok(json!({ "account": account, "path": path }))
    }
}

/// The most password reminders kept: past it, the oldest go.
const REMINDERS_MAX: usize = 64;

/// Whether the link `l` goes with the message as it is: made (or taken from a draft), not failed.
fn carried(l: &LinkAttachment) -> bool {
    l.shared.is_some() && matches!(l.state, LinkState::Ready | LinkState::Unverified)
}

/// The origin of a Nextcloud server's address, `https://host[:port]` without its path: how a
/// draft's copy names the server of a link ([`mime::LinkHeader::origin`]).
fn origin_of(base: &str) -> Option<String> {
    let base = quatrelle_model::valid_nextcloud_base(base)?;
    let host = base.strip_prefix("https://")?.split('/').next().filter(|h| !h.is_empty())?;
    Some(format!("https://{host}"))
}

impl Session {
    /// The address of `account`'s Nextcloud, as configured ([`quatrelle_model::valid_nextcloud_base`]).
    fn nextcloud_base(&self, account: &str) -> Option<String> {
        self.account(account)?.config.nextcloud.as_deref().and_then(quatrelle_model::valid_nextcloud_base)
    }

    /// The links of `c` a copy of it in Drafts keeps, by their number: those made (or taken from
    /// a draft) and not failed, whose account still has its Nextcloud configured. Never a
    /// password.
    fn carried_links(&self, c: &Compose) -> Vec<(u64, mime::LinkHeader)> {
        let header = |l: &LinkAttachment| {
            let shared = l.shared.as_ref()?;
            let origin = origin_of(&self.nextcloud_base(&l.account)?)?;
            let (id, token, path) = (shared.at.id, shared.at.token.clone(), shared.at.path.clone());
            Some((l.local, mime::LinkHeader { account: l.account.clone(), origin, id, token, path, name: l.name.clone(), size: l.size }))
        };
        c.links.iter().filter(|l| carried(l)).filter_map(header).take(mime::MAX_LINK_HEADERS).collect()
    }

    /// The headers a copy of `c` in Drafts carries, one per link ([`Session::carried_links`]).
    pub(crate) fn link_headers_of(&self, c: &Compose) -> Vec<mime::LinkHeader> {
        self.carried_links(c).into_iter().map(|(_, h)| h).collect()
    }

    /// The numbers of the links a copy of `c` in Drafts carries ([`Session::carried_links`]).
    pub(crate) fn saved_link_locals(&self, c: &Compose) -> Vec<u64> {
        self.carried_links(c).into_iter().map(|(local, _)| local).collect()
    }

    /// The links `locals` of the message `id` went into a copy in Drafts: closed without saving,
    /// they stay on the server.
    pub(crate) fn links_saved(&mut self, id: u64, locals: &[u64]) {
        let Some(c) = self.compose_mut(id) else { return };
        for l in c.links.iter_mut().filter(|l| locals.contains(&l.local)) {
            l.saved = true;
        }
    }

    /// The links a saved message `raw` (a draft's copy) carries, as pieces: kept only when their
    /// server is the Nextcloud configured for one of the user's accounts (which becomes theirs),
    /// unverified until that server says what they are (asked at once when the account is signed
    /// in). The others are said, once. Their addresses are made again from that server's, never
    /// read from the copy; they come with no password.
    pub(crate) fn links_from_saved(&mut self, raw: &[u8]) -> Vec<LinkAttachment> {
        let (headers, mut refused) = mime::link_headers(raw);
        let mut out = Vec::new();
        for h in headers {
            let Some(account) = self.link_home(&h) else {
                refused = refused.saturating_add(1);
                continue;
            };
            let at = cloud::LinkId { id: h.id, token: h.token, path: h.path.clone() };
            let (local, group) = (self.fresh_id(), self.fresh_id());
            let ask = self.cloud_check_saved(&account, &at);
            out.push(LinkAttachment {
                local,
                account,
                path: h.path,
                name: h.name,
                size: h.size,
                writable: true,
                shared: Some(SharedLink { at, rights: LinkRights::default(), protected: false }),
                state: LinkState::Unverified,
                saved: true,
                group,
                password: None,
                ask,
                upload: None,
                asked: None,
            });
        }
        if refused > 0 {
            log::info!("cloud: {refused} link(s) of a draft refused");
            self.notice_with("A link of this draft couldn't be taken back", &[], true);
        }
        out
    }

    /// The account whose Nextcloud the link `h` of a draft is on: the one it names when that is
    /// so, else the first whose server is of its origin.
    fn link_home(&self, h: &mime::LinkHeader) -> Option<String> {
        let on = |id: &str| self.nextcloud_base(id).is_some_and(|base| quatrelle_model::same_origin(&base, &h.origin));
        if on(&h.account) {
            return Some(h.account.clone());
        }
        self.accounts.iter().map(|a| a.config.id.clone()).find(|id| on(id))
    }

    /// The link `at` of a draft read again on `account`'s Nextcloud, when it is signed in and
    /// there's room: the ask.
    fn cloud_check_saved(&mut self, account: &str, at: &cloud::LinkId) -> Option<u64> {
        let config = self.cloud_account(account).ok()?;
        self.cloud_room(1).ok()?;
        let ask = self.fresh_id();
        self.cloud.asks.insert(ask, Asked::Link { account: account.to_string() });
        self.push_job(Job::Cloud { job: cloud::Job::Check { ask, account: config, link: at.clone() } });
        Some(ask)
    }

    /// `text` and `html` (what `c`'s author wrote, before the original under a reply) with the
    /// block of its links that go ([`carried`]), in the words of the interface's language. A
    /// message with no HTML yet but an original kept as HTML gets its HTML here, as
    /// [`Compose::with_quote`] would write it, for the block to be in it.
    pub(crate) fn with_links_block(&self, c: &Compose, text: String, html: Option<String>) -> (String, Option<String>) {
        let block: Vec<mime::BlockLink> = c
            .links
            .iter()
            .filter(|l| carried(l))
            .filter_map(|l| {
                let shared = l.shared.as_ref()?;
                let url = cloud::public_link(&self.nextcloud_base(&l.account)?, &shared.at.token);
                let rights = &shared.rights;
                Some(mime::BlockLink {
                    name: l.name.clone(),
                    size: l.size,
                    url,
                    editable: rights.edit,
                    expires: rights.expires.clone(),
                    protected: shared.protected,
                })
            })
            .collect();
        if block.is_empty() {
            return (text, html);
        }
        let html = match html {
            None if c.quote.is_some() && !c.plain => {
                let mut styles = c.styles.clone();
                styles.fit(&c.body);
                Some(mime::rich::to_html_in(&c.body, &styles, c.size))
            }
            html => html,
        };
        mime::insert_links(&text, html.as_deref(), &mime::links_block(&block, &self.cloud.words))
    }

    /// What to look at about `c`'s links before it goes: those that failed (left out of it), and
    /// those not read on their server again.
    pub(crate) fn link_checks(c: &Compose) -> Vec<SendCheck> {
        let mut found = Vec::new();
        let names: Vec<String> = c.links.iter().filter(|l| matches!(l.state, LinkState::Failed(_))).map(|l| l.name.clone()).collect();
        if !names.is_empty() {
            found.push(SendCheck::LinksFailed { names });
        }
        let count = c.links.iter().filter(|l| l.state == LinkState::Unverified).count();
        if count > 0 {
            found.push(SendCheck::LinksUnverified { count });
        }
        found
    }

    /// `c` went: the password of each group of its links sent with one, to remind the user to
    /// send it apart (the files' names together).
    pub(crate) fn remind_link_passwords(&mut self, c: &Compose) {
        let mut groups: Vec<(u64, PasswordReminder)> = Vec::new();
        for l in c.links.iter().filter(|l| carried(l)) {
            let Some(password) = &l.password else { continue };
            match groups.iter_mut().find(|(g, r)| *g == l.group && r.password == *password) {
                Some((_, r)) => r.names.push(l.name.clone()),
                None => groups.push((l.group, PasswordReminder { names: vec![l.name.clone()], password: password.clone() })),
            }
        }
        self.cloud.reminders.extend(groups.into_iter().map(|(_, r)| r));
        let over = self.cloud.reminders.len().saturating_sub(REMINDERS_MAX);
        self.cloud.reminders.drain(..over);
    }
}

/// A link's label: the message's subject, the file's name when it has none.
fn label_of(subject: &str, name: &str) -> String {
    if subject.is_empty() { name.to_string() } else { one_line(subject).chars().take(LABEL_MAX).collect() }
}

/// The most copies a message remembers came from Nextcloud.
const FROM_CLOUD_MAX: usize = 64;

/// `text` on one line.
fn one_line(text: &str) -> String {
    quatrelle_model::pim::teams::one_line(text)
}
