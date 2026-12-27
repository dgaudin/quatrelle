// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A folder's permissions on its server, for one of the account's own folders (any of an Exchange
//! mailbox's; a Microsoft 365 account's calendars; a CalDAV or CardDAV server's calendars, task
//! lists and address books, [`finding`]): read
//! each time the window opens, never kept; written as a whole only with `confirm`, after the
//! summary of what changes (`folder.setPermissions` without it writes nothing and gives the
//! summary); then read again, and what the server didn't do as asked said ([`PermissionGap`]).
//!
//! What's written is the set read, with the user's changes alone: an entry not touched goes back
//! as it came, Default and Anonymous are never changed by being left out, nobody can be added but
//! by an address, and a set that can't go back whole (cut, someone twice, someone with nothing to
//! name them by, a right read as a value Quatrelle doesn't know) isn't written. Sharing a calendar
//! or contacts is the same write for one person, and a notice opened as a draft for them once the
//! server says they have what was given: nothing is sent.

mod finding;
pub use finding::AlsoShared;

use std::sync::atomic::{AtomicU64, Ordering};

use quatrelle_model::job::{
    Level, MAX_PERMISSIONS, PERMISSION_NAME_CHARS, PERMISSIONS_CHANGED, PUBLIC_LINK_APPEARED, Permission, PermissionFolder, PermissionGap,
    PermissionSet, Rights, Sharees, Who, everyone_widened, permission_changes, permission_gaps,
};

use super::*;

/// Numbers the readings, so a late answer to an earlier window is told from the current one's.
static ASKED: AtomicU64 = AtomicU64::new(1);

/// The longest subject and text of a share's notice.
const NOTICE_SUBJECT: usize = 255;
const NOTICE_BODY: usize = 10_000;

/// Why a folder's permissions can't be read here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermissionsRefusal {
    NoAccount,
    /// Not an Exchange account (IMAP, JMAP, POP, a local one).
    NotExchange,
    /// A calendar, contacts or tasks on no server that shares them: an account of mail alone, or
    /// JMAP's.
    NoServer,
    /// On a CalDAV or CardDAV server known not to share (Google's), or that has said so.
    NoSharing,
    /// Microsoft 365 (Graph) shares calendars alone: its mail folders, contacts and tasks aren't.
    Graph,
    /// Not one of the account's own mailbox's folders: a shared mailbox's, a public folder, the
    /// online archive's, a colleague's calendar, one subscribed to by its link.
    NotOwn,
    /// Kept on this computer only.
    Local,
    NoFolder,
    /// Working offline, or the account isn't connected: the server has to be asked.
    Offline,
}

impl PermissionsRefusal {
    /// Why, in Quatrelle's words (a key of the interface's catalogs).
    pub fn reason(self) -> &'static str {
        match self {
            PermissionsRefusal::NoAccount => "no such account",
            PermissionsRefusal::NotExchange => "only an Exchange server keeps permissions on folders",
            PermissionsRefusal::NoServer => "only one kept on an Exchange, Microsoft 365, CalDAV or CardDAV server can be shared",
            PermissionsRefusal::NoSharing => quatrelle_model::job::NO_SHARING,
            PermissionsRefusal::Graph => "Microsoft 365 lets another program share calendars only: share this one in Outlook",
            PermissionsRefusal::NotOwn => "only the folders of the account's own mailbox: not someone else's, a public folder or the online archive",
            PermissionsRefusal::Local => "this one is kept on this computer only: nobody else sees it",
            PermissionsRefusal::NoFolder => "no such folder",
            PermissionsRefusal::Offline => "connect first: the server keeps these permissions",
        }
    }
}

/// A share waiting for the server to say the person has what was given: then the notice is
/// opened as a draft to them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShareNotice {
    pub who: Who,
    pub level: Level,
    pub subject: String,
    pub body: String,
}

