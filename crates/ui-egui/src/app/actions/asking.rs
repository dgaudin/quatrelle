// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! What the engine waits to ask about (a password, another domain, a data file changed,
//! Microsoft Graph for mail SMTP won't take, mail another mailbox's server wouldn't put in its
//! Deleted Items), asked one at a time, once nothing else is open.

use crate::*;

impl MailApp {
    /// The next question the engine has waiting, asked as a dialog when no other dialog and no
    /// File page is open.
    pub(super) fn ask_waiting(&mut self) {
        // An account with no password kept (a portable copy's, at each start) asks for it, one
        // at a time, when nothing else is open.
        if self.ui.dialog.is_none() && self.ui.backstage.is_none() && !self.session.ask_password.is_empty() {
            let id = self.session.ask_password.remove(0);
            if let Some(a) = self.session.account(&id).filter(|a| matches!(a.status, quatrelle_engine::model::SyncStatus::NeedsPassword { .. })) {
                self.ui.dialog = Some(Dialog::password(&a.config));
            }
        }
        // A server proposed another domain: asked one at a time, when nothing else is open. Unlike
        // the password, whatever the account's status says: a question from the calendars' or
        // contacts' discovery comes while its mail is online.
        // One whose account went or whose site was allowed meanwhile has nothing to ask.
        while self.ui.dialog.is_none() && self.ui.backstage.is_none() && !self.session.ask_trust.is_empty() {
            let (account, site) = self.session.ask_trust.remove(0);
            if self.session.account(&account).is_some_and(|a| !a.config.trusted_domains.contains(&site)) {
                self.ui.dialog = Some(Dialog::trust_domain(&account, &site));
            }
        }
        // A data file changed while its import was stopped: asked once, when nothing else is open.
        while self.ui.dialog.is_none() && self.ui.backstage.is_none() && !self.session.ask_import.is_empty() {
            let account = self.session.ask_import.remove(0);
            if self.session.account(&account).is_some() {
                self.ui.dialog = Some(Dialog::ImportChanged { account });
            }
        }
        // Mail the organisation won't let go over SMTP: Microsoft Graph offered, as where IMAP is
        // closed (issue #403). One that can't move any more (moved, gone) has nothing to ask.
        while self.ui.dialog.is_none() && self.ui.backstage.is_none() && !self.session.ask_graph.is_empty() {
            let id = self.session.ask_graph.remove(0);
            if let Some(email) = self.session.account(&id).filter(|_| self.session.can_use_graph(&id)).map(|a| a.config.email.clone()) {
                let error = quatrelle_engine::model::MICROSOFT_SMTP_CLOSED.to_string();
                self.ui.dialog = Some(Dialog::MailboxClosed { account: id, email, error, sending: true });
            }
        }
        // Deleted in another mailbox whose server wouldn't put it in that mailbox's Deleted Items:
        // back in its folder, asked whether to delete it for good, as Outlook asks there first
        // (not asked, as the option says, it goes).
        if self.ui.dialog.is_none()
            && self.ui.backstage.is_none()
            && let Some(keys) = self.session.take_refused_delete()
        {
            let ids: Vec<String> = keys.iter().map(quatrelle_engine::model::MessageKey::to_id).collect();
            if self.session.prefs.confirm_permanent_delete {
                self.ui.dialog = Some(Dialog::ConfirmDelete { count: ids.len(), exchange: true, asked: Vec::new(), keys: ids, refused: true });
            } else {
                self.run("mail.deleteRefused", serde_json::json!({"keys": ids}));
            }
        }
    }
}
