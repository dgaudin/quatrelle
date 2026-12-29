// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The session: adding, changing and removing accounts.

use super::*;

mod checking;
pub use checking::AccountCheck;
mod downloading;
mod kerberos;
pub(crate) use downloading::DownloadAll;
mod gone;
mod graph;
pub(crate) use graph::OUTBOX_MOVES;
mod importing;
mod naming;
mod pages;
pub(crate) use pages::Pages;
mod unread;
mod work;
pub(in crate::session) use importing::ImportReport;
pub use importing::{ImportState, UnfinishedImport};
pub use unread::ACCOUNTS_UNREAD;
pub(crate) use work::Work;
pub use work::{Cancel, WorkKind, WorkLine};

/// What an account dropped leaves ([`Session::drop_account`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Leaves {
    /// Its data file, closed, where it is (an account the user removes).
    DataFile,
    /// Nothing: its files go (one that never held anyone's mail).
    Nothing,
    /// Its files, for the network side to hand what waits in its Outbox over to the account it
    /// became, once its connections are over, then remove them (`Job::HandOverOutbox`, pushed by
    /// the caller). What's being written from it stays open, for the caller to move.
    Outbox,
}

/// The most accounts ever counted as removed.
const MOST_ACCOUNTS: usize = 1_000_000;

impl Session {
    /// Add an account (the password goes to the keychain through the `Start` job).
    /// Whether an account for `email` on these servers would send its password to one found
    /// through DNS records nothing vouches for (a mail exchanger or an SRV record that leads
    /// off the address's domain: anyone on the network can have answered). Such servers are
    /// shown, and the user says they are right, before the account is added. Servers typed
    /// in their place are the user's own.
    pub fn found_unconfirmed(&self, email: &str, incoming: &str, smtp: &str) -> bool {
        let email = email.trim().to_ascii_lowercase();
        if !self.discovered_unverified.contains(&email) {
            return false;
        }
        let Some(Some((Some(found), _))) = self.discovered.get(&email) else { return false };
        let same = |typed: &str, found: &str| !found.trim().is_empty() && typed.trim().eq_ignore_ascii_case(found.trim());
        same(incoming, &found.imap.host) || found.pop.as_ref().is_some_and(|p| same(incoming, &p.host)) || same(smtp, &found.smtp.host)
    }

    pub fn add_account(&mut self, mut config: AccountConfig, password: Option<Secret>) -> Result<String, CmdError> {
        self.accounts_writable()?;
        config.email = config.email.trim().to_string();
        if !addr::is_valid_email(&config.email) {
            return Err(CmdError::Params(format!("`{}` is not an email address", config.email)));
        }
        if self.accounts.iter().any(|a| a.config.email.eq_ignore_ascii_case(&config.email)) {
            return Err(CmdError::Params(format!("{} is already added", config.email)));
        }
        if config.username.trim().is_empty() {
            config.username = config.email.clone();
        }
        config.id = self.new_account_id();
        config.color = u8::try_from(self.accounts.len() % usize::from(ACCOUNT_COLORS)).unwrap_or(0);
        let local = config.is_local();
        let incoming = config.pop.as_ref().unwrap_or(&config.imap);
        if !local
            && !config.is_api()
            && (incoming.host.trim().is_empty() || incoming.port == 0 || config.smtp.host.trim().is_empty() || config.smtp.port == 0)
        {
            return Err(CmdError::Params("incoming and outgoing server names and ports are required".into()));
        }
        let id = config.id.clone();
        if config.online_only && !config.can_be_online_only() {
            return Err(CmdError::Params("a POP account keeps its mail on this computer: it can't be online only".into()));
        }
        if let Some(store) = &self.store
            && config.keeps_online()
        {
            store.set_online_only(&id, true).map_err(|e| CmdError::Failed(e.to_string()))?;
        }
        self.accounts.push(AccountState {
            config: config.clone(),
            folders: Vec::new(),
            status: SyncStatus::Connecting,
            quota: None,
            vacation: VacationState::Unknown,
            shared_refused: Vec::new(),
            trash_refused: Vec::new(),
            connections: Vec::new(),
        });
        // Whom a window offers depends on the accounts there are.
        self.contacts.changed();
        self.adopt_signatures();
        self.save_accounts()?;
        self.move_to_sending_account();
        if config.oauth.is_some() {
            self.jobs.push(Job::SignIn { account: config });
        } else if !local {
            self.jobs.push(Job::Start { account: config, password });
        }
        if self.accounts.len() == 1 || self.view == View::Empty {
            self.set_view(View::Folder { account: id.clone(), folder: "INBOX".into() });
            self.refresh_list();
        }
        Ok(id)
    }

