// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The keychain's names, against a keychain held in memory: never this computer's own.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use super::*;

type Entries = BTreeMap<(String, String), String>;

/// A keychain in memory, shared by the folders of a test as the system's is, that notes what was
/// asked of it.
#[derive(Default)]
struct Held {
    kept: Mutex<Entries>,
    asked: Mutex<Vec<(String, String)>>,
    /// Every write refused, as by a keychain that's locked.
    refuse: AtomicBool,
}

impl Held {
    fn put(&self, service: &str, user: &str, secret: &str) {
        self.kept.lock().unwrap().insert((service.into(), user.into()), secret.into());
    }
    fn get(&self, service: &str, user: &str) -> Option<String> {
        self.kept.lock().unwrap().get(&(service.to_string(), user.to_string())).cloned()
    }
    fn has(&self, service: &str, user: &str) -> bool {
        self.get(service, user).is_some()
    }
    fn all(&self) -> Entries {
        self.kept.lock().unwrap().clone()
    }
    /// The entries anything was asked of (service, name), in order.
    fn asked(&self) -> Vec<(String, String)> {
        self.asked.lock().unwrap().clone()
    }
}

struct Shared(Arc<Held>);

impl Shared {
    fn ask(&self, service: &str, user: &str) {
        self.0.asked.lock().unwrap().push((service.into(), user.into()));
    }
}

impl Vault for Shared {
    fn load(&self, service: &str, user: &str) -> Option<Zeroizing<String>> {
        self.ask(service, user);
        self.0.get(service, user).map(Zeroizing::new)
    }
    fn store(&self, service: &str, user: &str, secret: &str) -> Result<(), String> {
        self.ask(service, user);
        if self.0.refuse.load(Ordering::Relaxed) {
            return Err("the keychain is locked".into());
        }
        self.0.put(service, user, secret);
        Ok(())
    }
    fn remove(&self, service: &str, user: &str) {
        self.ask(service, user);
        self.0.kept.lock().unwrap().remove(&(service.to_string(), user.to_string()));
    }
}

static SERIAL: AtomicUsize = AtomicUsize::new(0);

/// A data folder of the test's own, removed when it ends.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Folder {
        let n = SERIAL.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("quatrelle-keychain-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Folder(dir)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn account(id: &str, email: &str) -> AccountConfig {
    let mut a = AccountConfig::guess(email);
    a.id = id.into();
    a
}

/// The keychain of `folder`: the usual folder's, or one opened with `--data`.
fn open(folder: &Folder, usual: bool, held: &Arc<Held>) -> Keychain {
    Keychain::open(folder.path(), usual, Box::new(Shared(held.clone()))).expect("the folder's names")
}

/// The usual folder reads, writes and removes its secrets under the names they have always had
/// (`a1|smtp`), and under no other: an older version taking turns with this one on the same
/// folder reads what this one renewed (a Microsoft 365 sign-in), and the other way round.
#[test]
fn the_usual_folder_keeps_the_names_it_always_had() {
    let held = Arc::new(Held::default());
    let folder = Folder::new();
    let a = account("a1", "me@one.example");
    let teams = quatrelle_net::teams::keyring();
    let password = format!("a1|{}|{}", a.username, a.imap.host);
    held.put(SERVICE, &password, "old password");
    held.put(SERVICE, "a1|smtp", "old smtp");
    held.put(SERVICE, "a1|smime", "old key");
    held.put(SERVICE, "teams|refresh", "old sign-in");
    let k = open(&folder, true, &held);
    assert_eq!(k.get(&a).as_deref().map(String::as_str), Some("old password"));
    assert_eq!(k.get_smtp(&a).as_deref().map(String::as_str), Some("old smtp"));
    assert_eq!(k.get_secret(&a, "smime").as_deref().map(String::as_str), Some("old key"));
    assert_eq!(k.get_secret(&teams, "refresh").as_deref().map(String::as_str), Some("old sign-in"));
    k.set(&a, "new password").unwrap();
    k.set_smtp(&a, "new smtp").unwrap();
    k.set_secret(&teams, "refresh", "renewed sign-in").unwrap();
    assert_eq!(held.get(SERVICE, &password).as_deref(), Some("new password"));
    assert_eq!(held.get(SERVICE, "a1|smtp").as_deref(), Some("new smtp"));
    assert_eq!(held.get(SERVICE, "teams|refresh").as_deref(), Some("renewed sign-in"), "where an older version reads it");
    // What an older version renews meanwhile is what this one reads next.
    held.put(SERVICE, "teams|refresh", "renewed by the older");
    assert_eq!(k.get_secret(&teams, "refresh").as_deref().map(String::as_str), Some("renewed by the older"));
    assert_eq!(held.all().len(), 4, "nothing kept under other names: {:?}", held.all());
    assert!(!folder.path().join(FILE).exists(), "no names file in the usual folder");
    k.delete(&a);
    k.delete_smtp(&a);
    k.delete_secret(&a, "smime");
    let left: Vec<(String, String)> = held.all().into_keys().collect();
    assert_eq!(left, [(SERVICE.to_string(), "teams|refresh".to_string())], "removed under the same names");
    // A names file found there (`--data` given the usual folder's place) changes nothing.
    open(&folder, false, &held).set_smtp(&a, "under a drawn name").unwrap();
    held.put(SERVICE, "a1|smtp", "usual smtp");
    assert_eq!(open(&folder, true, &held).get_smtp(&a).as_deref().map(String::as_str), Some("usual smtp"));
}

