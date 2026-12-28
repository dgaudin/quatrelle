// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A Microsoft account moving from IMAP and SMTP to Microsoft Graph: for a mailbox Microsoft
//! won't open over IMAP, or won't send from over SMTP (issue #403), offered once while Quatrelle
//! runs. What waits in its Outbox goes with it, each message once.

use super::*;
use quatrelle_model::MICROSOFT_SMTP_CLOSED;

/// The document keeping [`Session::outbox_moves`], for a move cut short to go on at the next start.
pub(crate) const OUTBOX_MOVES: &str = "outbox-moves.json";

/// The most accounts offered Graph, or with an Outbox being handed over, at once.
const MOVES_MAX: usize = 64;

impl Session {
    /// Whether account `id` can move to Microsoft Graph ([`Session::use_graph`]): a Microsoft
    /// account connected over IMAP, in a copy that signs in with Microsoft.
    pub fn can_use_graph(&self, id: &str) -> bool {
        let Some(c) = self.account(id).map(|a| &a.config) else { return false };
        let microsoft = c.oauth.as_deref() == Some("microsoft") || quatrelle_model::microsoft_password_account(c);
        microsoft
            && c.graph.is_none()
            && c.jmap.is_none()
            && c.ews.is_none()
            && c.pop.is_none()
            && quatrelle_model::microsoft_sign_in_possible(c, &self.oauth_available)
    }

    /// Mail from `account` kept in the Outbox, or not sent, because Microsoft won't take it over
    /// SMTP ([`MICROSOFT_SMTP_CLOSED`]): Microsoft Graph, which sends without SMTP, is offered
    /// ([`Session::ask_graph`]) once while Quatrelle runs, where the account can move to it.
    pub(in crate::session) fn offer_graph(&mut self, account: &str, error: &str) {
        if error.starts_with(MICROSOFT_SMTP_CLOSED)
            && self.can_use_graph(account)
            && self.asked_graph.len() < MOVES_MAX
            && self.asked_graph.insert(account.to_string())
        {
            self.ask_graph.push(account.to_string());
        }
    }

    /// A Microsoft account that signs in with Microsoft moved from IMAP and SMTP to Microsoft
    /// Graph. Graph names folders its own way, so it starts again as a new account in the same
    /// place: its mail comes down from the server. What's being written from it stays open, the
    /// new account's; what waits in its Outbox (mail SMTP refused) goes with it, handed over by
    /// the network side once the old account's connections are over (one being sent then
    /// finishes first), ahead of the new account's sign-in: each message is sent once, by one
    /// account or the other.
    pub fn use_graph(&mut self, id: &str) -> CmdResult {
        self.accounts_writable()?;
        let c = self.account(id).ok_or_else(|| CmdError::Params(format!("no account `{id}`")))?.config.clone();
        let microsoft = c.oauth.as_deref() == Some("microsoft") || quatrelle_model::microsoft_password_account(&c);
        if c.graph.is_some() || c.jmap.is_some() || c.ews.is_some() || c.pop.is_some() || !microsoft {
            return Err(CmdError::Params("only a Microsoft account connected over IMAP can move to Microsoft Graph".into()));
        }
        if !self.can_use_graph(id) {
            return Err(CmdError::Params("signing in with Microsoft isn't set up in this copy of Quatrelle".into()));
        }
        if self.outbox_moves.len() >= MOVES_MAX {
            return Err(CmdError::Failed("too many accounts are moving at once; try again once Quatrelle has started again".into()));
        }
        let at = self.accounts.iter().position(|x| x.config.id == id).unwrap_or(0);
        // What's being written from it, set aside while it goes (closed with it otherwise, or
        // moved to another account that sends).
        let current = self.compose.take_if(|w| w.account == id);
        let (written, others): (Vec<Compose>, Vec<Compose>) = std::mem::take(&mut self.composes).into_iter().partition(|w| w.account == id);
        self.composes = others;
        // Its id isn't given to the new account: its files stay until its Outbox is handed over.
        self.outbox_moves.push((id.to_string(), String::new()));
        let mark = self.jobs.len();
        // What's kept on this computer alone (events, contacts, tasks, notes, subscribed
        // calendars) goes with it, minus what came from the old server.
        let mut here = self.pim.get(id).cloned().unwrap_or_default();
        here.leave_server();
        // Its OpenPGP keys go with it, as its certificates do (adapted from upstream 2895c556:
        // dropped, it asked the keychain to forget their secret parts, and a key with no copy
        // elsewhere was lost): taken before it's dropped.
        let keys = self.take_pgp(id);
        // Which of its new mail is told, as it was.
        let told_of = self.prefs.notifying.mail_accounts.get(id).copied();
        let added = self.drop_account(id, Leaves::Outbox).and_then(|_| {
            let config = AccountConfig {
                name: c.name,
                email: c.email,
                account_name: c.account_name,
                username: String::new(),
                signature: c.signature,
                signature_html: c.signature_html,
                signature_styles: c.signature_styles,
                signature_raw_html: c.signature_raw_html,
                signature_pictures: c.signature_pictures,
                signature_not_new: c.signature_not_new,
                signature_not_replies: c.signature_not_replies,
                signature_id: c.signature_id,
                signature_replies_id: c.signature_replies_id,
                oauth: Some("microsoft".into()),
                graph: Some(quatrelle_model::GRAPH_URL.to_string()),
                // Its own registration goes with it.
                oauth_client_id: c.oauth_client_id,
                oauth_tenant: c.oauth_tenant,
                // The servers it was allowed to use go with it, and its Nextcloud server (signed
                // in to again: its sign-in went with the account it was).
                trusted_domains: c.trusted_domains,
                nextcloud: c.nextcloud,
                // Its read-receipt default goes with it (issue #418).
                read_receipt: c.read_receipt,
                ..Default::default()
            };
            self.add_account(config, None)
        });
        let new = match added {
            Ok(new) => new,
            Err(e) => {
                // Gone, or still here unchanged: its worker stops either way, its files kept.
                self.outbox_moves.retain(|(f, _)| f != id);
                if self.account(id).is_none() {
                    self.jobs.push(Job::Remove { account: id.to_string() });
                }
                // Still here: its keys are its own again (gone: forgotten with it).
                if self.account(id).is_some() {
                    self.give_pgp(id, keys, false);
                }
                self.composes.extend(written);
                if current.is_some() {
                    self.composes.extend(self.compose.take());
                    self.compose = current;
                }
                self.move_to_sending_account();
                return Err(e);
            }
        };
        if let Some(m) = self.outbox_moves.iter_mut().find(|(f, _)| f == id) {
            m.1 = new.clone();
        }
        *self.pim_mut(&new) = here;
        self.after_pim_change(&new, false);
        self.prefs.notifying.set_mail_of(&new, told_of);
        self.give_smime(id, &new);
        self.give_pgp(&new, keys, true);
        self.save_outbox_moves();
        // Ahead of the new account's sign-in.
        self.jobs.insert(mark.min(self.jobs.len()), Job::HandOverOutbox { from: id.to_string(), to: new.clone() });
        // Back, the new account's: its messages in the old account's folders are no longer here.
        let now_its = |w: &mut Compose| {
            w.account = new.clone();
            w.source = w.source.take().filter(|k| k.account != id);
            w.draft = w.draft.take().filter(|k| k.account != id);
        };
        let mut written = written;
        written.iter_mut().for_each(now_its);
        let mut current = current;
        current.iter_mut().for_each(now_its);
        self.sent_away.iter_mut().chain(&mut self.held_sends).filter(|w| w.account == id).for_each(now_its);
        self.composes.extend(written);
        if current.is_some() {
            self.compose = current;
        }
        if let Some(from) = self.accounts.iter().position(|x| x.config.id == new) {
            let mut moved = self.accounts.remove(from);
            moved.config.color = c.color;
            self.accounts.insert(at.min(self.accounts.len()), moved);
            self.save_accounts()?;
        }
        self.open_view(View::Folder { account: new.clone(), folder: "INBOX".into() });
        Ok(serde_json::json!({ "account": new, "graph": true }))
    }