    /// An id no account has, nor one whose Outbox is being handed over ([`Session::outbox_moves`]):
    /// its files are still there.
    /// The id of an account to add: never that of one removed, whose rules (one may forward mail), marks
    /// and permissions would be taken for the new one's. Those an earlier version left under it, when it
    /// gave the ids again, are forgotten.
    pub(super) fn new_account_id(&mut self) -> String {
        // (Bounded: a damaged settings file may count anything.)
        let mut n = self.accounts.len().max(self.prefs.accounts_gone.min(MOST_ACCOUNTS)).saturating_add(1);
        let ruled = |id: &str| self.rules.iter().any(|r| r.account.as_deref() == Some(id));
        let taken = |id: &str| self.accounts.iter().any(|a| a.config.id == id) || self.outbox_moves.iter().any(|(f, t)| f == id || t == id);
        while taken(&format!("a{n}")) || ruled(&format!("a{n}")) {
            n = n.saturating_add(1);
        }
        let id = format!("a{n}");
        self.prefs.forget_account(&id);
        id
    }

    /// Open an Outlook data file (`.pst`): a new account on this computer, named after the file,
    /// that the import fills.
    pub fn import_pst(&mut self, path: &str) -> CmdResult {
        self.accounts_writable()?;
        let path = path.trim();
        if path.is_empty() {
            return Err(CmdError::Params("`path` is required".into()));
        }
        let file = path.rsplit(['/', '\\']).next().unwrap_or(path).to_string();
        let stem = file.rsplit_once('.').map_or(file.as_str(), |(s, _)| s).trim().to_string();
        let id = self.new_account_id();
        let config = AccountConfig {
            id: id.clone(),
            name: if stem.is_empty() { file.clone() } else { stem },
            // Shown where an account's address would be; never an address, so never "me".
            email: file,
            color: u8::try_from(self.accounts.len() % usize::from(ACCOUNT_COLORS)).unwrap_or(0),
            ..Default::default()
        };
        self.accounts.push(AccountState {
            config,
            folders: Vec::new(),
            status: SyncStatus::Syncing { folder: String::new() },
            quota: None,
            vacation: VacationState::Unknown,
            shared_refused: Vec::new(),
            trash_refused: Vec::new(),
            connections: Vec::new(),
        });
        self.save_accounts()?;
        self.begin_import(&id, false, 0, None);
        self.jobs.push(Job::ImportPst { account: id.clone(), path: path.to_string() });
        Ok(serde_json::json!({ "account": id, "importing": true }))
    }

    /// When flagged messages are due and completed ones were done, and what each category is
    /// called, kept only here: they go into Outlook's files with the messages.
    pub(crate) fn export_marks(&self) -> quatrelle_model::organize::ExportMarks {
        quatrelle_model::organize::ExportMarks {
            due: self.prefs.follow_up.clone(),
            done: self.prefs.follow_up_done.clone(),
            categories: self.prefs.categories.clone(),
        }
    }

    /// Write an account's mail to an Outlook data file at `path`.
    pub fn export_pst(&mut self, account: &str, path: &str) -> CmdResult {
        let path = path.trim();
        if path.is_empty() {
            return Err(CmdError::Params("`path` is required".into()));
        }
        let a = self.account(account).ok_or_else(|| CmdError::Params(format!("no account `{account}`")))?;
        let name = if a.config.name.trim().is_empty() { a.config.email.clone() } else { a.config.name.clone() };
        let marks = self.export_marks();
        // A local account's marks still waiting for their thread are in the cache first: the
        // export reads it on a thread of its own (the pool waits there for its own writer).
        self.finish_local_marks();
        self.jobs.push(Job::ExportPst { account: account.to_string(), path: path.to_string(), name, marks });
        Ok(serde_json::json!({ "account": account, "exporting": true }))
    }

    /// How an export is going; `left`: messages not on this computer, and ones the data file
    /// already had; `pim`: occurrences of series whose rule Outlook can't keep, each written as an
    /// appointment of its own, and calendar items, contacts, notes or tasks that replaced their
    /// earlier copies in the data file (each said apart, once it's done).
    pub(super) fn exported(&mut self, account: &str, messages: usize, left: (usize, usize), pim: (usize, usize), done: bool, error: Option<String>) {
        let (occurrences, replaced) = pim;
        let (skipped, already) = left;
        let name = self.account(account).map(|a| a.config.email.clone()).unwrap_or_default();
        let (messages, skipped, already) = (messages.to_string(), skipped.to_string(), already.to_string());
        let args = [("name", name.as_str()), ("messages", messages.as_str()), ("skipped", skipped.as_str()), ("already", already.as_str())];
        let finished = done && error.is_none();
        match (done, error, left) {
            (false, _, _) => self.notice_with("{name}: {messages} messages exported so far…", &args, false),
            (true, Some(e), _) => self.notice_with("{name} could not be exported: {error}", &[("name", &name), ("error", &e)], true),
            (true, None, (0, 0)) => self.notice_with("{name}: {messages} messages exported", &args, false),
            (true, None, (_, 0)) => {
                self.notice_with("{name}: {messages} messages exported ({skipped} not on this computer were left out)", &args, false)
            }
            (true, None, (0, _)) => self.notice_with("{name}: {messages} messages exported ({already} the data file already had)", &args, false),
            (true, None, _) => self.notice_with(
                "{name}: {messages} messages exported ({skipped} not on this computer were left out; {already} the data file already had)",
                &args,
                false,
            ),
        }
        if finished && occurrences > 0 {
            let occurrences = occurrences.to_string();
            self.notice_with(
                "{name}: {occurrences} occurrences of series whose rule Outlook can't keep went in one by one",
                &[("name", &name), ("occurrences", &occurrences)],
                false,
            );
        }
        if finished && replaced > 0 {
            let replaced = replaced.to_string();
            self.notice_with(
                "{name}: {replaced} calendar items, contacts, notes or tasks changed since the last export replaced their earlier copies",
                &[("name", &name), ("replaced", &replaced)],
                false,
            );
        }
    }

