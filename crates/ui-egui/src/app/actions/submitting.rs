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
            // A rule that would send by itself: whom to is shown first.
            Ok(v) if self.ask_about_rules(id, p, &v) => {}
            Ok(v) => {
                // A ready-made Quick Step set up: it runs on the selection now.
                let then = matches!(&self.ui.dialog, Some(Dialog::QuickStep(f)) if f.set_up && id == "quickStep.edit")
                    .then(|| p.get("newName").or(p.get("name")).cloned())
                    .flatten();
                if matches!(id, "contact.create" | "group.create") {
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
                // The rule just kept, run on the mail already there.
                if id == "rules.set"
                    && let Some(run) = p.get("thenRun")
                {
                    self.run("rules.run", run.clone());
                }
                if let Some(name) = then {
                    self.run("quickStep.run", json!({"name": name}));
                }
            }
            Err(e) => self.refused(&e.to_string()),
        }
    }
    /// Opens dialog `d`, keeping the list it's opened from (Rules, for a rule), also when a
    /// question about it came between the two.
    pub(super) fn dialog_over_its_list(&mut self, d: Dialog) {
        let lists = |l: &mut Dialog| l.lists(&d);
        self.ui.dialog_list = self.ui.dialog.take_if(lists).or_else(|| self.ui.dialog_list.take_if(lists));
        self.ui.dialog = Some(d);
    }

    /// As a frame ends: the dialog opened from a list is done with (saved, cancelled, put away
    /// with Esc), and the list is back. Another dialog in its place ends the list too.
    pub(in crate::app) fn list_back(&mut self, ctx: &egui::Context) {
        let Some(list) = self.ui.dialog_list.take() else { return };
        match &self.ui.dialog {
            None => {
                self.ui.dialog = Some(list);
                ctx.request_repaint();
            }
            Some(d) if list.lists(d) => self.ui.dialog_list = Some(list),
            Some(_) => {}
        }
    }
}
