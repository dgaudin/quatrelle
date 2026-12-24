// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The folder shown as Quatrelle opens (File › Options › General), as Outlook's "Start Outlook in
//! this folder": the first account's Inbox, the folder last shown, or one chosen. One that's gone,
//! or whose account is, is the Inbox.

use super::*;

/// The longest account id or folder path read back, in bytes.
const PATH_MAX: usize = 4096;

/// Where Quatrelle opens.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "at", rename_all = "camelCase")]
pub enum StartAt {
    /// The first account's Inbox.
    #[default]
    Inbox,
    /// The folder last shown ([`Defaults::last_view`]).
    Last,
    Folder {
        account: String,
        folder: String,
    },
}

impl StartAt {
    pub(super) fn is_inbox(&self) -> bool {
        *self == StartAt::Inbox
    }

    /// As the settings file has it; what isn't one is the Inbox.
    pub(super) fn read(v: Option<&Value>) -> StartAt {
        let start = v.and_then(|v| StartAt::deserialize(v).ok()).unwrap_or_default();
        match &start {
            StartAt::Folder { account, folder } if !named(account, folder) => StartAt::Inbox,
            _ => start,
        }
    }
}

fn named(account: &str, folder: &str) -> bool {
    [account, folder].iter().all(|x| !x.is_empty() && x.len() <= PATH_MAX)
}

/// The view last shown as the settings file has it.
pub(super) fn read_view(v: Option<&Value>) -> Option<View> {
    let view = v.and_then(|v| View::deserialize(v).ok())?;
    match &view {
        View::Folder { account, folder } => named(account, folder).then_some(view),
        View::Unified { .. } | View::Outbox => Some(view),
        View::Empty => None,
    }
}

impl Session {
    /// Show the folder chosen for the start, once the settings are read. The Inbox stays when there
    /// is no such folder any more; an account whose folders aren't known yet (nothing of it is
    /// kept here) opens on it, and goes to its Inbox if its server doesn't list it.
    pub fn open_at_start(&mut self) {
        let view = match self.prefs.defaults.start.clone() {
            StartAt::Inbox => return,
            StartAt::Last => self.prefs.defaults.last_view.clone(),
            StartAt::Folder { account, folder } => Some(View::Folder { account, folder }),
        };
        let Some(view) = view else { return };
        let there = match &view {
            View::Folder { account, folder } => self.account(account).is_some_and(|a| {
                // Deleted, it's in Deleted Items: gone, until it's put back.
                let deleted =
                    a.folder(FolderRole::Trash).is_some_and(|t| t.path != *folder && quatrelle_model::is_within(folder, &t.path, t.delimiter));
                a.folders.is_empty() || (!deleted && a.folders.iter().any(|f| f.path == *folder && f.selectable))
            }),
            View::Unified { .. } => !self.accounts.is_empty(),
            View::Outbox => true,
            View::Empty => false,
        };
        if there && view != self.view {
            self.open_view(view);
        }
    }

    /// A folder was opened: it's the one last shown, when the start is to be on it.
    pub(in crate::session) fn note_last_view(&mut self) {
        if self.prefs.defaults.start == StartAt::Last && self.view != View::Empty {
            self.prefs.defaults.last_view = Some(self.view.clone());
        }
    }

    /// A folder was renamed or moved here: the start follows it.
    pub(in crate::session) fn start_follows_folder(&mut self, account: &str, from: &str, to: &str, delimiter: Option<char>) {
        let d = &mut self.prefs.defaults;
        let chosen = if let StartAt::Folder { account, folder } = &mut d.start { Some((account, folder)) } else { None };
        let last = if let Some(View::Folder { account, folder }) = &mut d.last_view { Some((account, folder)) } else { None };
        for (_, folder) in chosen.into_iter().chain(last).filter(|(a, _)| *a == account) {
            if let Some(new) = quatrelle_model::rebase_path(folder, from, to, delimiter) {
                *folder = new;
            }
        }
    }
}