    /// Bring an existing data file's mail into a new account before it first connects (Outlook's
    /// "use an existing data file" for POP accounts).
    pub fn attach_data_file(&mut self, account: &str, path: &str) -> CmdResult {
        let path = path.trim();
        if path.is_empty() {
            return Err(CmdError::Params("`path` is required".into()));
        }
        if self.account(account).is_none() {
            return Err(CmdError::Params(format!("no account `{account}`")));
        }
        // Connecting waits for the file, so the two don't write the Inbox at once.
        if let Some(i) = self.jobs.iter().position(|j| matches!(j, Job::Start { .. } | Job::SignIn { .. }) && j.account() == account) {
            let start = self.jobs.remove(i);
            self.held.insert(account.to_string(), start);
        }
        if let Some(a) = self.account_mut(account) {
            a.status = SyncStatus::Syncing { folder: String::new() };
        }
        self.begin_import(account, false, 0, None);
        self.jobs.push(Job::ImportPst { account: account.to_string(), path: path.to_string() });
        Ok(serde_json::json!({ "account": account, "importing": true }))
    }

    /// Move an account up (`by` < 0) or down the folder pane, as Outlook moves a mailbox.
    pub fn move_account(&mut self, id: &str, by: i64) -> CmdResult {
        if self.account(id).is_none() {
            return Err(CmdError::Params(format!("no account `{id}`")));
        }
        let to = self.move_pane_section(id, by)?;
        Ok(serde_json::json!({ "account": id, "position": to }))
    }

    /// The folder pane's mailboxes in order (issue #1): each account, and each shared mailbox an
    /// account opens as a mailbox of its own (`<account>|<address>`), placed where the user moved
    /// them; new ones after the mailbox they came with.
    pub fn pane_sections(&self) -> Vec<PaneSection> {
        let mut natural = Vec::new();
        // The Archives account comes below the others, whenever it was made.
        let archives = |a: &&AccountState| a.config.role == Some(quatrelle_model::AccountRole::Archives);
        for a in self.accounts.iter().filter(|a| !archives(a)).chain(self.accounts.iter().filter(archives)) {
            natural.push(PaneSection { key: a.config.id.clone(), account: a.config.id.clone(), mailbox: None });
            for top in a.folders.iter().filter(|f| f.depth() == 0) {
                if let Some(address) = &top.mailbox {
                    let key = format!("{}|{}", a.config.id, address.to_ascii_lowercase());
                    if !natural.iter().any(|s: &PaneSection| s.key == key) {
                        natural.push(PaneSection { key, account: a.config.id.clone(), mailbox: Some(top.path.clone()) });
                    }
                }
            }
        }
        let mut out: Vec<PaneSection> = self.prefs.pane_order.iter().filter_map(|k| natural.iter().find(|s| &s.key == k).cloned()).collect();
        for (i, s) in natural.iter().enumerate() {
            if out.iter().any(|o| o.key == s.key) {
                continue;
            }
            let after = natural.get(..i).unwrap_or_default().iter().rev().find_map(|p| out.iter().position(|o| o.key == p.key));
            out.insert(after.map_or(0, |at| at + 1), s.clone());
        }
        out
    }

