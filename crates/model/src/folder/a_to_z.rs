// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Show All Folders A to Z: an account's folders in the order the folder pane lists them with
//! it on. Inbox, Drafts, Sent Items and Deleted Items keep their places at the top, in that
//! order, as Outlook keeps them; every other folder, Archive and Junk Email among them, goes
//! from A to Z by the name it's shown under, and each folder's own folders under it the same way.

use super::*;

/// Where a special folder stays with A to Z: the top four, in their order; the rest by name.
fn pinned(role: FolderRole) -> u8 {
    match role {
        FolderRole::Inbox => 0,
        FolderRole::Drafts => 1,
        FolderRole::Sent => 2,
        FolderRole::Trash => 3,
        FolderRole::Archive | FolderRole::Junk | FolderRole::Outbox | FolderRole::Other => 4,
    }
}

/// The order of `folders` with Show All Folders A to Z (indices into it), each folder after its
/// parent: at each level the top four special folders first, then the rest from A to Z by the
/// name `shown` gives (the interface's, translated), accents and case set aside. A level no
/// folder stands for (a server's path through a folder it doesn't list) goes by its part of the
/// path. Folders whose keys are the same keep their order.
pub fn a_to_z_order(folders: &[&Folder], shown: impl Fn(&Folder) -> String) -> Vec<usize> {
    let by_path: std::collections::HashMap<&str, usize> = folders.iter().enumerate().map(|(i, f)| (f.path.as_str(), i)).collect();
    let names: Vec<String> = folders.iter().map(|f| crate::search::fold_word(&shown(f)).into_owned()).collect();
    let keys: Vec<Vec<(u8, String)>> = folders
        .iter()
        .map(|f| {
            // The path's prefixes, each a level: `INBOX`, `INBOX.Projects`, `INBOX.Projects.2026`;
            // below the account's root folder (issue #353) the levels start there: `INBOX.Projects`,
            // `INBOX.Projects.2026`, so `INBOX.Projects` is at the top, beside the Inbox.
            let ends: Vec<usize> = match f.delimiter {
                Some(d) => {
                    let tree = f.tree_path();
                    let base = f.path.len().saturating_sub(tree.len());
                    tree.char_indices().filter(|(_, c)| *c == d).map(|(i, _)| base + i).chain(std::iter::once(f.path.len())).collect()
                }
                None => vec![f.path.len()],
            };
            let mut from = 0;
            ends.into_iter()
                .map(|end| {
                    let prefix = f.path.get(..end).unwrap_or(&f.path);
                    let part = f.path.get(from..end).unwrap_or_default();
                    from = end.saturating_add(f.delimiter.map_or(0, char::len_utf8));
                    match by_path.get(prefix).and_then(|&i| Some((folders.get(i)?, names.get(i)?))) {
                        Some((up, name)) => (pinned(up.look()), name.clone()),
                        None => (4, crate::search::fold_word(&utf7::decode(part)).into_owned()),
                    }
                })
                .collect()
        })
        .collect();
    let mut order: Vec<usize> = (0..folders.len()).collect();
    order.sort_by(|&a, &b| keys.get(a).cmp(&keys.get(b)).then(a.cmp(&b)));
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(path: &str, role: FolderRole) -> Folder {
        Folder { account: "a".into(), path: path.into(), delimiter: Some('/'), role, selectable: true, ..Default::default() }
    }

    fn listed(folders: &[Folder]) -> Vec<String> {
        let refs: Vec<&Folder> = folders.iter().collect();
        a_to_z_order(&refs, Folder::display_name).into_iter().map(|i| folders[i].path.clone()).collect()
    }

    #[test]
    fn the_top_four_stay_and_the_rest_goes_a_to_z_by_its_shown_name() {
        let mut folders = vec![
            f("Projects", FolderRole::Other),
            f("Spam", FolderRole::Junk),
            f("INBOX", FolderRole::Inbox),
            f("Trash", FolderRole::Trash),
            f("Sent", FolderRole::Sent),
            f("Archive", FolderRole::Archive),
            f("Drafts", FolderRole::Drafts),
            f("Clients", FolderRole::Other),
            f("Écoles", FolderRole::Other),
            f("Projects/zeta", FolderRole::Other),
            f("Projects/Alpha", FolderRole::Other),
        ];
        crate::sort_folders(&mut folders);
        // As kept: every special folder first.
        assert_eq!(folders.iter().map(|f| f.path.as_str()).take(6).collect::<Vec<_>>(), ["INBOX", "Drafts", "Sent", "Archive", "Spam", "Trash"]);
        // A to Z: the four, then by the name shown ("Junk Email" for Spam), "Écoles" with the E's,
        // each folder's own under it.
        assert_eq!(
            listed(&folders),
            ["INBOX", "Drafts", "Sent", "Trash", "Archive", "Clients", "Écoles", "Spam", "Projects", "Projects/Alpha", "Projects/zeta"]
        );
    }

    #[test]
    fn a_server_keeping_everything_under_the_inbox_has_its_specials_first_under_it() {
        let dot = |p: &str, role| Folder { delimiter: Some('.'), ..f(p, role) };
        let folders = vec![
            dot("INBOX.Projects", FolderRole::Other),
            dot("INBOX", FolderRole::Inbox),
            dot("INBOX.Sent", FolderRole::Sent),
            dot("INBOX.Archive", FolderRole::Archive),
            dot("INBOX.Trash", FolderRole::Trash),
        ];
        assert_eq!(listed(&folders), ["INBOX", "INBOX.Sent", "INBOX.Trash", "INBOX.Archive", "INBOX.Projects"]);
    }

    #[test]
    fn a_level_not_listed_and_odd_paths_are_ordered_without_failing() {
        let folders = vec![
            f("Hidden/Child", FolderRole::Other),
            f("Alpha", FolderRole::Other),
            f("/", FolderRole::Other),
            f("", FolderRole::Other),
            Folder { delimiter: None, ..f("Flat", FolderRole::Other) },
        ];
        let order = listed(&folders);
        assert_eq!(order.len(), folders.len());
        let at = |p: &str| order.iter().position(|x| x == p).unwrap();
        assert!(at("Alpha") < at("Flat") && at("Flat") < at("Hidden/Child"), "{order:?}");
        assert!(listed(&[]).is_empty());
    }
}
