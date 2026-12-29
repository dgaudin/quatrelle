// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The session: what the network side reports, applied.

use super::*;

impl Session {
    /// Apply an event from the network layer.
    pub fn apply(&mut self, e: Event) {
        self.stir();
        // Only an event that can change what the To-Do List and the reminders read moves the
        // stamp: a status line, a fetched body or a search result doesn't.
        if matches!(
            e,
            Event::Folders { .. }
                | Event::Archived { .. }
                | Event::PutBack { .. }
                | Event::FolderChanged { .. }
                | Event::FolderSynced { .. }
                | Event::OpFailed { .. }
                | Event::OpsSetAside { .. }
                | Event::MessagesFiled { .. }
                | Event::MessageFileRead { .. }
                | Event::DavSynced { .. }
                | Event::Categories { .. }
                | Event::Transfer { .. }
        ) {
            self.mail_stamp = self.mail_stamp.wrapping_add(1);
        }
        // A folder's list changed on disk: its disk-read list for the To-Do List is stale.
        let written = match &e {
            Event::FolderChanged { account, folder } | Event::FolderSynced { account, folder, .. } => {
                self.disk_folder_changed(account, folder);
                self.drafts_listed(account, folder, matches!(&e, Event::FolderChanged { .. }));
                Some((account.clone(), folder.clone()))
            }
            _ => None,
        };
        // The certificate or key awaited came, or won't: a draft to be encrypted no longer waits.
        if let Event::Identity { account, .. } | Event::PgpKeys { account, .. } = &e {
            self.keys_coming.remove(account);
        }
        match e {
            e @ (Event::Identity { .. }
            | Event::Protected { .. }
            | Event::Decrypted { .. }
            | Event::Revocation { .. }
            | Event::HeldKeys { .. }
            | Event::DirectoryCertificates { .. }
            | Event::PgpKeys { .. }
            | Event::PgpDecrypted { .. }
            | Event::PgpBackedUp { .. }) => self.apply_smime(e),
            Event::Archived { account, moved, kept } => self.archived(&account, moved, kept),
            Event::PutBack { account, back, kept } => {
                self.put_back_done(&account, back, kept);
                self.take_in_held();
            }
            Event::DirectoryPeople { account, query, people, more, error } => self.apply_directory(account, query, people, more, error),
            Event::Directory { account, ask, answer } => self.apply_browsed(account, ask, answer),
            Event::ListExpanded { account, address, item_id, members, more, total, error } => {
                self.list_expanded(&account, address, item_id, members, more, total, error)
            }
            Event::Status { account, status } => {
                // Show more ended (with nothing new, or failing): its footer can be asked again.
                if !matches!(status, SyncStatus::Syncing { .. } | SyncStatus::Connecting)
                    && self.showing_more.as_ref().is_some_and(|(a, _)| *a == account)
                {
                    self.showing_more = None;
                }
                // Refusals that need something done say so once, as they come: a proxy that splits
                // the sign-in (issue #372) is for whoever runs it to change.
                if let SyncStatus::Error { error } = &status
                    && (error.starts_with(quatrelle_model::MICROSOFT_IMAP_CLOSED)
                        || error.starts_with(quatrelle_model::MICROSOFT_NO_PASSWORDS)
                        || error.starts_with(quatrelle_model::PROXY_SPLIT))
                    && self.account(&account).is_some_and(|a| a.status != status)
                {
                    let who = self.account(&account).map(|a| a.config.email.clone()).unwrap_or_default();
                    self.notice_with("{who}: {error}", &[("who", &who), ("error", error)], true);
                }
                if let SyncStatus::NeedsPassword { error } = &status {
                    let (who, browser) = self.account(&account).map(|a| (a.config.email.clone(), a.config.oauth.is_some())).unwrap_or_default();
                    // An account that signs in in the browser has no password to ask for.
                    let values = [("who", who.as_str()), ("error", error.as_str())];
                    match (browser, error.is_empty()) {
                        (true, true) => self.notice_with("{who} needs you to sign in again", &values, true),
                        (true, false) => self.notice_with("{who} needs you to sign in again: {error}", &values, true),
                        (false, true) => self.notice_with("{who} needs its password", &values, true),
                        (false, false) => self.notice_with("{who} needs its password: {error}", &values, true),
                    }
                    if !browser
                        && !self.account(&account).is_some_and(|a| a.config.signs_in_with_session())
                        && self.asked_password.insert(account.clone())
                    {
                        self.ask_password.push(account.clone());
                    }
                }
                // Coming online, not every "Online" after it: the sync says it after each folder
                // and each check for new mail (Syncing, then Online, every half minute), and the
                // rules were read (and a refused one sent again) that often — over a hundred
                // times a pass on a big mailbox. Losing the server starts it over.
                if matches!(
                    status,
                    SyncStatus::Offline
                        | SyncStatus::Connecting
                        | SyncStatus::Error { .. }
                        | SyncStatus::NeedsPassword { .. }
                        | SyncStatus::NeedsTrust { .. }
                ) {
                    self.rules_asked.remove(&account);
                    self.rules_online.remove(&account);
                }
                // A server proposed another domain: the account waits for the user's answer, and the
                // question is asked once while Quatrelle runs (`ask_trust_once`).
                if let SyncStatus::NeedsTrust { site } = &status
                    && self.account(&account).is_some()
                {
                    self.ask_trust_once(&account, site);
                }
                let online = matches!(status, SyncStatus::Online { .. }) && self.rules_online.insert(account.clone());
                // A server that has started syncing is readable: its rules are asked for then,
                // not once the whole mailbox (public folders and all) has been walked — that
                // takes minutes, and the Rules dialog would sit empty until then.
                let connecting = matches!(status, SyncStatus::Syncing { .. }) && self.rules_asked.insert(account.clone());
                // Its mail synced in full: an Inbox empty until now (so never said to have
                // changed) is marked, so its first message counts as arriving, not as the backlog.
                if matches!(status, SyncStatus::Online { .. }) {
                    self.mark_inbox(&account);
                    self.mark_sent();
                }
                let connected = matches!(status, SyncStatus::Online { .. });
                let stopped = matches!(status, SyncStatus::Offline);
                if let Some(a) = self.account_mut(&account) {
                    a.status = status;
                }
                // A folder copy's step went with a connection stopped; one waiting goes on.
                if stopped {
                    self.copies_stopped(&account);
                    self.transfers_stopped(&account);
                    self.rules_out_lost(&account);
                    self.rules_fetch_lost(&account);
                }
                // Once a day, mail older than the account's age is looked for (archiving by age).
                if connected {
                    self.consider_age(&account);
                    self.step_copies();
                    self.resume_transfers(Some(&account));
                }
                // Rules made while the account was offline reach its server now it's connected,
                // and the ones it keeps that Quatrelle didn't make are listed.
                if online || connecting {
                    self.resend_server_rules(&account);
                    self.refresh_server_rules(&account);
                }
                // Its Nextcloud, if a check failed for want of the network, is asked again now.
                if online {
                    self.nextcloud_check_now(&account);
                }
                // Its automatic replies, once it's connected (issue #330): while they're on, the
                // window says so, as Outlook does for Exchange. Exchange (on site or grommunio),
                // Graph and JMAP: asked once, on the account's own connection. Not IMAP's
                // ManageSieve at every start: a server that doesn't answer on its port would hold
                // the quick jobs up behind it; its replies are said once read (File › Info) or set.
                if online
                    && self.account(&account).is_some_and(|a| matches!(a.vacation, VacationState::Unknown) && !a.is_local() && a.config.is_api())
                {
                    let _ = self.load_vacation(&account);
                }
            }
            Event::Folders { account, mut folders } => {
                // They're this account's, whatever name they were kept under.
                for f in &mut folders {
                    if f.account != account {
                        f.account.clone_from(&account);
                    }
                }
                let (root, imap) = self.account(&account).map(|a| (a.config.root_folder.clone(), a.config.is_imap())).unwrap_or_default();
                quatrelle_model::arrange_folders(&mut folders, root.as_deref(), imap);
                // The pool counts a folder as it syncs it, and lists them all again now and then
                // (Drafts made, a draft's folder synced) with the others' counts from their last
                // sync, from before mail read here since reached the server: a count it reports
                // unchanged is no news, and the one counted here stands, until the folder is
                // synced (`FolderChanged`).
                let here: HashMap<String, (u32, u32)> =
                    self.account(&account).map(|a| a.folders.iter().map(|f| (f.path.clone(), (f.unread, f.total))).collect()).unwrap_or_default();
                for f in &mut folders {
                    let now = (f.unread, f.total);
                    let key = (account.clone(), f.path.clone());
                    let synced = self.counts_stale.remove(&key);
                    let before = self.reported_counts.insert(key, now);
                    if before == Some(now)
                        && !synced
                        && let Some(&(unread, total)) = here.get(&f.path)
                    {
                        (f.unread, f.total) = (unread, total);
                    }
                }
                let first = self.account(&account).is_some_and(|a| a.folders.is_empty());
                if let Some(a) = self.account_mut(&account) {
                    a.folders = folders;
                }

                // A view on a folder that no longer exists falls back to the Inbox.
                let missing = matches!(&self.view, View::Folder { account: va, folder } if *va == account && self.folder(va, folder).is_none());
                if missing {
                    let inbox =
                        self.account(&account).and_then(|a| a.folder(FolderRole::Inbox)).map(|f| f.path.clone()).unwrap_or_else(|| "INBOX".into());
                    self.open_view(View::Folder { account: account.clone(), folder: inbox });
                } else if first {
                    self.refresh_list();
                }
                self.lists_keep_listed(&account);
                self.mark_junk(&account);
                // The folder list comes again every few seconds, mostly the same: the search
                // index follows what changed in it (the list shows the search again then), rather
                // than starting over.
                if self.rescope_index() && self.search.is_some() {
                    self.refresh_list();
                }
                self.follow_public_favorites();
            }
            Event::FolderChanged { account, folder } => match self.echo_of(&account, &folder) {
                // The echo of a flag or category changed here: the folder in memory has it already.
                mailboxes::Echo::Kept => {}
                // A move or delete made here, on disk now: read again, its count no news.
                mailboxes::Echo::Made => self.folder_changed(&account, &folder),
                // Synced, or changed on disk otherwise: the next count reported for it is news,
                // whatever it is (a mark undone on another device comes back this way). The count
                // last reported is kept, for a change the server refuses.
                mailboxes::Echo::None => {
                    self.counts_stale.insert((account.clone(), folder.clone()));
                    self.folder_changed(&account, &folder);
                }
            },
            Event::FolderSynced { account, folder, change } => {
                // A sync that found mail changed: the next count reported for the folder is news.
                self.counts_stale.insert((account.clone(), folder.clone()));
                self.folder_synced(&account, &folder, *change)
            }
            Event::ServerSearched { account, query, keys, error, done } => {
                if let Some(ss) = self.server_search.as_mut().filter(|ss| ss.query == query) {
                    // What's found so far shows at once; the account is done at its last answer.
                    if done {
                        ss.pending = ss.pending.saturating_sub(1);
                    }
                    ss.found.extend(keys);
                    if let Some(e) = error {
                        let who = self.accounts.iter().find(|a| a.config.id == account).map(|a| a.config.email.clone()).unwrap_or(account);
                        if let Some(ss) = self.server_search.as_mut() {
                            ss.errors.push(format!("{who}: {e}"));
                        }
                    }
                    self.refresh_list();
                }
            }
            Event::DavSynced { account, mut sync } => {
                sync.withhold_private(self.pim.get(&account).map(|p| p.calendars.as_slice()).unwrap_or_default());
                self.apply_dav(&account, &sync);
                // A right to see a colleague's private items taken back: what was kept of them goes,
                // whether their calendar could be read again or not.
                if self.pim.get_mut(&account).is_some_and(quatrelle_model::pim::Pim::withhold_private) {
                    self.save_pim(&account);
                }
                // With its calendar, the work time its mailbox keeps (once an hour at most).
                self.read_mailbox_work(&account, false);
            }
            // A discovery during a sync named another domain: the mail goes on, the user is asked.
            Event::TrustAsked { account, site } => {
                if self.account(&account).is_some() {
                    self.ask_trust_once(&account, &site);
                }
            }
            Event::CalendarFetched { account, calendar, ics, etag, modified, unchanged, error } => {
                let read = match (ics, error) {
                    (_, Some(e)) => pim::web::WebRead::Failed(e),
                    (Some(ics), None) => pim::web::WebRead::Read { ics, etag, modified },
                    (None, None) if unchanged => pim::web::WebRead::Unchanged,
                    (None, None) => pim::web::WebRead::Failed("nothing came back".into()),
                };
                self.apply_web_calendar(&account, &calendar, read);
            }
            Event::Rooms { account, lists, rooms, error } => self.rooms_answered(&account, lists, rooms, error),
            Event::Availability { account, from, to, people, error } => self.availability_answered(&account, from, to, people, error),
            Event::MailTips { account, ask, tips, error } => self.mail_tips_answered(&account, ask, tips, error),
            Event::WorkTime { account, request, work, error, written } => self.mailbox_work_read(&account, request, work, error, written),
            Event::MessagesFiled { account, folder, added, failed } => {
                if self.filed.len() < 100 {
                    self.filed.push(Filed { account, folder, added, failed });
                }
            }
            Event::MsgSaved { ask, saved, failed } => self.msg_saved(ask, saved, failed),
            Event::MessageFileRead { path, raw } => self.message_file_read(&path, raw),
            Event::Imported { account, messages, skipped, total, folder, stopped, done, error } => {
                self.imported(accounts::ImportReport { account, messages, skipped, total, folder, stopped, done, error })
            }
            Event::CompactProgress { account, in_place, done, total } => self.compact_progress(&account, in_place, done, total),
            Event::Compacted { account, before, after, recompressed, no_room, error } => {
                self.compacted(&account, Compacted { account: String::new(), before, after, recompressed }, no_room, error)
            }
            Event::FolderSizes { account, server, folders, quota, error } => self.sizes_answered(&account, server, folders, quota, error),
            Event::Recoverable { account, ask, offset, items, more, error } => self.recoverable_listed(&account, ask, offset, items, more, error),
            Event::RecoverableDone { account, ask, done, purge, error } => self.recoverable_done(&account, ask, done, purge, error),
            Event::ShareInvitations { account, ask, read, done, error } => self.invitations_read(&account, ask, read, done, error),
            Event::Sharees { account, ask, found, error } => self.sharees_found(&account, ask, found, error),
            Event::Subscriptions { account, ask, folders, done, only, error } => self.subscriptions_read(&account, ask, folders, done, only, error),
            Event::FolderPermissions { account, ask, read, wrote, error } => self.permissions_read(&account, ask, read, wrote, error),
            Event::Delegates { account, ask, answer } => self.delegates_answered(&account, ask, *answer),
            Event::ReceivedFor { account, ask, told } => self.received_for_told(&account, ask, told),
            Event::AnsweredFor { account, ask, key, outcome, now } => self.answered_for(&account, ask, &key, outcome, now),
            Event::FolderCopied { account, ask, copied, last, validity, made, more, error, lost, mark, .. } => {
                self.folder_copied(&account, ask, copied, last, validity, made, more, error, lost, mark)
            }
            Event::LlmAnswered { id, text, error } => {
                if !self.scam_answered(id, &text, error.as_deref()) {
                    self.llm_answered(id, text, error);
                }
            }
            Event::LlmModels { url, models, error } => self.llm_models_answered(url, models, error),
            Event::WebexSignedIn { user, me, error } => self.webex_signed_in(user, me, error),
            Event::WebexCreated { ask, meeting, error } => self.webex_created(ask, meeting, error),
            Event::WebexUpdated { id, meeting, error } => self.webex_updated(&id, meeting, error),
            Event::WebexDeleted { error, .. } => self.webex_deleted(error),
            Event::NextcloudChecked { account, caps, error, token_user } => self.nextcloud_checked(&account, caps, error, token_user),
            Event::NextcloudSignedIn { account, server, user, error } => self.nextcloud_sign_in_done(&account, &server, user, error),
            Event::NextcloudSignedOut { account, error } => self.nextcloud_signed_out(&account, error),
            Event::TalkCreated { ask, meeting, error } => self.talk_created(ask, meeting, error),
            Event::TalkUpdated { link, error } => self.talk_updated(&link, error),
            Event::TalkDeleted { link, error } => self.talk_deleted(&link, error),
            Event::Teams { event } => self.teams_apply(event),
            Event::Talk { event } => self.talk_apply(event),
            Event::WebexChat { run, event } => self.webex_apply(run, event),
            Event::Cloud { event } => self.cloud_apply(event),
            Event::Transfer { event } => {
                self.transfer_event(event);
                self.take_in_held();
            }
            Event::Exported { account, messages, skipped, already, occurrences, replaced, done, error } => {
                self.exported(&account, messages, (skipped, already), (occurrences, replaced), done, error)
            }
            Event::Categories { account, categories } => self.take_master_categories(&account, categories),
            Event::Quota { account, used, limit } => {
                if let Some(a) = self.account_mut(&account) {
                    a.quota = Some((used, limit));
                }
            }
            Event::Connections { account, mut servers } => {
                if let Some(a) = self.account_mut(&account) {
                    servers.truncate(quatrelle_model::job::SERVERS_TOLD_MAX);
                    a.connections = servers;
                }
            }
            Event::SharedRefused { account, refused } => {
                if let Some(a) = self.account_mut(&account) {
                    // Only those still added, once each: as many as can be added at most.
                    let mut kept: Vec<(String, quatrelle_model::job::SharedRefusal)> = Vec::new();
                    for (who, why) in refused {
                        let added = a.config.shared_mailboxes.iter().any(|m| m.trim().eq_ignore_ascii_case(who.trim()));
                        if added && !kept.iter().any(|(k, _)| k.eq_ignore_ascii_case(&who)) {
                            kept.push((who, why));
                        }
                    }
                    a.shared_refused = kept;
                }
            }
            Event::Vacation { account, vacation, error } => {
                self.watch_vacation_read(&account, vacation.as_ref(), error.is_none());
                let mut failed = None;
                if let Some(a) = self.account_mut(&account) {
                    a.vacation = match (vacation, error) {
                        (Some(v), None) => VacationState::Loaded(Box::new(v)),
                        (Some(v), Some(e)) => {
                            // Read back after a change that failed: show what the server has.
                            failed = Some(e);
                            VacationState::Loaded(Box::new(v))
                        }
                        (None, e) => VacationState::Failed(e.unwrap_or_else(|| "this server doesn't offer automatic replies".into())),
                    };
                }
                if let Some(e) = failed {
                    self.notice_with("automatic replies weren't changed: {error}", &[("error", &e)], true);
                }
            }
            Event::SignalsFetched { account, signals } => {
                self.rulewatch_signals_audit(&account, signals);
            }
            Event::RulesNotRunning { account, not_running } => {
                // Said only while Quatrelle has rules there that are on: none, nothing stopped.
                let ours = self.rules.iter().any(|r| r.server && r.enabled && r.account.as_deref() == Some(account.as_str()));
                if not_running && ours {
                    self.rules_not_running.insert(account);
                } else {
                    self.rules_not_running.remove(&account);
                }
            }
            Event::OutlookRulesCopy { account, kept } => {
                if kept {
                    self.outlook_rules_copy.insert(account);
                } else {
                    self.outlook_rules_copy.remove(&account);
                }
            }
            // An account removed meanwhile keeps nothing.
            Event::ServerRules { account, .. } if self.account(&account).is_none() => {}
            Event::ServerRules { account, ids, others, cleared, error, watch, read, change, now } => {
                // The rule watch audits every rule the server listed (or says the read failed). A
                // change that failed, or was lost, lists none and read none.
                if change.is_none() || error.is_none() {
                    self.rulewatch_audit(&account, watch, error.clone());
                }
                // The rules the server keeps that Quatrelle didn't make (or no longer does):
                // listed as they are, whoever made them owns them.
                // A refusal says nothing of the rules the server keeps: the list stays as it was
                // (emptied, the rules made in Outlook vanished from the dialog each time).
                if error.is_none() {
                    log::info!("rules: {account} keeps {} rules made elsewhere", others.len());
                    self.foreign_rules.retain(|r| r.account != account);
                    self.foreign_rules.extend(others.into_iter().map(|mut r| {
                        r.account.clone_from(&account);
                        r
                    }));
                    self.foreign_rules.sort_by(|a, b| {
                        (a.account.as_str(), a.name.to_lowercase().as_str()).cmp(&(b.account.as_str(), b.name.to_lowercase().as_str()))
                    });
                }
                if let Some(e) = error {
                    // Another change after it on its way: that one's answer says what's shown.
                    let later = change.is_some_and(|n| self.own_rules_out_after(&account, n));
                    let asked = match change {
                        Some(n) if !read && organize::refused_for_good(&e) => self.rule_change_refused(&account, n, &e, now),
                        Some(n) => {
                            self.rule_change_unsent(&account, n);
                            Vec::new()
                        }
                        None => Vec::new(),
                    };
                    // A read that failed (the rule watch's, one an IMAP account without ManageSieve
                    // can't answer) changed nothing on the server: only the watch says it's
                    // unavailable. Told as rules not changed, it marked the rules waiting to go
                    // there as refused, though nothing was sent.
                    if read {
                        log::info!("rules: {account}'s rules couldn't be read: {e}");
                    } else {
                        self.server_rules_refused(&account, e, later, &asked);
                    }
                } else {
                    let sent = change.map(|n| self.rule_change_done(&account, n, &ids)).unwrap_or_default();
                    // Those removed there first: an id that comes back for a rule is the one it
                    // has, though it was the one to remove (the rule given again without it,
                    // written over the server's own).
                    let mut changed = self.rules_cleared(&account, &cleared, &ids, read);
                    // Keep the id the server gave each rule: it's what changes or removes it
                    // there next time (nothing else may touch it).
                    changed |= organize::take_ids(self.rules.iter_mut().filter(|r| r.account.as_deref() == Some(&account)), &ids, &sent);
                    // Only what changed goes to Exchange: ours that didn't aren't made elsewhere.
                    let ours = self.our_server_ids(&account);
                    self.foreign_rules.retain(|f| f.account != account || !ours.contains(&f.id));
                    if changed {
                        self.save_rules();
                    }
                }
            }
            Event::Photo { email, contact, media, data, error } => {
                // A picture (or the answer that there is none), kept so that whatever shows the
                // person doesn't ask again.
                let photo = (error.is_none() && !data.is_empty()).then(|| Photo { media, base64: quatrelle_model::vcard::base64_encode(&data) });
                self.photo_came(&email, contact.as_deref(), photo, error.as_deref());
            }
            Event::EventFile { ask, data, error } => self.event_file_came(ask, data, error),
            Event::FileNames { names } => self.file_names_told(names),
            Event::SearchCut { query, .. } => self.search_cut_short(&query),
            Event::Found { account, query, items, error } => self.found_by_server(&account, &query, items, error),
            Event::Older { account, folder, items, more, error } => self.older_from_server(&account, &folder, items, more, error),
            Event::Voted { key, choice, error } => self.voted(&key, &choice, error),
            // Older mail read on the server is shown, not kept (nor indexed).
            Event::Body { key, raw } if self.is_older(&key) => {
                self.hold_if_not_kept(&key, &raw);
                self.source_arrived(&key, &raw);
                // The open message's: parsed on another thread, where the window has one.
                if !self.defer_arrived(&key, &raw) {
                    self.show_body(&key, &raw);
                }
            }
            Event::Body { key, raw } => {
                self.hold_if_not_kept(&key, &raw);
                self.source_arrived(&key, &raw);
                if !self.defer_arrived(&key, &raw) {
                    self.show_body(&key, &raw);
                }
                self.index_body(&key, &raw);
                self.downloaded(&key, true);
                self.scam_body(&key, Some(&raw));
                self.read_arrived(&key, &raw);
                self.mentioned_arrived(&key, &raw);
                self.invitation_body(&key);
                self.rules_body(&key, &raw);
                self.tracked_body(&key, true);
            }
            Event::Filled { summary } => self.filled(*summary),
            Event::TextFirst { key, raw } => self.show_text_first(&key, &raw),
            Event::BodyFailed { key, error } => {
                self.source_failed(&key, &error);
                for w in self.windows.iter_mut().filter(|w| w.key == key && (w.parsed.is_none() || w.text_first)) {
                    w.error = Some(error.clone());
                }
                if let Some(r) = self.reading.as_mut()
                    && r.key == key
                {
                    r.error = Some(error);
                }
                self.downloaded(&key, false);
                self.scam_body(&key, None);
                self.rules_body_failed(&key);
                self.tracked_body(&key, false);
            }
            // One of a mail merge's: counted with the others, how it ended said once for all.
            Event::Sent { account, id } | Event::SendFailed { account, id, .. } | Event::Queued { account, id, .. }
                if self.mailing_moved(&account, id) => {}
            Event::MailingsChanged { .. } => self.mailings_changed(),
            Event::MailingWaits { account, mailing, error, again } => {
                self.offer_graph(&account, &error);
                self.mailing_waits(mailing, &error, again);
            }
            Event::Sent { id, .. } => {
                self.key_attached_sent(id);
                if let Some(c) = self.compose_by_id(id) {
                    self.finish_sent(&c, true);
                } else if !self.rule_mail_sent(id) {
                    self.notice("Message sent", false);
                }
                // Delivered from the Outbox: set the flag it owed.
                if let Some((key, flag, all)) = self.pending_marks.remove(&id) {
                    self.save_pending_marks();
                    self.mark_original(key, flag, all);
                }
                self.after_outbox_change();
            }
            Event::OutboxHandedOver { account, from, moved, error } => self.outbox_handed_over(&account, &from, moved, error),
            Event::ServerHolds { account, id, at } => self.server_holds(&account, id, at),
            Event::Queued { account, id, error } => {
                self.offer_graph(&account, &error);
                if let Some(c) = self.compose_by_id(id) {
                    // It's safe in the Outbox: as far as the user is concerned, the message is done
                    // (a Replied/Forwarded flag stays owed until delivery).
                    self.finish_sent(&c, false);
                    self.notices.pop();
                    self.notice("Saved in the Outbox: it will be sent when you're back online", false);
                } else {
                    log::info!("outbox {id}: still waiting ({error})");
                    self.kept_from_server(&account, id);
                }
                self.after_outbox_change();
            }
            Event::SendFailed { account, id, error, unconfirmed } => {
                self.offer_graph(&account, &error);
                // Closed while it was being sent: open again, to be sent again or kept.
                self.back_from_sent_away(id);
                if let Some(c) = self.compose.iter_mut().chain(self.composes.iter_mut()).find(|c| c.id == id) {
                    c.sending = false;
                    c.error = Some(error.clone());
                    c.maybe_sent = unconfirmed;
                }
                if !self.rule_mail_failed(id, &error) {
                    // The server never said whether it took it: it may have gone, never "Not sent".
                    if unconfirmed {
                        self.notice_with("It may have been sent: {error}", &[("error", &error)], true);
                    } else {
                        self.notice_with("Not sent: {error}", &[("error", &error)], true);
                    }
                }
                self.after_outbox_change();
            }
            Event::NoReceipts { account, id } => self.no_receipts(&account, id),
            Event::DraftReturned { account, raw, error, encrypt } => {
                self.draft_word(&account, false);
                self.draft_returned(&account, &raw, &error, encrypt)
            }
            Event::ArchiveTags { account, tags } => self.tags_told(account, tags),
            Event::ArchiveTagRead { key, tag, date, retention_tag, retention_date } => {
                self.tag_read(key, (tag, date), (retention_tag, retention_date))
            }
            Event::OpFailed { account, op, error } => {
                self.policy_failed(&account, &op);
                self.category_refused(&account, &op);
                // A group's move the server refused: its order isn't on its way any more.
                if matches!(op, Op::MoveCalendarGroup { .. }) {
                    self.group_order_waiting.remove(&account);
                }
                // What it counted here (a message read) didn't happen: the folders it names count
                // as the server last said, which the sync that follows may not say again (its
                // count unchanged, it reports none).
                let mut folders: BTreeSet<String> = op.keys().iter().filter(|k| k.account == account).map(|k| k.folder.clone()).collect();
                if let Op::Move { to, .. } = &op {
                    folders.insert(to.clone());
                }
                for f in folders {
                    let reported = self.reported_counts.get(&(account.clone(), f.clone())).copied();
                    if let (Some((unread, total)), Some(a)) = (reported, self.account_mut(&account))
                        && let Some(folder) = a.folders.iter_mut().find(|x| x.path == f)
                    {
                        (folder.unread, folder.total) = (unread, total);
                    }
                }
                // Mail of another mailbox its server wouldn't put in that mailbox's Deleted Items:
                // it comes back (its folder read again), and the window asks whether to delete it
                // for good, which is the question that says what happened. That refusal only: any
                // other failure of the change is one not kept, said below.
                if let Op::MoveToDeletedItems { keys } = &op
                    && error == quatrelle_model::job::TRASH_REFUSED
                {
                    log::info!("{account}: the server wouldn't put {} message(s) in Deleted Items: {error}", keys.len());
                    self.trash_refused(&account, keys);
                // A subject the server wouldn't take: the one it has shown again (issue #392).
                } else if matches!(op, Op::SetSubject { .. }) {
                    self.subject_failed(&account, &op, &error);
                } else if op.is_tidying() {
                    self.tidying_failed(op.keys());
                } else {
                    self.notice_with("A change wasn't kept: {error}", &[("error", &error)], true);
                }
            }
            Event::Replaced { from, to, kept } => self.replaced(from, to, kept),
            Event::OpsSetAside { account, count } => {
                // What they made here isn't the server's: none is waited on as an echo, and the
                // account's folders held in memory are read again.
                self.forget_echoes(&account);
                self.subjects_set_aside(&account);
                let count = count.to_string();
                self.notice_with(
                    "{count} changes made on this computer couldn't be read and weren't sent; they are kept aside, and what they changed may still show here",
                    &[("count", &count)],
                    true,
                );
                let held: Vec<String> = self.cache.keys().filter(|(a, _)| *a == account).map(|(_, f)| f.clone()).collect();
                for folder in held {
                    self.folder_changed(&account, &folder);
                }
            }
            Event::OpenUrl { url } => {
                if self.open_urls.len() < 8 {
                    self.open_urls.push(url);
                }
            }
            Event::SignedIn { account, user } => {
                // Who the browser signed in as, kept when it isn't the account's address: tried
                // when the mailbox won't open under that, and named when it still won't.
                let user = user.map(|u| u.trim().to_string()).filter(|u| !u.is_empty() && u.len() < 320);
                // A hint kept with the account: left as it was while the list of accounts can't be saved.
                let writable = self.accounts_writable();
                if let Some(a) = self.account_mut(&account) {
                    let other = user.filter(|u| !u.eq_ignore_ascii_case(&a.config.email));
                    let changed = a.config.oauth_user != other;
                    if changed && writable.is_ok() {
                        a.config.oauth_user = other.clone();
                    }
                    let config = a.config.clone();
                    let who = config.email.clone();
                    if changed {
                        match writable {
                            Ok(()) => {
                                let _ = self.save_accounts();
                            }
                            Err(e) => self.notice(e.to_string(), true),
                        }
                    }
                    let nextcloud = config.nextcloud.is_some();
                    self.jobs.push(Job::Start { account: config.clone(), password: None });
                    // A new sign-in is a new token: the account's Nextcloud is asked with it once.
                    if nextcloud {
                        self.jobs.push(Job::NextcloudCheck { account: config });
                    }
                    match other {
                        Some(o) => self.notice_with("{who} is signed in (as {user})", &[("who", &who), ("user", &o)], false),
                        None => self.notice_with("{who} is signed in", &[("who", &who)], false),
                    }
                }
            }
            Event::AccountChecked { check, incoming, outgoing } => self.account_checked(check, incoming, outgoing),
            Event::KdcsProposed { email, proposal } => self.kdcs_proposed(email, proposal),
            Event::SignInPageFound { find, email, issuer, password } => self.sign_in_page_found(find, email, issuer, password),
            Event::Discovered { email, config, source, unverified } => {
                let email = email.trim().to_ascii_lowercase();
                if unverified && config.is_some() {
                    self.discovered_unverified.insert(email.clone());
                } else {
                    self.discovered_unverified.remove(&email);
                }
                self.discovered.insert(email, Some((config.map(|c| *c), source)));
            }
            Event::Releases { releases, error } => {
                self.update = match error {
                    Some(e) => UpdateCheck::Failed(e),
                    None => match newer_release(env!("CARGO_PKG_VERSION"), self.build_sha.as_deref(), &releases, self.updates_stable_only) {
                        Some(r) => UpdateCheck::Available(r.clone()),
                        None => UpdateCheck::UpToDate(releases.first().map(|r| r.tag.clone()).unwrap_or_default()),
                    },
                };
            }
            Event::Fetched { url, data, error } => {
                let p = match (data, error) {
                    (Some(d), _) => Picture::Ready(Arc::new(d)),
                    (None, e) => Picture::Failed(e.unwrap_or_default()),
                };
                let signature = self.signatures.iter().any(|s| s.raw_html.contains(url.split('?').next().unwrap_or(&url)));
                self.pictures.insert(url, p);
                if signature {
                    self.keep_signature_pictures();
                }
            }
            Event::Notice { account, message } => {
                // A change that failed among them: what the account says changed next is read.
                self.forget_echoes(&account);
                // Said whole when no account says it (an export, the keychain).
                match self.account(&account).map(|a| a.config.email.clone()).filter(|w| !w.is_empty()) {
                    Some(who) => self.notice_with("{who}: {error}", &[("who", &who), ("error", &message)], true),
                    None if account.is_empty() => self.notice(message, true),
                    None => self.notice_with("{who}: {error}", &[("who", &account), ("error", &message)], true),
                }
            }
            Event::DraftNotice { account, message } => {
                self.draft_word(&account, true);
                // After a draft saved on its own (#327): the message says it was saved.
                if self.quiet_saves.contains(&account) {
                    log::info!("{account}: {message}");
                } else {
                    let who = self.account(&account).map(|a| a.config.email.clone()).filter(|w| !w.is_empty()).unwrap_or_else(|| account.clone());
                    self.notice(format!("{who}: {message}"), true);
                }
            }
        }
        // The network side wrote a folder's list: the mentions marked in it here stand.
        if let Some((account, folder)) = written {
            self.mentions_written_over(&account, &folder);
            self.drop_drafts_done(&account, &folder);
            self.refused_folder_read(&account, &folder);
        }
        // What came into the cache meanwhile, read by the fraud watch (here when the window has
        // no lane for it).
        self.read_arrivals_here();
    }
}

