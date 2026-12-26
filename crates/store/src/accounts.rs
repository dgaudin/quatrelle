// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The store: accounts' data, data files (kept or online only), and removing them.

use std::sync::atomic::AtomicBool;

use crate::*;

impl Store {
    /// The data file an account is kept in, when the cache keeps them so.
    pub fn data_file(&self, account: &str) -> Option<PathBuf> {
        if self.is_online_only(account) {
            return None;
        }
        match &self.files.main {
            #[cfg(not(target_arch = "wasm32"))]
            Files::Packed(x) => x.file(&safe_segment(account)),
            _ => None,
        }
    }

    /// An account's data file closed and renamed, in its folder, to `new_name` (a plain file name,
    /// not one Windows keeps for a device nor ending in a dot or a space;
    /// one taken already gets ` (2)`, ` (3)`… before its first dot): kept for the user, never
    /// opened again as the account's, which starts a file of its own when next written. Where it
    /// went; `None` when the account has none (online only, a cache that keeps no data files, or
    /// nothing written yet).
    pub fn set_aside_data_file(&self, account: &str, new_name: &str) -> Result<Option<PathBuf>> {
        self.files.may_change().map_err(io_err(&self.root))?;
        let plain = !new_name.is_empty()
            && new_name.len() <= 200
            && !new_name.ends_with(['.', ' '])
            && !reserved_by_windows(new_name)
            && !new_name.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*'));
        if !plain {
            return Err(StoreError::Io { path: new_name.to_string(), source: io::Error::new(io::ErrorKind::InvalidInput, "not a plain file name") });
        }
        if self.is_online_only(account) {
            return Ok(None);
        }
        match &self.files.main {
            #[cfg(not(target_arch = "wasm32"))]
            Files::Packed(x) => {
                // Closed and forgotten first: an open from now on makes a file of its own, under a
                // name of its own while this one is still there.
                let Some(file) = x.let_go(&safe_segment(account)) else { return Ok(None) };
                let dir = file.parent().map(Path::to_path_buf).unwrap_or_else(|| x.dir().to_path_buf());
                let (stem, rest) = new_name.split_once('.').map_or((new_name, String::new()), |(s, r)| (s, format!(".{r}")));
                let to = (1..100)
                    .map(|i| if i == 1 { dir.join(new_name) } else { dir.join(format!("{stem} ({i}){rest}")) })
                    .find(|p| !p.exists())
                    .ok_or_else(|| StoreError::Io { path: new_name.to_string(), source: io::Error::from(io::ErrorKind::AlreadyExists) })?;
                crate::atomic::rename(&file, &to).map_err(io_err(&file))?;
                Ok(Some(to))
            }
            _ => Ok(None),
        }
    }

    /// A file kept with an account, by its place in it (`chats/1f0c.json`): its bytes; `None` when
    /// there's none. The place is plain names joined by `/` ([`inner_path`]); another is refused.
    pub fn account_file(&self, account: &str, rel: &str) -> Result<Option<Vec<u8>>> {
        let path = self.inner(account, rel)?;
        match self.files.read(&path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(io_err(&path)(e)),
        }
    }

