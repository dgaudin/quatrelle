// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Send, for a mail merge: first what would go, whole (how many messages, from whom, how big,
//! who's left out and why, what's empty, what the checks of any message find over the whole list);
//! then, once that was agreed to, the messages made. What was agreed to is what goes: a list or a
//! text changed since is said again.

use quatrelle_model::merge::LeftOut;

use super::building::Make;
use super::*;

/// What a mail merge would send, for the person to agree to.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MergeSummary {
    /// How many messages go, one a person.
    pub count: usize,
    /// Who they're from.
    pub from: String,
    /// About how much they come to together.
    pub bytes: u64,
    pub left_out: Vec<LeftOut>,
    /// The addresses written to more than once (a file's), or once though they're there more
    /// than once (the contacts').
    pub twice: Vec<String>,
    /// Whether each of [`MergeSummary::twice`] gets a message for each time it's there.
    pub each_time: bool,
    /// The fields some of them have nothing for.
    pub empty: Vec<UsedField>,
    pub strays: Vec<String>,
    pub in_links: Vec<String>,
    /// How many values were cut, being too long.
    pub cut: usize,
    /// How many of them would have no subject.
    pub no_subject: usize,
    /// What's to be looked at before any message goes.
    pub checks: Vec<SendCheck>,
    /// When they go, when it's later.
    pub send_after: Option<i64>,
    /// What this was said of: given back to `compose.send`, it's what goes.
    pub accept: String,
}

impl Session {
    /// Send the mail merge being written. Unless `accepted` is what the summary said, nothing goes
    /// and the answer is that summary (`{"merge": {…}}`). `undoable`: agreed to, it's kept back as
    /// long as was chosen, for its Send to be undone; nothing of it is made before.
    pub(crate) fn send_merge(&mut self, allow_empty_subject: bool, accepted: Option<&str>, undoable: bool) -> CmdResult {
        // Encryption following the recipients: as they are now (and a merge isn't encrypted).
        if self.compose.as_ref().is_some_and(|c| c.encrypt_auto) {
            self.encryption_reach();
        }
        let c = self.compose.clone().ok_or_else(|| CmdError::Disabled("nothing to send".into()))?;
        if c.sending {
            return Err(CmdError::Disabled("already sending".into()));
        }
        self.can_send(&c.account)?;
        let (Some(now), Some(m)) = (self.merge_of(&c), c.merge.as_ref()) else { return Err(CmdError::Disabled("not a mail merge".into())) };
        if let Some(stop) = now.stop {
            return Err(CmdError::Params(stop.into()));
        }
        // Someone in To who isn't read yet, a group whose people aren't there: said as for any
        // message, never left out.
        let mut d = self.compose_draft(&c, &mut MentionIds::new([c.id, 0]))?;
        if d.subject.is_empty() && !allow_empty_subject {
            return Err(CmdError::Params("the subject is empty (send with {\"allowEmptySubject\": true} to send anyway)".into()));
        }
        let from = self.compose_from(&c);
        let accept = self.said_of(&c, &now);
        if accepted != Some(accept.as_str()) {
            d.to = now.list.people.iter().map(|p| p.who.clone()).collect();
            // Each gets theirs alone: nobody sees anybody else's address.
            let checks = self.send_checks(&c, &d).into_iter().filter(|k| !matches!(k, SendCheck::Exposed { .. })).collect();
            let places = filling::Places::of(&c, &now.list);
            let no_subject = (0..now.list.people.len()).filter(|n| places.subject_of(&c, &now.list, &m.instead, *n).trim().is_empty()).count();
            let summary = MergeSummary {
                count: now.list.people.len(),
                from: from.to_string(),
                bytes: now.bytes,
                left_out: now.list.left_out.clone(),
                twice: now.list.twice.clone(),
                each_time: m.file.is_some(),
                empty: now.used.iter().filter(|u| u.missing > 0).cloned().collect(),
                strays: now.strays.clone(),
                in_links: now.in_links.clone(),
                cut: now.list.cut,
                no_subject,
                checks,
                send_after: c.send_after.filter(|at| *at > self.clock.now),
                accept,
            };
            return Ok(serde_json::json!({ "merge": summary }));
        }
        // Its follow-up is watched for each: only so many are.
        if c.follow_up.is_some() && !self.can_watch(now.list.people.len()) {
            return Err(CmdError::Failed(refusals::FOLLOW_UPS.into()));
        }
        if undoable && let Some(secs) = self.undo_delay(&c) {
            if let Some(c) = &mut self.compose {
                c.held_accept = Some(accept);
            }
            return self.hold_send(secs);
        }
        // A bank account number never seen in sent mail is warned about (not held).
        let html = d.html.take().unwrap_or_default();
        self.iban_outgoing(&c.account, &d.body, &html);
        let written: Vec<EmailAddress> = now.list.people.iter().map(|p| p.who.clone()).collect();
        self.contacts_sent(&written);
        self.remember_sender(&c);
        let make = self.merge_to_make(&c, &now)?;
        let (id, count) = (c.id, now.list.people.len());
        self.mark_sending(id);
        self.make_merge(make);
        Ok(serde_json::json!({ "merging": id, "messages": count }))
    }