    /// Move a mailbox in the folder pane `by` places (an account's own order follows, as the
    /// accounts' order is theirs everywhere else). Returns where it is now.
    pub fn move_pane_section(&mut self, key: &str, by: i64) -> Result<usize, CmdError> {
        self.accounts_writable()?;
        let mut order: Vec<String> = self.pane_sections().into_iter().map(|s| s.key).collect();
        let from = order.iter().position(|k| k == key).ok_or_else(|| CmdError::Params(format!("no mailbox `{key}` in the folder pane")))?;
        let last = order.len().saturating_sub(1);
        let to = if by < 0 { from.saturating_sub(by.unsigned_abs() as usize) } else { from.saturating_add(by as usize).min(last) };
        if to != from {
            let k = order.remove(from);
            order.insert(to, k);
            let ids: Vec<String> = order.iter().filter(|k| !k.contains('|')).cloned().collect();
            let mut accounts = std::mem::take(&mut self.accounts);
            accounts.sort_by_key(|a| ids.iter().position(|id| *id == a.config.id).unwrap_or(usize::MAX));
            self.accounts = accounts;
            self.prefs.pane_order = order;
            self.save_accounts()?;
            self.revision = self.revision.wrapping_add(1);
        }
        Ok(to)
    }

    /// Remove an account as Outlook does: gone from here, its data file kept (closed) where it
    /// is, so it can be opened again from File › Open & Export; nothing changes on the server.
    pub fn remove_account(&mut self, id: &str) -> CmdResult {
        self.drop_account(id, Leaves::DataFile)
    }

    /// An account gone, leaving what `leaves` says.
    pub(super) fn drop_account(&mut self, id: &str, leaves: Leaves) -> CmdResult {
        self.accounts_writable()?;
        let Some(email) = self.account(id).map(|a| a.config.email.clone()) else {
            return Err(CmdError::Params(format!("no account `{id}`")));
        };
        // Its OpenPGP keys' secret parts go from the keychain, asked while its settings are here.
        self.forget_pgp_account(id);
        // So does its Nextcloud app password, revoked on its server first.
        let config = self.account(id).map(|a| a.config.clone());
        if let Some(config) = &config {
            self.nextcloud_leave(config);
        }
        self.nextcloud.accounts.remove(id);
        self.accounts.retain(|a| a.config.id != id);
        // Its Talk conversations go with it: its worker stopped and its copy forgotten, its rows
        // and the one open gone, so nothing can be written there any more.
        self.talk_reconcile();
        self.cache.retain(|(a, _), _| a != id);
        self.files_account_gone(id);
        self.forget_echoes(id);
        self.subjects_account_gone(id);
        self.received_account_gone(id);
        self.pim.remove(id);
        self.rules_unsent.remove(id);
        self.lists_forget(id, None, None);
        self.forget_rules_work(id);
        self.importing.remove(id);
        self.unfinished_imports.remove(id);
        self.ask_import.retain(|a| a != id);
        // An account added later under the same id has its own calendar and contacts to save.
        self.pim_unread.remove(id);
        self.import_taken.remove(id);
        self.forget_rooms(id);
        self.forget_work(id);
        self.forget_transfers(id);
        self.forget_junked(id);
        self.clear_directory_index();
        self.forget_browsed(id);
        self.forget_expansions(id);
        self.forget_name_checks(id);
        self.prefs.notifying.set_mail_of(id, None);
        self.prefs.forget_account(id);
        self.forget_tracks(id);
        self.unshared.retain(|(a, ..)| a != id);
        self.prefs.unread_folders.retain(|f| f.account != id);
        self.prefs.total_folders.retain(|f| f.account != id);
        let mut kept = None;
        if let Some(store) = &self.store
            && leaves != Leaves::Outbox
        {
            let gone = if leaves == Leaves::DataFile { store.remove_account(id).map(|f| kept = f) } else { store.delete_account(id) };
            if let Err(e) = gone {
                self.notice(e.to_string(), true);
            }
        }
        if let Some(f) = &kept {
            self.notice_with("{email} removed. Its data file stays at {path}", &[("email", &email), ("path", &f.display().to_string())], false);
        }
        self.save_accounts()?;
        // Handing its Outbox over stops it too (`Job::HandOverOutbox`, the caller's), and the
        // account it becomes keeps its sign-in. Otherwise its sign-in is given back to its
        // issuer, read before `Remove` wipes it from the keychain; never waited for.
        if leaves != Leaves::Outbox {
            if let Some(config) = config.filter(|c| c.oauth.is_some()) {
                self.jobs.push(Job::RevokeSignIn { account: config });
            }
            self.jobs.push(Job::Remove { account: id.to_string() });
        }
        if self.compose.as_ref().is_some_and(|c| c.account == id) {
            self.compose = None;
        }
        self.composes.retain(|c| c.account != id);
        self.mail_tips.retain(|_, s| s.account != id);
        let view = self.default_view();
        self.open_view(view);
        Ok(serde_json::json!({ "removed": id, "dataFile": kept.map(|f| f.display().to_string()) }))
    }

