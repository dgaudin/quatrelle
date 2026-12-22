// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! An account's worker: the jobs it's handed, mailbox settings, and changes made offline replayed.

use super::*;

mod archive;
mod copies;
mod copy_folder;
mod copy_mail;
mod filing;
mod pending_drafts;
mod permissions;
mod recovering;
mod remote;
mod replaying;
pub(super) mod rules;
mod subject;
mod transfer;

/// How many times in all an IMAP change is tried when the server keeps refusing it for now
/// (Gmail's "System Error", RFC 5530's `UNAVAILABLE`): the third refusal drops it, as a final one.
const LATER_TRIES: u8 = 3;
/// How many times in a row running a subject change may lose the connection before it's given up
/// as one that can't be made (a server breaking on its copy's source): tried again it would lose
/// it the same way, and hold up the changes after it. Any other change waits for the server, as
/// in Outlook; the connection lost elsewhere counts nothing.
const BROKEN_TRIES: u8 = 3;
/// How long before a change refused for now is tried again.
const LATER_EVERY: Duration = if cfg!(test) { Duration::from_millis(100) } else { Duration::from_secs(30) };

/// The IMAP change at the head of the journal that the server refused for now: how many times in
/// all, and when to try it again. In memory only: a restart counts afresh.
pub(super) struct Waiting {
    op: Op,
    tries: u8,
    pub(super) not_before: Instant,
}

pub(super) use archive::archive_here;
#[cfg(test)]
pub(super) use archive::copy_checked;
pub(super) use filing::{file_here, file_name};
pub(super) use pending_drafts::{PENDING_DRAFTS, PendingDraft, forget_draft, keep_draft};
use remote::expunge_keys;
pub use remote::{apply_remote, apply_remote_with};
#[cfg(test)]
pub(crate) use subject::imap_set_subject;
pub(super) use transfer::{OFFLINE, transfer_here};

