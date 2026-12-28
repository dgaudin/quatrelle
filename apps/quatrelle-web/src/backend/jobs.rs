// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! What each job does in the browser: over JMAP, or an answer that it needs the desktop app.

use super::*;

pub(super) fn sent_folder(sh: &Rcs, id: &str, given: Option<String>) -> Option<String> {
    given.or_else(|| sh.borrow().accounts.get(id).and_then(|a| a.folders.iter().find(|f| f.role == FolderRole::Sent).map(|f| f.path.clone())))
}

/// What S/MIME can't do in the browser: smart cards and the system's keychain.
pub(super) const BROWSER_SMIME: &str = "smart cards and the system's keychain are used by the Quatrelle desktop app, not in the browser";
/// Revocation servers don't let a web page ask them.
/// The local archive is the desktop app's: JMAP accounts aren't archived yet.
pub(super) const BROWSER_ARCHIVE: &str = "archiving mail on this computer is done by the Quatrelle desktop app, not in the browser";
pub(super) const BROWSER_REVOCATION: &str = "the browser can't ask a certificate's authority";
/// Copying a folder on its server and a folder's permissions are IMAP's and Exchange's; the
/// browser's accounts are JMAP, so the engine doesn't ask, but an answer keeps nothing waiting.
pub(super) const BROWSER_FOLDERS: &str = "this is done by the Quatrelle desktop app, not in the browser";

/// The answer to a job on Exchange's rules, which need the desktop app: to a change, by its
/// number, or a read (`None`).
pub(super) fn desktop_only_rules(account: String, change: Option<u64>) -> Event {
    Event::ServerRules {
        account,
        ids: Vec::new(),
        others: Vec::new(),
        cleared: Vec::new(),
        error: Some("rules can only be put on Exchange from the desktop app".into()),
        watch: Vec::new(),
        read: change.is_none(),
        change,
        now: None,
    }
}

