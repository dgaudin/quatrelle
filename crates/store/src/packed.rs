// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Each account in one data file, as Outlook keeps each account in a `.pst`.
//!
//! The store's paths stay the same: `<root>/<account>/<path>`. Under this backend everything in
//! an account's folder lives in `<files>/<name>.quatrelle`, a crash-safe single-file database
//! (redb) with one table from path to bytes; files directly in `<root>` (the account list, the
//! app's state) stay ordinary files there. `<files>` is "Quatrelle Files" in Documents unless
//! moved (`location.rs`); which file is whose is kept in `<root>/datafiles.json`.
//!
//! Data files are hostile input like everything else: one that can't be read is set aside
//! (`.damaged`) and a new one started, never a crash. Folders from before (an account's folder
//! of files in `<root>`) are brought into its data file when the store opens, and removed only
//! once every file is in and read back.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};

use crate::{Result, StoreError, io_err, write_atomic};

mod in_place;
mod kept;
mod meta;
mod names;
mod recompress;
use kept::*;
use meta::*;
use recompress::Writes;
pub use recompress::fuzz_data_file;

/// A data file's extension.
pub const EXTENSION: &str = "quatrelle";
/// Which data file is whose (in the root).
const NAMES: &str = "datafiles.json";
/// Memory for each open data file's cache.
const CACHE: usize = 16 << 20;

fn other(e: impl std::fmt::Display) -> io::Error {
    io::Error::other(e.to_string())
}

/// How an account's data file is opened: what a repair does is said in the log, every tenth of the
/// way (a file Quatrelle didn't close is gone through whole before it opens; each commit keeps
/// what makes that unneeded, [`Packs::change`], but one written by an earlier version needs it).
/// Whether a folder is one Quatrelle names itself ("Quatrelle Files", or the name it had before).
fn is_quatrelles(dir: &Path) -> bool {
    dir.file_name().is_some_and(|n| n == crate::location::FILES_FOLDER || n == crate::legacy::OLD_FILES)
}

/// Whether a data file that wouldn't open is damaged, so it's set aside and a new one started.
/// Not when another copy of Quatrelle has it open, nor when a repair was stopped (a file it may
/// not write) or a transaction is still going, nor when it is a data file of an older format
/// (`UpgradeRequired`), nor when the disk failed: setting it aside then put an account's mail out
/// of reach for nothing. Only what isn't a data file is.
pub(super) fn damaged(e: &redb::DatabaseError) -> bool {
    match e {
        redb::DatabaseError::DatabaseAlreadyOpen
        | redb::DatabaseError::RepairAborted
        | redb::DatabaseError::UpgradeRequired(_)
        | redb::DatabaseError::TransactionInProgress => false,
        redb::DatabaseError::Storage(redb::StorageError::Io(e)) => e.kind() == io::ErrorKind::InvalidData,
        _ => true,
    }
}

/// Open an account's data file, making it when it isn't there. On Unix only its owner may read
/// it: made so before anything is written to it, and closed if an earlier version left it open
/// to the computer's other accounts.
fn open_file(path: &Path) -> std::result::Result<Database, redb::DatabaseError> {
    crate::atomic::owner_only_file(path);
    builder(path).create(path)
}

fn builder(path: &Path) -> redb::Builder {
    let mut b = Database::builder();
    b.set_cache_size(CACHE);
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let told = std::cell::Cell::new(-1i32);
    b.set_repair_callback(move |r| {
        let tenth = (r.progress() * 10.0) as i32;
        if tenth > told.get() {
            told.set(tenth);
            log::info!("{name}: not closed properly last time, checked before it opens: {}%", tenth * 10);
        }
    });
    b
}

/// How many files a transaction of [`Packs::remove_many`] takes away.
const REMOVED_AT_ONCE: usize = 1000;

/// Where a store path lives.
enum Place {
    /// An ordinary file (directly in the root, or outside it).
    Disk,
    /// An account's folder itself.
    Account(String),
    /// A path inside an account's folder.
    In(String, String),
}