    /// [`Store::account_file`], at most `max` bytes as it was written: a longer one is refused as
    /// it is read ([`StoreError::too_large`]), never held past `max` and a byte (a compressed one
    /// is refused as it is inflated, one kept in pieces before its pieces are read). What a file
    /// someone else may have written is read with (a copy's records, its index).
    pub fn account_file_within(&self, account: &str, rel: &str, max: usize) -> Result<Option<Vec<u8>>> {
        let path = self.inner(account, rel)?;
        match self.files.read_within(&path, u64::try_from(max).unwrap_or(u64::MAX)) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(io_err(&path)(e)),
        }
    }

    /// Files kept with an account written together, by their places in it ([`Store::account_file`]):
    /// in one transaction of its data file, when it has one.
    pub fn write_account_files(&self, account: &str, files: &[(String, Vec<u8>)]) -> Result<()> {
        let mut items: Vec<(PathBuf, Vec<u8>)> = Vec::with_capacity(files.len());
        for (rel, bytes) in files {
            items.push((self.inner(account, rel)?, bytes.clone()));
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.files.write_many(&items)?;
        #[cfg(target_arch = "wasm32")]
        for (p, bytes) in &items {
            self.files.write(p, bytes)?;
        }
        Ok(())
    }

    /// The file at a place of an account, and everything under it as a folder, gone; none there is
    /// no error.
    pub fn remove_account_files(&self, account: &str, rel: &str) -> Result<()> {
        let path = self.inner(account, rel)?;
        let gone = |r: io::Result<()>| match r {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(io_err(&path)(e)),
            _ => Ok(()),
        };
        if self.files.is_file(&path) {
            gone(self.files.remove_file(&path))?;
        }
        if self.files.exists(&path) {
            gone(self.files.remove_dir_all(&path))?;
        }
        Ok(())
    }

    /// The names of the files directly in a folder of an account (its place, `""` for its own).
    pub fn account_files(&self, account: &str, folder: &str) -> Result<Vec<String>> {
        self.account_files_at_most(account, folder, usize::MAX)
    }

    /// [`Store::account_files`], `max` names at most: the listing stops there (a hostile file's
    /// folder of a million names isn't read whole first). In a data file, the first in order.
    pub fn account_files_at_most(&self, account: &str, folder: &str, max: usize) -> Result<Vec<String>> {
        let dir = if folder.is_empty() { self.account_dir(account) } else { self.inner(account, folder)? };
        let listed = self.files.try_list_at_most(&dir, max).map_err(io_err(&dir))?;
        Ok(listed.into_iter().map(|(name, _)| name).collect())
    }

    /// A place inside an account, when it's made of plain names.
    fn inner(&self, account: &str, rel: &str) -> Result<PathBuf> {
        match inner_path(rel) {
            Some(p) => Ok(self.account_dir(account).join(p)),
            None => {
                Err(StoreError::Io { path: rel.chars().take(80).collect(), source: io::Error::new(io::ErrorKind::InvalidInput, "not a plain path") })
            }
        }
    }

    /// The folder the data files are in, when the cache keeps them so.
    pub fn data_files_dir(&self) -> Option<PathBuf> {
        match &self.files.main {
            #[cfg(not(target_arch = "wasm32"))]
            Files::Packed(x) => Some(x.dir().to_path_buf()),
            _ => None,
        }
    }

    /// `account`'s data file is a new, empty one at `source` (Outlook's New Outlook Data File,
    /// upstream issue #360): made there now, once (its owner's only), filled as it's first
    /// written, and the user's own, never removed by Quatrelle. Why not, in plain words, when it
    /// can't be.
    pub fn new_in_place(&self, account: &str, source: &Path) -> std::result::Result<PathBuf, String> {
        self.files.may_change().map_err(|e| e.to_string())?;
        #[cfg(not(target_arch = "wasm32"))]
        if let Files::Packed(x) = &self.files.main {
            if self.data_file(account).is_some() {
                return Err("the account has a data file already".into());
            }
            return x.name_new_in_place(&safe_segment(account), source);
        }
        let _ = (account, source);
        Err("Quatrelle keeps no data files here".into())
    }

    /// The new data file named by [`Store::new_in_place`] made this account's: noted in the file
    /// itself (its first write), so it's known as the user's own, kept where it is.
    pub fn take_on_in_place(&self, account: &str) -> Result<()> {
        self.save_account_doc(account, "in-place.json", &true)
    }

    /// Keep an account online only (issue #4): its mail, folder lists, changes waiting for the
    /// server, Outbox, calendars and contacts are held in memory and never written anywhere, so
    /// nothing of it is left on this computer once Quatrelle closes. Turned on, what was kept on
    /// disk comes into memory (nothing is lost while Quatrelle runs) and its data file goes;
    /// turned off, what's held is written out to disk again.
    pub fn set_online_only(&self, account: &str, on: bool) -> Result<()> {
        if self.is_online_only(account) == on {
            return Ok(());
        }
        // Its files move: never through a copy that only reads.
        self.files.may_change().map_err(io_err(&self.root))?;
        let dir = self.account_dir(account);
        let (from, to) = if on { (&self.files.main, &self.files.held) } else { (&self.files.held, &self.files.main) };
        let mut items = Vec::new();
        // What's held of folders never written (an online archive's) stays behind.
        // A list that can't be made stops here too: nothing is switched or removed unread.
        for p in from.walk(&dir).map_err(io_err(&dir))?.into_iter().filter(|p| !self.files.in_held_folder(p)) {
            match from.read(&p) {
                Ok(bytes) => items.push((p, bytes)),
                // Gone since the folder was listed: nothing of it to carry over.
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                // Left behind, its only copy would go with the rest below: nothing is switched.
                Err(e) => return Err(io_err(&p)(e)),
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        to.write_many(&items)?;
        #[cfg(target_arch = "wasm32")]
        for (p, bytes) in &items {
            to.write(p, bytes)?;
        }
        {
            let mut online = self.files.online();
            if on {
                online.insert(safe_segment(account));
            } else {
                online.remove(&safe_segment(account));
            }
        }
        // Only once it's all on the other side: a failure above leaves it where it was. A data
        // file the system won't let go of yet (a sync writing to it) is switched all the same;
        // the next start, holding the account in memory from the outset, removes it.
        match from.remove_dir_all(&dir) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => log::warn!("{}: left for the next start: {e}", dir.display()),
            _ => {}
        }
        Ok(())
    }

    /// The folders of an account that are never written to this computer (an Exchange online
    /// archive's, read on the server as Outlook's Cached Exchange Mode reads it): their lists,
    /// message sources, search indexes and documents are held in memory while Quatrelle runs,
    /// whatever asks for them to be kept. `folders` replaces the account's list: a folder no
    /// longer in it lets go of what was held.
    pub fn hold_folders(&self, account: &str, folders: &[&str]) {
        let a = safe_segment(account);
        let wanted: std::collections::BTreeSet<String> = folders.iter().map(|f| format!("f{:016x}", fnv64(f))).collect();
        let dropped: Vec<String> = {
            let mut held = self.files.held_folders();
            let before = held.get(&a).cloned().unwrap_or_default();
            if before == wanted {
                return;
            }
            if wanted.is_empty() {
                held.remove(&a);
            } else {
                held.insert(a, wanted.clone());
            }
            before.difference(&wanted).cloned().collect()
        };
        // An online-only account's folders are all in memory: one that stops being the
        // archive's keeps what it has there.
        if !self.is_online_only(account) {
            for dir in dropped {
                let _ = self.files.held.remove_dir_all(&self.account_dir(account).join(dir));
            }
        }
    }

    /// Whether an account is kept online only.
    pub fn is_online_only(&self, account: &str) -> bool {
        self.files.online().contains(&safe_segment(account))
    }

    /// Drop an online-only account's held files; `false` when it isn't one.
    pub(super) fn forget_online(&self, account: &str) -> bool {
        if !self.files.online().remove(&safe_segment(account)) {
            return false;
        }
        let _ = self.files.held.remove_dir_all(&self.account_dir(account));
        true
    }

    /// Where an account's mail is kept (to show the user): its data file, or its folder. Before
    /// anything is written, the folder its data file goes in (its own folder never exists then).
    pub fn account_path(&self, account: &str) -> PathBuf {
        self.data_file(account).or_else(|| self.data_files_dir()).unwrap_or_else(|| self.account_dir(account))
    }

    pub(super) fn account_dir(&self, account: &str) -> PathBuf {
        self.root.join(safe_segment(account))
    }

    /// Fill an account from an existing Quatrelle data file (`.quatrelle`): its folders, mail,
    /// calendar and contacts, as they were. The file is only read (from a copy). Messages are
    /// renumbered as this account's; returns how many there are. The calendar and contacts go in
    /// the import's own document ([`quatrelle_model::IMPORT_PIM_DOC`]), as any import's: the session, which alone
    /// writes the account's, takes them in.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn import_data_file(&self, account: &str, path: &Path) -> Result<usize> {
        use quatrelle_model::IMPORT_PIM_DOC;
        use quatrelle_model::pim::{PIM_DOC, Pim};
        let dir = self.account_dir(account);
        let tmp = self.root.join(format!(".import-{}.tmp", safe_segment(account)));
        // What an import had brought in there, not among its calendar and contacts yet.
        let mut brought: Option<Vec<u8>> = None;
        packed::read_data_file(path, &tmp, &mut |batch| {
            // Paths come from a file: kept only when they stay inside the account. The old
            // account's changes still to make on its server, its unsent mail and its mail on the way
            // to another account stay behind.
            let items: Vec<(PathBuf, Vec<u8>)> = batch
                .into_iter()
                .filter(|(k, _)| k != "ops.json" && !k.starts_with("ops/") && !k.starts_with("outbox/") && !k.starts_with("transfers"))
                .filter_map(|(k, v)| match k.as_str() {
                    IMPORT_PIM_DOC => {
                        brought = Some(v);
                        None
                    }
                    PIM_DOC => Some((dir.join(IMPORT_PIM_DOC), v)),
                    _ => inner_path(&k).map(|rel| (dir.join(rel), v)),
                })
                .collect();
            self.files.write_many(&items)
        })?;
        let brought = brought.map(|b| serde_json::from_slice::<Pim>(&b)).transpose().unwrap_or_else(|e| {
            log::warn!("{account}: what an import had brought in to that data file can't be read: {e}");
            None
        });
        if let Some(brought) = brought {
            let mut pim: Pim = self.load_account_doc(account, IMPORT_PIM_DOC)?;
            pim.take_in(brought);
            self.save_account_doc(account, IMPORT_PIM_DOC, &pim)?;
        }
        // Folders and messages name the account they belong to: this one now.
        let mut folders = self.load_folders(account)?;
        if folders.iter().any(|f| f.account != account) {
            for f in &mut folders {
                f.account = account.to_string();
            }
            self.save_folders(account, &folders)?;
        }
        let mut messages = 0;
        for f in folders {
            let mut st = self.load_folder(account, &f.path)?;
            messages += st.messages.len();
            if st.messages.iter().any(|m| m.key.account != account) {
                for m in &mut st.messages {
                    m.key.account = account.to_string();
                }
                self.save_folder(account, &f.path, &st)?;
            }
        }
        Ok(messages)
    }

    /// Bytes an account's cache takes on disk (message sources, summaries, the Outbox).
    pub fn account_size(&self, account: &str) -> u64 {
        self.files.size(&self.account_dir(account))
    }

    /// The bytes each of an account's folders takes here (its list and the messages kept), as
    /// Outlook's Folder Size shows a data file's (Local Data): each folder named by its place.
    pub fn folder_sizes(&self, account: &str) -> Result<Vec<quatrelle_model::FolderSize>> {
        let folders = self.load_folders(account)?;
        Ok(folders
            .iter()
            .map(|f| {
                let decoded = quatrelle_model::utf7::decode(&f.path);
                let path = match f.delimiter {
                    Some(d) => decoded.split(d).map(str::to_string).collect(),
                    None => vec![decoded],
                };
                // (What search keeps of the files attached isn't mail.)
                let size = self.files.size(&self.folder_dir(account, &f.path)).saturating_sub(self.files_index_size(account, &f.path));
                quatrelle_model::FolderSize { path, size, items: 0, folder: Some(f.path.clone()) }
            })
            .collect())
    }

    /// An account removed, as Outlook removes one: its data file stays where it is, closed and
    /// no one's (returned, when there is one), and what's kept outside data files goes.
    pub fn remove_account(&self, account: &str) -> Result<Option<PathBuf>> {
        self.files.may_change().map_err(io_err(&self.root))?;
        let _gone = self.removing(account);
        self.lists_removed(account);
        // What was held of its online archive goes with it.
        self.hold_folders(account, &[]);
        if self.forget_online(account) {
            return Ok(None);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Files::Packed(x) = &self.files.main {
            let kept = x.let_go(&safe_segment(account));
            // A folder from before data files, if one is still there.
            let _ = fs::remove_dir_all(self.account_dir(account));
            return Ok(kept);
        }
        self.delete_files(account).map(|()| None)
    }

    /// Compact an account's data file, as Outlook's Compact Now: the space freed inside it goes
    /// back to the disk. Its size before and after; `None` when it has none (online only, or a
    /// cache that keeps no data files). Whatever else reads or writes the account meanwhile
    /// waits for it.
    pub fn compact_data_file(&self, account: &str) -> Result<Option<(u64, u64)>> {
        self.files.may_change().map_err(io_err(&self.root))?;
        if self.is_online_only(account) {
            return Ok(None);
        }
        match &self.files.main {
            #[cfg(not(target_arch = "wasm32"))]
            Files::Packed(x) => {
                let file = x.file(&safe_segment(account)).unwrap_or_default();
                x.compact(&safe_segment(account)).map_err(io_err(&file))
            }
            _ => Ok(None),
        }
    }

    /// What an account's data file keeps raw that compresses (a build before R3 kept base64
    /// attachments so) compressed again, a few files at a time: each batch is compressed away from
    /// the file, then written in a short sealed transaction of its own, so a write from the window
    /// waits at most for one. `cancel` stops it between batches; the next call goes on from where
    /// it got to, as after a sleep or a kill. `progress` hears how far it has come as it starts
    /// and after each batch. The file gets smaller only once compacted (the space freed is used
    /// again meanwhile). `None` when the account has no data file, or is removed while it runs
    /// (its file isn't made again).
    pub fn recompress_data_file(&self, account: &str, cancel: &AtomicBool, progress: &mut dyn FnMut(Recompressing)) -> Result<Option<Recompressed>> {
        self.files.may_change().map_err(io_err(&self.root))?;
        if self.is_online_only(account) {
            return Ok(None);
        }
        match &self.files.main {
            #[cfg(not(target_arch = "wasm32"))]
            Files::Packed(x) => {
                let a = safe_segment(account);
                // A removal waits for the batch being written, and the run stops after it.
                let seen = self.removals(account);
                let kept = |write: &mut dyn FnMut() -> io::Result<()>| self.while_kept(account, seen, write);
                match x.recompress(&a, cancel, progress, &kept) {
                    Err(_) if self.removals(account) != seen => Ok(None),
                    done => done.map_err(|source| StoreError::Io { path: a, source }),
                }
            }
            _ => {
                let _ = (cancel, progress);
                Ok(None)
            }
        }
    }

    /// Compact Now, whole: what an earlier build kept raw compressed again first
    /// ([`Store::recompress_data_file`]: the account is read and written as ever meanwhile), then
    /// the file compacted in place ([`Store::compact_data_file`]: what wants it waits, but a read
    /// from the window's thread is refused at once, [`crate::no_waiting`]). Without
    /// `recompress` (the drive hasn't the room for the file to grow while it's compressed again),
    /// only compacted. `progress` hears each step. Stopped by `cancel` while compressing, it isn't
    /// compacted (the next one goes on from there). Compressing again that fails (a damaged
    /// `META`, the disk) doesn't keep the file from being compacted. `None` when the account has
    /// no data file, or is removed meanwhile.
    pub fn compact_now(
        &self,
        account: &str,
        recompress: bool,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(CompactStep),
    ) -> Result<Option<Compacted>> {
        let Some(file) = self.data_file(account) else { return Ok(None) };
        // The room it takes on the disk, as File › Info says it.
        let size = || fs::metadata(&file).map_or(0, |m| crate::on_disk(&m));
        let before = size();
        let recompressed = match recompress {
            true => self.recompress_data_file(account, cancel, &mut |w| progress(CompactStep::Recompressing(w))),
            false => Ok(Some(Recompressed::default())),
        };
        let recompressed = match recompressed {
            Ok(None) => return Ok(None),
            Ok(Some(r)) => r,
            Err(e) => {
                log::warn!("{}: couldn't compress it again, compacted all the same: {e}", file.display());
                Recompressed::default()
            }
        };
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return Ok(Some(Compacted { before, after: size(), recompressed }));
        }
        progress(CompactStep::Compacting);
        let Some((_, after)) = self.compact_data_file(account)? else { return Ok(None) };
        Ok(Some(Compacted { before, after, recompressed }))
    }

    /// Forget everything about an account, its data file too (one that never held anyone's mail:
    /// a file that failed to open, an account starting again).
    pub fn delete_account(&self, account: &str) -> Result<()> {
        let _gone = self.removing(account);
        self.delete_files(account)
    }

    /// [`Store::delete_account`] once it's counted as removed.
    fn delete_files(&self, account: &str) -> Result<()> {
        if self.forget_online(account) {
            return Ok(());
        }
        let dir = self.account_dir(account);
        match self.files.remove_dir_all(&dir) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(io_err(&dir)(e)),
            _ => Ok(()),
        }
    }

    /// How many times `account` has been removed (or deleted): taken when a change for it is
    /// handed to another thread, to make it there with [`Store::while_kept`].
    pub fn removals(&self, account: &str) -> u64 {
        self.removals.read().unwrap_or_else(std::sync::PoisonError::into_inner).get(account).copied().unwrap_or(0)
    }

    /// `write` run unless `account` was removed since [`Store::removals`] said `seen`: a removal
    /// waits for one running, so what a change queued before it writes doesn't bring back the
    /// files of an account gone.
    pub fn while_kept<T>(&self, account: &str, seen: u64, write: impl FnOnce() -> T) -> Option<T> {
        let removals = self.removals.read().unwrap_or_else(std::sync::PoisonError::into_inner);
        if removals.get(account).copied().unwrap_or(0) != seen {
            return None;
        }
        Some(write())
    }

    /// `account` counted as removed, held until its files are gone.
    fn removing(&self, account: &str) -> std::sync::RwLockWriteGuard<'_, HashMap<String, u64>> {
        let mut removals = self.removals.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        let n = removals.entry(account.to_string()).or_insert(0);
        *n = n.saturating_add(1);
        removals
    }
}