/// The usual folder takes the fork's password and SMTP password over, as before: read from the
/// fork's service, put under this app's, and removed there only once it's here.
#[test]
fn the_usual_folder_takes_the_forks_passwords_over() {
    let held = Arc::new(Held::default());
    let folder = Folder::new();
    let a = account("a1", "me@one.example");
    let password = format!("a1|{}|{}", a.username, a.imap.host);
    held.put(OLD_SERVICE, &password, "fork's password");
    held.put(OLD_SERVICE, "a1|smtp", "fork's smtp");
    held.put(OLD_SERVICE, "a1|smime", "fork's key");
    let k = open(&folder, true, &held);
    // Read, but kept where it is while it can't be copied.
    held.refuse.store(true, Ordering::Relaxed);
    assert_eq!(k.get(&a).as_deref().map(String::as_str), Some("fork's password"));
    assert!(held.has(OLD_SERVICE, &password), "not removed before it's copied");
    held.refuse.store(false, Ordering::Relaxed);
    assert_eq!(k.get(&a).as_deref().map(String::as_str), Some("fork's password"));
    assert_eq!(k.get_smtp(&a).as_deref().map(String::as_str), Some("fork's smtp"));
    assert_eq!(held.get(SERVICE, &password).as_deref(), Some("fork's password"), "copied under the old name");
    assert_eq!(held.get(SERVICE, "a1|smtp").as_deref(), Some("fork's smtp"));
    assert!(!held.has(OLD_SERVICE, &password) && !held.has(OLD_SERVICE, "a1|smtp"), "removed once copied");
    // The other secrets were never looked for under the fork's service, nor are they now.
    assert_eq!(k.get_secret(&a, "smime"), None);
    assert!(held.has(OLD_SERVICE, "a1|smime"));
}

/// The flaw this guards against: two data folders (the usual one and one opened with `--data`)
/// whose accounts are both `a1` shared `a1|smtp`, `a1|smime` and the password's entry, so one
/// read or replaced the other's. A `--data` folder never reads, writes or removes an entry of the
/// usual folder's, nor the fork's: every name it asks for starts with its own id.
#[test]
fn a_data_folder_never_touches_the_usual_folders_entries() {
    let held = Arc::new(Held::default());
    let (usual, data) = (Folder::new(), Folder::new());
    // The same address in both, so even the password's entry was the same one.
    let a = account("a1", "me@one.example");
    let teams = quatrelle_net::teams::keyring();
    let mine = open(&usual, true, &held);
    mine.set(&a, "usual password").unwrap();
    mine.set_smtp(&a, "usual smtp").unwrap();
    mine.set_secret(&a, "smime", "usual key").unwrap();
    mine.set_secret(&teams, "refresh", "usual sign-in").unwrap();
    held.put(OLD_SERVICE, "a1|smtp", "fork's smtp");
    let before = held.all();
    let k = open(&data, false, &held);
    let from = held.asked().len();
    assert_eq!(k.get(&a), None);
    assert_eq!(k.get_smtp(&a), None);
    assert_eq!(k.get_secret(&a, "smime"), None);
    assert_eq!(k.get_secret(&teams, "refresh"), None);
    k.set(&a, "data password").unwrap();
    k.set_smtp(&a, "data smtp").unwrap();
    k.set_secret(&a, "smime", "data key").unwrap();
    assert_eq!(k.get_smtp(&a).as_deref().map(String::as_str), Some("data smtp"));
    k.delete(&a);
    k.delete_smtp(&a);
    k.delete_secret(&a, "smime");
    k.delete_secret(&teams, "refresh");
    let own = k.name("");
    assert!(own.len() > 16, "{own}");
    let asked = held.asked();
    let theirs: Vec<&(String, String)> = asked[from..].iter().filter(|(s, u)| s != SERVICE || !u.starts_with(&*own)).collect();
    assert!(theirs.is_empty(), "other names asked: {theirs:?}");
    assert_eq!(held.all(), before, "the usual folder's are all there, unchanged");
    assert_eq!(mine.get_smtp(&a).as_deref().map(String::as_str), Some("usual smtp"), "not replaced by the other folder's");
}