pub(crate) struct Packs {
    root: PathBuf,
    dir: PathBuf,
    open: Mutex<HashMap<String, Arc<Database>>>,
    names: Mutex<BTreeMap<String, String>>,
    /// The accounts whose data file is being compacted ([`Packs::compact`]): anything else that
    /// wants it waits for `compacted`.
    compacting: Mutex<std::collections::HashSet<String>>,
    compacted: Condvar,
    /// Accounts whose data file is being compressed again ([`Packs::recompress`]): one at a time.
    recompressing: Mutex<std::collections::HashSet<String>>,
    /// The writes to the data files, counted ([`Writes`]).
    writes: Writes,
    /// A test's account let go of: run once its file is closed, before its name is forgotten.
    #[cfg(test)]
    pub(super) let_go_hook: Mutex<Option<Box<dyn Fn() + Send>>>,
}

impl std::fmt::Debug for Packs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Packs").field("root", &self.root).field("dir", &self.dir).finish_non_exhaustive()
    }
}

impl Packs {
    /// Data files for the store at `root`, kept in `dir`; folders from before are brought in.
    /// The list of which is whose is read first: one that can't be read stops the opening with
    /// nothing made, neither the app's folder nor the data files' ([`names::read`]).
    pub(crate) fn open(root: &Path, dir: &Path) -> Result<Packs> {
        let names = names::read(root, dir)?;
        crate::atomic::private_dir(root)?;
        // The mail is in there: a folder that is Quatrelle's (made now, or under its name) is
        // its owner's alone, as the app folder is. One of the user's own keeps the access they
        // gave it; the data files in it are closed one by one ([`open_file`]).
        if !dir.exists() || is_quatrelles(dir) {
            crate::atomic::private_dir(dir)?;
        } else {
            fs::create_dir_all(dir).map_err(io_err(dir))?;
        }
        let p = Packs {
            root: root.to_path_buf(),
            dir: dir.to_path_buf(),
            open: Mutex::default(),
            names: Mutex::new(names),
            compacting: Mutex::default(),
            compacted: Condvar::new(),
            recompressing: Mutex::default(),
            writes: Writes::default(),
            #[cfg(test)]
            let_go_hook: Mutex::default(),
        };
        p.take_over_old_files();
        p.bring_in_folders()?;
        Ok(p)
    }

    /// Data files written under the fork's old extension are renamed to this one, once, and the
    /// names file follows: a mailbox keeps its data file, and its place, in the folder.
    fn take_over_old_files(&self) {
        let old = format!(".{}", crate::legacy::OLD_EXTENSION);
        let Ok(rd) = fs::read_dir(&self.dir) else { return };
        let mut renamed = false;
        for entry in rd.flatten() {
            let Some(name) = entry.file_name().to_str().map(str::to_string) else { continue };
            let Some(stem) = name.to_lowercase().strip_suffix(&old).map(|_| &name[..name.len() - old.len()]) else { continue };
            let new = format!("{stem}.{EXTENSION}");
            if self.dir.join(&new).exists() || !entry.file_type().is_ok_and(|t| t.is_file()) {
                continue;
            }
            if fs::rename(entry.path(), self.dir.join(&new)).is_ok() {
                let mut names = Packs::lock(&self.names);
                for v in names.values_mut() {
                    if *v == name {
                        *v = new.clone();
                    }
                }
                renamed = true;
            }
        }
        if renamed {
            names::save(&self.root, &Packs::lock(&self.names));
        }
    }

    pub(crate) fn dir(&self) -> &Path {
        &self.dir
    }

    fn place(&self, p: &Path) -> Place {
        let Ok(rel) = p.strip_prefix(&self.root) else { return Place::Disk };
        let parts: Vec<&str> = rel.iter().filter_map(|s| s.to_str()).collect();
        match parts.as_slice() {
            [] => Place::Disk,
            // Account folders are plain names (`safe_segment`); the root's own files have a dot.
            [one] if !one.contains('.') => Place::Account((*one).to_string()),
            [_] => Place::Disk,
            [account, rest @ ..] => Place::In((*account).to_string(), rest.join("/")),
        }
    }

    fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
        m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The data file of an account, when it has one (or is named already).
    pub(crate) fn file(&self, account: &str) -> Option<PathBuf> {
        Packs::lock(&self.names).get(account).map(|n| self.dir.join(n))
    }

