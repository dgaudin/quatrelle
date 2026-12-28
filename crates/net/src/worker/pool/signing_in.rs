// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Signing in by the browser: an OAuth account through its provider, an OpenID Connect one
//! through its own issuer; and the access token a sign-in without a lasting one leaves.

use super::*;

mod checked;
pub(in crate::worker) use checked::Checked as CheckedSignIn;

impl Pool {
    /// Browser sign-in for an OAuth account, on its own thread: the page opens through the UI
    /// (`Event::OpenUrl`), the refresh token goes to the keychain, then the account starts.
    pub(super) fn sign_in(&mut self, account: AccountConfig) {
        // An OpenID Connect account signs in through its own issuer, checked against the
        // account's address.
        if account.oauth.as_deref() == Some("oidc") {
            let made = self.checked_sign_in.take(&account);
            return self.sign_in_oidc(account, made);
        }
        let Some(p) = crate::oauth::provider_for_account(&account) else {
            let error = format!("signing in with {} isn't set up in this copy of Quatrelle", account.oauth.as_deref().unwrap_or("that provider"));
            return self.sink.emit(Event::Status { account: account.id, status: SyncStatus::NeedsPassword { error } });
        };
        let (sink, creds, attempt) = (self.sink.clone(), self.creds.clone(), self.attempt(&account.id));
        let spawned = std::thread::Builder::new().name("mail-sign-in".into()).spawn(move || {
            let mut open = |url: &str| -> std::result::Result<(), String> {
                attempt.say(|| sink.emit(Event::OpenUrl { url: url.to_string() })).then_some(()).ok_or_else(|| "it was begun again".to_string())
            };
            let failed = |error: String| Event::Status { account: account.id.clone(), status: SyncStatus::NeedsPassword { error } };
            match crate::oauth::authorize(&p, &account.email, &mut open, Duration::from_secs(5 * 60)) {
                Ok(t) => match t.refresh {
                    Some(r) => match attempt.finish(|| keep_refresh(&*creds, &account, &r), || creds.delete(&account)) {
                        Some(Ok(())) => sink.emit(Event::SignedIn { account: account.id, user: t.user }),
                        Some(Err(e)) => {
                            attempt.say_finished(|| sink.emit(failed(format!("the sign-in couldn't be kept in the keychain: {e}"))));
                        }
                        None => too_late(&account),
                    },
                    None => {
                        attempt.say_finished(|| sink.emit(failed(format!("{} gave no lasting sign-in; try again", p.name))));
                    }
                },
                Err(e) => {
                    attempt.say(|| sink.emit(failed(e.to_string())));
                }
            }
        });
        if let Err(e) = spawned {
            log::warn!("sign-in: {e}");
        }
    }

    /// Browser sign-in through the account's OpenID Connect issuer, on its own thread: the page
    /// opens through the UI, the ID token is checked against the account's address, and the
    /// refresh token goes to the keychain. A sign-in that came back without a lasting token
    /// says so once: it will be asked again when the provider's session ends. The one its check
    /// just `made` serves, with no page to show again.
    pub(super) fn sign_in_oidc(&mut self, account: AccountConfig, made: Option<crate::oauth::oidc::OidcSignIn>) {
        let (sink, creds, sign_ins, attempt) = (self.sink.clone(), self.creds.clone(), self.sign_ins.clone(), self.attempt(&account.id));
        let spawned = std::thread::Builder::new().name("oidc-sign-in".into()).spawn(move || {
            let mut open = |url: &str| -> std::result::Result<(), String> {
                attempt.say(|| sink.emit(Event::OpenUrl { url: url.to_string() })).then_some(()).ok_or_else(|| "it was begun again".to_string())
            };
            let failed = |error: String| Event::Status { account: account.id.clone(), status: SyncStatus::NeedsPassword { error } };
            match made.map_or_else(|| crate::oauth::oidc::oidc_sign_in(&account, &mut open, Duration::from_secs(5 * 60)), Ok) {
                Ok(s) => {
                    if !s.lasting {
                        attempt.say_finished(|| {
                            sink.emit(Event::Notice {
                                account: account.id.clone(),
                                message: "this sign-in isn't lasting: the provider will ask again when its session ends".into(),
                            })
                        });
                    }
                    match &s.tokens.refresh {
                        Some(r) => match attempt.finish(|| keep_refresh(&*creds, &account, r), || creds.delete(&account)) {
                            Some(Ok(())) => sink.emit(Event::SignedIn { account: account.id, user: s.tokens.user }),
                            Some(Err(e)) => {
                                attempt.say_finished(|| sink.emit(failed(format!("the sign-in couldn't be kept in the keychain: {e}"))));
                            }
                            None => too_late(&account),
                        },
                        None if s.lasting => {
                            attempt.say_finished(|| sink.emit(failed("the provider gave no lasting sign-in; try again".into())));
                        }
                        // Not lasting and no refresh token: the access token is kept for the
                        // account's start (`start`), and serves while it runs; the sign-in will
                        // be asked again after.
                        None => {
                            let user = s.tokens.user.clone();
                            let held = || sign_ins.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                            let keep = || {
                                held().insert(account.id.clone(), Auth::access_only(s.tokens));
                                Ok(())
                            };
                            let forget = || {
                                held().remove(&account.id);
                            };
                            match attempt.finish(keep, forget) {
                                Some(_) => sink.emit(Event::SignedIn { account: account.id, user }),
                                None => too_late(&account),
                            }
                        }
                    }
                }
                Err(e) => {
                    attempt.say(|| sink.emit(failed(e.to_string())));
                }
            }
        });
        if let Err(e) = spawned {
            log::warn!("oidc sign-in: {e}");
        }
    }

    /// The account's sign-in held, when it is only an access token still running.
    pub(super) fn held_access(&self, account: &str) -> Option<Arc<Mutex<Auth>>> {
        let auth = sign_in_of(&self.sign_ins, account)?;
        let live = auth.lock().unwrap_or_else(std::sync::PoisonError::into_inner).access_only_live();
        live.then_some(auth)
    }
}

/// A page finished once its account was removed, or moved to Microsoft Graph, which signs in anew.
fn too_late(account: &AccountConfig) {
    log::info!("{}: signed in too late: the account isn't that one any more", account.id);
}

/// Keeps a refresh token in the keychain. One that can't be read is not kept (never an empty
/// one, which would replace the good token the keychain has).
fn keep_refresh(creds: &dyn Credentials, account: &AccountConfig, refresh: &quatrelle_shield::Sealed) -> std::result::Result<(), String> {
    let refresh = crate::oauth::unsealed(refresh).map_err(|e| e.to_string())?;
    creds.set(account, &refresh)
}

#[cfg(test)]
mod pages;

#[cfg(test)]
mod tests {
    use quatrelle_shield::Sealed;

    use super::*;
    use crate::worker::MemoryCredentials;

    #[test]
    fn a_refresh_token_that_cant_be_read_never_replaces_the_one_kept() {
        let creds = MemoryCredentials::default();
        let acc = AccountConfig { id: "z22".into(), email: "me@studio.example".into(), ..Default::default() };
        creds.set(&acc, "r-old").unwrap();
        assert!(keep_refresh(&creds, &acc, &Sealed::damaged(12)).is_err());
        assert_eq!(creds.get(&acc).as_deref().map(String::as_str), Some("r-old"));
        keep_refresh(&creds, &acc, &Sealed::new(b"r-new")).unwrap();
        assert_eq!(creds.get(&acc).as_deref().map(String::as_str), Some("r-new"));
    }
}
