// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The session: the Outbox.

use super::*;

mod mailings;
pub(crate) use mailings::InOutbox;
pub use mailings::OutboxMerge;

/// Said, before what went wrong, when a message deleted from the Outbox couldn't be taken out of
/// it: it's still there, and may still go (unless it was refused, or may have gone already).
const NOT_DELETED: &str = "a message couldn't be taken out of the Outbox; it's still there, and may still be sent";
/// Said, before what went wrong, when a message to change couldn't be taken out of the Outbox:
/// opened all the same, it would go twice (as it was, and as changed).
const NOT_TAKEN_BACK: &str = "the message couldn't be taken out of the Outbox to be changed";
/// What the worker puts before why an Outbox message wasn't sent when the server never said
/// whether it took it (it may have gone), and when it refused it: neither goes again by itself.
const MAYBE_GONE: &str = "unconfirmed: ";
const REFUSED: &str = "refused: ";
/// The network layer's mark on a message held back that the server wouldn't keep with its time:
/// it waits here for its time, as on any other account (Delay Delivery on Microsoft 365). Not a
/// trouble: the user sees it waiting for its time.
const KEPT_HERE: &str = "kept here: ";

impl Session {
    /// Re-read the Outbox from disk.
    pub fn refresh_outbox(&mut self) {
        let Some(store) = self.store.clone() else { return };
        let before = self.outbox_rows();
        self.outbox = self.accounts.iter().flat_map(|a| store.outbox(&a.config.id).into_iter().map(|i| (a.config.id.clone(), i))).collect();
        // A row's key is another message's now: what was decrypted under it isn't that one's
        // (it was shown as it, and opened to be changed as it). Wherever the Outbox is read.
        if !before.iter().map(|(a, i)| (a.as_str(), *i)).eq(self.outbox.iter().map(|(a, i)| (a.as_str(), i.id))) {
            self.forget_opened_in(OUTBOX);
        }
        self.note_mailings();
    }

    /// The Outbox's messages in the order of their rows: their account and number.
    pub(crate) fn outbox_rows(&self) -> Vec<(String, u64)> {
        self.outbox.iter().map(|(a, i)| (a.clone(), i.id)).collect()
    }

    pub(super) fn after_outbox_change(&mut self) {
        let before = self.outbox_rows();
        self.refresh_outbox();
        self.outbox_rows_moved(&before);
    }

    /// The Outbox shown follows its rows, which were `before`.
    fn outbox_rows_moved(&mut self, before: &[(String, u64)]) {
        if self.view == View::Outbox {
            self.follow_outbox_rows(before);
            self.refresh_list();
            self.show_outbox_again();
        }
    }

    /// The Outbox message being read is asked for again under the row it has now.
    pub(crate) fn show_outbox_again(&mut self) {
        if let Some(key) = self.reading.as_ref().map(|r| r.key.clone()).filter(|k| k.folder == OUTBOX) {
            self.show_again(&key);
        }
    }

    /// An Outbox key counts rows, so a message's changes when one above it is sent or deleted.
    /// What's selected and what's open follow their messages to their new rows: left on the row
    /// number, they were another message, and Delete then took that one, never sent.
    pub(crate) fn follow_outbox_rows(&mut self, before: &[(String, u64)]) {
        let now = &self.outbox;
        let moved = |k: &MessageKey| -> Option<MessageKey> {
            if k.folder != OUTBOX {
                return Some(k.clone());
            }
            let (account, id) = before.get(usize::try_from(k.uid).ok()?.checked_sub(1)?)?;
            let at = now.iter().position(|(a, i)| a == account && i.id == *id)?;
            Some(MessageKey { uid: u32::try_from(at + 1).ok()?, ..k.clone() })
        };
        let selection: Vec<MessageKey> = self.selection.iter().filter_map(&moved).collect();
        let focus = self.focus.as_ref().and_then(moved);
        let anchor = self.anchor.as_ref().and_then(moved);
        let reading = self.reading.as_ref().map(|r| moved(&r.key));
        (self.selection, self.focus, self.anchor) = (selection, focus, anchor);
        match (reading, &mut self.reading) {
            (Some(Some(key)), Some(r)) => r.key = key,
            (Some(None), _) => self.reading = None,
            _ => {}
        }
    }

