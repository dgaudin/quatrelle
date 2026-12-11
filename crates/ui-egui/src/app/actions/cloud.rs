// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Attach File › Browse Nextcloud: the window over the user's own Nextcloud opens on the folder
//! last browsed for the account, and asks for it at once.

use super::*;

impl MailApp {
    /// Open the Nextcloud window for the message being written, and ask for its folder: the
    /// window waits on that ask, or says why it couldn't be made.
    pub(crate) fn cloud_browse(&mut self) {
        let Some(c) = &self.session.compose else { return };
        let mut d = Dialog::cloud_files(&self.session, c);
        if let Dialog::CloudFiles(f) = &mut d {
            match self.session.run("cloud.list", &json!({"account": f.account, "path": f.path})) {
                Ok(v) => f.ask = v.get("ask").and_then(Value::as_u64).unwrap_or_default(),
                Err(e) => f.error = Some(crate::i18n::error(e.to_string().trim_start_matches("bad parameters: "))),
            }
        }
        self.ui.dialog = Some(d);
    }
}