impl Session {
    /// The categories an account's server keeps (Exchange's and Microsoft 365's master list, as Outlook made them):
    /// each takes the colour Outlook gives it, and one not made here joins the list (as
    /// Outlook's Categorize lists the master list), unless it was deleted here or the list is full
    /// ([`organize::MAX_CATEGORIES`]: a mailbox that refuses its list gives the names its mail carries, which
    /// others choose). Those made here only stay.
    fn take_master_categories(&mut self, account: &str, categories: Vec<(String, Option<u8>)>) {
        let mut changed = 0usize;
        for (name, color) in categories.into_iter().take(organize::MAX_CATEGORIES) {
            let Some(name) = quatrelle_model::organize::category_name(&name).map(str::to_string) else { continue };
            let picked = self.category_color_of(&name);
            let kept_out = self.prefs.categories.len() >= organize::MAX_CATEGORIES || self.prefs.deleted_categories.contains(&name.to_lowercase());
            match self.prefs.categories.iter_mut().find(|c| c.name.eq_ignore_ascii_case(&name)) {
                Some(c) => {
                    if let Some(color) = color.filter(|col| *col != c.color) {
                        c.color = color;
                        changed += 1;
                    }
                }
                None if kept_out => {}
                None => {
                    self.prefs.categories.push(quatrelle_model::organize::Category::new(&name, color.unwrap_or(picked)));
                    changed += 1;
                }
            }
        }
        if changed > 0 {
            log::info!("{account}: {changed} categories taken from the server's list");
            self.revision = self.revision.wrapping_add(1);
        }
    }
}
