// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Passwords and sign-ins in the system keychain, under the app's own name.
//!
//! The usual data folder (the installation's own: no `--data`, no `QUATRELLE_DATA`, no portable
//! copy) keeps its secrets under the names they have always had, the account's alone (`a1|smtp`),
//! and nothing else: an older version and a newer one take turns on that folder, and a sign-in
//! either renews (a Microsoft 365 one) has to be the one the other reads next. A password kept by
//! the fork is taken over as before. Any other folder's names start with an id of its own, drawn at
//! random and kept in it (`names.rs`): two folders whose accounts are both `a1` never read,
//! replace or remove each other's secrets, and such a folder never reads, writes or removes a name
//! of the usual folder's; at worst it asks for a password once.

use std::borrow::Cow;
use std::path::Path;
use std::sync::Arc;

use quatrelle_engine::model::AccountConfig;
use quatrelle_engine::model::job::Zeroizing;
use quatrelle_net::worker::{Credentials, MemoryCredentials};

use crate::secrets;

mod names;
#[cfg(test)]
mod tests;

/// Where secrets are kept: the system's keychain in the app, memory in the tests.
pub(crate) trait Vault: Send + Sync {
    fn load(&self, service: &str, user: &str) -> Option<Zeroizing<String>>;
    fn store(&self, service: &str, user: &str, secret: &str) -> Result<(), String>;
    fn remove(&self, service: &str, user: &str);
}

/// The system keychain (Windows Credential Manager, macOS Keychain, Secret Service).
struct System;

impl Vault for System {
    fn load(&self, service: &str, user: &str) -> Option<Zeroizing<String>> {
        secrets::load(service, user)
    }
    fn store(&self, service: &str, user: &str, secret: &str) -> Result<(), String> {
        secrets::store(service, user, secret)
    }
    fn remove(&self, service: &str, user: &str) {
        secrets::remove(service, user)
    }
}

/// Passwords in the system keychain, under the names of one data folder.
pub(crate) struct Keychain {
    vault: Box<dyn Vault>,
    /// The folder's own names; `None`: the usual folder's, the names entries have always had.
    names: Option<names::Names>,
}

pub(crate) const SERVICE: &str = "Quatrelle";

/// A data folder's file of names (none in the usual folder).
const FILE: &str = "keychain.json";

/// The fork's keychain service, whose passwords the usual folder takes over.
const OLD_SERVICE: &str = quatrelle_engine::store::legacy::OLD_KEYCHAIN;

/// The keychain entry an account's password or sign-in is kept under (in the usual folder).
fn entry(a: &AccountConfig) -> String {
    format!("{}|{}|{}", a.id, a.username, a.imap.host)
}

/// The outgoing server's own password, for an account whose SMTP sign-in is its own.
fn smtp_entry(a: &AccountConfig) -> String {
    format!("{}|smtp", a.id)
}

/// Another secret of the account's.
fn secret_entry(a: &AccountConfig, what: &str) -> String {
    format!("{}|{what}", a.id)
}

/// The credentials of the data folder `folder`: memory only for a portable Quatrelle (never the
/// system's keychain), and when another folder's names can't be kept; the keychain otherwise.
/// `usual`: the installation's own folder, under the names entries have always had.
pub(crate) fn credentials(folder: &Path, portable: bool, usual: bool) -> Arc<dyn Credentials> {
    if portable {
        return Arc::new(MemoryCredentials::default());
    }
    match Keychain::open(folder, usual, Box::new(System)) {
        Some(k) => Arc::new(k),
        None => Arc::new(MemoryCredentials::default()),
    }
}

impl Keychain {
    /// The keychain under the names of the data folder `folder` (see [`credentials`]); `None`
    /// when another folder's names can't be read or kept.
    pub(crate) fn open(folder: &Path, usual: bool, vault: Box<dyn Vault>) -> Option<Keychain> {
        let names = if usual { None } else { Some(names::Names::open(folder)?) };
        Some(Keychain { vault, names })
    }

