// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Where passwords live: the keychain trait, and the memory-only store behind the CLI and the tests.

use std::collections::HashMap;
use std::sync::Mutex;

use quatrelle_model::AccountConfig;
use quatrelle_model::job::{Secret, Zeroizing};
use quatrelle_shield::Sealed;

/// Where passwords live. The desktop app backs this with the system keychain. What it hands out
/// is a copy that wipes itself when dropped.
pub trait Credentials: Send + Sync {
    fn get(&self, account: &AccountConfig) -> Option<Zeroizing<String>>;
    fn set(&self, account: &AccountConfig, password: &str) -> std::result::Result<(), String>;
    fn delete(&self, account: &AccountConfig);
    /// The outgoing server's own password (accounts with an `smtp_username`), kept apart.
    fn get_smtp(&self, account: &AccountConfig) -> Option<Zeroizing<String>>;
    fn set_smtp(&self, account: &AccountConfig, password: &str) -> std::result::Result<(), String>;
    fn delete_smtp(&self, account: &AccountConfig);
    /// Another secret of the account's, named by `what` (`smime`: its S/MIME certificate's
    /// private key). A store without them keeps none.
    fn get_secret(&self, _account: &AccountConfig, _what: &str) -> Option<Zeroizing<String>> {
        None
    }
    fn set_secret(&self, _account: &AccountConfig, _what: &str, _secret: &str) -> std::result::Result<(), String> {
        Err("there's no keychain to keep it in".into())
    }
    fn delete_secret(&self, _account: &AccountConfig, _what: &str) {}
    /// Whether what is kept here is still there the next time Quatrelle starts (the system's
    /// keychain). Credentials held in memory say no: a sign-in they take lasts this run only,
    /// and whoever signs in is told so.
    fn persists(&self) -> bool {
        true
    }
}

/// The password typed for `account`, let go for one that signs in with this computer's session:
/// neither kept nor sent.
pub(super) fn typed_password(account: &AccountConfig, typed: Option<Secret>) -> Option<Secret> {
    typed.filter(|_| !account.signs_in_with_session())
}

impl super::Pool {
    /// What `account` signs in with, from the keychain: nothing at all, and the keychain not
    /// asked, for one that signs in with this computer's session (a password may be left there).
    pub(super) fn kept_password(&self, account: &AccountConfig) -> Option<Zeroizing<String>> {
        if account.signs_in_with_session() { Some(Zeroizing::default()) } else { self.creds.get(account) }
    }
}

/// Passwords held in memory only (tests, the CLI, and when no keychain is available), sealed.
#[derive(Default)]
pub struct MemoryCredentials(Mutex<HashMap<String, Sealed>>);

impl MemoryCredentials {
    fn read(&self, key: &str) -> Option<Zeroizing<String>> {
        let m = self.0.lock().ok()?;
        m.get(key)?.open_str(|s| Zeroizing::new(s.to_string()))
    }
    fn keep(&self, key: String, secret: &str) -> std::result::Result<(), String> {
        self.0.lock().map_err(|e| e.to_string())?.insert(key, Sealed::new(secret.as_bytes()));
        Ok(())
    }
    fn forget(&self, key: &str) {
        if let Ok(mut m) = self.0.lock() {
            m.remove(key);
        }
    }
    /// The table as it is in memory, for the tests that look for a secret in it.
    #[cfg(test)]
    pub(crate) fn table_debug(&self) -> String {
        self.0.lock().map(|m| format!("{m:?}")).unwrap_or_default()
    }
    /// Whether nothing is kept.
    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.0.lock().map(|m| m.is_empty()).unwrap_or(true)
    }
    /// Every entry, opened, for the tests that look at what was kept.
    #[cfg(test)]
    pub(crate) fn entries(&self) -> HashMap<String, String> {
        let Ok(m) = self.0.lock() else { return HashMap::new() };
        m.iter().filter_map(|(k, v)| Some((k.clone(), v.open_str(str::to_string)?))).collect()
    }
}

impl Credentials for MemoryCredentials {
    fn get(&self, account: &AccountConfig) -> Option<Zeroizing<String>> {
        self.read(&account.id)
    }
    fn set(&self, account: &AccountConfig, password: &str) -> std::result::Result<(), String> {
        self.keep(account.id.clone(), password)
    }
    fn delete(&self, account: &AccountConfig) {
        self.forget(&account.id);
    }
    fn get_smtp(&self, account: &AccountConfig) -> Option<Zeroizing<String>> {
        self.read(&format!("{}|smtp", account.id))
    }
    fn set_smtp(&self, account: &AccountConfig, password: &str) -> std::result::Result<(), String> {
        self.keep(format!("{}|smtp", account.id), password)
    }
    fn delete_smtp(&self, account: &AccountConfig) {
        self.forget(&format!("{}|smtp", account.id));
    }
    fn get_secret(&self, account: &AccountConfig, what: &str) -> Option<Zeroizing<String>> {
        self.read(&format!("{}|{what}", account.id))
    }
    fn set_secret(&self, account: &AccountConfig, what: &str, secret: &str) -> std::result::Result<(), String> {
        self.keep(format!("{}|{what}", account.id), secret)
    }
    fn delete_secret(&self, account: &AccountConfig, what: &str) {
        self.forget(&format!("{}|{what}", account.id));
    }
    fn persists(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_credentials_seal_what_they_keep() {
        let creds = MemoryCredentials::default();
        let acc = AccountConfig::default();
        let pw = "correct-horse-battery-staple-4711";
        creds.set(&acc, pw).unwrap();
        assert_eq!(creds.get(&acc).as_deref().map(String::as_str), Some(pw));
        assert!(!creds.table_debug().contains(pw), "the table shows the password");
        creds.set_secret(&acc, "x", "other-secret-value").unwrap();
        assert_eq!(creds.get_secret(&acc, "x").as_deref().map(String::as_str), Some("other-secret-value"));
        creds.delete(&acc);
        assert!(creds.get(&acc).is_none());
    }
}
