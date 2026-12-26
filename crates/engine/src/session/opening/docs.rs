// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The session's documents, read as it opens: the rules and the snoozed mail, the contacts, the
//! marks still due, the list of accounts and each account's folders.

use super::*;
use crate::session::writing::PENDING_REPLY_ALL;

/// What an account whose folder list is damaged says (the file is left as it is): its server's
/// next listing makes it again.
pub(crate) const FOLDERS_DAMAGED: &str = "this account's list of folders is damaged and is read again from the server";
/// What an account with no server (POP, on this computer) whose folder list is damaged says before
/// why: nothing makes it again, and nothing is written over it.
pub(crate) const FOLDERS_DAMAGED_HERE: &str = "this account's list of folders is damaged, so nothing is filed in it for now";

impl Session {
    /// Reads what the data folder keeps for the session, as it opens.
    pub(in crate::session) fn load_documents(&mut self) {
        let mut why = None;
        let mut marks_unread = false;
        // The accounts whose folder list is damaged: who, what was said, and whether a server lists.
        let mut damaged: Vec<(String, String, bool)> = Vec::new();
        // What a rule answers with is looked at as the rules are read.
        self.load_templates();
        self.load_rules_and_snoozes();
        self.load_signatures();
        self.load_follow_ups();
        self.load_drafts_done();
        self.load_cloud_unshares();
        self.load_cloud_sent();
        self.load_talk_made();
        if let Some(store) = &self.store {
            self.contacts = Contacts::load(store);
            match store.load_doc_strict::<Vec<(u64, MessageKey, Flag)>>(PENDING_MARKS) {
                Ok(marks) => self.pending_marks = marks.into_iter().map(|(id, k, f)| (id, (k, f, false))).collect(),
                Err(e) => {
                    // The Replied and Forwarded flags replies in the Outbox owe: ones owed from
                    // now on are set if they go before Quatrelle closes. A damaged file is kept
                    // whole beside (`.bad`) and the list starts again, saved as it grows; one that
                    // can't be read, or can't be kept aside, is never saved over. Said either
                    // way: what they answer may never show as answered.
                    log::warn!("the flags owed by replies in the Outbox couldn't be read: {}", kind_of(&e));
                    let damaged = matches!(e, quatrelle_store::StoreError::Damaged { .. });
                    if !damaged || store.set_doc_aside(PENDING_MARKS).is_err() {
                        self.docs_unread.insert(PENDING_MARKS);
                    }
                    marks_unread = true;
                }
            }
            // Which of those marks are replies to all, kept beside (1.5.0 reads the marks alone):
            // read leniently, a damaged list set aside and read as none, ids no longer owed left
            // out. Either way the original is marked replied to. One that can't be read isn't
            // saved over.
            match store.load_doc::<Vec<u64>>(PENDING_REPLY_ALL) {
                Ok(ids) => {
                    for id in ids.iter().take(1000) {
                        if let Some((_, Flag::Answered, all)) = self.pending_marks.get_mut(id) {
                            *all = true;
                        }
                    }
                }
                Err(e) => {
                    log::warn!("the replies to all owed by replies in the Outbox couldn't be read: {}", kind_of(&e));
                    self.docs_unread.insert(PENDING_REPLY_ALL);
                }
            }
            // Never taken for none: with none shown, the first change saved would write one
            // account over the others, whose data files would then be nobody's.
            let accounts = match store.load_accounts() {
                Ok(list) => list,
                Err(e) => {
                    log::warn!("the list of accounts can't be read: {}", kind_of(&e));
                    why = Some(e.to_string());
                    Vec::new()
                }
            };
            for config in accounts {
                // Online only: held in memory from the start (anything left on disk goes). A
                // cache that's only read is left as it is.
                if config.keeps_online()
                    && !store.only_reads()
                    && let Err(e) = store.set_online_only(&config.id, true)
                {
                    log::warn!("{}: couldn't be kept online only: {e}", config.id);
                }
                // Never taken for none: the account opens with no folders shown, its file left as
                // it is, and it's said.
                let mut folders = match store.load_folders(&config.id) {
                    Ok(folders) => folders,
                    Err(e) => {
                        log::warn!("{}: the folder list can't be read: {}", config.id, kind_of(&e));
                        if matches!(e, quatrelle_store::StoreError::Damaged { .. }) {
                            let who = if config.email.is_empty() { config.id.clone() } else { config.email.clone() };
                            damaged.push((who, e.to_string(), config.is_local() || config.pop.is_some()));
                        }
                        Vec::new()
                    }
                };
                // A folder belongs to the account it's kept with (a data file brought in from
                // another account once kept that one's name).
                for f in &mut folders {
                    if f.account != config.id {
                        f.account.clone_from(&config.id);
                    }
                }
                quatrelle_model::arrange_folders(&mut folders, config.root_folder.as_deref(), config.is_imap());
                self.accounts.push(AccountState {
                    config,
                    folders,
                    status: SyncStatus::Offline,
                    quota: None,
                    vacation: VacationState::Unknown,
                    shared_refused: Vec::new(),
                    trash_refused: Vec::new(),
                    connections: Vec::new(),
                });
            }
        }
        self.load_unsent_rules();
        self.turn_off_losing();
        self.load_held();
        if marks_unread {
            self.notice("What replies waiting in the Outbox answer couldn't be read: that mail may not be marked as answered", true);
        }
        if let Some(why) = why {
            self.notice_with("the list of accounts couldn't be read, so it isn't saved: {error}", &[("error", &why)], true);
            self.accounts_unread = Some(why);
        }
        for (who, e, here) in damaged {
            let said = if here { format!("{FOLDERS_DAMAGED_HERE}: {e}") } else { FOLDERS_DAMAGED.to_string() };
            self.notice_with("{who}: {error}", &[("who", &who), ("error", &said)], true);
        }
    }
}

/// What kind of trouble a read had, for the log (never the file's words: they can name it).
fn kind_of(e: &quatrelle_store::StoreError) -> String {
    match e {
        quatrelle_store::StoreError::Io { source, .. } => source.kind().to_string(),
        quatrelle_store::StoreError::Damaged { .. } => "damaged".into(),
        _ => "other".into(),
    }
}