    /// Queued messages, as list rows. Their key is `(account, OUTBOX, 0, n)`, `n` counting from 1
    /// in Outbox order.
    pub(super) fn outbox_summaries(&self) -> Vec<Summary> {
        let Some(store) = &self.store else { return Vec::new() };
        let mut out = Vec::new();
        for (n, (account, item)) in self.outbox.iter().enumerate() {
            let key = MessageKey { account: account.clone(), folder: OUTBOX.to_string(), validity: 0, uid: u32::try_from(n + 1).unwrap_or(u32::MAX) };
            let mut m = match item.batch.as_ref().and_then(|b| b.row.as_deref()) {
                // A mail merge's comes with its row: hundreds of sources aren't read to be listed.
                Some(row) => Summary { key, ..row.clone() },
                None => {
                    let raw = store.outbox_raw(account, item.id).unwrap_or_default();
                    let size = u32::try_from(raw.len()).unwrap_or(u32::MAX);
                    let flags = quatrelle_model::Flags { seen: true, ..Default::default() };
                    mime::summary_from_full(&raw, key, flags, size, item.queued)
                }
            };
            // Held until its time, and only waiting for the connection (to be handed to the
            // server, on Exchange): its time is what it says, as before it was tried.
            let held = item.not_before > self.clock.now;
            let refused = item.error.as_deref().is_some_and(|e| e.starts_with(REFUSED));
            m.preview = match Self::outbox_trouble(item) {
                // The server never said whether it took it: it may have gone, never "Not sent".
                Some((true, e)) => format!("May have been sent: {e}"),
                Some((false, e)) if refused || !held => format!("Not sent yet: {e}"),
                _ if held => format!("Will be sent {}", quatrelle_model::dates::full_time(item.not_before, &self.clock)),
                _ if item.error.as_deref() == Some(quatrelle_store::GOING) => "Being sent".to_string(),
                _ => "Waiting to be sent".to_string(),
            };
            out.push(m);
        }
        out
    }

    /// What went wrong the last time an Outbox message was tried, as the user is told it: `None`
    /// when nothing did (or it was only offline, or it waits here for the time its server didn't
    /// keep); else whether it may have gone already (the server never said whether it took it),
    /// and why, without the worker's mark.
    pub fn outbox_trouble(item: &OutboxItem) -> Option<(bool, &str)> {
        let e = item.error.as_deref().filter(|e| *e != "offline" && *e != quatrelle_store::GOING && !e.starts_with(KEPT_HERE))?;
        Some(match e.strip_prefix(MAYBE_GONE) {
            Some(why) => (true, why),
            None => (false, e.strip_prefix(REFUSED).unwrap_or(e)),
        })
    }

    /// The Outbox entry behind an Outbox key.
    pub fn outbox_entry(&self, key: &MessageKey) -> Option<(String, OutboxItem)> {
        if key.folder != OUTBOX {
            return None;
        }
        let n = usize::try_from(key.uid).ok()?.checked_sub(1)?;
        self.outbox.get(n).filter(|(a, _)| *a == key.account).cloned()
    }

    /// Send one held-back Outbox message now (Delay Delivery off), as its Send now button. One
    /// that may have gone already waits for the user's word, and this is it (its row and the
    /// reading pane over its button say it may have gone, and how to find out first): it's sent
    /// again.
    pub fn send_outbox_now(&mut self, key: &MessageKey) -> CmdResult {
        let (account, mut item) = self.outbox_entry(key).ok_or_else(|| CmdError::Params("not an Outbox message".into()))?;
        self.can_send(&account)?;
        let again = Self::outbox_trouble(&item).is_some_and(|(maybe_gone, _)| maybe_gone);
        // One left of a mail merge stopped, or over, goes on its own.
        let alone = item.batch.as_ref().is_some_and(|b| self.outbox_merges().iter().any(|m| m.id == b.id && (m.stopped || !m.is_going())));
        if item.not_before != 0 || again {
            let now = |i: &mut OutboxItem| {
                i.not_before = 0;
                if again {
                    i.error = None;
                }
                if alone {
                    i.batch = None;
                }
            };
            now(&mut item);
            if let Some(store) = &self.store {
                let failed = |e: quatrelle_store::StoreError| CmdError::Failed(e.to_string());
                let changed = store.outbox_change(&account, item.id, |i| {
                    now(i);
                    true
                });
                // Its server took it with its time, and this window doesn't know yet: it comes
                // back, to be taken from there and sent. Sent already, it doesn't.
                if changed.map_err(failed)?.is_none() && store.outbox_ask_again(&account, item.id, now).map_err(failed)?.is_none() {
                    self.after_outbox_change();
                    return Err(CmdError::Failed("the message is gone".into()));
                }
            }
            self.after_outbox_change();
        }
        self.jobs.push(Job::FlushOutbox { account });
        Ok(serde_json::json!({ "sending": item.id }))
    }

