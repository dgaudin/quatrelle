// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The store: mail on its way to another account ([`TransferLot`]), a file each with the source
//! account (`transfers/<lot>.json`), and the messages read and set aside for it
//! (`transfers/src/<lot>-<sha256>`), named after their content, never after an id a server chose.
//! A source goes once no entry of its lot needs it. A file that can't be read, or that isn't one
//! Quatrelle could have written, is moved to `transfers-aside/` and never read as a transfer
//! again: its messages stay where they are.

use quatrelle_model::MessageKey;
use quatrelle_model::job::transfer::{TRANSFER_LOT_MAX_BYTES, TRANSFER_MAX_BYTES, TransferLot, TransferState, is_sha256};
use sha2::{Digest, Sha256};

use crate::*;

/// The folder of the transfers, in the source account's.
const DIR: &str = "transfers";
/// The messages set aside, in it.
const SOURCES: &str = "src";
/// Where files that can't be read are kept: never read as transfers.
const ASIDE: &str = "transfers-aside";
/// The most transfer files read for an account, and the most kept aside under one name.
const LOTS_MAX: usize = 1000;

/// A message's SHA-256, in hexadecimal.
fn sha256(raw: &[u8]) -> String {
    Sha256::digest(raw).iter().map(|b| format!("{b:02x}")).collect()
}

impl Store {
    pub(crate) fn transfers_dir(&self, account: &str) -> PathBuf {
        self.account_dir(account).join(DIR)
    }

    pub(crate) fn lot_path(&self, account: &str, lot: u64) -> PathBuf {
        self.transfers_dir(account).join(format!("{lot}.json"))
    }

    pub(crate) fn source_path(&self, account: &str, lot: u64, sha: &str) -> Option<PathBuf> {
        is_sha256(sha).then(|| self.transfers_dir(account).join(SOURCES).join(format!("{lot}-{sha}")))
    }

    fn lock_transfers(&self) -> std::sync::MutexGuard<'_, ()> {
        self.transfers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A lot read back; `None` when it isn't there, or was damaged and went aside.
    fn read_lot(&self, account: &str, lot: u64) -> Result<Option<TransferLot>> {
        let path = self.lot_path(account, lot);
        let max = u64::try_from(TRANSFER_LOT_MAX_BYTES).unwrap_or(u64::MAX);
        let why = match self.files.read_within(&path, max) {
            Ok(bytes) => match TransferLot::from_json(&bytes) {
                // Another account's file, or another lot's, put here: not ours to follow.
                Ok(l) if l.source == account && l.lot == lot => return Ok(Some(l)),
                Ok(_) => "it names another transfer".to_string(),
                // Not what serde says: it quotes the file.
                Err(_) => "it can't be read".to_string(),
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) if e.kind() == io::ErrorKind::FileTooLarge => "it's longer than its cap".to_string(),
            Err(e) => return Err(io_err(&path)(e)),
        };
        let dir = self.account_dir(account).join(ASIDE);
        let to = (1..=LOTS_MAX)
            .map(|n| dir.join(if n == 1 { format!("{lot}.json") } else { format!("{lot}.json.{n}") }))
            .find(|p| !self.files.exists(p))
            .ok_or_else(|| StoreError::Damaged { path: path.display().to_string() })?;
        self.files.private_dir(&dir)?;
        self.files.rename(&path, &to).map_err(io_err(&path))?;
        log::warn!("{}: {why}; kept aside, its messages stay where they are", path.display());
        Ok(None)
    }

    fn write_lot(&self, account: &str, lot: &TransferLot) -> Result<()> {
        let path = self.lot_path(account, lot.lot);
        let refuse = |why: String| StoreError::Io { path: path.display().to_string(), source: io::Error::other(why) };
        lot.check().map_err(refuse)?;
        let bytes = lot.to_json();
        if bytes.is_empty() || bytes.len() > TRANSFER_LOT_MAX_BYTES {
            return Err(refuse("the transfer is too large to be written".into()));
        }
        self.files.private_dir(&self.transfers_dir(account))?;
        self.files.write(&path, &bytes)
    }

    /// Write a new lot with its source account. One of that number already there is an error:
    /// nothing is written over.
    pub fn add_transfer_lot(&self, lot: &TransferLot) -> Result<()> {
        let _held = self.lock_transfers();
        let path = self.lot_path(&lot.source, lot.lot);
        if self.files.exists(&path) {
            return Err(StoreError::Io { path: path.display().to_string(), source: io::Error::from(io::ErrorKind::AlreadyExists) });
        }
        self.write_lot(&lot.source, lot)
    }

    /// The transfers from `account`, by number, and how many of their files were damaged and went
    /// aside.
    pub fn transfer_lots(&self, account: &str) -> Result<(Vec<TransferLot>, usize)> {
        let _held = self.lock_transfers();
        let dir = self.transfers_dir(account);
        let mut numbers: Vec<u64> = self
            .files
            .try_list_at_most(&dir, LOTS_MAX)
            .map_err(io_err(&dir))?
            .into_iter()
            .filter_map(|(name, _)| {
                let n: u64 = name.strip_suffix(".json")?.parse().ok()?;
                // `+7.json`, `007.json`: not a name Quatrelle writes.
                (format!("{n}.json") == name).then_some(n)
            })
            .collect();
        numbers.sort_unstable();
        let (mut lots, mut aside) = (Vec::new(), 0);
        for n in numbers {
            match self.read_lot(account, n)? {
                Some(l) => lots.push(l),
                None => aside += 1,
            }
        }
        Ok((lots, aside))
    }