    /// The name of an account's data file, chosen the first time: its address, as Outlook names
    /// a `.pst` (an opened data file keeps that file's name).
    fn name(&self, account: &str) -> String {
        if let Some(n) = Packs::lock(&self.names).get(account) {
            return n.clone();
        }
        let stem = names::stem(&self.root, account);
        let mut names = Packs::lock(&self.names);
        let taken = |n: &str| names.values().any(|v| v.eq_ignore_ascii_case(n)) || self.dir.join(n).exists();
        let mut name = format!("{stem}.{EXTENSION}");
        let mut i = 2;
        while taken(&name) {
            name = format!("{stem} ({i}).{EXTENSION}");
            i += 1;
        }
        names.insert(account.to_string(), name.clone());
        names::save(&self.root, &names);
        name
    }

    /// An account's open data file; `create` makes it when there's none.
    fn db(&self, account: &str, create: bool) -> io::Result<Option<Arc<Database>>> {
        self.open_db(account, create, false)
    }

    /// [`Packs::db`], for a write when `write` (one from the window's thread waits for a
    /// compaction, where a read is refused: [`crate::no_waiting`]).
    fn open_db(&self, account: &str, create: bool, write: bool) -> io::Result<Option<Arc<Database>>> {
        self.wait_while_compacted(account, write)?;
        // Held until the file is open and noted: two threads that both found it not open yet
        // both opened it, and the second heard "open in another copy" (an account's sync
        // connections start at once).
        let mut open = Packs::lock(&self.open);
        if let Some(db) = open.get(account) {
            return Ok(Some(db.clone()));
        }
        let known = Packs::lock(&self.names).contains_key(account);
        if !create && !known {
            return Ok(None);
        }
        let path = self.dir.join(self.name(account));
        if !create && !path.exists() {
            return Ok(None);
        }
        // Made new: it says how it's kept (`META`).
        let mut fresh = !path.exists();
        let db = match closing::open(&path) {
            Ok(db) => db,
            Err(redb::DatabaseError::DatabaseAlreadyOpen) => {
                return Err(other(format!("{} is open in another copy of Quatrelle", path.display())));
            }
            // The disk failing isn't damage (a file that isn't a data file is: InvalidData).
            Err(redb::DatabaseError::Storage(redb::StorageError::Io(e))) if e.kind() != io::ErrorKind::InvalidData => return Err(e),
            Err(e) if !damaged(&e) => return Err(other(format!("{}: {e}", path.display()))),
            Err(e) => {
                // Damaged: set aside, and start again (the server has the mail of most accounts).
                let aside = path.with_extension(format!("{EXTENSION}.damaged"));
                log::warn!("{}: {e}; set aside as {}", path.display(), aside.display());
                fs::rename(&path, &aside)?;
                fresh = true;
                open_file(&path).map_err(other)?
            }
        };
        if fresh {
            mark_new(&db, &path);
        }
        let db = Arc::new(db);
        open.insert(account.to_string(), db.clone());
        Ok(Some(db))
    }

    fn get(&self, account: &str, key: &str) -> io::Result<Option<Vec<u8>>> {
        self.get_capped(account, key, None)
    }

    /// [`Packs::get`], at most `max` bytes as written ([`read_file_within`]).
    fn get_within(&self, account: &str, key: &str, max: u64) -> io::Result<Option<Vec<u8>>> {
        self.get_capped(account, key, Some(max))
    }

    /// A file, without a cap ([`read_file`]: as every read always was) or within one.
    fn get_capped(&self, account: &str, key: &str, cap: Option<u64>) -> io::Result<Option<Vec<u8>>> {
        let Some(db) = self.db(account, false)? else { return Ok(None) };
        let tx = db.begin_read().map_err(other)?;
        let table = match tx.open_table(FILES) {
            Ok(t) => t,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(None),
            Err(e) => return Err(other(e)),
        };
        match cap {
            None => read_file(&tx, &table, key),
            Some(max) => read_file_within(&tx, &table, key, max),
        }
    }

