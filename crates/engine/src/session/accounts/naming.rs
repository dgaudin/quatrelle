// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! An account's own name (Outlook's Account name): what the folder pane and the lists of
//! accounts call it, in place of its address.

use super::*;

/// Longest name an account can take, in characters.
const MAX_ACCOUNT_NAME: usize = 100;

impl AccountState {
    /// The name the user gave this account, if any.
    pub fn own_name(&self) -> Option<&str> {
        Some(self.config.account_name.trim()).filter(|n| !n.is_empty())
    }

    /// What this account is called where one is picked: its own name, else its address.
    pub fn shown_name(&self) -> &str {
        self.own_name().unwrap_or(&self.config.email)
    }

    /// The same in short, beside a folder or a message: its own name, else its address up to
    /// the @.
    pub fn short_name(&self) -> &str {
        self.own_name().unwrap_or_else(|| self.config.email.split('@').next().unwrap_or_default())
    }
}

impl Session {
    /// Names account `id` as the user calls it; an empty name shows its address again. Nothing
    /// of its connection, nor of the name on its mail, changes.
    pub fn rename_account(&mut self, id: &str, name: &str) -> CmdResult {
        self.accounts_writable()?;
        let line: String = name.trim().chars().take(MAX_ACCOUNT_NAME).map(|c| if c.is_control() { ' ' } else { c }).collect();
        let line = line.trim().to_string();
        let Some(a) = self.accounts.iter_mut().find(|a| a.config.id == id) else {
            return Err(CmdError::Params(format!("no account `{id}`")));
        };
        if a.config.account_name != line {
            a.config.account_name.clone_from(&line);
            self.save_accounts()?;
        }
        Ok(serde_json::json!({"account": id, "name": line}))
    }
}