impl Worker {
    pub(super) fn handle(&mut self, job: Job) {
        match job {
            Job::SyncAll { .. } => {
                if self.conn.is_none() {
                    self.auth_failed = false;
                    self.token_retried = false;
                    self.next_attempt = Instant::now();
                    self.connect_and_sync();
                }
                self.last_full = None;
            }
            Job::SyncFolder { folder, .. } => {
                self.read_followed();
                if self.conn.is_none() {
                    self.next_attempt = Instant::now();
                    self.connect_and_sync();
                }
                if self.conn.is_some() {
                    self.sync_one(&folder);
                }
            }
            Job::MoreMail { folder, more, .. } => {
                let kept = self.store.load_folder(&self.acc.id, &folder).map(|f| f.messages.len()).unwrap_or(0);
                self.read_followed();
                let now = self.options_for(&folder).window.max(kept);
                self.windows.insert(folder.clone(), now.saturating_add(more as usize).min(1_000_000));
                let windows = &self.windows;
                if let Some(Err(e)) =
                    self.store.while_kept(&self.acc.id, self.removals, || self.store.save_account_doc(&self.acc.id, WINDOWS, windows))
                {
                    log::warn!("{}: {WINDOWS}: {e}", self.acc.id);
                }
                if self.conn.is_none() {
                    self.next_attempt = Instant::now();
                    self.connect_and_sync();
                }
                if self.conn.is_some() {
                    self.sync_one(&folder);
                }
            }
            Job::SearchServer { folders, query, search, .. } => self.search_server(&folders, query, search),
            Job::FetchBody { key } => self.fetch(key),
            Job::FetchTextFirst { key } => self.fetch_text_first(key),
            Job::Older { folder, offset, .. } => self.older(&folder, offset),
            Job::ReadOnline { key } => self.read_online_body(key),
            Job::Search { query, folder, .. } => self.search(query, folder),
            // Already in the cache and the journal (the pool wrote them): push the queue.
            Job::Apply { op, .. } if self.acc.pop.is_none() => {
                if op.is_folder_op() {
                    self.reload_folders();
                }
                if self.conn.is_some() {
                    self.replay();
                }
            }
            Job::Vote { key, choice } => self.vote(key, choice),
            Job::ReadArchiveTag { key } => self.read_archive_tag(key),
            Job::Apply { op, .. } => {
                // Made while the account is kept ([`Store::while_kept`]): one removed meanwhile has
                // nothing of it written again (its files would come back). (Waits for a removal in
                // progress, which is bounded.)
                let made = self.store.while_kept(&self.acc.id, self.removals, || {
                    // POP: a move is carried out here (there's no server copy to come back); what's
                    // deleted for good is noted, for removing the server's copy when the account says.
                    let gone: Vec<quatrelle_model::MessageKey> = match &op {
                        Op::Expunge { keys, .. } => keys.clone(),
                        Op::EmptyFolder { path } => {
                            self.store.load_folder(&self.acc.id, path).map(|f| f.messages.into_iter().map(|m| m.key).collect()).unwrap_or_default()
                        }
                        _ => Vec::new(),
                    };
                    let noted = crate::pop::deleted_for_good(&self.store, &self.acc.id, &gone);
                    let applied = match &op {
                        Op::Move { keys, to } if self.acc.pop.is_some() => crate::pop::move_locally(&self.store, &self.acc.id, keys, to),
                        Op::Copy { keys, to, .. } => {
                            self.store.copy_messages(&self.acc.id, keys, to).map(|()| vec![to.clone()]).map_err(NetError::from)
                        }
                        Op::SetSubject { .. } if self.acc.pop.is_some() => subject::subject_locally(&self.store, &self.acc.id, &op),
                        _ => self.store.apply_op(&self.acc.id, &op).map_err(NetError::from),
                    };
                    (noted, applied)
                });
                let Some((noted, applied)) = made else { return };
                if let Err(e) = noted {
                    self.notice(e.to_string());
                }
                match applied {
                    Ok(changed) => {
                        if op.is_folder_op() && self.reload_folders() {
                            self.publish_folders();
                        }
                        for folder in changed {
                            self.sink.emit(Event::FolderChanged { account: self.id(), folder });
                        }
                    }
                    Err(e) => self.notice(e.to_string()),
                }
                if let Some(Err(e)) = self.store.while_kept(&self.acc.id, self.removals, || self.store.add_op(&self.acc.id, op)) {
                    self.notice(e.to_string());
                }
                if self.conn.is_some() {
                    self.replay();
                }
            }
            Job::Send { id, raw, from, recipients, sent_folder, .. } => self.send(id, &raw, &from, &recipients, sent_folder),
            // The pool keeps these itself; one reaching a worker is kept the same way.
            Job::KeepDraft { raw, folder, replaces, .. } => {
                if let Err(e) = keep_draft(&self.store, &self.acc.id, &folder, replaces, raw) {
                    log::warn!("{}: the draft couldn't be kept: {e}", self.acc.id);
                }
            }
            Job::SaveDraft { raw, folder, replaces, .. } => {
                let folder = self.drafts_here(folder);
                let (raw_kept, replaces_kept) = (raw.clone(), replaces.clone());
                let mut filed = folder.clone();
                let r = (|| -> Result<()> {
                    if self.conn.is_none() {
                        self.connect()?;
                    }
                    // An API server's earlier copies of the same draft (#462): filed by a save the
                    // session didn't know of yet (Drafts not listed after it), so this save
                    // replaced nothing, and a copy stayed in Drafts after the message was sent.
                    // Looked for where IMAP's are, below.
                    let earlier = if replaces.is_none() && matches!(self.conn, Some(Conn::Jmap(_) | Conn::Graph(_) | Conn::Ews(_))) {
                        self.listed_copies(&folder, &quatrelle_mime::written_message_id(&raw), None)
                    } else {
                        Vec::new()
                    };
                    // An API server's ids follow a message from folder to folder: a copy
                    // another client moved out of the drafts folder is still listed here,
                    // and must not be expunged (it would be destroyed for good).
                    let earlier = match self.conn.as_ref() {
                        Some(Conn::Jmap(_) | Conn::Graph(_) | Conn::Ews(_)) => self.still_in_folder(&folder, &earlier),
                        _ => earlier,
                    };
                    // The copy this save replaces, the same way: sent from another device since
                    // it was listed, it's in Sent Items under the same id, and stays.
                    let replaces = match self.conn.as_ref() {
                        Some(Conn::Jmap(_) | Conn::Graph(_) | Conn::Ews(_)) => {
                            replaces.filter(|k| !self.still_in_folder(&k.folder, std::slice::from_ref(k)).is_empty())
                        }
                        _ => replaces,
                    };
                    if let Some(Conn::Pop) = self.conn.as_ref() {
                        let flags = quatrelle_model::Flags { draft: true, seen: true, ..Default::default() };
                        crate::pop::file_locally(&self.store, &self.acc.id, &folder, &raw, flags, now())?;
                        if let Some(old) = replaces {
                            self.store.apply_op(&self.acc.id, &Op::Expunge { keys: vec![old], tidy: true })?;
                        }
                        return Ok(());
                    }
                    if let Some(Conn::Jmap(c)) = self.conn.as_mut() {
                        jmap::append(c, &self.jstate, &folder, &raw, &["$draft", "$seen"])?;
                        if let Some(old) = replaces {
                            jmap::apply_remote(c, &self.jstate, &Op::Expunge { keys: vec![old], tidy: true })?;
                        }
                        // Only the replaced copy's failure is the filing's, as on IMAP: logged, not fatal.
                        if !earlier.is_empty()
                            && let Err(e) = jmap::apply_remote(c, &self.jstate, &Op::Expunge { keys: earlier, tidy: true })
                        {
                            log::info!("{}: an earlier copy of a draft stays: {e}", self.acc.id);
                        }
                        return Ok(());
                    }
                    if let Some(Conn::Graph(c)) = self.conn.as_mut() {
                        crate::graph::append(c, &self.jstate, &folder, &raw)?;
                        if let Some(old) = replaces {
                            crate::graph::apply_remote(c, &self.jstate, &Op::Expunge { keys: vec![old], tidy: true })?;
                        }
                        if !earlier.is_empty()
                            && let Err(e) = crate::graph::apply_remote(c, &self.jstate, &Op::Expunge { keys: earlier, tidy: true })
                        {
                            log::info!("{}: an earlier copy of a draft stays: {e}", self.acc.id);
                        }
                        return Ok(());
                    }
                    if let Some(Conn::Ews(c)) = self.conn.as_mut() {
                        crate::ews::append(c, &self.jstate, &folder, &raw)?;
                        if let Some(old) = replaces {
                            crate::ews::apply_remote(c, &self.jstate, &Op::Expunge { keys: vec![old], tidy: true })?;
                        }
                        if !earlier.is_empty()
                            && let Err(e) = crate::ews::apply_remote(c, &self.jstate, &Op::Expunge { keys: earlier, tidy: true })
                        {
                            log::info!("{}: an earlier copy of a draft stays: {e}", self.acc.id);
                        }
                        return Ok(());
                    }
                    // A server without Drafts gets one, as it gets Sent Items (a draft was refused,
                    // and lost as Quatrelle closed): once its folders are known (those listed
                    // before, when this connection hasn't listed them yet).
                    if self.folders.is_empty()
                        && let Ok(listed) = self.store.load_folders(&self.acc.id)
                    {
                        self.folders = listed;
                    }
                    let missing = !self.folders.is_empty() && !self.folders.iter().any(|f| f.path == folder);
                    if missing && FolderRole::from_name(&folder, None) == FolderRole::Drafts {
                        filed = self.role_folder(FolderRole::Drafts, "Drafts")?.unwrap_or_else(|| folder.clone());
                    }
                    let trash = self.folders.iter().find(|f| f.role == FolderRole::Trash).map(|f| f.path.clone());
                    let c = self.client()?;
                    c.append(&filed, "\\Draft \\Seen", &raw)?;
                    if let Some(old) = replaces {
                        // Without UIDPLUS a plain EXPUNGE would take another program's
                        // marked-deleted mail too: only mark, and expunge when what's left is ours.
                        let message_id = quatrelle_mime::written_message_id(&raw);
                        copies::replace_copy(c, &[old], trash.as_deref(), &message_id)?;
                    }
                    Ok(())
                })();
                match r {
                    Ok(()) => {
                        forget_draft(&self.store, &self.acc.id, &raw_kept);
                        self.sync_one(&filed)
                    }
                    Err(e) => {
                        // Not lost: kept on this computer and saved when the account connects.
                        match keep_draft(&self.store, &self.acc.id, &folder, replaces_kept, raw_kept.clone()) {
                            Ok(()) => self.draft_notice(
                                "the draft couldn't be saved to the server; it's kept on this computer and saved there when the account connects",
                            ),
                            // Neither the server nor the disk: back to the screen, not lost.
                            Err(k) => self.sink.emit(Event::DraftReturned {
                                account: self.id(),
                                raw: raw_kept,
                                error: format!("{e}; and this computer's disk refused its copy: {k}"),
                                encrypt: false,
                            }),
                        }
                        self.failed(e);
                    }
                }
            }
            Job::FileMessages { folder, paths, .. } => self.file_messages(folder, paths),
            Job::Transfer { job } => self.transfer(job),
            Job::FlushOutbox { .. } => self.flush_outbox(),
            Job::SyncDav { .. } => self.sync_dav(),
            Job::SyncCalendars { calendars, .. } => self.sync_calendars(&calendars),
            Job::GetVacation { .. } => {
                let r = self.vacation(None);
                self.report_vacation(r, None);
            }
            Job::SetVacation { vacation, .. } => {
                let r = self.vacation(Some(&vacation));
                match r {
                    Ok(v) => self.report_vacation(Ok(v), None),
                    // Show what the server still has, with why the change failed.
                    Err(e) => {
                        let back = self.vacation(None);
                        self.report_vacation(back, Some(e.to_string()));
                    }
                }
            }
            Job::SetServerRules { rules, delete, categories, change, .. } => self.set_server_rules(rules, delete, categories, change),
            Job::GetServerRules { ours, categories, .. } => match self.read_server_rules(ours, &categories) {
                Ok((ids, others, cleared, watch)) => {
                    log::info!("{}: the server keeps {} rules ({} of ours, {} others)", self.id(), ids.len() + others.len(), ids.len(), others.len());
                    self.sink.emit(Event::ServerRules {
                        account: self.id(),
                        ids,
                        others,
                        cleared,
                        error: None,
                        watch,
                        read: true,
                        change: None,
                        now: None,
                    });
                }
                // Read by itself on connecting: one that fails (the server busy, a connection
                // dropped) is only logged — the list kept is still right, and a red "the server's
                // rules weren't changed" for a read nobody asked for was one more false alarm.
                Err(e) => {
                    log::warn!("{}: the server's rules couldn't be read: {e}", self.id());
                    if e.is_fatal() || e.is_refused_sign_in() {
                        self.failed(e);
                    }
                }
            },
            // The watch's other signals (auto-replies, delegates, permissions, hidden folders,
            // associated rule items when asked): each signal carries its own error, so one
            // refused operation doesn't hide the others — and none is read as "all is well".
            Job::AuditSignals { associated_rules, .. } => {
                if self.conn.is_none()
                    && let Err(e) = self.connect()
                {
                    log::warn!("{}: rule watch signals: {e}", self.id());
                }
                let signals = match self.conn.as_ref() {
                    Some(Conn::Ews(c)) => c.watch_signals(associated_rules),
                    _ => {
                        let e = "this server can't be asked for that (only Exchange can)".to_string();
                        quatrelle_model::organize::rulewatch::signals::Signals {
                            oof: quatrelle_model::organize::rulewatch::signals::Maybe::err(e.clone()),
                            delegates: quatrelle_model::organize::rulewatch::signals::Maybe::err(e.clone()),
                            permissions: quatrelle_model::organize::rulewatch::signals::Maybe::err(e.clone()),
                            hidden_folders: quatrelle_model::organize::rulewatch::signals::Maybe::err(e.clone()),
                            associated_rules: quatrelle_model::organize::rulewatch::signals::Maybe::err(e),
                        }
                    }
                };
                self.sink.emit(Event::SignalsFetched { account: self.id(), signals });
            }
            // The rule watch asked for this read: every answer is an event, a failure included —
            // the watch must be able to say « unavailable », and an error must never look like
            // « no rules » (and must never replace the baseline).
            Job::AuditRules { ours, categories, .. } => match self.read_server_rules(ours, &categories) {
                Ok((ids, others, cleared, watch)) => {
                    log::info!("{}: rule watch: the server keeps {} rules", self.id(), watch.len());
                    self.sink.emit(Event::ServerRules {
                        account: self.id(),
                        ids,
                        others,
                        cleared,
                        error: None,
                        watch,
                        read: true,
                        change: None,
                        now: None,
                    });
                }
                Err(e) => {
                    log::warn!("{}: rule watch: the server's rules couldn't be read: {e}", self.id());
                    self.sink.emit(Event::ServerRules {
                        account: self.id(),
                        ids: Vec::new(),
                        others: Vec::new(),
                        cleared: Vec::new(),
                        error: Some(e.to_string()),
                        watch: Vec::new(),
                        read: true,
                        change: None,
                        now: None,
                    });
                    if e.is_fatal() || e.is_refused_sign_in() {
                        self.failed(e);
                    }
                }
            },
            Job::SetServerRuleEnabled { id, enabled, ours, categories, change, .. } => {
                self.change_server_rule(&id, Some(enabled), false, ours, &categories, change)
            }
            Job::SetServerRule { id, rule, ours, categories, change, .. } => self.edit_server_rule(&id, &rule, ours, &categories, change),
            Job::DeleteServerRule { id, ours, categories, change, .. } => self.change_server_rule(&id, None, true, ours, &categories, change),
            // The changes queued after it run on this connection with Outlook's copy removed.
            Job::ReplaceOutlookRules { .. } => {
                if self.conn.is_none()
                    && let Err(e) = self.connect()
                {
                    log::warn!("{}: Outlook's copy of the rules: {e}", self.id());
                }
                if let Some(Conn::Ews(c)) = self.conn.as_ref() {
                    c.replace_outlook_rules();
                }
            }
            Job::FetchPhoto { email, contact, .. } => self.fetch_photo(&email, contact.as_deref()),
            Job::FetchEventFile { reference, ask, .. } => self.fetch_event_file(&reference, ask),
            Job::GetRooms { .. } => self.rooms(),
            Job::GetAvailability { emails, from, to, .. } => self.availability(&emails, from, to),
            Job::GetMailTips { from, recipients, ask, .. } => self.mail_tips(&from, &recipients, ask),
            Job::WorkTime { request, set, seen, .. } => self.work_time(request, set, seen),
            Job::ForwardEvent { id, item, to, .. } => self.forward_event(id, &item, &to),
            Job::ServerFolderSizes { .. } => self.folder_sizes(),
            Job::ListRecoverable { ask, offset, .. } => self.list_recoverable(ask, offset),
            Job::RestoreRecoverable { ask, ids, purge, .. } => self.restore_recoverable(ask, ids, purge),
            Job::FolderPermissions { ask, folder, set, seen, .. } => self.folder_permissions(ask, folder, set, seen),
            Job::CopyFolder { ask, from, to, after, validity, mark, made, retry, whole, messages, .. } => {
                self.copy_folder(copy_folder::Step { ask, from, to, after, validity, mark, made, retry, whole, messages })
            }
            Job::FindCertificates { emails, .. } => self.directory_certificates(&emails),
            Job::SearchDirectory { query, .. } => self.search_directory(&query),
            Job::ExpandList { address, item_id, .. } => self.expand_list(address, item_id),
            Job::FetchUrl { .. }
            | Job::FetchCalendar { .. }
            | Job::Discover { .. }
            | Job::FindKdcs { .. }
            | Job::CheckAccount { .. }
            | Job::SignIn { .. }
            | Job::ForgetSignIn { .. }
            | Job::RevokeSignIn { .. }
            | Job::ImportPst { .. }
            | Job::StopImport { .. }
            | Job::ResumeImport { .. }
            | Job::ReadMessageFile { .. }
            | Job::CompactDataFile { .. }
            | Job::AskLlm { .. }
            | Job::ListLlmModels { .. }
            | Job::SetLlmKey { .. }
            | Job::WebexSignIn { .. }
            | Job::WebexSignOut
            | Job::SetWebexSecret { .. }
            | Job::WebexCreate { .. }
            | Job::WebexUpdate { .. }
            | Job::WebexDelete { .. }
            | Job::NextcloudCheck { .. }
            | Job::NextcloudSignIn { .. }
            | Job::NextcloudCancelSignIn { .. }
            | Job::NextcloudSignInPassword { .. }
            | Job::NextcloudSignOut { .. }
            | Job::TalkCreate { .. }
            | Job::TalkUpdate { .. }
            | Job::TalkDelete { .. }
            | Job::Teams { .. }
            | Job::Talk { .. }
            | Job::Cloud { .. }
            | Job::LocalFolderSizes { .. }
            | Job::ExportPst { .. }
            | Job::ImportIdentity { .. }
            | Job::ForgetIdentity { .. }
            | Job::ForgetOlderIdentity { .. }
            | Job::UseOlderIdentity { .. }
            | Job::Protect { .. }
            | Job::Decrypt { .. }
            | Job::SealDraft { .. }
            | Job::CheckRevocation { .. }
            | Job::FindHeldKeys { .. }
            | Job::UseHeldKey { .. }
            | Job::Pgp { .. }
            | Job::CheckUpdates
            | Job::StopSearch => {}
            Job::Archive { keys, to_account, to_folder, .. } => self.archive(keys, to_account, to_folder),
            Job::PutBack { keys, to_folder, .. } => self.put_back(keys, to_folder),
            Job::Start { .. }
            | Job::SmtpPassword { .. }
            | Job::Remove { .. }
            | Job::HandOverOutbox { .. }
            | Job::WorkOffline { .. }
            | Job::SetSync { .. } => {}
        }
    }