/// Whether Windows keeps a file name for a device (`CON`, `nul.txt`, `COM1.log`, `LPT¹`…): only
/// the part before the first dot counts. As `quatrelle_mime::files` makes names safe.
fn reserved_by_windows(name: &str) -> bool {
    let base = name.split('.').next().unwrap_or_default().trim_end().to_uppercase();
    if ["AUX", "CON", "CONIN$", "CONOUT$", "NUL", "PRN"].contains(&base.as_str()) {
        return true;
    }
    let port = base.strip_prefix("COM").or_else(|| base.strip_prefix("LPT"));
    let mut digit = port.unwrap_or_default().chars();
    port.is_some() && matches!((digit.next(), digit.next()), (Some('0'..='9' | '¹' | '²' | '³'), None))
}

/// How far compressing a data file again has come ([`Store::recompress_data_file`]): files
/// looked at, of all those it has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Recompressing {
    pub done: u64,
    pub total: u64,
}

/// What compressing a data file again did ([`Store::recompress_data_file`]), in this run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recompressed {
    /// Files compressed again: how many, and their bytes as they were kept and as they are now.
    pub files: u64,
    pub before: u64,
    pub after: u64,
    /// Files tried that stayed as they were (they don't compress: pictures, archives), and their
    /// bytes.
    pub stayed_raw: u64,
    pub stayed_raw_bytes: u64,
    /// Files written again while they were being compressed: left as written.
    pub changed: u64,
    /// Files kept raw passed over, and their bytes as kept: damaged ones, and those bigger than a
    /// run takes (64 MiB). The data file says what every run passed over (`recompress.passed`).
    pub passed_over: u64,
    pub passed_over_bytes: u64,
    /// What every run of it has saved, as the data file records it.
    pub saved_in_all: u64,
    /// Everything was looked at: the data file says it's kept as this build keeps it (what's left
    /// raw doesn't compress, or was passed over). Otherwise it was stopped, and the next run goes
    /// on from where it got to.
    pub finished: bool,
}

/// A step of Compact Now ([`Store::compact_now`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompactStep {
    /// Compressing again what an earlier build kept raw: the window goes on as ever.
    Recompressing(Recompressing),
    /// Compacting in place: the file is had to itself.
    Compacting,
}

/// What Compact Now did ([`Store::compact_now`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Compacted {
    /// The data file's size before and after.
    pub before: u64,
    pub after: u64,
    /// What compressing again did first (nothing when the file had nothing kept raw).
    pub recompressed: Recompressed,
}