/// The window on a folder's permissions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PermissionsView {
    pub account: String,
    pub folder: PermissionFolder,
    /// The folder's name, as the account lists it.
    pub name: String,
    pub ask: u64,
    /// What the server listed last; `None` while reading, or when what it has isn't known (a
    /// write whose read back failed).
    pub read: Option<PermissionSet>,
    pub loading: bool,
    pub writing: bool,
    pub error: Option<String>,
    /// The set last written, and where what came back isn't it (empty: as asked).
    pub asked: Option<Vec<Permission>>,
    pub gaps: Option<Vec<PermissionGap>>,
    /// Counts the server's answers: the window takes its set again at each.
    pub revision: u64,
    pub share: Option<ShareNotice>,
    /// The notice opened for a share (its compose id), once the server confirmed it.
    pub notice_opened: Option<u64>,
    /// The server confirmed the last share.
    pub shared: bool,
    /// Whom the server's own search found, for a server that shares with its people alone
    /// (Nextcloud); `finding` while it's asked.
    pub found: Option<Sharees>,
    pub finding: bool,
    /// Everyone its searches found since the window opened, each as named last: any of them can be
    /// added, not only those of the last search.
    pub known: Vec<Who>,
}

/// The levels a share of a folder shared as `read` offers, from the least: availability,
/// availability with subject and place, everything, editing (contacts: reading or editing), those
/// of them its server knows.
pub fn share_levels(read: &PermissionSet, calendar: bool) -> Vec<Level> {
    let all: &[Level] = if calendar {
        &[Level::FreeBusyTimeOnly, Level::FreeBusyTimeAndSubjectAndLocation, Level::Reviewer, Level::Editor]
    } else {
        &[Level::Reviewer, Level::Editor]
    };
    all.iter().copied().filter(|l| read.terms.as_ref().is_none_or(|t| t.levels.contains(l))).collect()
}

/// A single address, lowercased; `None` for anything else.
pub(super) fn one_address(text: &str) -> Option<String> {
    let email = text.trim().to_ascii_lowercase();
    let ok = quatrelle_model::addr::parse_list(&email).is_ok_and(|l| l.len() == 1 && l.first().is_some_and(|a| a.email.eq_ignore_ascii_case(&email)));
    (ok && !email.contains(['/', '\\'])).then_some(email)
}

/// An entry as a command gives it: whom (`{"kind": "user", "address"}`, `default`, `anonymous`,
/// or someone read, by any of their ids), and a named level or the rights right by right.
fn entry_of(v: &serde_json::Value, calendar: bool) -> Result<Permission, CmdError> {
    let who: Who = serde_json::from_value(v.get("who").cloned().unwrap_or_default()).map_err(|_| CmdError::Params("an entry names nobody".into()))?;
    let rights = match (v.get("rights"), v.get("level").and_then(|l| l.as_str())) {
        (Some(r), _) if !r.is_null() => {
            serde_json::from_value::<Rights>(r.clone()).map_err(|_| CmdError::Params("rights that aren't rights".into()))?
        }
        (_, Some(name)) => {
            let level = Level::from_name(name).ok_or_else(|| CmdError::Params(format!("not a level: {name}")))?;
            if !Level::named(calendar).contains(&level) {
                return Err(CmdError::Params(format!("not a level of this folder: {name}")));
            }
            level.rights().unwrap_or_default()
        }
        _ => return Err(CmdError::Params("an entry needs a level or its rights".into())),
    };
    if !calendar && rights.read.calendar_only() {
        return Err(CmdError::Params("only a calendar is read by its availability".into()));
    }
    Ok(Permission { who, rights, said: None, unreadable: false })
}

impl Session {
    /// The folder `kind` and `id` name: a mail folder by its path, a calendar, address book or
    /// task list by its id (a task list's empty for the account's Tasks).
    pub fn permission_folder(kind: &str, id: &str) -> Result<PermissionFolder, CmdError> {
        Ok(match kind {
            "mail" => PermissionFolder::Mail { path: id.to_string() },
            "calendar" => PermissionFolder::Calendar { id: id.to_string() },
            "contacts" => PermissionFolder::Contacts { id: id.to_string() },
            "tasks" => PermissionFolder::Tasks { id: id.to_string() },
            other => return Err(CmdError::Params(format!("not a kind of folder: {other}"))),
        })
    }