    /// Whether a file is there (without reading it).
    fn has(&self, account: &str, key: &str) -> io::Result<bool> {
        let Some(db) = self.db(account, false)? else { return Ok(false) };
        let tx = db.begin_read().map_err(other)?;
        match tx.open_table(FILES) {
            Ok(t) => Ok(t.get(key).map_err(other)?.is_some()),
            Err(redb::TableError::TableDoesNotExist(_)) => Ok(false),
            Err(e) => Err(other(e)),
        }
    }

    /// Whether any file is under `prefix` (a folder), from the first key alone.
    fn has_under(&self, account: &str, prefix: &str) -> io::Result<bool> {
        let Some(db) = self.db(account, false)? else { return Ok(false) };
        let tx = db.begin_read().map_err(other)?;
        let table = match tx.open_table(FILES) {
            Ok(t) => t,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(false),
            Err(e) => return Err(other(e)),
        };
        let start = if prefix.is_empty() { String::new() } else { format!("{prefix}/") };
        let first = table.range(start.as_str()..).map_err(other)?.next();
        match first {
            Some(item) => Ok(item.map_err(other)?.0.value().starts_with(start.as_str())),
            None => Ok(false),
        }
    }

    /// The names of the files directly in `prefix` (a folder: `""` for the account's own), by key
    /// alone: what they hold isn't read (`cached_bodies` lists a validity folder of messages this
    /// way), and a folder inside is passed over in one step, not walked file by file (no listing
    /// today is of a folder with others inside; this keeps one from costing what they hold).
    /// Also how many keys it looked at. `max` names at most, the first in order: no key is looked
    /// at past them.
    fn children(&self, account: &str, prefix: &str, max: usize) -> io::Result<(Vec<String>, usize)> {
        if max == 0 {
            return Ok((Vec::new(), 0));
        }
        let Some(db) = self.db(account, false)? else { return Ok((Vec::new(), 0)) };
        let tx = db.begin_read().map_err(other)?;
        let table = match tx.open_table(FILES) {
            Ok(t) => t,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok((Vec::new(), 0)),
            Err(e) => return Err(other(e)),
        };
        let start = if prefix.is_empty() { String::new() } else { format!("{prefix}/") };
        let (mut out, mut looked) = (Vec::new(), 0usize);
        let mut from = start.clone();
        'seek: loop {
            for item in table.range(from.as_str()..).map_err(other)? {
                let (k, _) = item.map_err(other)?;
                looked = looked.saturating_add(1);
                let Some(name) = k.value().strip_prefix(start.as_str()) else { break 'seek };
                match name.split_once('/') {
                    None => {
                        out.push(name.to_string());
                        if out.len() >= max {
                            break 'seek;
                        }
                    }
                    // A folder: on past everything in it ('0' comes right after '/').
                    Some((inner, _)) => {
                        from = format!("{start}{inner}0");
                        continue 'seek;
                    }
                }
            }
            break;
        }
        Ok((out, looked))
    }

    /// Keys under `prefix` (a folder: `""` for the account's own), with their sizes.
    fn keys(&self, account: &str, prefix: &str) -> io::Result<Vec<(String, u64)>> {
        let Some(db) = self.db(account, false)? else { return Ok(Vec::new()) };
        let tx = db.begin_read().map_err(other)?;
        let table = match tx.open_table(FILES) {
            Ok(t) => t,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(Vec::new()),
            Err(e) => return Err(other(e)),
        };
        let start = if prefix.is_empty() { String::new() } else { format!("{prefix}/") };
        let mut out = Vec::new();
        for item in table.range(start.as_str()..).map_err(other)? {
            let (k, v) = item.map_err(other)?;
            let k = k.value();
            if !k.starts_with(&start) {
                break;
            }
            let v = v.value();
            out.push((k.to_string(), pieced_len(v).unwrap_or(v.len() as u64)));
        }
        Ok(out)
    }

