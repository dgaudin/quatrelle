// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The folder pane's tree: what a folder is inside, the key it's collapsed under, and the order
//! of an account's folders: as the session keeps them (every special folder first, the rest
//! from A to Z), or with Show All Folders A to Z on, the top four first and every other folder
//! from A to Z by the name it shows in the interface's language. That order is worked out again
//! only when the folders or the language change.

use std::hash::{Hash, Hasher};
use std::sync::Arc;

use super::*;

/// The key a folder is collapsed under (see `Prefs::collapsed`).
pub(super) fn folder_key(account: &str, path: &str) -> String {
    format!("folder:{account}/{path}")
}

/// The folders a folder is inside (`A/B/C` → `A`, `A/B`). Not the account's root folder
/// (issue #353): `INBOX.Sent` is beside the Inbox, not in it.
pub(super) fn ancestors(f: &Folder) -> Vec<String> {
    let d = f.delimiter.unwrap_or('/');
    let tree = f.tree_path();
    let base = &f.path[..f.path.len().saturating_sub(tree.len())];
    let parts: Vec<&str> = tree.split(d).collect();
    (1..parts.len()).map(|n| format!("{base}{}", parts.get(..n).unwrap_or_default().join(&d.to_string()))).collect()
}

/// The account's own folders (not another mailbox's), in the order the pane lists them.
pub(super) fn own_folders<'a>(ui: &Ui, s: &Session, a: &'a quatrelle_engine::AccountState) -> Vec<&'a Folder> {
    let own: Vec<&Folder> = a.folders.iter().filter(|f| f.mailbox.is_none()).collect();
    if !s.prefs.folders_a_to_z {
        return own;
    }
    // What the order is made of: each folder's path, delimiter and role, and the language.
    let mut h = std::collections::hash_map::DefaultHasher::new();
    crate::i18n::current().code().hash(&mut h);
    for f in &own {
        (&f.path, f.delimiter, f.look(), f.server_name()).hash(&mut h);
    }
    let made_of = h.finish();
    let id = egui::Id::unique(("folders-a-to-z", a.config.id.as_str()));
    let kept: Option<(u64, Arc<Vec<usize>>)> = ui.data(|d| d.get_temp(id));
    let order = match kept {
        Some((was, order)) if was == made_of => order,
        _ => {
            let order = Arc::new(quatrelle_engine::model::a_to_z_order(&own, crate::i18n::folder));
            ui.data_mut(|d| d.insert_temp(id, (made_of, Arc::clone(&order))));
            order
        }
    };
    order.iter().filter_map(|&i| own.get(i).copied()).collect()
}
