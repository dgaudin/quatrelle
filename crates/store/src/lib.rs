// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Quatrelle's local-first cache.
//!
//! Everything the app shows comes from here, so mail stays readable and searchable offline. The
//! network layer writes what it syncs; the engine reads. Layout under the data folder:
//!
//! ```text
//! accounts.json                       account settings (never passwords)
//! <account>/folders.json              the folder list with counts
//! <account>/ops/<n>.json              changes made offline, replayed when online (RFC 4549),
//!                                     one a file in the order made (an `ops.json` from
//!                                     before is read first)
//! <account>/<folder-hash>/state.json  UIDVALIDITY, UIDNEXT, HIGHESTMODSEQ and the summaries
//! <account>/<folder-hash>/<validity>/<uid>.eml   downloaded message sources
//! <account>/<folder-hash>/files/      what the files attached say, read for search: a text a
//!                                     message, and the words of all
//! keymap.json                         the user's own keyboard shortcuts, written by hand and
//!                                     only ever read ([`keymap`])
//! ```
//!
//! Every file is written to a temporary name and renamed into place, so a crash or power cut
//! leaves either the old or the new version, never half of one.
//!
//! [`Store::memory`] keeps the same layout in memory instead, for the browser (which has no
//! files) and for tests; [`Store::snapshot`] and [`Store::memory_from`] carry what should
//! outlast the page.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod keymap;
pub mod location;
#[cfg(not(target_arch = "wasm32"))]
mod packed;
#[cfg(not(target_arch = "wasm32"))]
pub use packed::EXTENSION as DATA_FILE_EXTENSION;
#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub use packed::fuzz_data_file;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

use quatrelle_model::{AccountConfig, Folder, MessageKey, Op, SendOptions, Summary, sort_newest_first};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("{path}: {source}")]
    Io { path: String, source: io::Error },
    #[error("{path}: {source}")]
    Json { path: String, source: serde_json::Error },
    /// The list of data files (`datafiles.json`) couldn't be read at all: nothing is opened.
    #[error("the list of data files couldn't be read: {path}")]
    NamesUnreadable {
        path: String,
        #[source]
        source: io::Error,
    },
    /// A file that must not be taken for an empty one is there and can't be read as what it is.
    /// It stays where it is, as it is.
    #[error("a file Quatrelle keeps is damaged: {path}")]
    Damaged { path: String },
}

pub type Result<T> = std::result::Result<T, StoreError>;

/// How many damaged copies of one file are kept aside ([`Store::set_aside`]: `.bad`, `.bad.2`…).
const ASIDE_COPIES: u32 = 9;

impl StoreError {
    /// Whether a file was refused for its length ([`Store::account_file_within`]).
    pub fn too_large(&self) -> bool {
        matches!(self, StoreError::Io { source, .. } if source.kind() == io::ErrorKind::FileTooLarge)
    }
}

fn io_err(path: &Path) -> impl FnOnce(io::Error) -> StoreError + '_ {
    move |source| StoreError::Io { path: path.display().to_string(), source }
}

/// The room a file takes on the disk: its length, less the holes in it on Unix. redb grows a
/// file under 4 GiB by doubling it, and on Linux the new half is a hole until it's written: by
/// its length, the cache looked twice as big as it was right after Compact Now. Windows (NTFS)
/// reserves the room it grows by: its length is what it takes.
pub(crate) fn on_disk(m: &fs::Metadata) -> u64 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        m.len().min(m.blocks().saturating_mul(512))
    }
    #[cfg(not(unix))]
    {
        m.len()
    }
}

/// What the cache knows about one folder (RFC 4549 §4.3 and RFC 7162 state). The session keeps
/// its messages shared ([`FolderState::shared`]) with the list on screen and search results,
/// rather than copied into them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderState<M = Summary> {
    /// UIDVALIDITY when the cache was filled; a different value on the server empties it.
    pub validity: u32,
    /// UIDNEXT at the last sync: messages at or above it are new.
    pub uid_next: u32,
    /// HIGHESTMODSEQ at the last sync (0 when the server lacks CONDSTORE).
    pub highest_modseq: u64,
    /// Newest first.
    pub messages: Vec<M>,
    /// How many of the newest messages it was filled with (the setting then): raised since,
    /// the older mail is fetched once.
    #[serde(default)]
    pub window: usize,
}

