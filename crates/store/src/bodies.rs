// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The store: message bodies, kept search indexes, and the Outbox.

use crate::*;

mod arrivals;
mod handing;
mod inside;
mod mailings;
#[cfg(test)]
mod tests;

pub use arrivals::ARRIVALS_MAX;
pub(crate) use arrivals::Arrivals;
use handing::HANDED;
pub use handing::Handed;
pub use inside::{FilesPass, KeptFiles};
pub(crate) use mailings::lenient as batch_lenient;
pub use mailings::{Batch, GOING, Mailing};

/// The end of the mark a message taken out of the Outbox has beside its files while any of them
/// is left ([`Store::outbox_remove`]).
const GONE: &str = ".gone";
/// The end of a message's bookkeeping copied to another account's Outbox, not listed there until
/// taken out of its own ([`Store::outbox_hand_over`]).
const MOVING: &str = ".moving";

impl Store {
    pub fn read_body(&self, key: &MessageKey) -> Option<Vec<u8>> {
        self.reads.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.files.read(&self.body_path(key)).ok()
    }

    /// [`Store::read_body`], at most `max` bytes: a body past the cap is treated as absent (with
    /// a warning), never read whole — a cache file is hostile like any other file, and an agent's
    /// read must not make the window hold hundreds of megabytes to parse them.
    pub fn read_body_within(&self, key: &MessageKey, max: u64) -> Option<Vec<u8>> {
        self.reads.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = self.body_path(key);
        match self.files.read_within(&path, max) {
            Ok(raw) => Some(raw),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) if e.kind() == io::ErrorKind::FileTooLarge => {
                log::warn!("{}: past the {} bytes read for it, taken as absent", path.display(), max);
                None
            }
            Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                log::warn!("{}: damaged, taken as missing: {e}", path.display());
                None
            }
            Err(_) => None,
        }
    }

    /// How many message sources were read since the cache opened (clones count together): a
    /// search that needs none can be shown to read none.
    pub fn reads(&self) -> u64 {
        self.reads.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// A message's source, `None` when it isn't kept here (never downloaded, or damaged past
    /// reading: like a damaged cache file, never worth stopping over); an error when it is but
    /// couldn't be read now, so that what goes on to rewrite it stops rather than lose it.
    pub fn load_body(&self, key: &MessageKey) -> Result<Option<Vec<u8>>> {
        self.reads.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = self.body_path(key);
        match self.files.read(&path) {
            Ok(raw) => Ok(Some(raw)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                log::warn!("{}: damaged, taken as missing: {e}", path.display());
                Ok(None)
            }
            Err(e) => Err(io_err(&path)(e)),
        }
    }

    pub fn has_body(&self, key: &MessageKey) -> bool {
        self.files.is_file(&self.body_path(key))
    }

    /// Keep a message's source, noted as come ([`Store::take_arrivals`]).
    pub fn write_body(&self, key: &MessageKey, raw: &[u8]) -> Result<()> {
        self.files.write(&self.body_path(key), raw)?;
        // (Written again, its files may not be those read.)
        self.remove_files_text(key);
        self.note_arrival(key);
        Ok(())
    }

    /// A message's source kept here written again as `change` makes it (its subject changed,
    /// issue #392): whether there was one. Only whole sources are kept here (a message's text
    /// that came first is shown, never stored), so each is the message itself.
    pub fn rewrite_body(&self, key: &MessageKey, change: impl Fn(&[u8]) -> Vec<u8>) -> Result<bool> {
        let Some(raw) = self.load_body(key)? else { return Ok(false) };
        let new = change(&raw);
        if new != raw {
            self.write_body(key, &new)?;
        }
        Ok(true)
    }

    /// Many message sources at once: one transaction for all of them in a data file (importing
    /// hundreds of thousands, a commit each spent most of the time waiting for the disk).
    pub fn write_bodies(&self, bodies: &[(MessageKey, Vec<u8>)]) -> Result<()> {
        let items: Vec<(PathBuf, Vec<u8>)> = bodies.iter().map(|(k, raw)| (self.body_path(k), raw.clone())).collect();
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.files.write_many(&items)
        }
        #[cfg(target_arch = "wasm32")]
        {
            for (p, raw) in &items {
                self.files.write(p, raw)?;
            }
            Ok(())
        }
    }

    /// [`Store::write_bodies`] for mail that comes in: each noted as come, as
    /// [`Store::write_body`] does.
    pub fn keep_bodies(&self, bodies: &[(MessageKey, Vec<u8>)]) -> Result<()> {
        self.write_bodies(bodies)?;
        for (key, _) in bodies {
            self.remove_files_text(key);
            self.note_arrival(key);
        }
        Ok(())
    }

    pub fn remove_body(&self, key: &MessageKey) {
        self.remove_bodies(std::iter::once(key));
    }

    /// Many messages' sources gone at once, and what their files said ([`Store::remove_files_text`]):
    /// a transaction for hundreds of them in a data file, not three for each (thousands deleted
    /// for good kept Quatrelle from closing for a minute).
    pub fn remove_bodies<'k>(&self, keys: impl IntoIterator<Item = &'k MessageKey>) {
        let mut paths = Vec::new();
        let mut folders = std::collections::BTreeSet::new();
        for key in keys {
            paths.extend([self.body_path(key), self.files_text_path(key)]);
            folders.insert((key.account.as_str(), key.folder.as_str()));
        }
        paths.extend(folders.into_iter().map(|(account, folder)| self.files_pass_path(account, folder)));
        if let Err(e) = self.files.remove_many(&paths) {
            log::warn!("{} message sources gone from the cache may still be there: {e}", paths.len() / 2);
        }
    }

    /// Where a folder's kept search index lives, beside what it caches of its messages.
    pub(super) fn search_index_path(&self, account: &str, folder: &str) -> PathBuf {
        self.folder_dir(account, folder).join("search.idx")
    }

    /// Keep a folder's search index (its bytes are `quatrelle_model::search::FolderIndex`'s): the
    /// next run reads it back instead of reading the folder's messages again.
    pub fn save_search_index(&self, account: &str, folder: &str, bytes: &[u8]) -> Result<()> {
        self.files.write(&self.search_index_path(account, folder), bytes)
    }

    /// The index kept for a folder, if any (a damaged one is refused by its reader).
    pub fn load_search_index(&self, account: &str, folder: &str) -> Option<Vec<u8>> {
        self.files.read(&self.search_index_path(account, folder)).ok()
    }

    pub fn remove_search_index(&self, account: &str, folder: &str) {
        let _ = self.files.remove_file(&self.search_index_path(account, folder));
    }

    pub(super) fn outbox_dir(&self, account: &str) -> PathBuf {
        self.account_dir(account).join("outbox")
    }

    /// Queue a message to send when the account is back online. A mark an earlier message of the
    /// id left ([`Store::outbox_remove`]) goes first: left, it would hide this one, which would
    /// then never go and never be seen; one that can't go is an error, and nothing is queued.
    pub fn outbox_add(&self, account: &str, item: &OutboxItem, raw: &[u8]) -> Result<()> {
        let _turn = self.outbox_turn();
        let dir = self.outbox_dir(account);
        let mark = dir.join(format!("{}{GONE}", item.id));
        if let Some(e) = self.left_after_removal(&mark) {
            return Err(io_err(&mark)(e));
        }
        let _ = self.files.remove_file(&dir.join(format!("{}{HANDED}", item.id)));
        self.files.write(&dir.join(format!("{}.eml", item.id)), raw)?;
        self.write_json(&dir.join(format!("{}.json", item.id)), item)
    }

    /// Update a queued message's bookkeeping (attempts, last error), whatever it is now: where the
    /// window and the worker may both write it, [`Store::outbox_change`].
    pub fn outbox_update(&self, account: &str, item: &OutboxItem) -> Result<()> {
        let _turn = self.outbox_turn();
        self.write_json(&self.outbox_dir(account).join(format!("{}.json", item.id)), item)
    }

    /// Queued messages, oldest first: each with its source, and not taken out
    /// ([`Store::outbox_remove`]); a mail merge's once they're all there ([`Mailing`]).
    pub fn outbox(&self, account: &str) -> Vec<OutboxItem> {
        let files = self.files.list(&self.outbox_dir(account));
        let there: HashSet<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
        let hiding = self.hiding(account, &there);
        let mut items: Vec<OutboxItem> =
            self.listed_in(&files, &there).filter(|i| !i.batch.and_then(|b| hiding.get(&b.id)).is_some_and(|h| h.hides(i.id))).collect();
        items.sort_by_key(|i| (i.queued, i.id));
        items
    }

    /// The messages of the Outbox's `files` (their names, `there`) that have their source and
    /// weren't taken out.
    fn listed_in<'a>(&'a self, files: &'a [(String, PathBuf)], there: &'a HashSet<&str>) -> impl Iterator<Item = OutboxItem> + 'a {
        files
            .iter()
            .filter(|(name, _)| name.ends_with(".json"))
            .filter_map(|(_, p)| self.files.read(p).ok())
            .filter_map(|b| serde_json::from_slice::<OutboxItem>(&b).ok())
            .filter(|i| there.contains(format!("{}.eml", i.id).as_str()) && !there.contains(format!("{}{GONE}", i.id).as_str()))
    }

    pub fn outbox_raw(&self, account: &str, id: u64) -> Option<Vec<u8>> {
        self.files.read(&self.outbox_dir(account).join(format!("{id}.eml"))).ok()
    }

    /// A message taken out of the Outbox (sent, deleted, or taken back to be changed): never
    /// listed again, so never sent again. A mark (`<id>.gone`) is written beside it first, then its
    /// files are removed, then the mark once none is left: whatever stops on the way (a file
    /// another program holds, a failing disk, a removal that answers as if done and leaves the
    /// file), the mark keeps the message out of the list, and [`Store::outbox_sweep`] removes what
    /// is left later. Only [`Store::outbox_add`] of the same id lists one again. An error only when
    /// the message may still be listed: the mark couldn't be written, and neither file went.
    pub fn outbox_remove(&self, account: &str, id: u64) -> Result<()> {
        let _turn = self.outbox_turn();
        self.take_out(account, id)
    }

    /// [`Store::outbox_remove`], the Outbox held already.
    fn take_out(&self, account: &str, id: u64) -> Result<()> {
        let dir = self.outbox_dir(account);
        let mark = dir.join(format!("{id}{GONE}"));
        let marked = self.files.write(&mark, b"");
        let mut left: Vec<(PathBuf, io::Error)> = Vec::new();
        for name in [format!("{id}.json"), format!("{id}.eml")] {
            let path = dir.join(name);
            if let Some(e) = self.left_after_removal(&path) {
                left.push((path, e));
            }
        }
        match (marked, left.len()) {
            // Nothing left to hide: the mark goes too (left, the sweep takes it).
            (Ok(()), 0) => {
                let _ = self.files.remove_file(&dir.join(format!("{id}{HANDED}")));
                let _ = self.files.remove_file(&mark);
                Ok(())
            }
            (Ok(()), n) => {
                log::warn!("{account}: an Outbox message taken out left {n} of its files; its mark keeps it out");
                Ok(())
            }
            (Err(_), 0) => Ok(()),
            // Without one of its files it isn't listed: what's left is litter, not mail to send.
            (Err(_), 1) => {
                log::warn!("{account}: an Outbox message taken out left one of its files, and no mark");
                Ok(())
            }
            (Err(e), _) => {
                log::warn!("{account}: an Outbox message couldn't be taken out: neither its files nor a mark could be changed");
                Err(left.into_iter().next().map_or(e, |(path, why)| io_err(&path)(why)))
            }
        }
    }

    /// What [`Store::outbox_remove`] left of the messages taken out, removed now where it can be:
    /// a marked message's files, then its mark once neither of them is left. One pass over the
    /// Outbox's files, each mark tried once. One its server took stays until the window knows
    /// ([`Store::outbox_hand`]).
    pub fn outbox_sweep(&self, account: &str) {
        let _turn = self.outbox_turn();
        let dir = self.outbox_dir(account);
        let (mut swept, mut held) = (0usize, 0usize);
        for (name, mark) in self.files.list(&dir) {
            let Some(id) = name.strip_suffix(GONE).filter(|id| id.parse::<u64>().is_ok()) else { continue };
            if self.files.is_file(&dir.join(format!("{id}{HANDED}"))) {
                continue;
            }
            // Both tried, each time.
            let left = [".json", ".eml"].iter().filter(|ext| self.left_after_removal(&dir.join(format!("{id}{ext}"))).is_some()).count();
            if left > 0 {
                held += 1;
            } else if self.left_after_removal(&mark).is_none() {
                swept += 1;
            }
        }
        if swept > 0 || held > 0 {
            log::info!("{account}: Outbox: {swept} messages taken out earlier cleared away, {held} still have files left");
        }
    }

    /// What waits in `from`'s Outbox moved to `to`'s (an account started again under another
    /// id: moving to Microsoft Graph, issue #403), each message once, and never listed in both,
    /// where both accounts would send it: its source and its bookkeeping are copied to `to`'s
    /// unlisted (`<id>.moving`), it's taken out of `from`'s ([`Store::outbox_remove`]), then
    /// listed in `to`'s. A move cut short (an error, Quatrelle closed) leaves it unlisted in
    /// `to`'s, listed in `from`'s or nowhere: the next move takes it from where it is. What
    /// `from`'s doesn't list (sent, its files left behind a mark) doesn't move. To be called once
    /// nothing sends from `from` any more. How many messages were listed in `to`'s; an error stops
    /// at the message that couldn't move, the rest staying where they are, to move later.
    pub fn outbox_hand_over(&self, from: &str, to: &str) -> Result<usize> {
        if from == to {
            return Ok(0);
        }
        let (src, dst) = (self.outbox_dir(from), self.outbox_dir(to));
        let waiting: Vec<OutboxItem> = self.outbox(from);
        self.copy_mailings(from, to)?;
        let mut moved = 0;
        // Moves cut short once taken out of `from`'s: listed in `to`'s now.
        for (name, path) in self.files.list(&dst) {
            let Some(id) = name.strip_suffix(MOVING).and_then(|id| id.parse::<u64>().ok()) else { continue };
            if waiting.iter().any(|i| i.id == id) {
                continue;
            }
            match self.files.read(&path).ok().and_then(|b| serde_json::from_slice::<OutboxItem>(&b).ok()) {
                Some(item) if item.id == id && self.files.is_file(&dst.join(format!("{id}.eml"))) => {
                    self.write_json(&dst.join(format!("{id}.json")), &item)?;
                    moved += 1;
                }
                _ => log::warn!("{to}: a message moved from another account's Outbox couldn't be read back"),
            }
            let _ = self.files.remove_file(&path);
        }
        for item in waiting {
            let id = item.id;
            let raw = self.files.read(&src.join(format!("{id}.eml"))).map_err(io_err(&src))?;
            let (mark, moving) = (dst.join(format!("{id}{GONE}")), dst.join(format!("{id}{MOVING}")));
            if let Some(e) = self.left_after_removal(&mark) {
                return Err(io_err(&mark)(e));
            }
            self.files.write(&dst.join(format!("{id}.eml")), &raw)?;
            self.write_json(&moving, &item)?;
            self.outbox_remove(from, id)?;
            self.write_json(&dst.join(format!("{id}.json")), &item)?;
            let _ = self.files.remove_file(&moving);
            moved += 1;
        }
        self.outbox_mailings(from).iter().filter(|m| m.ready).for_each(|m| self.outbox_mailing_end(from, m.id));
        Ok(moved)
    }

    /// Removes a file of the Outbox, and says why it's still there when it is: its removal failed,
    /// or answered as if done and left it (a data file that couldn't look whether it was there).
    /// One that wasn't there is gone.
    fn left_after_removal(&self, path: &Path) -> Option<io::Error> {
        match self.files.remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Some(e),
            _ if self.files.is_file(path) => Some(io::Error::other("still there after its removal")),
            _ => None,
        }
    }

    /// Cached sources across all folders of an account, as (key, path) pairs, for indexing.
    pub fn cached_bodies(&self, account: &str, folder: &str, validity: u32) -> Vec<u32> {
        let dir = self.folder_dir(account, folder).join(validity.to_string());
        self.files.list(&dir).into_iter().filter_map(|(n, _)| n.strip_suffix(".eml").and_then(|n| n.parse().ok())).collect()
    }
}