    /// An account that signs in to Microsoft with a password (which Microsoft refuses) switched to
    /// Sign in with Microsoft, keeping its mail: the browser opens, and the token replaces the
    /// password in the keychain.
    pub fn use_microsoft_sign_in(&mut self, id: &str) -> CmdResult {
        self.accounts_writable()?;
        let a = self.account_mut(id).ok_or_else(|| CmdError::Params(format!("no account `{id}`")))?;
        if !quatrelle_model::microsoft_password_account(&a.config) {
            return Err(CmdError::Params("this account doesn't sign in to Microsoft with a password".into()));
        }
        a.config.oauth = Some("microsoft".into());
        // Outlook.com's own servers, where the address is one of Microsoft's.
        if a.config.imap.host.trim().is_empty() || quatrelle_model::microsoft_consumer(&a.config.email) && a.config.pop.is_none() {
            let guess = AccountConfig::guess(&a.config.email);
            a.config.imap = guess.imap;
            a.config.smtp = guess.smtp;
        }
        a.status = SyncStatus::Connecting;
        let config = a.config.clone();
        self.save_accounts()?;
        self.jobs.push(Job::SignIn { account: config });
        Ok(serde_json::json!({ "account": id, "signingIn": true }))
    }

    /// What closing would lose: online-only accounts' mail still waiting to be sent, and their
    /// changes not yet on the server, held in memory only.
    pub fn lost_on_close(&self) -> (usize, usize) {
        let online: Vec<&str> = self.accounts.iter().filter(|a| a.config.keeps_online()).map(|a| a.config.id.as_str()).collect();
        if online.is_empty() {
            return (0, 0);
        }
        let unsent = self.outbox.iter().filter(|(a, _)| online.contains(&a.as_str())).count();
        let changes = online.iter().map(|a| self.store.as_ref().and_then(|s| s.load_ops(a).ok()).map_or(0, |o| o.len())).sum();
        (unsent, changes)
    }

    /// How many more of the folder on view its server has than are kept here, with the folder:
    /// shown at the end of its list, to show more (mail past what's kept).
    pub fn more_on_server(&self) -> Option<(String, String, u32)> {
        let View::Folder { account, folder } = &self.view else { return None };
        if self.search.is_some() {
            return None;
        }
        let a = self.account(account)?;
        if a.is_local() || a.config.pop.is_some() {
            return None;
        }
        let total = a.folders.iter().find(|f| &f.path == folder)?.total;
        // The folder on view is loaded (its list is on screen); with the older mail read on the
        // server so far, until it has no more.
        let older = match &self.older {
            Some((oa, of, items, more)) if oa == account && of == folder => Some((items.len(), *more)),
            _ => None,
        };
        if older.is_some_and(|(_, more)| !more) {
            return None;
        }
        let kept = self.cache.get(&(account.clone(), folder.clone())).map_or(0, |st| st.messages.len()) + older.map_or(0, |(n, _)| n);
        let kept = u32::try_from(kept).unwrap_or(u32::MAX);
        (total > kept).then(|| (account.clone(), folder.clone(), total - kept))
    }

    /// Keep `more` older messages of a folder than it keeps now, fetched from its server.
    pub fn show_more(&mut self, account: &str, folder: &str, more: u32) -> CmdResult {
        let a = self.account(account).ok_or_else(|| CmdError::Params(format!("no account `{account}`")))?;
        if a.is_local() || a.config.pop.is_some() {
            return Err(CmdError::Disabled("this account keeps all its mail here".into()));
        }
        // Exchange, keeping mail for a time (Cached Exchange Mode): what's older is read on the
        // server, a page at a time, and held in memory; the others keep more of it, as before.
        // The online archive's, always: nothing of it is kept, whatever the time kept.
        if a.config.ews.is_some() && (self.prefs.keep_days > 0 || self.in_online_archive(account, folder)) {
            let offset = match &self.older {
                Some((oa, of, items, _)) if oa == account && of == folder => items.len(),
                _ => 0,
            };
            self.jobs.push(Job::Older {
                account: account.to_string(),
                folder: folder.to_string(),
                offset: u32::try_from(offset).unwrap_or(u32::MAX),
            });
        } else {
            self.jobs.push(Job::MoreMail { account: account.to_string(), folder: folder.to_string(), more });
        }
        self.showing_more = Some((account.to_string(), folder.to_string()));
        Ok(serde_json::json!({ "account": account, "folder": folder, "more": more }))
    }

    /// Ask the servers for the search box's query (issue #4: mail past what's kept here): the
    /// folder on view, or every folder of every account with a server.
    pub fn search_server(&mut self) -> CmdResult {
        let (q, scope) = self.search.clone().ok_or_else(|| CmdError::Disabled("search for something first".into()))?;
        let mut by_account: Vec<(String, Vec<String>)> = Vec::new();
        self.remember_search(&q);
        for (a, f) in self.scope_folders(scope) {
            if self.account(&a).is_none_or(|x| x.is_local() || x.config.pop.is_some()) {
                continue;
            }
            match by_account.iter_mut().find(|(x, _)| *x == a) {
                Some((_, v)) => v.push(f),
                None => by_account.push((a, vec![f])),
            }
        }
        if by_account.is_empty() {
            return Err(CmdError::Disabled("no account here has its mail on a server".into()));
        }
        self.searches = self.searches.wrapping_add(1).max(1);
        let id = self.searches;
        // Each folder is searched on its own, further than all of them together were.
        self.search_cut = false;
        self.server_search = Some(ServerSearch { id, query: q.clone(), pending: by_account.len(), ..Default::default() });
        for (account, folders) in by_account {
            self.jobs.push(Job::SearchServer { account, folders, query: q.clone(), search: id });
        }
        Ok(serde_json::json!({ "query": q, "searching": true }))
    }