    /// Why `folder`'s permissions can't be read for `account`, or `None` when they can: one of
    /// the account's own mailbox's folders, on an Exchange server, connected.
    pub fn permissions_refused(&self, account: &str, folder: &PermissionFolder) -> Option<PermissionsRefusal> {
        let Some(a) = self.account(account) else { return Some(PermissionsRefusal::NoAccount) };
        let p = self.pim.get(account);
        let graph = a.config.graph.is_some();
        if a.is_local() || (a.config.ews.is_none() && !graph && !finding::on_dav(folder)) {
            let mail = matches!(folder, PermissionFolder::Mail { .. });
            return Some(if mail { PermissionsRefusal::NotExchange } else { PermissionsRefusal::NoServer });
        }
        if graph && !folder.is_calendar() {
            return Some(PermissionsRefusal::Graph);
        }
        let own = match folder {
            _ if a.config.ews.is_none() && !graph => match finding::dav_collection(p, folder) {
                None => return Some(PermissionsRefusal::NoFolder),
                Some(own) => own,
            },
            PermissionFolder::Calendar { id } if graph => match p.and_then(|p| p.calendars.iter().find(|c| c.id == *id)) {
                None => return Some(PermissionsRefusal::NoFolder),
                Some(_) if id == quatrelle_model::pim::LOCAL => return Some(PermissionsRefusal::Local),
                Some(c) => {
                    !c.not_own
                        && !c.read_only
                        && quatrelle_model::pim::shared_calendar_owner(id).is_none()
                        && !quatrelle_model::pim::is_web_calendar(id)
                }
            },
            PermissionFolder::Mail { path } => match a.folders.iter().find(|f| f.path == *path) {
                None => return Some(PermissionsRefusal::NoFolder),
                Some(f) => f.mailbox.is_none() && !f.archive && !quatrelle_model::is_public_folder(&f.path) && f.selectable,
            },
            PermissionFolder::Calendar { id } => match p.and_then(|p| p.calendars.iter().find(|c| c.id == *id)) {
                None => return Some(PermissionsRefusal::NoFolder),
                Some(_) if id == quatrelle_model::pim::LOCAL => return Some(PermissionsRefusal::Local),
                Some(c) => !c.not_own && (id == "ews:calendar" || id.strip_prefix("ews:folder:").is_some_and(|x| !x.is_empty())),
            },
            PermissionFolder::Contacts { id } => match p.and_then(|p| p.books.iter().find(|b| b.id == *id)) {
                None => return Some(PermissionsRefusal::NoFolder),
                Some(_) if id == quatrelle_model::pim::LOCAL || quatrelle_model::pim::is_local_book(id) => return Some(PermissionsRefusal::Local),
                Some(b) => !b.read_only && (id == "ews:contacts" || id.strip_prefix("ews:book:").is_some_and(|x| !x.is_empty())),
            },
            PermissionFolder::Tasks { id } if id.is_empty() => true,
            PermissionFolder::Tasks { id } => match p.and_then(|p| p.task_lists.iter().find(|l| l.id == *id)) {
                None => return Some(PermissionsRefusal::NoFolder),
                Some(_) if quatrelle_model::pim::is_local_task_list(id) => return Some(PermissionsRefusal::Local),
                Some(_) => id.strip_prefix("ews:tasks:").is_some_and(|x| !x.is_empty()),
            },
        };
        if !own {
            return Some(PermissionsRefusal::NotOwn);
        }
        if a.config.ews.is_none() && !graph && self.shares_nothing(account, folder) {
            return Some(PermissionsRefusal::NoSharing);
        }
        if self.prefs.work_offline || !a.status.is_online() {
            return Some(PermissionsRefusal::Offline);
        }
        None
    }

    /// The name `folder` has in `account`.
    fn permission_folder_name(&self, account: &str, folder: &PermissionFolder) -> String {
        let p = self.pim.get(account);
        let name = match folder {
            PermissionFolder::Mail { path } => self
                .account(account)
                .and_then(|a| a.folders.iter().find(|f| f.path == *path))
                .map(|f| f.name.clone().unwrap_or_else(|| quatrelle_model::utf7::decode(f.path.rsplit(['/', '.']).next().unwrap_or(&f.path)))),
            PermissionFolder::Calendar { id } => p.and_then(|p| p.calendars.iter().find(|c| c.id == *id)).map(|c| c.name.clone()),
            PermissionFolder::Contacts { id } => p.and_then(|p| p.books.iter().find(|b| b.id == *id)).map(|b| b.name.clone()),
            PermissionFolder::Tasks { id } if id.is_empty() => Some("Tasks".into()),
            PermissionFolder::Tasks { id } => p.and_then(|p| p.task_lists.iter().find(|l| l.id == *id)).map(|l| l.name.clone()),
        };
        name.unwrap_or_default()
    }