pub(super) async fn job(sh: &Rcs, id: &str, j: Job) {
    let store = store(sh);
    match j {
        Job::CopyFolder { account, ask, from, to, validity, mark, made, .. } => {
            let error = Some(BROWSER_FOLDERS.to_string());
            emit(sh, Event::FolderCopied { account, ask, from, to, copied: 0, last: 0, validity, made, more: false, error, lost: false, mark });
        }
        Job::FolderPermissions { account, ask, .. } => {
            emit(sh, Event::FolderPermissions { account, ask, read: None, wrote: false, error: Some(BROWSER_FOLDERS.to_string()) });
        }
        Job::Delegates { account, ask, .. } => {
            let answer = quatrelle_engine::model::job::DelegatesAnswer { error: Some(BROWSER_FOLDERS.to_string()), ..Default::default() };
            emit(sh, Event::Delegates { account, ask, answer: Box::new(answer) });
        }
        Job::ReceivedFor { account, ask, messages, .. } => {
            let told = messages.into_iter().map(|(key, _)| (key, Err(BROWSER_FOLDERS.to_string()))).collect();
            emit(sh, Event::ReceivedFor { account, ask, told });
        }
        Job::AnswerFor { account, ask, key, .. } => {
            let outcome = quatrelle_engine::model::job::AnsweredFor::Refused(BROWSER_FOLDERS.to_string());
            emit(sh, Event::AnsweredFor { account, ask, key, outcome, now: None });
        }
        Job::FindSharees { account, ask, .. } => {
            emit(sh, Event::Sharees { account, ask, found: Default::default(), error: Some(BROWSER_FOLDERS.to_string()) });
        }
        Job::ShareInvitations { account, ask, .. } => {
            emit(sh, Event::ShareInvitations { account, ask, read: None, done: false, error: Some(BROWSER_FOLDERS.to_string()) });
        }
        Job::Subscriptions { account, ask, .. } => {
            let error = Some(BROWSER_FOLDERS.to_string());
            emit(sh, Event::Subscriptions { account, ask, folders: None, done: Vec::new(), only: None, error });
        }
        Job::SyncAll { .. } => {
            if client(sh, id).is_some() {
                sync_all(sh, id).await;
            } else {
                connect(sh, id).await;
            }
        }
        Job::SyncFolder { folder, .. } => sync_one(sh, id, &folder).await,
        Job::FetchBody { key } | Job::FetchTextFirst { key } => {
            let r = match client(sh, id) {
                Some(c) => match check_old_numbers(sh, id, &c, std::slice::from_ref(&key)).await {
                    Ok(()) => quatrelle_jmap::fetch_body(&c, &state(sh, id), &store, &key).await,
                    Err(e) => Err(e),
                },
                None => {
                    store.read_body(&key).map(|raw| (raw, None)).ok_or_else(|| Error::No("not downloaded yet, and the account is offline".into()))
                }
            };
            match r {
                Ok((raw, filled)) => {
                    emit(sh, Event::Body { key, raw });
                    if let Some(summary) = filled {
                        emit(sh, Event::Filled { summary: Box::new(summary) });
                    }
                }
                Err(e) => emit(sh, Event::BodyFailed { key, error: e.to_string() }),
            }
        }
        Job::Apply { op, .. } => {
            // The cache first, so the change shows at once.
            match store.apply_op(id, &op) {
                Ok(changed) => {
                    if op.is_folder_op() {
                        let folders = store.load_folders(id).unwrap_or_default();
                        if let Some(a) = sh.borrow_mut().accounts.get_mut(id) {
                            a.folders = folders.clone();
                        }
                        emit(sh, Event::Folders { account: id.to_string(), folders });
                    }
                    for folder in changed {
                        emit(sh, Event::FolderChanged { account: id.to_string(), folder });
                    }
                }
                Err(e) => notice(sh, id, e.to_string()),
            }
            remote(sh, id, op).await;
        }
        Job::Send { id: msg, raw, from, recipients, sent_folder: sent, options, .. } => {
            let Some(c) = client(sh, id) else {
                return emit(sh, Event::SendFailed { account: id.to_string(), id: msg, error: "the account is offline".into(), unconfirmed: false });
            };
            // The folder chosen for its copy is in its options: this one is where it goes else.
            let sent = sent_folder(sh, id, sent.filter(|_| options.copy.folder().is_none()));
            match quatrelle_jmap::send(&c, &state(sh, id), sent.as_deref(), &raw, &from, &recipients, &options).await {
                Ok(elsewhere) => {
                    emit(sh, Event::Sent { account: id.to_string(), id: msg });
                    if elsewhere {
                        notice(sh, id, quatrelle_engine::model::job::COPY_IN_SENT.into());
                    }
                    let chosen = options.copy.folder().filter(|_| !elsewhere).map(str::to_string);
                    if let Some(f) = chosen.or(sent) {
                        sync_one(sh, id, &f).await;
                    }
                }
                Err(Error::NoReceipts) => emit(sh, Event::NoReceipts { account: id.to_string(), id: msg }),
                Err(e) => {
                    let unconfirmed = matches!(e, Error::Unconfirmed(_));
                    emit(sh, Event::SendFailed { account: id.to_string(), id: msg, error: e.to_string(), unconfirmed })
                }
            }
        }
        // The browser has no closing to keep a draft through: it's filed as any other. Nor a disk
        // to keep one the server didn't take: it goes back to the message being written, which
        // isn't said saved then, says so (once, saved on its own) and saves it at its next look.
        Job::SaveDraft { raw, folder, replaces, .. } | Job::KeepDraft { raw, folder, replaces, .. } => {
            let Some(c) = client(sh, id) else {
                return emit(sh, Event::DraftReturned { account: id.to_string(), raw, error: "the account is offline".into(), encrypt: false });
            };
            let r = async {
                if let Some(old) = &replaces {
                    check_old_numbers(sh, id, &c, std::slice::from_ref(old)).await?;
                }
                let st = state(sh, id);
                quatrelle_jmap::append(&c, &st, &folder, &raw, &["$draft", "$seen"]).await?;
                if let Some(old) = replaces {
                    quatrelle_jmap::apply_remote(&c, &st, &Op::Expunge { keys: vec![old], tidy: true }).await?;
                }
                Ok::<(), Error>(())
            }
            .await;
            match r {
                Ok(()) => sync_one(sh, id, &folder).await,
                Err(e) => {
                    emit(sh, Event::DraftReturned { account: id.to_string(), raw, error: e.to_string(), encrypt: false });
                    let _ = account_failed(sh, id, e);
                }
            }
        }
        Job::GetVacation { .. } | Job::SetVacation { .. } => {
            let Some(c) = client(sh, id) else {
                return emit(sh, Event::Vacation { account: id.to_string(), vacation: None, error: Some("the account is offline".into()) });
            };
            let mut failed_change = None;
            if let Job::SetVacation { vacation, .. } = &j
                && let Err(e) = c.set_vacation(vacation).await
            {
                failed_change = Some(e.to_string());
            }
            let (vacation, error) = match c.vacation().await {
                Ok(v) => (Some(v), failed_change),
                Err(e) => (None, Some(failed_change.unwrap_or_else(|| e.to_string()))),
            };
            emit(sh, Event::Vacation { account: id.to_string(), vacation, error });
        }
        // Rules on Exchange's server need the desktop app (the browser reaches JMAP accounts).
        // A read (the rule watch's, the one on connecting) changed nothing: said as such, it isn't
        // told as a change refused.
        Job::GetServerRules { account, .. } | Job::AuditRules { account, .. } | Job::AuditSignals { account, .. } => {
            emit(sh, desktop_only_rules(account, None))
        }
        Job::SetServerRules { account, change, .. }
        | Job::SetServerRule { account, change, .. }
        | Job::SetServerRuleEnabled { account, change, .. }
        | Job::DeleteServerRule { account, change, .. } => emit(sh, desktop_only_rules(account, Some(change))),
        // A directory picture comes from Exchange, which the browser doesn't reach.
        Job::FetchPhoto { email, contact, .. } => emit(
            sh,
            Event::Photo {
                email: email.clone(),
                contact: contact.clone(),
                media: String::new(),
                data: Vec::new(),
                error: Some("pictures come from Exchange, which the browser doesn't reach".into()),
            },
        ),
        // An appointment's file left on Exchange, which the browser doesn't reach (R25).
        Job::FetchEventFile { ask, .. } => emit(
            sh,
            Event::EventFile {
                ask,
                data: Vec::new(),
                error: Some("appointments' files come from Exchange, which the browser doesn't reach".into()),
            },
        ),
        // An archive policy is Exchange's, which the browser doesn't reach.
        Job::ReadArchiveTag { .. } => {}
        // Voting buttons come with Exchange accounts, which the browser doesn't reach.
        Job::Vote { key, choice } => {
            let error = Some("voting buttons can only be answered on Exchange and Microsoft 365 accounts".to_string());
            emit(sh, Event::Voted { key, choice, error });
        }
        // Rooms and free/busy come from Exchange, which the browser doesn't reach.
        Job::GetRooms { account } => {
            let error = Some("rooms are offered by Exchange and Microsoft 365 accounts, which the browser doesn't reach".into());
            emit(sh, Event::Rooms { account, lists: Vec::new(), rooms: Vec::new(), error });
        }
        Job::GetAvailability { account, emails, from, to } => {
            let error = "availability comes from Exchange and Microsoft 365 accounts, which the browser doesn't reach".to_string();
            let people = emails
                .into_iter()
                .map(|email| quatrelle_engine::model::scheduling::Availability { email, slots: Vec::new(), error: Some(error.clone()), ..Default::default() })
                .collect();
            emit(sh, Event::Availability { account, from, to, people, error: Some(error) });
        }
        // MailTips too: the browser doesn't reach Exchange or Microsoft 365.
        Job::GetMailTips { account, ask, .. } => {
            let error = Some("MailTips come from Exchange and Microsoft 365 accounts, which the browser doesn't reach".to_string());
            emit(sh, Event::MailTips { account, ask, tips: Vec::new(), error });
        }
        // A mailbox's own work time is an Exchange one's: the browser doesn't reach Exchange.
        Job::WorkTime { account, request, .. } => {
            let error = Some("the work time comes from Exchange accounts, which the browser doesn't reach".to_string());
            emit(sh, Event::WorkTime { account, request, work: None, error, written: false });
        }
        // Nothing to do in the browser: no Outbox (sending needs the server), no CalDAV.
        Job::FlushOutbox { .. } | Job::SyncDav { .. } | Job::SyncCalendars { .. } => {}
        // Mail past what's kept (issue #4).
        Job::SearchServer { folders, query, search, .. } => search_server(sh, id, &folders, query, search).await,
        Job::MoreMail { folder, more, .. } => {
            let windows = {
                let mut s = sh.borrow_mut();
                let (store, base) = (s.store.clone(), s.opts.window);
                let Some(a) = s.accounts.get_mut(id) else { return };
                let kept = store.load_folder(id, &folder).map(|f| f.messages.len()).unwrap_or(0);
                let now = a.windows.get(&folder).copied().unwrap_or(0).max(base).max(kept);
                a.windows.insert(folder.clone(), now.saturating_add(more as usize).min(1_000_000));
                a.windows.clone()
            };
            if let Err(e) = store.save_account_doc(id, WINDOWS, &windows) {
                log::warn!("{id}: {WINDOWS}: {e}");
            }
            sync_one(sh, id, &folder).await;
        }
        j @ (Job::ImportIdentity { .. }
        | Job::ForgetIdentity { .. }
        | Job::ForgetOlderIdentity { .. }
        | Job::UseOlderIdentity { .. }
        | Job::Protect { .. }
        | Job::Decrypt { .. }
        | Job::SealDraft { .. }) => smime::job(sh, id, j),
        // OpenPGP with the account's own keys isn't in the browser yet: answered so.
        Job::Pgp { work, .. } => pgp::job(sh, id, work),
        Job::CheckRevocation { chain } => emit(
            sh,
            Event::Revocation {
                cert: chain.into_iter().next().unwrap_or_default(),
                status: quatrelle_engine::model::Revocation::Unknown { why: BROWSER_REVOCATION.into() },
            },
        ),
        Job::FindHeldKeys { .. } => emit(sh, Event::HeldKeys { keys: Vec::new(), error: Some(BROWSER_SMIME.into()) }),
        // A meeting forwarded by Microsoft 365: the browser's accounts are JMAP, so the engine
        // mails the invitation itself, but an answer keeps nothing waiting.
        Job::ForwardEvent { id: ask, .. } => {
            emit(sh, Event::SendFailed { account: id.to_string(), id: ask, error: BROWSER_FOLDERS.into(), unconfirmed: false })
        }
        // Nextcloud's files need the desktop app, as Talk does: an answer keeps nothing waiting.
        Job::Cloud { job } => emit(sh, Event::Cloud { event: job.refused(NextcloudError::Failed(BROWSER_FOLDERS.into())) }),
        // Mail between accounts needs the desktop app: refused, it goes back where it was.
        Job::Transfer { job } => {
            if let Some(event) = job.refused(quatrelle_engine::model::job::transfer::BROWSER_TRANSFER) {
                emit(sh, Event::Transfer { event });
            }
        }
        Job::UseHeldKey { .. } => emit(
            sh,
            Event::Identity { account: id.to_string(), chain: Vec::new(), older: Vec::new(), for_reading: false, error: Some(BROWSER_SMIME.into()) },
        ),
        Job::Start { .. }
        | Job::SmtpPassword { .. }
        | Job::CheckUpdates
        | Job::StopSearch
        | Job::Remove { .. }
        | Job::HandOverOutbox { .. }
        | Job::FetchUrl { .. }
        | Job::FetchCalendar { .. }
        | Job::Discover { .. }
        | Job::CheckAccount { .. }
        | Job::SignIn { .. }
        | Job::ForgetSignIn { .. }
        | Job::RevokeSignIn { .. }
        | Job::ImportPst { .. }
        | Job::StopImport { .. }
        | Job::ResumeImport { .. }
        | Job::FileMessages { .. }
        | Job::Archive { .. }
        | Job::PutBack { .. }
        | Job::ReadMessageFile { .. }
        | Job::SaveMsg { .. }
        | Job::CompactDataFile { .. }
        | Job::LocalFolderSizes { .. }
        | Job::ServerFolderSizes { .. }
        | Job::ListRecoverable { .. }
        | Job::RestoreRecoverable { .. }
        | Job::FindCertificates { .. }
        | Job::SearchDirectory { .. }
        | Job::ExpandList { .. }
        | Job::Directory { .. }
        | Job::ReplaceOutlookRules { .. }
        | Job::AskLlm { .. }
        | Job::ListLlmModels { .. }
        | Job::SetLlmKey { .. }
        | Job::WebexSignIn { .. }
        | Job::WebexSignOut
        | Job::SetWebexSecret { .. }
        | Job::WebexCreate { .. }
        | Job::WebexUpdate { .. }
        | Job::WebexDelete { .. }
        // Nextcloud and Talk need the desktop app: the browser's build never shows them.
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
        | Job::WebexChat { .. }
        | Job::ExportPst { .. }
        | Job::WorkOffline { .. }
        | Job::SetSync { .. }
        // Older mail read online is Exchange's; the browser's accounts keep more instead.
        | Job::Older { .. }
        | Job::ReadOnline { .. }
        | Job::FindKdcs { .. }
        // The browser's accounts are JMAP's: no Exchange server's page to look for, no check to leave.
        | Job::FindSignInPage { .. }
        | Job::StopFindingSignInPage
        | Job::StopCheck { .. }
        | Job::Search { .. } => {}
    }
}