    /// Ask for Quatrelle's releases (File › About › Check for updates).
    pub(crate) fn check_updates(&mut self) {
        self.update = UpdateCheck::Checking;
        self.jobs.push(Job::CheckUpdates);
    }

    /// Keep an account's outgoing server's own password (its `smtp_username`'s), in the keychain.
    pub(crate) fn keep_smtp_password(&mut self, account: &str, password: Secret) {
        if let Some(a) = self.account(account) {
            self.jobs.push(Job::SmtpPassword { account: a.config.clone(), password });
        }
    }

    pub fn update_account(&mut self, config: AccountConfig, password: Option<Secret>) -> CmdResult {
        self.accounts_writable()?;
        let id = config.id.clone();
        let Some(a) = self.account_mut(&id) else { return Err(CmdError::Params(format!("no account `{id}`"))) };
        // `trusted_domains` is normalised and capped only by the trust commands: the settings UI goes through them.
        let reconnect = a.config.imap != config.imap
            || a.config.smtp != config.smtp
            || a.config.jmap != config.jmap
            || a.config.graph != config.graph
            || a.config.ews != config.ews
            || a.config.pop != config.pop
            || a.config.pop_delete != config.pop_delete
            || a.config.pop_keep_days != config.pop_keep_days
            || a.config.pop_delete_with_trash != config.pop_delete_with_trash
            || a.config.username != config.username
            || a.config.smtp_username != config.smtp_username
            || a.config.shared_mailboxes != config.shared_mailboxes
            || a.config.user_agent != config.user_agent
            || a.config.online_only != config.online_only
            || a.config.shared_online != config.shared_online
            || a.config.trusted_domains != config.trusted_domains
            || a.config.withdrawn_domains != config.withdrawn_domains
            || a.config.oauth != config.oauth
            || a.config.oidc_issuer != config.oidc_issuer
            || a.config.oidc_client_id != config.oidc_client_id
            || a.config.signs_in_with_session() != config.signs_in_with_session()
            || password.is_some();
        let session_changed = a.config.signs_in_with_session() != config.signs_in_with_session();
        // The sign-in mode changed (password ↔ the organisation's page ↔ this computer's session)
        // or the page/client id did:
        // the sign-in kept for the old one is forgotten (the keychain's entry goes), and the
        // account starts again without one, so it's asked for anew.
        let sign_in_changed = session_changed
            || a.config.oauth != config.oauth
            || a.config.oidc_issuer != config.oidc_issuer
            || a.config.oidc_client_id != config.oidc_client_id;
        if config.online_only && !config.can_be_online_only() {
            return Err(CmdError::Params("a POP account keeps its mail on this computer: it can't be online only".into()));
        }
        // Online only, or kept here again: what's kept moves between memory and the disk first.
        if a.config.online_only != config.online_only
            && let Some(store) = self.store.clone()
        {
            store.set_online_only(&id, config.keeps_online()).map_err(|e| CmdError::Failed(e.to_string()))?;
        }
        let Some(a) = self.account_mut(&id) else { return Err(CmdError::Params(format!("no account `{id}`"))) };
        let shared_changed = a.config.shared_mailboxes != config.shared_mailboxes;
        // Other servers: what the old ones' connections showed is theirs.
        if a.config.imap != config.imap
            || a.config.smtp != config.smtp
            || a.config.jmap != config.jmap
            || a.config.graph != config.graph
            || a.config.ews != config.ews
            || a.config.pop != config.pop
        {
            a.connections.clear();
        }
        let was = quatrelle_model::job::transfer::target_server(&a.config);
        a.config = config.clone();
        // Its root folder changed (issue #353): its folders where they now go, at once.
        quatrelle_model::arrange_folders(&mut a.folders, a.config.root_folder.as_deref(), a.config.is_imap());
        let local = a.is_local();
        // The shared mailboxes are suggested: what was worked out for a field is out of date.
        if shared_changed {
            self.contacts.changed();
        }
        self.save_accounts()?;
        // Mail being moved out of it: nothing is read nor deleted on another server than its own.
        self.source_moved(&id, &was);
        if sign_in_changed && !local {
            // Back to a password: it's asked for, even if it was once already.
            self.asked_password.remove(&id);
            self.jobs.push(Job::ForgetSignIn { account: config.clone() });
        }
        if reconnect && !local {
            self.work_settings_changed(&id);
            self.jobs.push(Job::Start { account: config, password });
        }
        // Public Favorites kept, or no longer: the sync is told which to follow.
        self.follow_public_favorites();
        Ok(serde_json::json!({ "updated": id }))
    }