    /// A message sent with Delay Delivery is the server's now ([`Event::ServerHolds`]): it
    /// waits in the account's Outbox there until `at`, and left Quatrelle's. As far as the user
    /// is concerned it's sent (Outlook marks what it answers when Send is clicked): the flag it
    /// owed its original is set now.
    pub(crate) fn server_holds(&mut self, account: &str, id: u64, at: i64) {
        log::info!("{account}: message {id} waits on the server until {at}");
        // Another word of the user's crossed this one (Send now): it's in the Outbox still.
        if let Some(store) = &self.store {
            if store.outbox_item(account, id).is_some() {
                return self.after_outbox_change();
            }
            if let Err(e) = store.outbox_remove(account, id) {
                log::warn!("{account}: message {id}, its server's now, left files here: {e}");
            }
        }
        self.key_attached_sent(id);
        if let Some((key, flag, all)) = self.pending_marks.remove(&id) {
            self.save_pending_marks();
            self.mark_original(key, flag, all);
        }
        if self.mailing_moved(account, id) {
            return;
        }
        self.after_outbox_change();
    }

    /// A message sent for later goes from here at `at`: said, as Quatrelle has to be running then.
    pub(super) fn waits_here(&mut self, at: i64) {
        let when = quatrelle_model::dates::full_time(at, &self.clock);
        self.notice_with("It waits in Quatrelle and will be sent {when} (Quatrelle has to be running then)", &[("when", &when)], false);
    }

    /// The message `id` still waits: said when it's because its server didn't keep its time, which
    /// only the handing over told ("It will be sent" was said as Send was clicked).
    pub(super) fn kept_from_server(&mut self, account: &str, id: u64) {
        let item = self.store.as_ref().and_then(|s| s.outbox_item(account, id));
        if let Some(i) = item.filter(|i| i.not_before > self.clock.now && i.error.as_deref().is_some_and(|e| e.starts_with(KEPT_HERE))) {
            self.waits_here(i.not_before);
        }
    }

    /// Whether `account`'s server keeps what's sent for later: a message here may be there too.
    pub(super) fn server_may_have(&self, account: &str) -> bool {
        self.account(account).is_some_and(|a| a.config.server_holds_delayed())
    }

    /// `id` taken out of `account`'s Outbox at the user's word, and to be taken back from its
    /// server, which may have it by now (handed over with its time as the user spoke).
    fn take_out_of_outbox(&mut self, store: &Store, account: &str, id: u64) -> quatrelle_store::Result<()> {
        if !self.server_may_have(account) {
            return store.outbox_remove(account, id);
        }
        store.outbox_recall(account, id)?;
        self.jobs.push(Job::FlushOutbox { account: account.to_string() });
        Ok(())
    }

    /// Ask the accounts holding Outbox mail whose time has come to send it. Called with
    /// [`Session::tick`]; each message is asked for once.
    pub(crate) fn flush_due_outbox(&mut self) {
        let now = self.clock.now;
        let due: Vec<(String, u64)> = self
            .outbox
            .iter()
            .filter(|(a, i)| i.not_before != 0 && i.not_before <= now && !self.flushed.contains(&i.id) && self.send_block(a).is_none())
            .map(|(a, i)| (a.clone(), i.id))
            .collect();
        let mut accounts: Vec<String> = Vec::new();
        for (a, id) in due {
            self.flushed.insert(id);
            if !accounts.contains(&a) {
                accounts.push(a);
            }
        }
        for account in accounts {
            self.jobs.push(Job::FlushOutbox { account });
        }
    }

    /// Try to send everything in the Outbox now (what's held for an account that can't send
    /// stays: [`SendBlock`](crate::SendBlock)).
    pub fn send_outbox(&mut self) -> CmdResult {
        let mut accounts: Vec<String> = self.outbox.iter().map(|(a, _)| a.clone()).filter(|a| self.send_block(a).is_none()).collect();
        accounts.dedup();
        if accounts.is_empty()
            && let Some(b) = self.outbox.first().and_then(|(a, _)| self.send_block(a))
        {
            return Err(CmdError::Disabled(b.reason().into()));
        }
        for a in &accounts {
            self.jobs.push(Job::FlushOutbox { account: a.clone() });
        }
        Ok(serde_json::json!({ "accounts": accounts.len(), "messages": self.outbox.len() }))
    }