    /// Change an account's data file in one transaction. Each commit keeps the file's free space
    /// with it (redb's quick repair): after a crash or a power cut the file opens at once, where a
    /// 45 GB one was gone through for 72 s first; a commit takes no longer for it (measured on a
    /// 17 GB file: 8.1 ms against 8.4).
    fn change(&self, account: &str, f: impl FnOnce(&mut Tables<'_>) -> io::Result<()>) -> io::Result<()> {
        self.change_in_tx(account, true, |t, _| f(t))
    }

    /// [`Packs::change`], `f` also given the transaction (to write `META` in the same commit: a
    /// recompress's cursor goes in with the batch it's after). The data file is made when the
    /// account has none only when `create` (a recompress never makes one: its account may have
    /// been removed meanwhile).
    fn change_in_tx(
        &self,
        account: &str,
        create: bool,
        f: impl FnOnce(&mut Tables<'_>, &redb::WriteTransaction) -> io::Result<()>,
    ) -> io::Result<()> {
        let Some(db) = self.open_db(account, create, true)? else { return Err(io::Error::from(io::ErrorKind::NotFound)) };
        let mut tx = db.begin_write().map_err(other)?;
        let _writing = self.writes.begin();
        tx.set_quick_repair(true);
        {
            let mut tables = Tables { files: tx.open_table(FILES).map_err(other)?, pieces: tx.open_table(PIECES).map_err(other)? };
            f(&mut tables, &tx)?;
        }
        tx.commit().map_err(other)
    }

    /// Write many files at once: one transaction per data file (a commit each was slow).
    pub(crate) fn write_many(&self, items: &[(PathBuf, Vec<u8>)]) -> Result<()> {
        let mut by_account: std::collections::BTreeMap<String, Vec<(String, &[u8])>> = std::collections::BTreeMap::new();
        for (p, bytes) in items {
            match self.place(p) {
                Place::In(a, k) => by_account.entry(a).or_default().push((k, bytes.as_slice())),
                Place::Account(_) | Place::Disk => write_atomic(p, bytes)?,
            }
        }
        for (a, files) in by_account {
            self.change(&a, |t| {
                for (k, bytes) in &files {
                    t.put(k.as_str(), bytes)?;
                }
                Ok(())
            })
            .map_err(|source| StoreError::Io { path: a.clone(), source })?;
        }
        Ok(())
    }

    pub(crate) fn read(&self, p: &Path) -> io::Result<Vec<u8>> {
        match self.place(p) {
            Place::In(a, k) => self.get(&a, &k)?.ok_or_else(|| io::Error::from(io::ErrorKind::NotFound)),
            Place::Account(_) => Err(io::Error::from(io::ErrorKind::IsADirectory)),
            Place::Disk => crate::files::read_settled(p),
        }
    }

    /// [`Packs::read`], at most `max` bytes as written: refused as it is read, never held past
    /// `max` and a byte ([`read_file_within`]).
    pub(crate) fn read_within(&self, p: &Path, max: u64) -> io::Result<Vec<u8>> {
        match self.place(p) {
            Place::In(a, k) => self.get_within(&a, &k, max)?.ok_or_else(|| io::Error::from(io::ErrorKind::NotFound)),
            Place::Account(_) => Err(io::Error::from(io::ErrorKind::IsADirectory)),
            Place::Disk => crate::files::read_disk_within(p, max),
        }
    }

    pub(crate) fn write(&self, p: &Path, bytes: &[u8]) -> Result<()> {
        match self.place(p) {
            Place::In(a, k) => {
                self.change(&a, |t| t.put(k.as_str(), bytes)).map_err(|source| StoreError::Io { path: p.display().to_string(), source })
            }
            Place::Account(_) | Place::Disk => write_atomic(p, bytes),
        }
    }

    pub(crate) fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        match (self.place(from), self.place(to)) {
            (Place::In(a, k), Place::In(b, k2)) if a == b => {
                let moving: Vec<String> = self.keys(&a, &k)?.into_iter().map(|(n, _)| n).chain(self.has(&a, &k)?.then(|| k.clone())).collect();
                if moving.is_empty() {
                    return Err(io::Error::from(io::ErrorKind::NotFound));
                }
                self.change_in_tx(&a, true, |t, tx| {
                    // The first key a file kept raw that compresses may have moved to.
                    let mut raw_to: Option<String> = None;
                    for old in &moving {
                        let new = format!("{k2}{}", old.strip_prefix(k.as_str()).unwrap_or(""));
                        // Moved as kept: not uncompressed and compressed again.
                        if let Some(v) = t.take_kept(old.as_str())? {
                            t.put_kept(new.as_str(), &v)?;
                            if v.len() >= DEFLATE_MIN && !deflated(&v) && raw_to.as_ref().is_none_or(|r| new < *r) {
                                raw_to = Some(new);
                            }
                        }
                    }
                    // A recompress may have passed where it went: it goes back for it.
                    match raw_to {
                        Some(to) => pull_back(tx, &t.files, &to, Packs::lock(&self.recompressing).contains(&a)),
                        None => Ok(()),
                    }
                })
            }
            (Place::Disk, Place::Disk) => crate::atomic::rename(from, to),
            _ => Err(io::Error::new(io::ErrorKind::Unsupported, "can't move between data files")),
        }
    }

    pub(crate) fn remove_file(&self, p: &Path) -> io::Result<()> {
        match self.place(p) {
            Place::In(a, k) => {
                if !self.has(&a, &k)? {
                    return Err(io::Error::from(io::ErrorKind::NotFound));
                }
                self.change(&a, |t| t.take_kept(k.as_str()).map(drop))
            }
            Place::Account(_) => Err(io::Error::from(io::ErrorKind::IsADirectory)),
            Place::Disk => fs::remove_file(p),
        }
    }

    /// Remove many files at once, those not there passed over: a transaction for
    /// [`REMOVED_AT_ONCE`] of them (one each held whoever waited for thousands to go: 47 s for
    /// 4,190 messages, as Quatrelle closed), so that another write waits for no more than that.
    /// Every one is tried; the first refusal is said.
    pub(crate) fn remove_many(&self, paths: &[PathBuf]) -> io::Result<()> {
        let mut said = Ok(());
        let mut hear = |r: io::Result<()>| {
            if said.is_ok() {
                said = r;
            }
        };
        let mut by_account: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for p in paths {
            match self.place(p) {
                // One not there asks for no transaction; one that can't be told is tried.
                Place::In(a, k) => {
                    if self.has(&a, &k).unwrap_or(true) {
                        by_account.entry(a).or_default().push(k);
                    }
                }
                Place::Account(_) => {}
                Place::Disk => match fs::remove_file(p) {
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    r => hear(r),
                },
            }
        }
        for (a, keys) in by_account {
            for some in keys.chunks(REMOVED_AT_ONCE) {
                hear(self.change(&a, |t| some.iter().try_for_each(|k| t.drop_kept(k))));
            }
        }
        said
    }

    /// An account's data file closed and its name forgotten together, under the lock an open takes
    /// (and looks the name up under): an open begun before ends first and is closed, one begun
    /// after finds no name and makes a file of its own. Closed and then forgotten in a second
    /// step, an open begun between the two put the old file back among the open ones with no
    /// name, and every later write for the id went into it: a new account given the id wrote in
    /// the removed one's file. Returns whether it was open, and its name.
    fn close_and_forget(&self, account: &str) -> (bool, Option<String>) {
        let mut open = Packs::lock(&self.open);
        let was_open = open.remove(account).is_some();
        #[cfg(test)]
        if let Some(hook) = Packs::lock(&self.let_go_hook).as_ref() {
            hook();
        }
        let name = Packs::lock(&self.names).remove(account);
        drop(open);
        (was_open, name)
    }

    /// An account let go but its data file kept where it is, as Outlook keeps a removed account's
    /// `.pst`: closed and no longer anyone's, so it can be opened again (File › Open & Export) and
    /// the same address added again gets a file of its own beside it. Returns the file.
    pub(crate) fn let_go(&self, account: &str) -> Option<PathBuf> {
        let (_, name) = self.close_and_forget(account);
        names::save(&self.root, &Packs::lock(&self.names));
        name.map(|n| self.dir.join(n)).filter(|f| f.exists())
    }

    pub(crate) fn remove_dir_all(&self, p: &Path) -> io::Result<()> {
        match self.place(p) {
            // The account goes: its data file with it — unless the user put it where they chose
            // (named by its whole path), which is theirs and stays there.
            Place::Account(a) => {
                let (had, name) = self.close_and_forget(&a);
                names::save(&self.root, &Packs::lock(&self.names));
                let legacy = fs::remove_dir_all(p).is_ok();
                match name.filter(|n| !Path::new(n).is_absolute()).map(|n| fs::remove_file(self.dir.join(n))) {
                    Some(r) => r.or(Ok(())),
                    None if had || legacy => Ok(()),
                    None => Err(io::Error::from(io::ErrorKind::NotFound)),
                }
            }
            Place::In(a, k) => {
                let gone: Vec<String> = self.keys(&a, &k)?.into_iter().map(|(n, _)| n).collect();
                if gone.is_empty() {
                    return Err(io::Error::from(io::ErrorKind::NotFound));
                }
                self.change(&a, |t| {
                    for g in &gone {
                        t.take_kept(g.as_str())?;
                    }
                    Ok(())
                })
            }
            Place::Disk => fs::remove_dir_all(p),
        }
    }

    pub(crate) fn is_file(&self, p: &Path) -> bool {
        match self.place(p) {
            Place::In(a, k) => self.has(&a, &k).unwrap_or(false),
            Place::Account(_) => false,
            Place::Disk => p.is_file(),
        }
    }

    pub(crate) fn exists(&self, p: &Path) -> bool {
        match self.place(p) {
            Place::In(a, k) => self.has(&a, &k).unwrap_or(false) || self.has_under(&a, &k).unwrap_or(false),
            Place::Account(a) => self.file(&a).is_some_and(|f| f.exists()),
            Place::Disk => p.exists(),
        }
    }

    /// The files directly in a folder, by name, `max` at most; an error when its data file can't
    /// be read.
    pub(crate) fn try_list(&self, dir: &Path, max: usize) -> io::Result<Vec<(String, PathBuf)>> {
        let (a, k) = match self.place(dir) {
            Place::In(a, k) => (a, k),
            Place::Account(a) => (a, String::new()),
            Place::Disk => {
                let rd = match fs::read_dir(dir) {
                    Ok(rd) => rd,
                    Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
                    Err(e) => return Err(e),
                };
                return Ok(rd
                    .filter_map(|e| e.ok())
                    .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                    .filter_map(|e| Some((e.file_name().to_str()?.to_string(), e.path())))
                    .take(max)
                    .collect());
            }
        };
        Ok(self.children(&a, &k, max)?.0.into_iter().map(|name| (name.clone(), dir.join(name))).collect())
    }

    /// Every file under a folder (an account's: all of its data file), at any depth. A data file
    /// that can't be opened or read is an error, never an empty list: what's carried over by this
    /// list is all that's kept of a file about to be removed.
    pub(crate) fn walk(&self, dir: &Path) -> io::Result<Vec<PathBuf>> {
        let (a, k) = match self.place(dir) {
            Place::In(a, k) => (a, k),
            Place::Account(a) => (a, String::new()),
            Place::Disk => return Ok(Vec::new()),
        };
        let base = self.root.join(&a);
        Ok(self.keys(&a, &k)?.into_iter().map(|(key, _)| key.split('/').fold(base.clone(), |p, seg| p.join(seg))).collect())
    }

    /// Bytes under a folder: an account's is its data file's size.
    pub(crate) fn size(&self, dir: &Path) -> Option<u64> {
        match self.place(dir) {
            Place::Account(a) => Some(self.file(&a).and_then(|f| fs::metadata(f).ok()).map_or(0, |m| on_disk(&m))),
            Place::In(a, k) => Some(self.keys(&a, &k).unwrap_or_default().iter().map(|(_, n)| n).fold(0u64, |s, n| s.saturating_add(*n))),
            Place::Disk => None,
        }
    }

    /// Account folders from before (files in `<root>/<account>`) come into their data files;
    /// each folder goes once all its files are in and read back.
    fn bring_in_folders(&self) -> Result<()> {
        let Ok(rd) = fs::read_dir(&self.root) else { return Ok(()) };
        let accounts: Vec<String> = crate::files::read_settled(&self.root.join("accounts.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<Vec<quatrelle_model::AccountConfig>>(&b).ok())
            .map(|l| l.into_iter().map(|a| crate::safe_segment(&a.id)).collect())
            .unwrap_or_default();
        for entry in rd.flatten() {
            let Some(name) = entry.file_name().to_str().map(str::to_string) else { continue };
            if !entry.file_type().is_ok_and(|t| t.is_dir()) || !accounts.contains(&name) {
                continue;
            }
            let folder = entry.path();
            let mut files = Vec::new();
            let mut stack = vec![(folder.clone(), String::new())];
            while let Some((dir, rel)) = stack.pop() {
                for e in fs::read_dir(&dir).map_err(io_err(&dir))?.flatten() {
                    let Some(n) = e.file_name().to_str().map(str::to_string) else { continue };
                    let key = if rel.is_empty() { n } else { format!("{rel}/{n}") };
                    match e.file_type() {
                        Ok(t) if t.is_dir() => stack.push((e.path(), key)),
                        Ok(t) if t.is_file() => files.push((key, e.path())),
                        _ => {}
                    }
                }
            }
            let had_file = self.file(&name).is_some_and(|f| f.exists());
            let r = (|| -> io::Result<()> {
                self.change(&name, |t| {
                    for (key, path) in &files {
                        // A file already in the data file is newer than one left in a folder.
                        if !t.has(key.as_str())? {
                            t.put(key.as_str(), &fs::read(path)?)?;
                        }
                    }
                    Ok(())
                })?;
                for (key, path) in &files {
                    let back = self.get(&name, key)?;
                    if back.is_none() || (!had_file && back != fs::read(path).ok()) {
                        return Err(other(format!("{key} didn't come in whole")));
                    }
                }
                Ok(())
            })();
            match r {
                Ok(()) => {
                    let _ = fs::remove_dir_all(&folder);
                }
                Err(e) => {
                    if !had_file {
                        Packs::lock(&self.open).remove(&name);
                        if let Some(f) = self.file(&name) {
                            let _ = fs::remove_file(f);
                        }
                    }
                    return Err(io_err(&folder)(e));
                }
            }
        }
        Ok(())
    }
}

/// Batches of a data file read for copying, at most this many bytes each.
const BATCH: usize = 32 << 20;

/// Every file in the data file at `path` (its path inside the account, its bytes), handed to
/// `each` in batches. It's read from a copy at `tmp`, so the original is never changed (opening a
/// database may write to it) and one another Quatrelle has open can still be read.
pub(crate) fn read_data_file(path: &Path, tmp: &Path, each: &mut dyn FnMut(Vec<(String, Vec<u8>)>) -> Result<()>) -> Result<usize> {
    let io_err = |source: io::Error| StoreError::Io { path: path.display().to_string(), source };
    fs::copy(path, tmp).map_err(|e| match e.raw_os_error() {
        // Windows' sharing and lock violations: an account here (or another copy) has it open.
        Some(32 | 33) => io_err(io::Error::other("it's in use: an account in Quatrelle has it open")),
        _ => io_err(e),
    })?;
    let read = (|| -> Result<usize> {
        let not_ours = |e: &dyn std::fmt::Display| io_err(io::Error::new(io::ErrorKind::InvalidData, format!("not a Quatrelle data file ({e})")));
        let db = Database::builder().set_cache_size(CACHE).open(tmp).map_err(|e| not_ours(&e))?;
        let tx = db.begin_read().map_err(|e| not_ours(&e))?;
        let table = match tx.open_table(FILES) {
            Ok(t) => t,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(0),
            Err(e) => return Err(not_ours(&e)),
        };
        let (mut batch, mut size, mut n) = (Vec::new(), 0usize, 0usize);
        for item in table.iter().map_err(|e| not_ours(&e))? {
            let (k, _) = item.map_err(|e| not_ours(&e))?;
            let Some(v) = read_file(&tx, &table, k.value()).map_err(|e| not_ours(&e))? else { continue };
            size = size.saturating_add(v.len());
            batch.push((k.value().to_string(), v));
            n += 1;
            if size >= BATCH {
                each(std::mem::take(&mut batch))?;
                size = 0;
            }
        }
        if !batch.is_empty() {
            each(batch)?;
        }
        Ok(n)
    })();
    let _ = fs::remove_file(tmp);
    read
}

pub(crate) use crate::on_disk;

mod closing;
mod compact;
pub(crate) use closing::may_be_closing;
pub(crate) use compact::no_waiting;
#[cfg(test)]
mod tests;