    /// The list of accounts kept, refused while it wasn't read (the second barrier: what changes
    /// the accounts asks [`Session::accounts_writable`] first). A store that can't write it is
    /// said in a notice.
    pub(super) fn save_accounts(&mut self) -> Result<(), CmdError> {
        self.accounts_writable()?;
        let configs: Vec<AccountConfig> = self.accounts.iter().map(|a| a.config.clone()).collect();
        if let Some(store) = &self.store
            && let Err(e) = store.save_accounts(&configs)
        {
            self.notice_with("account settings could not be saved: {error}", &[("error", &e.to_string())], true);
        }
        Ok(())
    }

    /// Ask every account to sync now.
    /// Work offline, or connect again: every account's connection closes (changes, sent mail and
    /// drafts wait on this computer) or opens. Ahead of anything queued, so what follows sees it.
    #[cfg(test)]
    pub(crate) fn jobs_push_for_test(&mut self, j: Job) {
        self.jobs.push(j);
    }

    /// Tell the network side how much mail to keep (ahead of anything queued, so accounts
    /// start with it).
    pub fn apply_sync_prefs(&mut self) {
        self.jobs.retain(|j| !matches!(j, Job::SetSync { .. }));
        self.jobs.insert(0, Job::SetSync { days: self.prefs.keep_days, messages: 0, full: true });
    }

    pub fn set_work_offline(&mut self, on: bool) {
        self.prefs.work_offline = on;
        self.jobs.retain(|j| !matches!(j, Job::WorkOffline { .. }));
        self.jobs.insert(0, Job::WorkOffline { on });
        if on {
            for a in self.accounts.iter_mut().filter(|a| !a.is_local()) {
                a.status = SyncStatus::Offline;
            }
        } else {
            // Back online: a Nextcloud check waiting is asked at the next tick.
            let ids: Vec<String> = self.accounts.iter().map(|a| a.config.id.clone()).collect();
            for id in ids {
                self.nextcloud_check_now(&id);
            }
        }
    }

    pub fn sync_all(&mut self) -> usize {
        let ids: Vec<(String, Option<String>)> = self
            .accounts
            .iter()
            .filter(|a| !a.is_local())
            .map(|a| (a.config.id.clone(), a.folder(FolderRole::Inbox).map(|f| f.path.clone())))
            .collect();
        for (id, inbox) in &ids {
            // The Inbox at once (a full sync of a large mailbox takes minutes), then the rest.
            if let Some(folder) = inbox {
                self.jobs.push(Job::SyncFolder { account: id.clone(), folder: folder.clone() });
            }
            self.jobs.push(Job::SyncAll { account: id.clone() });
        }
        self.resume_transfers(None);
        ids.len()
    }
}

/// One account and what the session knows about it.
#[derive(Clone, Debug, PartialEq)]
pub struct AccountState {
    pub config: AccountConfig,
    pub folders: Vec<Folder>,
    pub status: SyncStatus,
    /// Space used on the server and its limit in bytes, once reported.
    pub quota: Option<(u64, u64)>,
    /// The automatic replies as last read from the server.
    pub vacation: VacationState,
    /// The shared mailboxes added to it that its last folder listing couldn't open, and why
    /// (Exchange and Microsoft 365): said in Account settings till a listing opens them.
    pub shared_refused: Vec<(String, quatrelle_model::job::SharedRefusal)>,
    /// The other mailboxes opened here whose server wouldn't put their mail in their own Deleted
    /// Items ([`Op::MoveToDeletedItems`]), by address: Delete there is for good, asked first.
    /// Known for this session (tried again after a restart).
    pub trash_refused: Vec<String>,
    /// What the connections to its servers showed of their encryption in this session (File ›
    /// Info): each server joined, at most [`quatrelle_model::job::SERVERS_TOLD_MAX`]. In memory
    /// only; forgotten when its servers change.
    pub connections: Vec<quatrelle_model::job::ServerTls>,
}

/// What is known of an account's automatic replies.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum VacationState {
    #[default]
    Unknown,
    /// Asked the server.
    Loading,
    Loaded(Box<Vacation>),
    /// The server offers none, or reading or changing them failed.
    Failed(String),
}

impl AccountState {
    /// This account's own folder for a role (not one in another mailbox opened here).
    pub fn folder(&self, role: FolderRole) -> Option<&Folder> {
        self.folders.iter().find(|f| f.role == role && f.mailbox.is_none() && self.config.folder_owner(&f.path).is_none())
    }