    /// The picture kept for a person: the one their contact item carries (`contact`), or else
    /// the one the directory keeps for their address. None is an answer too (the person simply
    /// has no picture, or the server doesn't keep them).
    pub(super) fn fetch_photo(&mut self, email: &str, contact: Option<&str>) {
        let r = (|| -> Result<(String, Vec<u8>)> {
            if self.conn.is_none() {
                self.connect()?;
            }
            if let Some(id) = contact {
                let own = match self.conn.as_mut() {
                    Some(Conn::Ews(c)) => c.contact_photo(id),
                    Some(Conn::Graph(c)) => c.contact_photo(id),
                    _ => Err(NetError::No("this server keeps no contact pictures".into())),
                };
                // A contact without a picture of its own may still have one in the directory.
                match own {
                    Ok(p) => return Ok(p),
                    Err(NetError::No(_)) => {}
                    Err(e) => return Err(e),
                }
            }
            match self.conn.as_mut() {
                Some(Conn::Ews(c)) => c.user_photo(email),
                Some(Conn::Graph(c)) => c.user_photo(email),
                _ => Err(NetError::No("this server keeps no pictures".into())),
            }
        })();
        let (media, data, error) = match r {
            Ok((media, data)) => (media, data, None),
            Err(e) => {
                let said = e.to_string();
                // The connection lost or the sign-in refused is the account's, as when a message
                // is opened: left unsaid, "Connecting…" stayed up for good.
                if e.is_fatal() || e.is_refused_sign_in() {
                    self.failed(e);
                }
                (String::new(), Vec::new(), Some(said))
            }
        };
        // Said in the log either way: "why is there no picture?" is answered without a debugger.
        match &error {
            Some(e) => log::info!("picture of {email}: none ({e})"),
            None => log::info!("picture of {email}: {} bytes, {media}", data.len()),
        }
        self.sink.emit(Event::Photo { email: email.to_string(), media, data, error });
    }