    /// What `entry` (its name in the usual folder) is called in this folder.
    fn name<'a>(&self, entry: &'a str) -> Cow<'a, str> {
        match &self.names {
            Some(names) => Cow::Owned(names.own(entry)),
            None => Cow::Borrowed(entry),
        }
    }

    /// `entry`'s secret. `from_fork`: in the usual folder, one the fork kept is taken over: read
    /// from its service, put under this app's, and removed there only once it's here.
    fn read(&self, entry: &str, from_fork: bool) -> Option<Zeroizing<String>> {
        if let Some(s) = self.vault.load(SERVICE, &self.name(entry)) {
            return Some(s);
        }
        if self.names.is_some() || !from_fork {
            return None;
        }
        let secret = self.vault.load(OLD_SERVICE, entry)?;
        if self.vault.store(SERVICE, entry, &secret).is_ok() {
            self.vault.remove(OLD_SERVICE, entry);
        }
        Some(secret)
    }

    fn write(&self, entry: &str, secret: &str) -> Result<(), String> {
        self.vault.store(SERVICE, &self.name(entry), secret)
    }

    fn forget(&self, entry: &str) {
        self.vault.remove(SERVICE, &self.name(entry));
    }
}

// Kept whatever their length (`secrets.rs`): a Microsoft 365 sign-in is longer than one Windows
// Credential Manager entry holds (issue #5).
impl Credentials for Keychain {
    fn get(&self, account: &AccountConfig) -> Option<Zeroizing<String>> {
        self.read(&entry(account), true)
    }
    fn set(&self, account: &AccountConfig, password: &str) -> Result<(), String> {
        self.write(&entry(account), password)
    }
    fn delete(&self, account: &AccountConfig) {
        self.forget(&entry(account));
    }
    fn get_smtp(&self, account: &AccountConfig) -> Option<Zeroizing<String>> {
        self.read(&smtp_entry(account), true)
    }
    fn set_smtp(&self, account: &AccountConfig, password: &str) -> Result<(), String> {
        self.write(&smtp_entry(account), password)
    }
    fn delete_smtp(&self, account: &AccountConfig) {
        self.forget(&smtp_entry(account));
    }
    // Another secret of the account's (`smime`: its S/MIME certificate's private key).
    fn get_secret(&self, account: &AccountConfig, what: &str) -> Option<Zeroizing<String>> {
        self.read(&secret_entry(account, what), false)
    }
    fn set_secret(&self, account: &AccountConfig, what: &str, secret: &str) -> Result<(), String> {
        self.write(&secret_entry(account, what), secret)
    }
    fn delete_secret(&self, account: &AccountConfig, what: &str) {
        self.forget(&secret_entry(account, what));
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;
    use crate::secrets::one_at_a_time;

    /// Removes a keychain test's entries when it ends, failed or not.
    struct Cleanup<F: FnMut()>(F);

    impl<F: FnMut()> Drop for Cleanup<F> {
        fn drop(&mut self) {
            (self.0)()
        }
    }

    /// The entries of keychain test runs that were stopped before they could remove them (`test-`
    /// and a process id no longer running). 226 of them once filled Credential Manager until
    /// Windows refused any more (error 8), and every run after failed.
    fn remove_stopped_runs_entries() {
        use std::process::Command;
        let Ok(list) = Command::new("cmdkey").arg("/list").output() else { return };
        let suffix = format!(".{SERVICE}");
        for line in String::from_utf8_lossy(&list.stdout).lines() {
            let Some((_, target)) = line.split_once("target=") else { continue };
            let target = target.trim();
            let pid = target.strip_prefix("test-").and_then(|r| r.split('|').next()).and_then(|p| p.parse::<u32>().ok());
            let Some(pid) = pid.filter(|&p| p != std::process::id()) else { continue };
            // When tasklist can't say, the run is taken as still going: never another's entries.
            let stopped = Command::new("tasklist")
                .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
                .output()
                .is_ok_and(|o| o.status.success() && !String::from_utf8_lossy(&o.stdout).contains(&format!("\"{pid}\"")));
            if target.ends_with(&suffix) && stopped {
                let _ = Command::new("cmdkey").arg(format!("/delete:{target}")).output();
            }
        }
    }

    /// Issue #5: a Microsoft 365 sign-in (a refresh token of about 2,000 characters, and more
    /// with more claims) couldn't be kept in Windows' Credential Manager. Run here against the
    /// real keychain, under an entry of the test's own that it removes.
    #[test]
    fn a_long_sign_in_is_kept_in_the_keychain() {
        remove_stopped_runs_entries();
        let token: String = (0..2000).map(|i| char::from(b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz-_."[i * 7 % 65])).collect();
        let mut a = AccountConfig::guess("keychain-test@contoso.example");
        a.id = format!("test-{}", std::process::id());
        let k = Keychain { vault: Box::new(System), names: None };
        let _cleanup = Cleanup(|| k.delete(&a));
        let kept = k.set(&a, &token);
        let back = k.get(&a);
        k.delete(&a);
        assert_eq!(kept, Ok(()));
        assert_eq!(back.as_deref().map(String::as_str), Some(token.as_str()));
        assert_eq!(k.get(&a), None, "removed with the account");
    }

    /// Trying to break it, on the real keychain: a password kept by an earlier version (UTF-16,
    /// one entry) still reads and is replaced; a secret growing and shrinking leaves no stale
    /// parts; a very long one and one in other scripts come back whole; removing leaves nothing,
    /// not even the parts a write that failed in an earlier version left.
    #[test]
    fn the_keychain_keeps_secrets_growing_shrinking_and_old() {
        remove_stopped_runs_entries();
        let user = format!("test-{}|grow|example", std::process::id());
        let _cleanup = Cleanup(|| secrets::remove(SERVICE, &user));
        let parts_left = || {
            let _turn = one_at_a_time();
            (2..=secrets::MAX_PARTS)
                .filter(|n| keyring::Entry::new(SERVICE, &format!("{user}|part{n}")).is_ok_and(|e| e.get_secret().is_ok()))
                .count()
        };
        // As an earlier Quatrelle kept it.
        {
            let _turn = one_at_a_time();
            keyring::Entry::new(SERVICE, &user).unwrap().set_password("old pässword").unwrap()
        };
        assert_eq!(secrets::load(SERVICE, &user).as_deref().map(String::as_str), Some("old pässword"));
        let long = "t".repeat(7000);
        secrets::store(SERVICE, &user, &long).unwrap();
        assert_eq!(secrets::load(SERVICE, &user).as_deref().map(String::as_str), Some(long.as_str()));
        assert_eq!(parts_left(), 2, "7000 bytes in three entries");
        secrets::store(SERVICE, &user, "short").unwrap();
        assert_eq!(secrets::load(SERVICE, &user).as_deref().map(String::as_str), Some("short"));
        assert_eq!(parts_left(), 0, "the longer one's parts went");
        let huge: String = "密码🔑-".repeat(3000);
        secrets::store(SERVICE, &user, &huge).unwrap();
        assert_eq!(secrets::load(SERVICE, &user).as_deref().map(String::as_str), Some(huge.as_str()));
        secrets::remove(SERVICE, &user);
        assert_eq!(secrets::load(SERVICE, &user), None);
        assert_eq!(parts_left(), 0, "every part removed");
        assert!(secrets::store(SERVICE, &user, &"x".repeat(200_000)).is_err(), "too long is refused, not cut");
        assert_eq!(secrets::load(SERVICE, &user), None, "and nothing half-kept");
        assert_eq!(parts_left(), 0, "no parts of the refused one either");
        // Parts with no first part to name them, as a write that failed partway left them in
        // earlier versions (127 of them filled Credential Manager): removing takes them too.
        for n in [2, 9, secrets::MAX_PARTS] {
            let _turn = one_at_a_time();
            keyring::Entry::new(SERVICE, &format!("{user}|part{n}")).unwrap().set_secret(b"orphan").unwrap();
        }
        assert_eq!(parts_left(), 3);
        secrets::remove(SERVICE, &user);
        assert_eq!(parts_left(), 0, "orphaned parts removed");
    }
}
