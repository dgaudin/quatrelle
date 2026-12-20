// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A dialog's command run (`Action::Submit`), and what follows from its answer: the dialog
//! closed (left open for an account's check), what it made shown, or why it was refused.

use super::*;

impl MailApp {
    /// Runs command `id` with a dialog's params `p`. The caller wipes them afterwards: they may
    /// carry what was typed (an account's password).
    pub(super) fn submit(&mut self, id: &'static str, p: &Value) {
        match self.session.run(id, p) {
            Ok(v) => {
                // A ready-made Quick Step set up: it runs on the selection now.
                let then = matches!(&self.ui.dialog, Some(Dialog::QuickStep(f)) if f.set_up && id == "quickStep.edit")
                    .then(|| p.get("newName").or(p.get("name")).cloned())
                    .flatten();
                if id == "contact.create" {
                    self.ui.person = v.get("uid").and_then(Value::as_str).map(str::to_string);
                }
                if id == "event.move" {
                    self.moved_event(&v);
                }
                // A Search Folder made or changed opens: not a search typed in.
                if self.session.open_search_folder_name().is_some() {
                    self.ui.search_text.clear();
                }
                // A check of an account's settings leaves its window open for the answer.
                if id != "account.check" {
                    self.ui.dialog = None;
                }
                // An account added says so, and its Inbox opens (issue #466).
                if id == "account.add"
                    && let Some(account) = v.get("account").and_then(Value::as_str)
                {
                    self.account_added(account);
                }
                if let Some(name) = then {
                    self.run("quickStep.run", json!({"name": name}));
                }
            }
            Err(e) => self.refused(&e.to_string()),
        }
    }
}