    /// Open the window on `folder`'s permissions and ask the server for them.
    pub fn folder_permissions(&mut self, account: &str, folder: PermissionFolder) -> CmdResult {
        if let Some(why) = self.permissions_refused(account, &folder) {
            return Err(CmdError::Disabled(why.reason().into()));
        }
        let ask = ASKED.fetch_add(1, Ordering::Relaxed);
        let name = self.permission_folder_name(account, &folder);
        self.permissions = Some(PermissionsView {
            account: account.to_string(),
            folder: folder.clone(),
            name: name.clone(),
            ask,
            read: None,
            loading: true,
            writing: false,
            error: None,
            asked: None,
            gaps: None,
            revision: 0,
            share: None,
            notice_opened: None,
            shared: false,
            found: None,
            finding: false,
            known: Vec::new(),
        });
        self.jobs.push(Job::FolderPermissions { account: account.to_string(), ask, folder: folder.clone(), set: None, seen: None });
        Ok(serde_json::json!({"account": account, "kind": folder.kind(), "name": name}))
    }

    /// Read the folder's permissions again (after a failure, or to see what changed meanwhile).
    pub fn reread_permissions(&mut self) -> CmdResult {
        let v = self.permissions.as_mut().ok_or_else(|| CmdError::Disabled("the permissions aren't open".into()))?;
        if v.loading || v.writing {
            return Ok(serde_json::json!({"asked": false}));
        }
        v.loading = true;
        v.error = None;
        let (account, ask, folder) = (v.account.clone(), v.ask, v.folder.clone());
        self.jobs.push(Job::FolderPermissions { account, ask, folder, set: None, seen: None });
        Ok(serde_json::json!({"asked": true}))
    }

    pub fn close_permissions(&mut self) -> CmdResult {
        self.permissions = None;
        Ok(serde_json::json!({}))
    }

    /// The set to write in place of what was read, from `wanted` as a command gives it, checked:
    /// the people read keep their ids, those added are addresses, Default and Anonymous left out
    /// go back as read, and nothing that can't go back whole.
    fn permissions_to_write(&self, wanted: Vec<Permission>) -> Result<(PermissionsView, PermissionSet, Vec<Permission>), CmdError> {
        let v = self.permissions.clone().ok_or_else(|| CmdError::Disabled("open the folder's permissions first".into()))?;
        if v.loading || v.writing {
            return Err(CmdError::Disabled("wait for the server's answer".into()));
        }
        let read = v.read.clone().ok_or_else(|| CmdError::Disabled("the server's permissions aren't known: read them again".into()))?;
        if let Some(why) = read.unwritable() {
            return Err(CmdError::Disabled(why.into()));
        }
        if wanted.len() > MAX_PERMISSIONS {
            return Err(CmdError::Params(format!("at most {MAX_PERMISSIONS} people")));
        }
        let own = self.account(&v.account).map(|a| a.config.email.to_ascii_lowercase()).unwrap_or_default();
        let mut out: Vec<Permission> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for mut w in wanted {
            // Exchange has no such thing; elsewhere someone's level is checked against the server's.
            if read.terms.is_none() && !w.rights.role.is_plain() {
                return Err(CmdError::Params("a delegate is made in Outlook".into()));
            }
            match read.get(&w.who) {
                Some(r) => {
                    // Written one by one, someone left as they are isn't sent at all.
                    if r.unreadable && r.rights == w.rights && read.terms.is_none() {
                        return Err(CmdError::Disabled(format!(
                            "{} has rights the server gave oddly: choose their level again first",
                            r.who.shown()
                        )));
                    }
                    w.who = r.who.clone();
                    if read.terms.is_some() && r.rights != w.rights && !read.levels_for(&r.who).contains(&w.level(read.calendar)) {
                        return Err(CmdError::Params(format!("the server doesn't give {} that level", r.who.shown())));
                    }
                }
                None if read.terms.is_some() => w = self.sharee(&v, &read, w, &own)?,
                None => {
                    let Who::User { address, name, sid } = &w.who else {
                        return Err(CmdError::Params("only a person can be added, by their address".into()));
                    };
                    let address = one_address(address).ok_or_else(|| CmdError::Params(format!("not an email address: {address}")))?;
                    if !sid.is_empty() {
                        return Err(CmdError::Params("someone is added by their address".into()));
                    }
                    if address == own {
                        return Err(CmdError::Params("that's this account itself: it has every right".into()));
                    }
                    let name: String = name.chars().filter(|c| !c.is_control()).take(PERMISSION_NAME_CHARS).collect();
                    w.who = Who::User { address, name: name.trim().to_string(), sid: String::new() };
                }
            }
            if !seen.insert(w.who.key()) {
                return Err(CmdError::Params(format!("{} is there twice", w.who.shown())));
            }
            w.said = None;
            w.unreadable = false;
            out.push(w);
        }
        // Default and Anonymous are always there: one left out goes back as it was, unless it was
        // read oddly (it would go back as the least of its rights, unseen).
        for r in read.entries.iter().filter(|r| !read.removable(&r.who)) {
            if seen.insert(r.who.key()) {
                if !r.who.is_everyone() {
                    return Err(CmdError::Disabled(format!("the server doesn't let {} be taken off", r.who.shown())));
                }
                if r.unreadable && read.terms.is_none() {
                    return Err(CmdError::Disabled(format!("{} has rights the server gave oddly: choose their level again first", r.who.shown())));
                }
                out.push(r.clone());
            }
        }
        Ok((v, read, out))
    }