    /// The mailbox a folder path is in (`None`: this account's own), whether the server marks
    /// its folders (`mailbox`, Exchange) or names them after the address (Graph's `/users`).
    /// The account's own online archive isn't another mailbox: nothing is sent from it, and what
    /// goes beside one of its folders (a reply's copy, mail deleted) is the account's.
    pub fn folder_mailbox(&self, path: &str) -> Option<String> {
        match self.folders.iter().find(|f| f.path == path) {
            Some(f) if f.archive => None,
            Some(f) if f.mailbox.is_some() => f.mailbox.clone(),
            _ => self.config.folder_owner(path).map(str::to_string),
        }
    }

    /// The folder for a role in the mailbox `path` is in: another mailbox's own (its Deleted
    /// Items for mail deleted there), else this account's.
    pub fn folder_beside(&self, path: &str, role: FolderRole) -> Option<&Folder> {
        if let Some(owner) = self.folder_mailbox(path) {
            return self
                .folders
                .iter()
                .find(|f| f.mailbox.as_deref() == Some(owner.as_str()) && f.mailbox_role == role)
                .or_else(|| self.folders.iter().find(|f| f.role == role && self.config.folder_owner(&f.path) == Some(owner.as_str())));
        }
        self.folder(role)
    }

    /// Whether Delete in the folder `path` is for good: it's the Deleted Items of its mailbox (the
    /// account's, or another's opened here), or it's in another mailbox opened here whose Deleted
    /// Items isn't listed (its Inbox alone shared, say) and whose server won't put the mail there
    /// ([`AccountState::server_trashes`]), where Outlook deletes for good, having asked first.
    pub fn deletes_for_good(&self, path: &str) -> bool {
        match self.folder_beside(path, FolderRole::Trash) {
            Some(trash) => trash.path == path,
            None => self.folder_mailbox(path).is_some_and(|owner| !self.server_trashes(&owner)),
        }
    }

    /// Whether mail deleted in another mailbox opened here (`owner`), whose Deleted Items isn't
    /// listed, is first given to the server to put there ([`Op::MoveToDeletedItems`]): Exchange
    /// and grommunio (EWS) do, the account needing no right on that folder, unless this mailbox's
    /// refused it already.
    pub fn server_trashes(&self, owner: &str) -> bool {
        self.config.ews.is_some() && !self.trash_refused.iter().any(|m| m.eq_ignore_ascii_case(owner))
    }

    /// A local-only account (the sample mailbox): no server, changes apply to the cache alone.
    pub fn is_local(&self) -> bool {
        self.config.is_local()
    }

    /// An Outlook data file opened here (its "address" is the file's name).
    pub fn is_data_file(&self) -> bool {
        self.is_local() && !addr::is_valid_email(&self.config.email)
    }
}

/// File › About › Check for updates.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum UpdateCheck {
    #[default]
    NotAsked,
    Checking,
    /// This is the newest (the newest release's tag, when there is one).
    UpToDate(String),
    /// A newer one is out.
    Available(quatrelle_model::job::Release),
    Failed(String),
}

/// The newest release `releases` has for a build of `version` made from commit `build_sha`:
/// `Some` when it's newer. A newer version is; the same version at a later test build is when
/// this build is one of that version's earlier test builds (by its commit). A build made from
/// no release (a developer's), ahead or the same, is up to date. A version's release ranks after
/// its own test builds (`pre`); `stable_only` leaves the pre-releases out, GitHub's flag being
/// unsigned, also a tag with a suffix after the version (`v1.10.0-rc.1`) and a test build's number.
pub fn newer_release<'a>(
    version: &str,
    build_sha: Option<&str>,
    releases: &'a [quatrelle_model::job::Release],
    stable_only: bool,
) -> Option<&'a quatrelle_model::job::Release> {
    let parse = |v: &str| -> Option<(u32, u32, u32)> {
        let mut p = v.split('.').map(|n| n.parse::<u32>().ok());
        Some((p.next()??, p.next()??, p.next()??))
    };
    let current = parse(version)?;
    let newest = releases
        .iter()
        .filter(|r| !(stable_only && (r.pre || r.build > 0 || r.tag.contains('-'))))
        .filter_map(|r| parse(&r.version).map(|v| (v, r)))
        .max_by_key(|(v, r)| (*v, !r.pre, r.build))?;
    match newest.0.cmp(&current) {
        std::cmp::Ordering::Greater => Some(newest.1),
        std::cmp::Ordering::Less => None,
        std::cmp::Ordering::Equal => {
            let sha = build_sha.map(str::trim).filter(|s| s.len() >= 7)?;
            let mine = releases.iter().find(|r| !r.commit.is_empty() && (r.commit.starts_with(sha) || sha.starts_with(&r.commit)))?;
            (mine.version == newest.1.version && mine.build < newest.1.build).then_some(newest.1)
        }
    }
}