/// Removing the account `a1` in a `--data` folder (as `Job::Remove` does) leaves the usual
/// folder's `a1|…` entries be, and the other way round.
#[test]
fn removing_a1_in_one_folder_leaves_the_others() {
    let held = Arc::new(Held::default());
    let (one, two) = (Folder::new(), Folder::new());
    let a = account("a1", "me@one.example");
    let usual = open(&one, true, &held);
    let data = open(&two, false, &held);
    let keep = |k: &Keychain, who: &str| {
        k.set(&a, &format!("{who} password")).unwrap();
        k.set_smtp(&a, &format!("{who} smtp")).unwrap();
        k.set_secret(&a, "smime", &format!("{who} key")).unwrap();
    };
    let remove = |k: &Keychain| {
        k.delete(&a);
        k.delete_smtp(&a);
        k.delete_secret(&a, "smime");
    };
    let kept =
        |k: &Keychain| (k.get(&a).map(|s| s.to_string()), k.get_smtp(&a).map(|s| s.to_string()), k.get_secret(&a, "smime").map(|s| s.to_string()));
    let some = |who: &str| (Some(format!("{who} password")), Some(format!("{who} smtp")), Some(format!("{who} key")));
    keep(&usual, "usual");
    keep(&data, "data");
    remove(&data);
    assert_eq!(kept(&usual), some("usual"), "the usual folder's stay");
    assert!(held.has(SERVICE, "a1|smtp") && held.has(SERVICE, "a1|smime"));
    assert_eq!(kept(&data), (None, None, None), "and the other's went");
    keep(&data, "data");
    remove(&usual);
    assert_eq!(kept(&data), some("data"), "the other folder's stay");
    assert_eq!(kept(&usual), (None, None, None));
    assert!(!held.has(SERVICE, "a1|smtp") && !held.has(SERVICE, "a1|smime"));
}

/// A `--data` folder copied (or moved) elsewhere takes names of its own: what's done in the copy
/// never reaches the folder it was copied from. Left where it is, a folder keeps its names.
#[test]
fn a_copied_folder_takes_names_of_its_own() {
    let held = Arc::new(Held::default());
    let (from, copy) = (Folder::new(), Folder::new());
    let a = account("a1", "me@one.example");
    open(&from, false, &held).set_smtp(&a, "original").unwrap();
    std::fs::copy(from.path().join(FILE), copy.path().join(FILE)).unwrap();
    let copied = open(&copy, false, &held);
    assert_eq!(copied.get_smtp(&a), None, "the original's secrets aren't read");
    copied.set_smtp(&a, "copy").unwrap();
    assert_eq!(open(&copy, false, &held).get_smtp(&a).as_deref().map(String::as_str), Some("copy"), "the copy keeps its new names");
    copied.delete_smtp(&a);
    assert_eq!(open(&from, false, &held).get_smtp(&a).as_deref().map(String::as_str), Some("original"));
}

/// A damaged names file is set aside, never fatal: the folder takes new names. One written by an
/// earlier build, with lists this one no longer keeps, still reads.
#[test]
fn a_damaged_names_file_is_set_aside() {
    let held = Arc::new(Held::default());
    let folder = Folder::new();
    let a = account("a1", "me@one.example");
    open(&folder, false, &held).set_smtp(&a, "before").unwrap();
    std::fs::write(folder.path().join(FILE), b"{ not json").unwrap();
    let k = open(&folder, false, &held);
    assert_eq!(k.get_smtp(&a), None, "new names");
    assert!(folder.path().join(format!("{FILE}.damaged")).exists(), "set aside");
    assert!(std::fs::read(folder.path().join(FILE)).is_ok_and(|b| serde_json::from_slice::<serde_json::Value>(&b).is_ok()));
    // Junk of every sort reads as a damaged file too, never a crash.
    let long = vec![b' '; (1 << 20) + 2];
    for junk in [&b"[]"[..], b"{\"id\":7}", b"{\"id\":\"\"}", b"{\"id\":\"x|y\",\"legacy\":\"a1\"}", b"\xff\xfe", &long[..]] {
        std::fs::write(folder.path().join(FILE), junk).unwrap();
        assert!(Keychain::open(folder.path(), false, Box::new(Shared(held.clone()))).is_some());
    }
    let here = std::fs::canonicalize(folder.path()).unwrap().to_string_lossy().into_owned();
    let earlier = serde_json::json!({"id": "Ab-cd_ef0123456789xyz", "folder": here, "legacy": ["a1", "teams"], "closed": ["a1|smtp"]});
    std::fs::write(folder.path().join(FILE), serde_json::to_vec(&earlier).unwrap()).unwrap();
    assert_eq!(open(&folder, false, &held).name("a1|smtp"), "Ab-cd_ef0123456789xyz|a1|smtp");
}

/// A names file that can't be read leaves the folder's passwords in memory for the run (the
/// caller's), never under names nothing would find again; the usual folder has no such file.
#[test]
fn a_names_file_that_cant_be_read_keeps_nothing_in_the_keychain() {
    let held = Arc::new(Held::default());
    let folder = Folder::new();
    std::fs::create_dir(folder.path().join(FILE)).unwrap();
    assert!(Keychain::open(folder.path(), false, Box::new(Shared(held.clone()))).is_none());
    assert!(Keychain::open(folder.path(), true, Box::new(Shared(held.clone()))).is_some());
    assert!(held.asked().is_empty());
}

/// What Quatrelle writes is readable by the user only.
#[cfg(unix)]
#[test]
fn the_names_file_is_the_users_only() {
    use std::os::unix::fs::PermissionsExt;
    let held = Arc::new(Held::default());
    let folder = Folder::new();
    open(&folder, false, &held);
    let mode = std::fs::metadata(folder.path().join(FILE)).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
}