    /// Write `wanted` as the folder's permissions: without `confirm`, only the summary of what
    /// would change (nothing is written); with it, written, then read again.
    pub fn set_folder_permissions(&mut self, wanted: Vec<Permission>, confirm: bool) -> CmdResult {
        self.write_permissions(wanted, confirm, None)
    }

    fn write_permissions(&mut self, wanted: Vec<Permission>, confirm: bool, share: Option<ShareNotice>) -> CmdResult {
        let (v, read, set) = self.permissions_to_write(wanted)?;
        let changes = permission_changes(&read, &set);
        let widened = everyone_widened(read.calendar, &set);
        let also = self.also_shared(&v.account, &v.folder).map(|a| a.said());
        if changes.is_empty() {
            // Already as asked: a share's notice can go at once (the server said so last).
            if confirm && let Some(share) = share {
                let id = self.open_share_notice(&v.account, &share)?;
                if let Some(view) = self.permissions.as_mut() {
                    view.notice_opened = id;
                    view.shared = true;
                }
                return Ok(serde_json::json!({"changes": [], "notice": id}));
            }
            return Ok(serde_json::json!({"changes": [], "nothing": true}));
        }
        if !confirm {
            return Ok(
                serde_json::json!({"changes": changes, "widened": widened, "public": read.is_public(), "alsoShared": also, "confirm": "nothing is written until this is run again with confirm: true"}),
            );
        }
        log::info!("{}: {} folder permissions written ({} changes)", v.account, v.folder.kind(), changes.len());
        if let Some(view) = self.permissions.as_mut() {
            view.writing = true;
            view.error = None;
            view.gaps = None;
            view.asked = Some(set.clone());
            view.share = share;
            view.notice_opened = None;
            view.shared = false;
        }
        // The set the summary was made on goes with it: the server is held to it just before
        // the write, and someone given rights since isn't taken off unseen.
        self.jobs.push(Job::FolderPermissions { account: v.account.clone(), ask: v.ask, folder: v.folder.clone(), set: Some(set), seen: Some(read) });
        Ok(serde_json::json!({"writing": true, "changes": changes, "widened": widened, "alsoShared": also}))
    }

    /// Share the folder open in the window with `email` at `level` (a calendar: availability,
    /// with subject and place, everything, or editing; contacts: reading or editing): the same
    /// write for that person, and once the server has it a notice to them opened as a draft,
    /// `subject` and `body` its words. Nothing is sent.
    pub fn share_folder(&mut self, kind: &str, id: &str, email: &str, level: &str, notice: (&str, &str), confirm: bool) -> CmdResult {
        let v = self.permissions.clone().ok_or_else(|| CmdError::Disabled("open the folder's permissions first".into()))?;
        let calendar = match (&v.folder, kind) {
            (PermissionFolder::Calendar { id: x }, "calendar") if x == id => true,
            (PermissionFolder::Contacts { id: x }, "contacts") if x == id => false,
            _ => return Err(CmdError::Disabled("open this folder's permissions first".into())),
        };
        let level = Level::from_name(level).ok_or_else(|| CmdError::Params(format!("not a level: {level}")))?;
        let read = v.read.clone().ok_or_else(|| CmdError::Disabled("wait for the server's answer".into()))?;
        let offered = share_levels(&read, calendar);
        if !offered.contains(&level) {
            return Err(CmdError::Params(format!("a share gives one of: {}", offered.iter().map(|l| l.ews()).collect::<Vec<_>>().join(", "))));
        }
        let who = if read.terms.as_ref().is_some_and(|t| t.find) {
            finding::one_found(&v, &read, email)?
        } else {
            let email = one_address(email).ok_or_else(|| CmdError::Params(format!("not an email address: {email}")))?;
            Who::User { address: email, name: String::new(), sid: String::new() }
        };
        let mut wanted = read.entries.clone();
        let rights = level.rights().unwrap_or_default();
        match wanted.iter_mut().find(|p| p.who.key() == who.key()) {
            Some(p) => p.rights = rights,
            None => wanted.push(Permission { who: who.clone(), rights, said: None, unreadable: false }),
        }
        let subject: String = notice.0.chars().map(|c| if c.is_control() { ' ' } else { c }).take(NOTICE_SUBJECT).collect();
        let body: String = notice.1.chars().take(NOTICE_BODY).collect();
        let share = ShareNotice { who, level, subject: subject.trim().to_string(), body };
        self.write_permissions(wanted, confirm, Some(share))
    }

