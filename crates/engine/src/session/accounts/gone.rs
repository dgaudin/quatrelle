// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What was chosen on this computer for an account, gone with it; and its id, which no account added
//! later has: that one starts as any other, with nothing hidden, and nothing allowed, on the
//! first's account.

use super::*;

impl Prefs {
    /// Forgets what is kept of account `id`: the scam check's reading of its mail (allowed account
    /// by account), its calendars' marks, its folders' lists, its Nextcloud's folders. Its number is
    /// counted.
    pub(crate) fn forget_account(&mut self, id: &str) {
        if let Some(n) = id.strip_prefix('a').and_then(|n| n.parse::<u32>().ok()) {
            self.accounts_gone = self.accounts_gone.max(usize::try_from(n).unwrap_or(0));
        }
        // (`a1/…`, never `a10/…`.)
        let its = |key: &str| key.strip_prefix(id).is_some_and(|rest| rest.starts_with('/'));
        let its_folder = |key: &str| key.strip_prefix("folder:").is_some_and(its);
        for accounts in [&mut self.scam_accounts, &mut self.server_sorted] {
            accounts.remove(id);
        }
        for calendars in [&mut self.hidden_calendars, &mut self.known_calendars, &mut self.removed_calendars, &mut self.folded_calendar_groups] {
            calendars.retain(|key| !its(key));
        }
        self.calendar_colors.retain(|key, _| !its(key));
        self.calendar_order.remove(id);
        self.cloud_folders.remove(id);
        self.cloud_upload_folders.remove(id);
        self.folder_lists.retain(|key, _| !its_folder(key));
        self.collapsed.retain(|key| !its_folder(key) && key.strip_prefix("account:") != Some(id));
    }
}