    /// Read (and first change, when `set`) the automatic replies: JMAP's own, or a Sieve script
    /// through ManageSieve on the IMAP host.
    pub(super) fn vacation(&mut self, set: Option<&quatrelle_model::job::Vacation>) -> Result<quatrelle_model::job::Vacation> {
        // Not connected: one try, and a failure shows as the account's status (it said
        // "Connecting…" for good when the vacation page was opened on an account that can't).
        // (The second connection asks ManageSieve straight away: it needs no IMAP session.)
        if self.conn.is_none() && (self.main.is_none() || self.acc.is_api()) {
            if self.auth_failed {
                return Err(NetError::Refused("it shows once the account is connected".into()));
            }
            if let Err(e) = self.connect() {
                if self.main.is_some() {
                    return Err(e);
                }
                self.connect_failed(e);
                return Err(NetError::Refused("it shows once the account is connected".into()));
            }
        }
        if let Some(Conn::Pop) = &self.conn {
            return Err(NetError::No("POP accounts have no automatic replies on the server".into()));
        }
        if let Some(Conn::Jmap(c)) = &self.conn {
            if let Some(v) = set {
                c.set_vacation(v)?;
            }
            return c.vacation();
        }
        if let Some(Conn::Graph(c)) = &self.conn {
            if let Some(v) = set {
                c.set_vacation(v)?;
            }
            return c.vacation();
        }
        if let Some(Conn::Ews(c)) = &self.conn {
            if let Some(v) = set {
                c.set_vacation(v)?;
            }
            return c.vacation();
        }
        let secret = self.secret()?;
        let user = if self.acc.username.is_empty() { self.acc.email.clone() } else { self.acc.username.clone() };
        let mut s = crate::sieve::Client::connect(&self.acc.imap, self.sieve_port).map_err(|e| match e {
            NetError::Io(_) => NetError::No("this server doesn't offer automatic replies (no ManageSieve)".into()),
            e => e,
        })?;
        s.addresses = self.own_addresses();
        if self.acc.oauth.is_some() {
            s.login_xoauth2(&user, &secret)?;
        } else {
            s.login(&user, &secret)?;
        }
        if let Some(v) = set {
            s.set_vacation(v)?;
        }
        let v = s.vacation();
        s.logout();
        v
    }

    /// The account's addresses, its automatic replies answering mail to each (issue #330): its own
    /// and the others mail was sent from through it. Junk is left out by the script.
    pub(super) fn own_addresses(&self) -> Vec<String> {
        let others = self.acc.send_from.iter().filter_map(|f| quatrelle_model::addr::parse_list(f).ok()).flatten().map(|a| a.email);
        std::iter::once(self.acc.email.clone()).chain(others).collect()
    }

    pub(super) fn report_vacation(&self, r: Result<quatrelle_model::job::Vacation>, failed: Option<String>) {
        let (vacation, error) = match r {
            Ok(v) => (Some(v), failed),
            Err(e) => (None, Some(failed.unwrap_or_else(|| e.to_string()))),
        };
        self.sink.emit(Event::Vacation { account: self.id(), vacation, error });
    }
}
