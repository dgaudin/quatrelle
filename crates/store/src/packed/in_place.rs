// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Data files: a new Quatrelle data file where the user chose it (Outlook's New Outlook Data
//! File, upstream issue #360) is that account's where it is: named in the names file by its
//! whole path (by its name when it's in the data files' folder, so it moves with them), never
//! copied, and never removed — the account removed lets go of it and leaves it there.

use super::*;

/// A path's key: its absolute form, case and separators apart, when it can be made absolute.
fn same_key(p: &Path) -> String {
    std::path::absolute(p).map(|a| a.to_string_lossy().replace('\\', "/")).unwrap_or_else(|_| p.to_string_lossy().to_string()).to_lowercase()
}

impl Packs {
    /// `account`'s data file is a new one at `source` (Outlook's New Outlook Data File, upstream
    /// issue #360), named as the account's and made there now, once: empty, its owner's only
    /// (0600 on Unix), and filled as it's first written. The user's own from the start, so never
    /// removed. Refused, with why in plain words and nothing made, for a name that isn't a data
    /// file's, a file (or a link) there already, or a folder that isn't there or can't be written.
    pub(crate) fn name_new_in_place(&self, account: &str, source: &Path) -> std::result::Result<PathBuf, String> {
        let source = std::path::absolute(source).unwrap_or_else(|_| source.to_path_buf());
        if !source.extension().is_some_and(|x| x.eq_ignore_ascii_case(EXTENSION)) {
            return Err(format!("a Quatrelle data file's name ends in .{EXTENSION}"));
        }
        if fs::symlink_metadata(&source).is_ok() {
            return Err("there's a file there already: open it with Open data file instead".into());
        }
        if !source.parent().is_some_and(Path::is_dir) {
            return Err("the folder it would go in isn't there".into());
        }
        let Some(whole) = source.to_str().map(str::to_string) else { return Err("its path has characters Quatrelle can't keep".into()) };
        let name = match (source.parent(), source.file_name().and_then(|n| n.to_str())) {
            (Some(dir), Some(file)) if same_key(dir) == same_key(&self.dir) => file.to_string(),
            _ => whole,
        };
        let mut names = Packs::lock(&self.names);
        if names.contains_key(account) {
            return Err("the account has a data file already".into());
        }
        // Made here, the data file itself, before it's named: the folder takes a file (it isn't
        // read-only, nor on a drive refusing writes), and nothing can be put in its place before
        // it's first written (`create_new` takes no file or link there already).
        if let Err(e) = crate::atomic::owner_only_new_file(&source) {
            return Err(format!("it can't be made there ({e})"));
        }
        names.insert(account.to_string(), name);
        super::names::save(&self.root, &names);
        Ok(source)
    }
}