    /// Delete the selected Outbox messages (they are never sent). One that can't be taken out is
    /// said: it's still there, to be sent, with the flag it owes.
    pub fn delete_outbox_selection(&mut self) -> CmdResult {
        let mut gone: Vec<(String, OutboxItem)> = self.selection.iter().filter_map(|k| self.outbox_entry(k)).collect();
        let mut kept = None;
        if let Some(store) = self.store.clone() {
            // A mail merge's being sent this moment: it goes, and is said to have.
            gone.retain(|(a, i)| i.batch.is_none() || store.outbox_item(a, i.id).is_none_or(|i| i.error.as_deref() != Some(quatrelle_store::GOING)));
            gone.retain(|(a, i)| match self.take_out_of_outbox(&store, a, i.id) {
                Ok(()) => true,
                Err(e) => {
                    kept = Some(e);
                    false
                }
            });
        }
        // Removed from the Outbox undelivered: whatever flags they owed are dropped.
        let before = self.pending_marks.len();
        self.pending_marks.retain(|id, _| !gone.iter().any(|(_, i)| i.id == *id));
        if self.pending_marks.len() != before {
            self.save_pending_marks();
        }
        self.reading = None;
        self.selection.clear();
        self.focus = None;
        self.after_outbox_change();
        if let Some(e) = kept {
            return Err(CmdError::Failed(format!("{NOT_DELETED}: {e}")));
        }
        Ok(serde_json::json!({ "deleted": gone.len() }))
    }

    /// Take a message back out of the Outbox to change it: it opens for editing.
    pub fn edit_outbox(&mut self, key: &MessageKey) -> CmdResult {
        let (account, item) = self.outbox_entry(key).ok_or_else(|| CmdError::Params("not an Outbox message".into()))?;
        let store = self.store.clone().ok_or_else(|| CmdError::Failed("no mail cache".into()))?;
        let stored = store.outbox_raw(&account, item.id).ok_or_else(|| CmdError::Failed("the message is gone".into()))?;
        // Watched for a reply under the Message-ID it waits with, whatever it's sealed in.
        let waits_as = super::written_message_id(&stored);
        // What waits there is what goes: signed or encrypted already. It's changed as it was
        // written, so its signature comes off; one encrypted opens once it's been decrypted (it's
        // asked for as the message is shown). Opened as it stood, the text was the protection's
        // file, and the message that waited was gone with it from the Outbox.
        let (raw, signed, encrypted) = self.as_written(key, stored);
        if crate::session::security::is_sealed(&raw) {
            return Err(CmdError::Disabled("the message is encrypted: it opens to be changed once it has been decrypted".into()));
        }
        let p = mime::parse(&raw).ok_or_else(|| CmdError::Failed("the message can't be read".into()))?;
        // As it went in: formatted, its pictures in place (it came back as plain text, its
        // pictures as files), a reply's original as it was.
        let mut c = self.compose_from_saved(&account, key, &raw)?;
        // Bcc isn't written into a message: it's the envelope recipients not in To or Cc.
        let shown: Vec<String> = p.to.iter().chain(&p.cc).map(|a| a.email.to_ascii_lowercase()).collect();
        let bcc: Vec<String> = item.recipients.iter().filter(|r| !shown.contains(&r.to_ascii_lowercase())).cloned().collect();
        c.bcc = if bcc.is_empty() { String::new() } else { format!("{}; ", bcc.join("; ")) };
        c.show_cc = !bcc.is_empty();
        // What it answers comes with what the Outbox owed it, below; it's no copy in Drafts.
        (c.source, c.mode) = (None, None);
        c.saved_id.clear();
        // What it asked of its sending, and its time while that's still to come.
        c.options.send = item.options.clone();
        c.send_after = Some(item.not_before).filter(|at| *at > self.clock.now);
        // Signed and encrypted again as it goes.
        c.sign = signed;
        c.encrypt = encrypted;
        // Out of the Outbox before it opens: left there, it would go as well as the changed one.
        self.take_out_of_outbox(&store, &account, item.id).map_err(|e| CmdError::Failed(format!("{NOT_TAKEN_BACK}: {e}")))?;
        // Its follow-up comes with it; it's watched again under the Message-ID it goes with.
        c.follow_up = self.take_watch(&waits_as);
        let id = c.id;
        self.open_compose(c);
        // Pulled back for editing: the owed flag moves onto the compose, for its delivery.
        if let Some((src, flag, all)) = self.pending_marks.remove(&item.id) {
            self.save_pending_marks();
            if let Some(c) = self.compose.as_mut() {
                c.source = Some(src);
                c.mode = Some(match flag {
                    Flag::Forwarded => ReplyMode::Forward,
                    _ if all => ReplyMode::ReplyAll,
                    _ => ReplyMode::Reply,
                });
            }
        }
        self.reading = None;
        self.selection.clear();
        self.after_outbox_change();
        Ok(serde_json::json!({ "compose": id }))
    }
}