/// Folder lists longer than this are kept in pages of this many messages (by number, so new mail
/// changes the last page only, and a flag one page).
pub const PAGE_MESSAGES: usize = 4096;

/// A folder's `state.json`: the folder's sync state and its list, or for a big folder the hashes
/// of the pages its list is kept in (`state-<n>.json`).
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct StateFile {
    validity: u32,
    uid_next: u32,
    highest_modseq: u64,
    messages: Vec<Summary>,
    window: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pages: Vec<u64>,
    /// The first number in each page (a head from before has none): a mark reads the page its
    /// message is in alone ([`folders::MARKS`]).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    firsts: Vec<u32>,
    /// How many messages its pages hold.
    #[serde(skip_serializing_if = "is_zero_usize")]
    count: usize,
}

fn is_zero_usize(n: &usize) -> bool {
    *n == 0
}

mod listing;
pub use listing::ListWriter;

/// A page's hash (FNV-1a over its JSON), to tell which pages changed.
fn page_hash(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

impl<M: std::borrow::Borrow<Summary>> FolderState<M> {
    pub fn find(&self, uid: u32) -> Option<&Summary> {
        self.messages.iter().map(M::borrow).find(|m| m.key.uid == uid)
    }

    pub fn unread(&self) -> u32 {
        u32::try_from(self.messages.iter().map(M::borrow).filter(|m| !m.flags.seen && !m.flags.deleted).count()).unwrap_or(u32::MAX)
    }

    /// The number for the next message filed in `account`'s `folder` (this list): at least
    /// `uid_next`, past every number in the list, never 0; an error once they've run out (a
    /// damaged list at the last one).
    pub fn free_uid(&self, account: &str, folder: &str) -> Result<u32> {
        let past = match self.messages.iter().map(|m| m.borrow().key.uid).max() {
            Some(u) => u.checked_add(1).ok_or_else(|| no_uids_left(account, folder))?,
            None => 1,
        };
        Ok(self.uid_next.max(past).max(1))
    }

    /// The same state with other messages.
    fn with<N>(&self, messages: Vec<N>) -> FolderState<N> {
        FolderState { validity: self.validity, uid_next: self.uid_next, highest_modseq: self.highest_modseq, messages, window: self.window }
    }
}

impl FolderState {
    pub fn find_mut(&mut self, uid: u32) -> Option<&mut Summary> {
        self.messages.iter_mut().find(|m| m.key.uid == uid)
    }

    /// Give `uid` to a message filed in `account`'s `folder` and move `uid` on: an error, to be
    /// returned before anything is written, when there's no number after it (two messages under
    /// one number are one source written over the other).
    pub fn take_uid(uid: &mut u32, account: &str, folder: &str) -> Result<u32> {
        let next = uid.checked_add(1).ok_or_else(|| no_uids_left(account, folder))?;
        Ok(std::mem::replace(uid, next))
    }

    /// Its messages shared, each copied only when changed (as the session keeps a folder).
    pub fn shared(self) -> FolderState<Arc<Summary>> {
        let head = self.with(Vec::new());
        FolderState { messages: self.messages.into_iter().map(Arc::new).collect(), ..head }
    }
}

impl FolderState<Arc<Summary>> {
    /// A message to change: this one's alone (a list shown before keeps it as it was).
    pub fn find_mut(&mut self, uid: u32) -> Option<&mut Summary> {
        self.messages.iter_mut().find(|m| m.key.uid == uid).map(Arc::make_mut)
    }

    /// Its messages copied out, to be written.
    pub fn owned(&self) -> FolderState {
        self.with(self.messages.iter().map(|m| Summary::clone(m)).collect())
    }
}

fn no_uids_left(account: &str, folder: &str) -> StoreError {
    StoreError::Io { path: format!("{account}/{folder}"), source: io::Error::other("the folder has no message numbers left") }
}

/// A message waiting in the Outbox (its source is stored next to it as `<id>.eml`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutboxItem {
    pub id: u64,
    /// Envelope sender and recipients (Bcc included: it isn't in the message).
    pub from: String,
    pub recipients: Vec<String>,
    /// Where a copy goes once sent.
    #[serde(default)]
    pub sent_folder: Option<String>,
    /// When it was queued (Unix seconds).
    #[serde(default)]
    pub queued: i64,
    #[serde(default)]
    pub attempts: u32,
    /// Why the last attempt failed.
    #[serde(default)]
    pub error: Option<String>,
    /// Held back until then (Unix seconds; 0 = send at once): Outlook's Delay Delivery.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub not_before: i64,
    /// What it asks of its sending (a delivery receipt, its copy). An earlier version doesn't
    /// read them, and sends it all the same.
    #[serde(default, skip_serializing_if = "SendOptions::is_plain", deserialize_with = "SendOptions::lenient")]
    pub options: SendOptions,
    /// The mail merge it's of. An earlier version doesn't read it, and sends it all the same.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "bodies::batch_lenient")]
    pub batch: Option<Batch>,
}