    /// The notice of a share, opened as a new message to the person from the folder's account:
    /// left for the user to read and send. Its compose id; none for someone the server gives no
    /// address for (a group, mostly), or without words to say.
    fn open_share_notice(&mut self, account: &str, share: &ShareNotice) -> Result<Option<u64>, CmdError> {
        let Some(to) = share.who.address().and_then(one_address) else { return Ok(None) };
        let c = self.new_compose(Some(account))?;
        c.to = to;
        c.subject = share.subject.clone();
        let signature = std::mem::take(&mut c.body);
        c.set_text(format!("{}{signature}", share.body));
        let (id, window) = (c.id, c.window);
        if !window {
            self.module = crate::Module::Mail;
        }
        Ok(Some(id))
    }

    /// The server's answer about a folder's permissions came in.
    pub(in crate::session) fn permissions_read(&mut self, account: &str, ask: u64, read: Option<PermissionSet>, wrote: bool, error: Option<String>) {
        let Some(folder) = self.permissions.as_ref().filter(|v| v.ask == ask && v.account == account).map(|v| v.folder.clone()) else { return };
        self.note_sharing(account, &folder, read.is_some(), error.as_deref());
        let Some(v) = self.permissions.as_mut() else { return };
        let after_write = v.writing;
        v.loading = false;
        v.writing = false;
        v.revision = v.revision.wrapping_add(1);
        v.error = error;
        // Nothing written: the permissions had changed since they were read. What the server has
        // now is shown, to be looked at and confirmed again; no gap, no share's notice.
        let changed = after_write && !wrote && v.error.as_deref().is_some_and(|e| [PERMISSIONS_CHANGED, PUBLIC_LINK_APPEARED].contains(&e));
        if changed {
            v.asked = None;
            v.share = None;
        }
        if let (true, Some(asked), Some(got), Some(before)) = (after_write, v.asked.as_ref(), read.as_ref(), v.read.as_ref()) {
            v.gaps = Some(permission_gaps(asked, before, got));
        }
        // Read again: what a write came to is no longer what's listed.
        if !after_write || changed {
            v.gaps = None;
            v.asked = None;
        }
        v.read = read;
        // A share's notice, only once the server lists the person as given.
        let share = v.share.take();
        let given = |v: &PermissionsView, s: &ShareNotice| {
            wrote && v.read.as_ref().and_then(|r| r.get(&s.who)).is_some_and(|p| Some(p.rights) == s.level.rights())
        };
        if let Some(s) = share.filter(|s| given(v, s)) {
            v.shared = true;
            let account = v.account.clone();
            match self.open_share_notice(&account, &s) {
                Ok(id) => {
                    if let Some(v) = self.permissions.as_mut() {
                        v.notice_opened = id;
                    }
                }
                Err(e) => {
                    if let Some(v) = self.permissions.as_mut() {
                        v.error = Some(e.to_string());
                    }
                }
            }
        }
    }

    /// The entries of `v` as a command gives them, checked.
    pub fn permission_entries(&self, v: &serde_json::Value) -> Result<Vec<Permission>, CmdError> {
        let calendar = self.permissions.as_ref().is_some_and(|p| p.folder.is_calendar());
        let list = v.get("entries").and_then(|e| e.as_array()).ok_or_else(|| CmdError::Params("give the entries".into()))?;
        if list.len() > MAX_PERMISSIONS {
            return Err(CmdError::Params(format!("at most {MAX_PERMISSIONS} people")));
        }
        list.iter().map(|e| entry_of(e, calendar)).collect()
    }
}