    /// The message being written, kept back until now, goes. Of a mail merge, what was `accepted`
    /// is what goes: its list or its text another since (a contact changed), or nothing agreed to,
    /// none of it does, and it's said (its summary is no departure).
    pub(in crate::session) fn send_held(&mut self, accepted: Option<&str>) -> CmdResult {
        let said = match accepted {
            Some(accepted) => self.send_merge(true, Some(accepted), false)?,
            None => self.send_compose(true, true, false)?,
        };
        if said.get("merge").is_some() { Err(CmdError::Failed(refusals::CHANGED.into())) } else { Ok(said) }
    }

    /// What a summary is said of, in short: the message as it's written, who it's from and
    /// everything the list says. Changed, the summary is another.
    fn said_of(&self, c: &Compose, now: &MergeNow) -> String {
        let (list, m) = (&now.list, c.merge.as_ref());
        let people: Vec<(&EmailAddress, Vec<&str>)> = (0..list.people.len())
            .filter_map(|n| Some((&list.people.get(n)?.who, (0..list.fields.len()).map(|f| list.say(n, f, &NOTHING)).collect())))
            .collect();
        let asks = (c.importance, c.read_receipt, &c.reply_to, c.plain, c.html, &c.signature_html);
        let styles = serde_json::to_string(&c.styles).unwrap_or_default();
        format!("{:016x}", digest((c.id, c.fingerprint(), &c.account, &c.from, asks, styles, people, list.left_out.len(), m.map(|m| &m.names))))
    }

    /// Everything the messages are made from, read from the session now: it isn't there where
    /// they're made.
    fn merge_to_make(&mut self, c: &Compose, now: &MergeNow) -> Result<Make, CmdError> {
        let store = self.store.clone().ok_or_else(|| CmdError::Failed("there is nowhere to keep it".into()))?;
        let mut c = c.clone();
        // Where the photos were taken stays with the sender.
        if !self.prefs.keep_photo_location {
            for a in &mut c.attachments {
                if let Some(clean) = mime::without_location(&a.data) {
                    a.data = clean;
                }
            }
        }
        let local = self.account(&c.account).is_some_and(AccountState::is_local);
        let options = self.send_options(&c);
        let sent_folder = self.sent_copy_folder(&c.account, &options);
        let email = self.account(&c.account).map(|a| a.config.email.clone()).unwrap_or_default();
        let at = self.clock.now;
        let mut messages = Vec::with_capacity(now.list.people.len());
        for _ in &now.list.people {
            let mid = mime::new_message_id(&email, at, self.random());
            messages.push(building::Message { id: self.fresh_id(), mid, mentions: [self.random(), self.random()] });
        }
        let id = self.fresh_id();
        let item = OutboxItem {
            from: email,
            sent_folder,
            queued: at,
            not_before: c.send_after.filter(|t| *t > at && !local).unwrap_or(0),
            options,
            batch: Some(quatrelle_store::Batch { id, row: None }),
            ..Default::default()
        };
        Ok(Make {
            compose: c.id,
            account: c.account.clone(),
            removals: store.removals(&c.account),
            store,
            around: self.around(&c),
            from: self.compose_from(&c),
            // The account's OpenPGP key goes along, for answers to be encrypted (Autocrypt).
            head: self.with_autocrypt(&c, Vec::new()),
            attachments: std::mem::take(&mut c.attachments),
            c,
            list: now.list.clone(),
            messages,
            mailing: id,
            item,
        })
    }
}

/// Nothing in place of what's empty.
static NOTHING: BTreeMap<String, String> = BTreeMap::new();