    /// The network side handed account `from`'s Outbox over to `account` ([`Session::use_graph`]):
    /// what came is sent; what couldn't come yet is said, and comes at the next start.
    pub(in crate::session) fn outbox_handed_over(&mut self, account: &str, from: &str, moved: usize, error: Option<String>) {
        match error {
            None => {
                self.outbox_moves.retain(|(f, t)| !(f == from && t == account));
                self.save_outbox_moves();
            }
            Some(e) => self.notice_with(
                "Some mail waiting in the Outbox couldn't move to the account yet; it will when Quatrelle starts again: {error}",
                &[("error", &e)],
                true,
            ),
        }
        self.after_outbox_change();
        if moved > 0 && self.account(account).is_some() {
            self.jobs.push(Job::FlushOutbox { account: account.to_string() });
        }
    }

    /// The Outboxes whose hand-over Quatrelle closed before: handed over again, ahead of the
    /// accounts' starts. One whose new account is gone since goes with it; one that names an
    /// account still here (a damaged file) is forgotten.
    pub(in crate::session) fn resume_outbox_moves(&mut self, moves: Vec<(String, String)>) {
        let kept = moves.clone();
        for (from, to) in moves.into_iter().take(MOVES_MAX) {
            if from.is_empty() || to.is_empty() || from == to || self.account(&from).is_some() {
                continue;
            }
            if self.account(&to).is_none() {
                if let Some(store) = &self.store
                    && let Err(e) = store.delete_account(&from)
                {
                    log::warn!("{from}: what an account moving to Microsoft Graph left couldn't be removed: {e}");
                }
                continue;
            }
            self.jobs.push(Job::HandOverOutbox { from: from.clone(), to: to.clone() });
            self.outbox_moves.push((from, to));
        }
        if self.outbox_moves != kept {
            self.save_outbox_moves();
        }
    }

    fn save_outbox_moves(&self) {
        let Some(store) = &self.store else { return };
        let done: Vec<&(String, String)> = self.outbox_moves.iter().filter(|(_, t)| !t.is_empty()).collect();
        if let Err(e) = store.save_doc(OUTBOX_MOVES, &done) {
            log::warn!("{OUTBOX_MOVES}: {e}");
        }
    }
}
