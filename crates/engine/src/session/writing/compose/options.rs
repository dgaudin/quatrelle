// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a message being written says of itself and asks of its sending: its sensitivity, when it
//! expires, a delivery receipt, and where its copy goes. They're kept in its draft
//! ([`mime::DraftOptions`]) and with it in the Outbox, and what can't be had from the account's
//! server is said before the message goes, never after.

use quatrelle_model::{SendOptions, Sensitivity, SentCopy, expired, expiry};
use serde_json::Value;

use super::*;

/// Why a copy can't be put elsewhere on an account whose server files each message sent itself.
pub const COPY_BY_SERVER: &str = "this account's server keeps a copy of everything sent by itself";

/// What a message being written asks for, beside its importance and its read receipt.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MessageOptions {
    pub sensitivity: Sensitivity,
    /// When it stops being worth reading (Unix seconds; 0: never).
    pub expires: i64,
    pub send: SendOptions,
}

impl MessageOptions {
    pub fn is_plain(&self) -> bool {
        *self == MessageOptions::default()
    }
}

impl Compose {
    /// Its options, its time and its voting buttons into its fingerprint: a draft is saved again
    /// when they change. Nothing for a message without any.
    pub(super) fn hash_options(&self, h: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        if !self.options.is_plain() {
            self.options.hash(h);
        }
        if let Some(at) = self.send_after {
            at.hash(h);
        }
        if !self.voting.is_empty() {
            self.voting.hash(h);
        }
    }

    /// What its draft's copy keeps that no header of the message says.
    pub(in crate::session) fn draft_options(&self) -> mime::DraftOptions {
        let merge = self.merge.as_ref().map(|m| mime::DraftMerge {
            names: m.names.clone(),
            instead: m.instead.clone(),
            file: m.file.as_ref().map(|f| f.name.clone()).or_else(|| m.file_gone.clone()),
        });
        mime::DraftOptions { send: self.options.send.clone(), send_after: self.send_after.unwrap_or(0), voting: self.voting.clone(), merge }
    }

    /// The options of the saved message `raw` it's opened from; a time to send at that has passed
    /// is none.
    pub(in crate::session) fn take_saved_options(&mut self, raw: &[u8], now: i64) {
        let (sensitivity, expires) = mime::written_properties(raw);
        let kept = mime::draft_options(raw);
        self.options = MessageOptions { sensitivity, expires, send: kept.send };
        self.send_after = Some(kept.send_after).filter(|at| *at > now);
        self.voting = kept.voting;
        // A mail merge's people were kept in Bcc ([`mime::DraftMerge`]): back in To, looked up in
        // the contacts as they are now.
        if let Some(m) = kept.merge {
            let people: Vec<String> =
                [std::mem::take(&mut self.to), std::mem::take(&mut self.bcc)].into_iter().filter(|f| !f.trim().is_empty()).collect();
            // Each ends with its separator ([`addr::format_field`]).
            self.to = people.concat();
            self.show_cc = !self.cc.trim().is_empty();
            self.merge = Some(Merge { names: m.names, instead: m.instead, file_gone: m.file, ..Default::default() });
        }
    }

    /// It goes from `account` now: a folder of the one it leaves is no folder of the other's; one
    /// whose server files its copies (`by_server`: [`Session::copy_refusal`]) has the usual one.
    pub fn goes_from(&mut self, account: &str, by_server: bool) {
        if self.account != account {
            self.account = account.to_string();
            if by_server || self.options.send.copy.folder().is_some() {
                self.options.send.copy = SentCopy::Usual;
            }
        }
    }

    /// What's said once it has gone.
    pub(in crate::session) fn sent_words(&self) -> &'static str {
        match self.options.send.copy {
            SentCopy::None => "Message sent. No copy was kept, as you chose",
            _ => "Message sent",
        }
    }
}

