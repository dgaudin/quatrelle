// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The engine's door into the browser backend: jobs in, events out.

use super::*;

/// What Webex's jobs answer in the browser.
pub(super) fn webex_refused() -> WebexError {
    WebexError::Failed("Webex needs the desktop app".into())
}

/// Why message files aren't read here.
pub(super) const DESKTOP_FILES: &str = "reading message files from the computer needs the desktop app";

impl Backend for WebBackend {
    fn submit(&mut self, job: Job) {
        let sh = &self.shared;
        match job {
            Job::FetchUrl { url } => wasm_bindgen_futures::spawn_local(fetch_url(sh.clone(), url)),
            Job::FetchCalendar { account, calendar, url, .. } => {
                wasm_bindgen_futures::spawn_local(fetch_calendar(sh.clone(), account, calendar, url))
            }
            // No autoconfiguration in the browser: the user gives the JMAP address.
            Job::Discover { email } => emit(sh, Event::Discovered { email, config: None, source: String::new(), unverified: false }),
            // Nor a check before an account is added: it's added, and connecting says how it went.
            Job::CheckAccount { check, .. } => emit(sh, Event::AccountChecked { check, incoming: Checked::Skipped, outgoing: Checked::Skipped }),
            Job::SignIn { account } => {
                status(sh, &account.id, SyncStatus::NeedsPassword { error: "signing in through Google or Microsoft needs the desktop app".into() })
            }
            // The browser keeps no sign-in to forget.
            Job::ForgetSignIn { .. } | Job::RevokeSignIn { .. } => {}
            Job::ImportPst { account, .. } | Job::ResumeImport { account, .. } => emit(
                sh,
                Event::Imported {
                    account,
                    messages: 0,
                    skipped: 0,
                    total: None,
                    folder: String::new(),
                    stopped: false,
                    done: true,
                    error: Some("opening Outlook data files needs the desktop app".into()),
                },
            ),
            // A page reads no files by their paths.
            Job::FileMessages { account, folder, paths } => {
                let failed = paths.into_iter().map(|p| (p, DESKTOP_FILES.to_string())).collect();
                emit(sh, Event::MessagesFiled { account, folder, added: 0, failed })
            }
            Job::Archive { account, keys, .. } => {
                let kept = keys.into_iter().map(|k| (k, BROWSER_ARCHIVE.to_string())).collect();
                emit(sh, Event::Archived { account, moved: Vec::new(), kept })
            }
            Job::PutBack { account, keys, .. } => {
                let kept = keys.into_iter().map(|k| (k, BROWSER_ARCHIVE.to_string())).collect();
                emit(sh, Event::PutBack { account, back: Vec::new(), kept })
            }
            // Mail goes between accounts in the desktop app: said at the first step, its messages
            // staying where they are.
            Job::Transfer { job } => {
                if let Some(event) = job.refused(BROWSER_TRANSFER) {
                    emit(sh, Event::Transfer { event });
                }
            }
            Job::SaveMsg { ask, .. } => emit(sh, Event::MsgSaved { ask, saved: Vec::new(), failed: vec![DESKTOP_FILES.into()] }),
            Job::ReadMessageFile { path } => emit(sh, Event::MessageFileRead { path, raw: Err(DESKTOP_FILES.into()) }),
            // The browser keeps no data files: nothing to compact.
            Job::CompactDataFile { account } => emit(
                sh,
                Event::Compacted {
                    account,
                    before: 0,
                    after: 0,
                    recompressed: 0,
                    no_room: false,
                    error: Some("the browser keeps no data file".into()),
                },
            ),
            // What the browser keeps of each folder; a JMAP server doesn't tell each one's size.
            Job::LocalFolderSizes { account } => {
                let (folders, error) = match store(sh).folder_sizes(&account) {
                    Ok(f) => (f, None),
                    Err(e) => (Vec::new(), Some(e.to_string())),
                };
                emit(sh, Event::FolderSizes { account, server: false, folders, quota: None, error })
            }
            Job::AskLlm { id, .. } => {
                emit(sh, Event::LlmAnswered { id, text: String::new(), error: Some("the language model needs the desktop app".into()) })
            }
            Job::ListLlmModels { url } => {
                emit(sh, Event::LlmModels { url, models: Vec::new(), error: Some("the language model needs the desktop app".into()) })
            }
            Job::SetLlmKey { .. } => {}
            Job::WebexSignIn { .. } => emit(sh, Event::WebexSignedIn { user: None, me: None, error: Some(webex_refused()) }),
            Job::WebexCreate { ask, .. } => emit(sh, Event::WebexCreated { ask, meeting: None, error: Some(webex_refused()) }),
            Job::WebexUpdate { id, .. } => emit(sh, Event::WebexUpdated { id, meeting: None, error: Some(webex_refused()) }),
            Job::WebexDelete { id, .. } => emit(sh, Event::WebexDeleted { id, error: Some(webex_refused()) }),
            Job::WebexSignOut | Job::SetWebexSecret { .. } => {}
            // Teams and Webex's spaces need the desktop app: the browser's build never shows them.
            Job::Teams { .. } | Job::WebexChat { .. } => {}
            Job::FindCertificates { account, .. } => {
                let error = Some("only an Exchange account's address book keeps certificates".to_string());
                emit(sh, Event::DirectoryCertificates { account, found: Vec::new(), error })
            }
            Job::SearchDirectory { account, query } => {
                let error = Some("only an Exchange account's directory is searched".to_string());
                emit(sh, Event::DirectoryPeople { account, query, people: Vec::new(), more: false, error })
            }
            Job::Directory { account, ask } => {
                emit(sh, Event::Directory { account, ask, answer: Err(quatrelle_engine::model::addr::directory::DirectoryNo::NotPermitted) })
            }
            Job::ExpandList { account, address, item_id } => {
                let error = Some("only an Exchange account's lists are expanded".to_string());
                emit(sh, Event::ListExpanded { account, address, item_id, members: Vec::new(), more: false, total: 0, error })
            }
            // Only Exchange keeps deleted items to bring back; a browser account is JMAP.
            Job::ListRecoverable { account, ask, offset } => {
                let error = Some("this server doesn't keep deleted items".to_string());
                emit(sh, Event::Recoverable { account, ask, offset, items: Vec::new(), more: false, error })
            }
            Job::RestoreRecoverable { account, ask, purge, .. } => {
                let error = Some("this server doesn't keep deleted items".to_string());
                emit(sh, Event::RecoverableDone { account, ask, done: Vec::new(), purge, error })
            }
            Job::ServerFolderSizes { account } => {
                let error = Some("this server doesn't tell each folder's size".to_string());
                emit(sh, Event::FolderSizes { account, server: true, folders: Vec::new(), quota: None, error })
            }
            Job::ExportPst { account, .. } => emit(
                sh,
                Event::Exported {
                    account,
                    messages: 0,
                    skipped: 0,
                    already: 0,
                    occurrences: 0,
                    replaced: 0,
                    done: true,
                    error: Some("writing Outlook data files needs the desktop app".into()),
                },
            ),
            Job::Start { account, password } => accounts::start(sh, account, password),
            Job::Remove { account } => {
                sh.borrow_mut().accounts.remove(&account);
            }
            // No IMAP account here to move to Microsoft Graph from; handed over all the same.
            Job::HandOverOutbox { from, to } => {
                sh.borrow_mut().accounts.remove(&from);
                let st = store(sh);
                let (moved, error) = match st.outbox_hand_over(&from, &to) {
                    Ok(n) => {
                        if let Err(e) = st.delete_account(&from) {
                            log::warn!("{from}: {e}");
                        }
                        (n, None)
                    }
                    Err(e) => (0, Some(e.to_string())),
                };
                emit(sh, Event::OutboxHandedOver { account: to, from, moved, error });
            }
            Job::StopSearch => sh.borrow_mut().search = 0,
            other => {
                if let Job::SearchServer { search, .. } = &other {
                    sh.borrow_mut().search = *search;
                }
                let id = other.account().to_string();
                if sh.borrow().accounts.contains_key(&id) {
                    enqueue(sh, &id, Task::Job(other));
                } else if let Job::FetchBody { key } | Job::FetchTextFirst { key } = other {
                    // The sample mailbox and other accounts with no server: the cache has it or nobody does.
                    let raw = store(sh).read_body(&key);
                    match raw {
                        Some(raw) => emit(sh, Event::Body { key, raw }),
                        None => emit(sh, Event::BodyFailed { key, error: "not downloaded".into() }),
                    }
                } else if let Job::Apply { account, op } = other {
                    match store(sh).apply_op(&account, &op) {
                        Ok(changed) => {
                            if op.is_folder_op() {
                                let folders = store(sh).load_folders(&account).unwrap_or_default();
                                emit(sh, Event::Folders { account: account.clone(), folders });
                            }
                            for folder in changed {
                                emit(sh, Event::FolderChanged { account: account.clone(), folder });
                            }
                        }
                        Err(e) => notice(sh, &account, e.to_string()),
                    }
                } else if let Job::Send { account, id, .. } = other {
                    emit(sh, Event::SendFailed { account, id, error: "this mailbox has no server to send through".into(), unconfirmed: false });
                }
            }
        }
    }

    fn poll(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.shared.borrow_mut().events)
    }
}