    /// One transfer; `None` when it's over (or was damaged, and went aside).
    pub fn transfer_lot(&self, account: &str, lot: u64) -> Result<Option<TransferLot>> {
        let _held = self.lock_transfers();
        self.read_lot(account, lot)
    }

    /// Change a transfer, read and written back under one lock, and say what `f` said; `None` when
    /// it isn't there. A lot past its limits after `f` is an error, and the file is as it was. The
    /// sources its entries no longer need go, and so does its file once it has no entry.
    pub fn update_transfer_lot<T>(&self, account: &str, lot: u64, f: impl FnOnce(&mut TransferLot) -> T) -> Result<Option<T>> {
        let _held = self.lock_transfers();
        let Some(mut l) = self.read_lot(account, lot)? else { return Ok(None) };
        let before = l.clone();
        let said = f(&mut l);
        if l != before {
            if l.entries.is_empty() {
                let path = self.lot_path(account, lot);
                match self.files.remove_file(&path) {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(io_err(&path)(e)),
                    _ => {}
                }
            } else {
                self.write_lot(account, &l)?;
            }
            self.drop_sources(account, &before, &l);
        }
        Ok(Some(said))
    }

    /// The sources `before` needed that `after` doesn't. One that can't go now goes at the next
    /// start ([`Store::drop_unused_sources`]).
    fn drop_sources(&self, account: &str, before: &TransferLot, after: &TransferLot) {
        let needed =
            |l: &TransferLot| -> HashSet<String> { l.entries.iter().filter(|e| e.needs_source()).filter_map(|e| e.sha256.clone()).collect() };
        for sha in needed(before).difference(&needed(after)) {
            if let Some(p) = self.source_path(account, before.lot, sha) {
                let _ = self.files.remove_file(&p);
            }
        }
    }

    /// Set a message aside for its transfer: written, read back and compared, and only then is
    /// its entry [`TransferState::Staged`]. `false` when the entry isn't waiting any more
    /// (cancelled meanwhile): nothing is kept.
    pub fn stage_transfer(&self, account: &str, lot: u64, key: &MessageKey, raw: &[u8], message_id: Option<String>) -> Result<bool> {
        let _held = self.lock_transfers();
        let Some(mut l) = self.read_lot(account, lot)? else { return Ok(false) };
        let Some(e) = l.entry_mut(key).filter(|e| e.state == TransferState::Waiting) else { return Ok(false) };
        let sha = sha256(raw);
        let Some(path) = self.source_path(account, lot, &sha) else { return Ok(false) };
        self.files.private_dir(&self.transfers_dir(account).join(SOURCES))?;
        self.files.write(&path, raw)?;
        if self.files.read_within(&path, TRANSFER_MAX_BYTES).map_err(io_err(&path))? != raw {
            let _ = self.files.remove_file(&path);
            return Err(StoreError::Damaged { path: path.display().to_string() });
        }
        e.size = Some(u64::try_from(raw.len()).unwrap_or(u64::MAX));
        e.sha256 = Some(sha);
        e.message_id = message_id;
        e.state = TransferState::Staged;
        self.write_lot(account, &l)?;
        Ok(true)
    }

    /// A message set aside; `None` when it isn't there, or no longer is what was set aside (it
    /// goes then: it's read again).
    pub fn staged_source(&self, account: &str, lot: u64, sha: &str) -> Result<Option<Vec<u8>>> {
        let Some(path) = self.source_path(account, lot, sha) else { return Ok(None) };
        match self.files.read_within(&path, TRANSFER_MAX_BYTES) {
            Ok(raw) if sha256(&raw) == sha => Ok(Some(raw)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) if e.kind() != io::ErrorKind::FileTooLarge => Err(io_err(&path)(e)),
            _ => {
                log::warn!("{}: no longer what was set aside", path.display());
                let _ = self.files.remove_file(&path);
                Ok(None)
            }
        }
    }

    /// Remove the sources no transfer of `account` needs (what a stop left behind). How many.
    pub fn drop_unused_sources(&self, account: &str) -> Result<usize> {
        let dir = self.transfers_dir(account).join(SOURCES);
        if self.files.try_list_at_most(&dir, 1).map_err(io_err(&dir))?.is_empty() {
            return Ok(0);
        }
        let (lots, _) = self.transfer_lots(account)?;
        let _held = self.lock_transfers();
        let needed: HashSet<String> = lots
            .iter()
            .flat_map(|l| l.entries.iter().filter(|e| e.needs_source()).filter_map(|e| Some(format!("{}-{}", l.lot, e.sha256.as_deref()?))))
            .collect();
        let mut gone = 0;
        for (name, path) in self.files.try_list(&dir).map_err(io_err(&dir))? {
            if !needed.contains(&name) && self.files.remove_file(&path).is_ok() {
                gone += 1;
            }
        }
        Ok(gone)
    }
}