impl Session {
    /// Why `account`'s sent copies always go in Sent, when they do: the choice isn't offered.
    pub fn copy_refusal(&self, account: &str) -> Option<&'static str> {
        let c = &self.account(account)?.config;
        let gmail = |host: &str| host.ends_with("gmail.com") || host.ends_with("googlemail.com");
        (!c.is_api() && gmail(&c.smtp.host)).then_some(COPY_BY_SERVER)
    }

    /// Whether `account`'s outgoing server said it offers no delivery receipts.
    pub fn lacks_receipts(&self, account: &str) -> bool {
        self.no_receipts.contains(account)
    }

    /// The folders of `account` a sent copy can go in: its own, where mail can be, but Drafts and
    /// the Outbox.
    pub fn copy_folders(&self, account: &str) -> Vec<&quatrelle_model::Folder> {
        let fits = |f: &&quatrelle_model::Folder| {
            f.selectable
                && f.mailbox.is_none()
                && !matches!(f.role, FolderRole::Drafts | FolderRole::Outbox)
                && !quatrelle_model::is_public_folder(&f.path)
        };
        self.account(account).map(|a| a.folders.iter().filter(fits).collect()).unwrap_or_default()
    }

    /// The place `c`'s saved copy names for the one sent, let go of when it isn't one offered: a
    /// draft's is written on its server, which could name any folder.
    pub(in crate::session) fn check_copy(&self, c: &mut Compose) {
        let copy = &c.options.send.copy;
        let offered = copy.folder().is_none_or(|p| self.copy_folders(&c.account).iter().any(|f| f.path == p));
        if !offered || self.copy_refusal(&c.account).is_some() {
            c.options.send.copy = SentCopy::Usual;
        }
    }

    /// The options of the message being written, changed as a command's parameters say;
    /// `account`: the one it goes to with them. A folder of the account it leaves is no folder of
    /// the other's.
    pub(crate) fn options_asked(&self, account: Option<&str>, v: &Value) -> Result<MessageOptions, CmdError> {
        let Some(c) = &self.compose else { return Ok(MessageOptions::default()) };
        let mut o = c.options.clone();
        let account = account.unwrap_or(&c.account);
        if account != c.account && (o.send.copy.folder().is_some() || self.copy_refusal(account).is_some()) {
            o.send.copy = SentCopy::Usual;
        }
        if let Some(s) = v.get("sensitivity") {
            let code = s.as_str().unwrap_or_default();
            o.sensitivity =
                Sensitivity::from_code(code).ok_or_else(|| CmdError::Params("`sensitivity` is normal, personal, private or confidential".into()))?;
        }
        if let Some(t) = v.get("expires") {
            let t = t.as_i64().ok_or_else(|| CmdError::Params("`expires` is a time in Unix seconds, 0 for none".into()))?;
            if t != 0 && expiry(t) == 0 {
                return Err(CmdError::Params("`expires` isn't a time a message can carry".into()));
            }
            o.expires = t;
        }
        if let Some(r) = v.get("deliveryReceipt") {
            o.send.delivery_receipt = r.as_bool().ok_or_else(|| CmdError::Params("`deliveryReceipt` is true or false".into()))?;
        }
        match v.get("sentCopy") {
            None => {}
            Some(w) if w.as_str() == Some("usual") => o.send.copy = SentCopy::Usual,
            Some(_) if self.copy_refusal(account).is_some() => return Err(CmdError::Disabled(COPY_BY_SERVER.into())),
            Some(w) if w.as_str() == Some("none") => o.send.copy = SentCopy::None,
            Some(w) => {
                let path = w.get("folder").and_then(Value::as_str);
                let path = path.ok_or_else(|| CmdError::Params("`sentCopy` is \"usual\", \"none\" or {\"folder\": a path}".into()))?;
                let known = self.copy_folders(account).iter().any(|f| f.path == path);
                let copy = SentCopy::in_folder(path).filter(|_| known);
                o.send.copy = copy.ok_or_else(|| CmdError::Params("no such folder in this account for a sent copy".into()))?;
            }
        }
        Ok(o)
    }

    /// What `c` asks of its sending, as its account can: no receipt from a server known to offer
    /// none (the user was told, and sent it anyway), the usual copy where the server keeps its own.
    pub(in crate::session) fn send_options(&self, c: &Compose) -> SendOptions {
        let mut o = c.options.send.clone();
        o.delivery_receipt &= !self.lacks_receipts(&c.account);
        if self.copy_refusal(&c.account).is_some() {
            o.copy = SentCopy::Usual;
        }
        o
    }

    /// Where a sent copy goes: the folder chosen while the account has it, else Sent. Said to the
    /// network layer beside the options, and to an earlier version reading the Outbox, which knows
    /// only of this.
    pub(in crate::session) fn sent_copy_folder(&self, account: &str, options: &SendOptions) -> Option<String> {
        let a = self.account(account)?;
        let chosen = options.copy.folder().filter(|f| a.folders.iter().any(|x| x.path == *f)).map(str::to_string);
        chosen.or_else(|| a.folder(FolderRole::Sent).map(|f| f.path.clone()))
    }

    /// What `c`'s options can't do, to be looked at before it goes.
    pub(in crate::session) fn option_checks(&self, c: &Compose) -> Vec<SendCheck> {
        let mut found = Vec::new();
        if c.options.send.delivery_receipt && self.lacks_receipts(&c.account) {
            found.push(SendCheck::NoReceipts);
        }
        let goes = c.send_after.unwrap_or(0).max(self.clock.now);
        if expired(c.options.expires, goes) {
            found.push(SendCheck::Expired);
        }
        found
    }

    /// The outgoing server of `account` offers no delivery receipts, and message `id` wasn't given
    /// to it: remembered, and the message, still open (or open again), waits for the user's word.
    pub(in crate::session) fn no_receipts(&mut self, account: &str, id: u64) {
        const WHY: &str = "Not sent: this account's server doesn't offer delivery receipts. Send again to send it without one";
        self.no_receipts.insert(account.to_string());
        self.back_from_sent_away(id);
        if let Some(c) = self.compose_mut(id) {
            c.sending = false;
            c.error = Some(WHY.into());
        }
        self.notice(WHY, true);
        self.after_outbox_change();
    }
}