fn is_zero(n: &i64) -> bool {
    *n == 0
}

/// FNV-1a: a stable, dependency-free hash for folder directory names (folder names can hold
/// characters no file system accepts).
pub fn fnv64(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Keep only characters that are safe in a path segment.
pub(crate) fn safe_segment(s: &str) -> String {
    let v: String = s.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').take(64).collect();
    if v.is_empty() { format!("x{:x}", fnv64(s)) } else { v }
}

/// A path inside an account (`a/b/c`) from a data file, when every part of it is a plain name:
/// nothing that climbs out (`..`), no drive or root, no odd characters.
fn inner_path(key: &str) -> Option<PathBuf> {
    if key.is_empty() || key.len() > 512 {
        return None;
    }
    let mut out = PathBuf::new();
    for part in key.split('/') {
        let plain = !part.is_empty()
            && part != "."
            && part != ".."
            && part.len() <= 128
            && part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
        if !plain {
            return None;
        }
        out.push(part);
    }
    Some(out)
}

/// A document name kept inside the data folder.
fn safe_doc(name: &str) -> String {
    let v: String = name.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')).take(64).collect();
    let v = v.trim_start_matches('.').to_string();
    if v.is_empty() { "doc.json".into() } else { v }
}

#[derive(Clone, Debug)]
pub struct Store {
    root: PathBuf,
    files: Routed,
    /// Serializes changes to the journal of changes waiting (`ops/`, and an `ops.json` from
    /// before) between the pool (the window's thread) and the account threads.
    changes: Arc<Mutex<()>>,
    /// Serializes changes to the transfers' files ([`Store::update_transfer_lot`]).
    transfers: Arc<Mutex<()>>,
    /// Serializes changes to the Outboxes' files between the window and the account threads.
    outboxes: Arc<Mutex<()>>,
    /// How many times each account was removed ([`Store::while_kept`]).
    removals: Arc<RwLock<HashMap<String, u64>>>,
    /// How many message sources were read ([`Store::reads`]).
    reads: Arc<std::sync::atomic::AtomicU64>,
    /// The folders whose lists' changes are noted ([`Store::note_changes`]).
    noting: Arc<Mutex<folders::Notings>>,
    /// Which folders' lists were written since it opened ([`Store::list_stamp`]).
    stamps: Arc<Mutex<folders::Stamps>>,
    /// The message numbers set aside ([`Store::set_numbers_aside`]).
    aside: Arc<Mutex<folders::Aside>>,
    /// The message sources written since the window last took them ([`Store::take_arrivals`]).
    arrivals: Arc<Mutex<bodies::Arrivals>>,
}

impl Store {
    /// Open (creating if needed) a cache rooted at `root`.
    pub fn open(root: impl Into<PathBuf>) -> Result<Store> {
        let root = root.into();
        private_dir(&root)?;
        Ok(Store {
            files: Routed::new(&root, Files::Disk),
            root,
            changes: Arc::default(),
            transfers: Arc::default(),
            outboxes: Arc::default(),
            removals: Arc::default(),
            reads: Arc::default(),
            noting: Arc::default(),
            stamps: Arc::default(),
            aside: Arc::default(),
            arrivals: Arc::default(),
        })
    }

    /// A cache whose accounts are each one data file in `files` (as Outlook keeps a `.pst` per
    /// account), with the account list and the app's own files in `root`. Account folders a
    /// cache at `root` had from before are brought into data files. A list of which data file is
    /// whose that can't be read is [`StoreError::NamesUnreadable`], with nothing made: `root` is
    /// made once it's read.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open_packed(root: impl Into<PathBuf>, files: impl AsRef<Path>) -> Result<Store> {
        let root = root.into();
        let packs = packed::Packs::open(&root, files.as_ref())?;
        Ok(Store {
            files: Routed::new(&root, Files::Packed(Arc::new(packs))),
            root,
            changes: Arc::default(),
            transfers: Arc::default(),
            outboxes: Arc::default(),
            removals: Arc::default(),
            reads: Arc::default(),
            noting: Arc::default(),
            stamps: Arc::default(),
            aside: Arc::default(),
            arrivals: Arc::default(),
        })
    }

    /// A cache kept in memory only (clones share it).
    pub fn memory() -> Store {
        let root = PathBuf::from("memory");
        Store {
            files: Routed::new(&root, Files::Memory(Arc::default(), Arc::default())),
            root,
            changes: Arc::default(),
            transfers: Arc::default(),
            outboxes: Arc::default(),
            removals: Arc::default(),
            reads: Arc::default(),
            noting: Arc::default(),
            stamps: Arc::default(),
            aside: Arc::default(),
            arrivals: Arc::default(),
        }
    }

    /// A memory cache whose files can be made to fail ([`Store::fail`]), for tests of what a
    /// store error loses.
    #[doc(hidden)]
    pub fn failing() -> Store {
        let root = PathBuf::from("memory");
        let faults = files::Faults {
            files: Files::Memory(Arc::default(), Arc::default()),
            reads: Mutex::default(),
            writes: Mutex::default(),
            quiet: Mutex::default(),
            left: Mutex::default(),
            written: Mutex::default(),
        };
        Store {
            files: Routed::new(&root, Files::Failing(Arc::new(faults))),
            root,
            changes: Arc::default(),
            transfers: Arc::default(),
            outboxes: Arc::default(),
            removals: Arc::default(),
            reads: Arc::default(),
            noting: Arc::default(),
            stamps: Arc::default(),
            aside: Arc::default(),
            arrivals: Arc::default(),
        }
    }

    /// From now on, a [`Store::failing`] cache fails to read the files whose path ends with
    /// `reads` (`state.json`, `.eml`), and to write, rename or remove those ending with `writes`;
    /// `None` lets them work again; a leading `!` makes them damaged rather than failing; `|`
    /// separates several endings (`7.json|7.eml`). Other caches ignore it.
    #[doc(hidden)]
    pub fn fail(&self, reads: Option<&str>, writes: Option<&str>) {
        if let Files::Failing(f) = &self.files.main {
            *f.reads.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = reads.map(str::to_string);
            *f.writes.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = writes.map(str::to_string);
        }
    }

    /// From now on, a [`Store::failing`] cache answers `Ok` to a removal of the files or folders
    /// whose path ends with `removals`, and removes nothing: what a data file does when it can't
    /// look whether they're there; `|` separates several endings. `None` lets them go again.
    /// Other caches ignore it.
    #[doc(hidden)]
    pub fn fail_quietly(&self, removals: Option<&str>) {
        if let Files::Failing(f) = &self.files.main {
            *f.quiet.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = removals.map(str::to_string);
        }
    }

    /// A [`Store::failing`] cache makes `writes` more writes and removals, then none, as when the
    /// power goes or the process is killed: what's kept is what was written till then. `None`:
    /// the power is back. Other caches ignore it.
    #[doc(hidden)]
    pub fn cut_after(&self, writes: Option<usize>) {
        if let Files::Failing(f) = &self.files.main {
            *f.left.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = writes;
        }
    }

    /// Whether [`Store::cut_after`]'s writes are all made.
    #[doc(hidden)]
    pub fn is_cut(&self) -> bool {
        matches!(&self.files.main, Files::Failing(f) if *f.left.lock().unwrap_or_else(std::sync::PoisonError::into_inner) == Some(0))
    }

    /// What a [`Store::failing`] cache wrote so far: by file name, how many times and the bytes
    /// (nothing for other caches).
    #[doc(hidden)]
    pub fn written(&self) -> BTreeMap<String, (usize, u64)> {
        match &self.files.main {
            Files::Failing(f) => f.written.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone(),
            _ => BTreeMap::new(),
        }
    }

    /// A memory cache holding files from an earlier [`Store::snapshot`].
    pub fn memory_from(files: Vec<(String, Vec<u8>)>) -> Store {
        let s = Store::memory();
        if let Files::Memory(m, _) = &s.files.main {
            // Paths stay inside the cache.
            let inside = files.into_iter().filter(|(p, _)| !p.split('/').any(|seg| seg.is_empty() || seg == "." || seg == ".."));
            let entries: BTreeMap<PathBuf, Vec<u8>> = inside.map(|(p, v)| (p.split('/').fold(s.root.clone(), |acc, seg| acc.join(seg)), v)).collect();
            Files::with(m, |m| m.extend(entries));
        }
        s
    }

    /// This cache as a reader has it: the same files, nothing of them written, renamed or removed
    /// through it (each is refused with an error). AI agents read through one beside the
    /// window's session, which alone changes the cache: a reading session that saved would write
    /// over what the window changed since it read.
    pub fn reading(&self) -> Store {
        let mut s = self.clone();
        s.files.reading = true;
        s
    }

    /// Whether this is a copy that only reads ([`Store::reading`]).
    pub fn only_reads(&self) -> bool {
        self.files.reading
    }

    /// A memory cache's files whose relative path (`a1/folders.json`) `keep` accepts; empty for
    /// a cache on disk.
    pub fn snapshot(&self, keep: impl Fn(&str) -> bool) -> Vec<(String, Vec<u8>)> {
        let Files::Memory(m, _) = &self.files.main else { return Vec::new() };
        Files::with(m, |m| {
            m.iter()
                .filter_map(|(k, v)| {
                    let rel = k.strip_prefix(&self.root).ok()?;
                    let rel: Vec<&str> = rel.iter().map(|s| s.to_str()).collect::<Option<_>>()?;
                    Some((rel.join("/"), v))
                })
                .filter(|(p, _)| keep(p))
                .map(|(p, v)| (p, v.clone()))
                .collect()
        })
    }

    /// Whether the cache lives in memory.
    pub fn is_memory(&self) -> bool {
        matches!(self.files.main, Files::Memory(..))
    }

    /// Start noting which files of a memory cache change, for [`Store::take_changes`].
    pub fn track_changes(&self) {
        if let Files::Memory(_, changed) = &self.files.main {
            let mut g = changed.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            g.get_or_insert_with(Default::default);
        }
    }

    /// The files of a memory cache changed since the last call (once [`Store::track_changes`]
    /// started): relative path and the bytes now, `None` for a file removed. Lets the browser
    /// keep the cache between visits.
    pub fn take_changes(&self) -> Vec<(String, Option<Vec<u8>>)> {
        let Files::Memory(m, changed) = &self.files.main else { return Vec::new() };
        let paths = {
            let mut g = changed.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match g.as_mut() {
                Some(set) => std::mem::take(set),
                None => return Vec::new(),
            }
        };
        Files::with(m, |m| {
            paths
                .into_iter()
                .filter_map(|k| {
                    let rel = k.strip_prefix(&self.root).ok()?;
                    let rel: Vec<&str> = rel.iter().map(|s| s.to_str()).collect::<Option<_>>()?;
                    Some((rel.join("/"), m.get(&k).cloned()))
                })
                .collect()
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Where the cache writes on disk: its data files' folder, or the cache itself; `None` for
    /// one kept in memory.
    pub fn data_dir(&self) -> Option<PathBuf> {
        match &self.files.main {
            Files::Disk => Some(self.root.clone()),
            #[cfg(not(target_arch = "wasm32"))]
            Files::Packed(p) => Some(p.dir().to_path_buf()),
            Files::Memory(..) | Files::Failing(_) => None,
        }
    }

    fn folder_dir(&self, account: &str, folder: &str) -> PathBuf {
        self.account_dir(account).join(format!("f{:016x}", fnv64(folder)))
    }

    /// Where a message's source is cached.
    pub fn body_path(&self, key: &MessageKey) -> PathBuf {
        self.folder_dir(&key.account, &key.folder).join(key.validity.to_string()).join(format!("{}.eml", key.uid))
    }

    fn read_json<T: DeserializeOwned + Default>(&self, path: &Path) -> Result<T> {
        self.read_json_within(path, None)
    }

    /// As `read_json`, no further than `max` bytes when given: a longer file is set aside as a
    /// damaged one is, unread.
    fn read_json_within<T: DeserializeOwned + Default>(&self, path: &Path, max: Option<u64>) -> Result<T> {
        let read = match max {
            Some(max) => self.files.read_within(path, max),
            None => self.files.read(path),
        };
        match read {
            Err(e) if e.kind() == io::ErrorKind::FileTooLarge => {
                log::warn!("{}: longer than its cap, starting fresh", path.display());
                let _ = self.files.rename(path, &path.with_extension("json.bad"));
                Ok(T::default())
            }
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(v) => Ok(v),
                Err(source) => {
                    // A damaged cache file is not worth failing over: it is rebuilt by the next
                    // sync. Keep the bad copy for diagnosis.
                    log::warn!("{}: unreadable, starting fresh: {source}", path.display());
                    let _ = self.files.rename(path, &path.with_extension("json.bad"));
                    Ok(T::default())
                }
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(T::default()),
            Err(e) => Err(io_err(path)(e)),
        }
    }

    /// As `read_json`, but a damaged file is an error and is neither renamed nor replaced. One that
    /// isn't there is empty.
    fn read_json_strict<T: DeserializeOwned + Default>(&self, path: &Path) -> Result<T> {
        match self.files.read(path) {
            // Not what serde says: it quotes the file.
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| StoreError::Damaged { path: path.display().to_string() }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(T::default()),
            Err(e) => Err(io_err(path)(e)),
        }
    }

    fn write_json<T: Serialize + ?Sized>(&self, path: &Path, value: &T) -> Result<()> {
        let bytes = serde_json::to_vec(value).map_err(|source| StoreError::Json { path: path.display().to_string(), source })?;
        self.files.write(path, &bytes)
    }

    /// A damaged file set aside under a name of its own (`.bad`, `.bad.2`… the oldest replaced past
    /// 9): a copy written whole, the file left where it is for what replaces it to be written after
    /// (a copy that can't be written is an error, and then nothing should be). None there, none.
    pub(crate) fn set_aside(&self, path: &Path) -> Result<()> {
        let bytes = match self.files.read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(io_err(path)(e)),
        };
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let slot = |i: u32| path.with_file_name(if i == 1 { format!("{name}.bad") } else { format!("{name}.bad.{i}") });
        let to = match (1..=ASIDE_COPIES).map(slot).find(|p| !self.files.exists(p)) {
            Some(free) => free,
            // All taken: the oldest (`.bad`) goes, each other moves down one, this one last.
            None => {
                let oldest = slot(1);
                match self.files.remove_file(&oldest) {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(io_err(&oldest)(e)),
                    _ => {}
                }
                for i in 2..=ASIDE_COPIES {
                    let from = slot(i);
                    self.files.rename(&from, &slot(i - 1)).map_err(io_err(&from))?;
                }
                slot(ASIDE_COPIES)
            }
        };
        self.files.write(&to, &bytes)?;
        log::warn!("{}: damaged, a copy kept as {}", path.display(), to.display());
        Ok(())
    }

    /// A small document at the top of the data folder (`rules.json`, `snoozes.json`); empty when
    /// missing or damaged. `name` is a plain file name.
    pub fn load_doc<T: DeserializeOwned + Default>(&self, name: &str) -> Result<T> {
        self.read_json(&self.root.join(safe_doc(name)))
    }

    /// As [`Store::load_doc`], read no further than `max` bytes: a longer document is set aside
    /// as a damaged one is (`.json.bad`), and read as empty. For a document whose length the
    /// person, or anyone with the folder, decides (the templates).
    pub fn load_doc_within<T: DeserializeOwned + Default>(&self, name: &str, max: u64) -> Result<T> {
        self.read_json_within(&self.root.join(safe_doc(name)), Some(max))
    }

    /// As [`Store::load_doc`], for a document that must never be taken for an empty one: a damaged
    /// one is [`StoreError::Damaged`], left as it is ([`Store::set_doc_aside`] takes it away).
    pub fn load_doc_strict<T: DeserializeOwned + Default>(&self, name: &str) -> Result<T> {
        self.read_json_strict(&self.root.join(safe_doc(name)))
    }

    /// A damaged document at the top of the data folder set aside ([`Store::set_aside`]), then gone
    /// from its place: read next, it's none, and saved anew.
    pub fn set_doc_aside(&self, name: &str) -> Result<()> {
        let path = self.root.join(safe_doc(name));
        self.set_aside(&path)?;
        match self.files.remove_file(&path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(io_err(&path)(e)),
            _ => Ok(()),
        }
    }

    pub fn save_doc<T: Serialize + ?Sized>(&self, name: &str, value: &T) -> Result<()> {
        self.write_json(&self.root.join(safe_doc(name)), value)
    }

    /// A small document kept with an account's cache (removed with it).
    pub fn load_account_doc<T: DeserializeOwned + Default>(&self, account: &str, name: &str) -> Result<T> {
        self.read_json(&self.account_dir(account).join(safe_doc(name)))
    }

    /// As [`Store::load_account_doc`], for a document that must never be taken for an empty one
    /// (the public folders followed: taken for none, every one kept lost its cache): a damaged
    /// one is [`StoreError::Damaged`], left as it is.
    pub fn load_account_doc_strict<T: DeserializeOwned + Default>(&self, account: &str, name: &str) -> Result<T> {
        self.read_json_strict(&self.account_dir(account).join(safe_doc(name)))
    }

    /// As [`Store::load_account_doc`], no further than `max` bytes: a longer document is set aside
    /// unread, as a damaged one is.
    pub fn load_account_doc_within<T: DeserializeOwned + Default>(&self, account: &str, name: &str, max: u64) -> Result<T> {
        self.read_json_within(&self.account_dir(account).join(safe_doc(name)), Some(max))
    }

    pub fn save_account_doc<T: Serialize + ?Sized>(&self, account: &str, name: &str, value: &T) -> Result<()> {
        self.write_json(&self.account_dir(account).join(safe_doc(name)), value)
    }

    /// An account's document gone (from its data file too, which may outlive the account); none
    /// there is no error.
    pub fn remove_account_doc(&self, account: &str, name: &str) -> Result<()> {
        self.files.may_change().map_err(io_err(&self.root))?;
        let path = self.account_dir(account).join(safe_doc(name));
        match self.files.remove_file(&path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(io_err(&path)(e)),
            _ => Ok(()),
        }
    }

    /// The list of accounts kept. None yet is no account; one that can't be read is the disk's
    /// error, and a damaged one [`StoreError::Damaged`], left as it is: never taken for none, which
    /// the next save would have written over.
    pub fn load_accounts(&self) -> Result<Vec<AccountConfig>> {
        self.read_json_strict(&self.root.join("accounts.json"))
    }

    /// The list of accounts kept. An account added beside a data file of its name (one removed,
    /// its file kept) gets its own file now, numbered beside it; one kept online only has none.
    pub fn save_accounts(&self, accounts: &[AccountConfig]) -> Result<()> {
        self.write_json(&self.root.join("accounts.json"), accounts)?;
        #[cfg(not(target_arch = "wasm32"))]
        if let Files::Packed(x) = &self.files.main {
            for a in accounts.iter().filter(|a| !a.keeps_online() && !self.is_online_only(&a.id)) {
                // Not made now: made at its first write, as before.
                if let Err(e) = x.number_beside_its_name(&safe_segment(&a.id), &a.email) {
                    log::warn!("an account's data file wasn't made yet: {:?}", e.kind());
                }
            }
        }
        Ok(())
    }

    /// An account's folder list; none there is an empty one. A damaged one is an error that names
    /// it ([`StoreError::Damaged`]), left where it is: taken for none, every folder kept here was
    /// taken for gone, and the next list saved (one folder touched) was written over the others.
    /// The folders of its online archive (`Folder::archive`) are held in memory from here on
    /// ([`Store::hold_folders`]): a new run knows them before it reads one.
    pub fn load_folders(&self, account: &str) -> Result<Vec<Folder>> {
        let folders: Vec<Folder> = self.read_json_strict(&self.account_dir(account).join("folders.json"))?;
        self.hold_archive(account, &folders);
        Ok(folders)
    }

    /// Keep an account's folder list; the folders of its online archive are held in memory from
    /// here on, never written ([`Store::hold_folders`]). A damaged list it replaces is set aside
    /// first ([`Store::set_aside`]): one that can't be is left as it was, nothing saved.
    pub fn save_folders(&self, account: &str, folders: &[Folder]) -> Result<()> {
        let path = self.account_dir(account).join("folders.json");
        if matches!(self.read_json_strict::<Vec<Folder>>(&path), Err(StoreError::Damaged { .. })) {
            self.set_aside(&path)?;
        }
        self.hold_archive(account, folders);
        self.write_json(&path, folders)
    }

    fn hold_archive(&self, account: &str, folders: &[Folder]) {
        let archive: Vec<&str> = folders.iter().filter(|f| f.archive).map(|f| f.path.as_str()).collect();
        self.hold_folders(account, &archive);
    }
}

/// The calling thread (the window's) is never kept waiting by Compact Now: what it reads of the
/// data file being compacted fails at once ("being compacted") until it's done, rather than
/// freezing the window. Writes still wait.
pub fn no_waiting() {
    #[cfg(not(target_arch = "wasm32"))]
    packed::no_waiting();
}

/// Quatrelle just started: another whose window has gone may be finishing what it writes, and for `within` its
/// data files are waited for rather than said to be open in another copy. The CLI, which runs beside an open
/// Quatrelle, never asks for it.
#[cfg(not(target_arch = "wasm32"))]
pub fn another_may_be_closing(within: std::time::Duration) {
    packed::may_be_closing(within);
}

pub use accounts::{CompactStep, Compacted, Recompressed, Recompressing};
use atomic::private_dir;
pub use atomic::{check_writable, patient, put_in_place, save_file, write_atomic, write_atomic_with};
pub use bodies::{ARRIVALS_MAX, Batch, FilesPass, GOING, Handed, KeptFiles, Left, Mailing};
use files::{Files, Routed};
pub use folders::{Answers, Lists, Maybe, NOTED_MAX, NoteGuard, Noted, NumbersAside, ThreadIds, lists, message_ids, subject_id};
#[cfg(not(target_arch = "wasm32"))]
pub use scratch::handed::clear_scratch;
#[cfg(not(target_arch = "wasm32"))]
pub use scratch::remove_older;
pub use scratch::{HANDED, JUST_HANDED, LEFT_OVER, PASTED_KEPT, VOICE, default_root, env_data_dir, handed_folder, is_recorded_voice, scratch_dir};

mod accounts;
mod atomic;
mod bodies;
mod files;
mod filing;
mod folders;
mod journal;
mod scratch;
mod transfers;

pub mod legacy;

#[cfg(test)]
mod tests;
