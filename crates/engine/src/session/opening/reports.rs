// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A delivery report or a read receipt shown with the message it's about. Anyone can write one, so it's believed
//! only as far as it goes: it names a message (by the id its envelope went with, or the
//! `Message-ID` of what it returns), and that one is looked for among the mail sent from the
//! account. Not found there, the report is said to match nothing sent; found, it's believed for
//! those the message was sent to alone, as whoever had it knows its id. Where the copy here doesn't
//! say who was in Bcc, an address in neither To nor Cc may have been one: what became of it is said,
//! and that it isn't vouched for. Nothing is ever changed or sent for it.

use quatrelle_model::thread::norm_id;

use super::*;

/// The most reports remembered while they're shown.
const REPORTS_MAX: usize = 20;

/// What a delivery report says, and the message sent it's about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AboutSent {
    pub report: mime::DeliveryReport,
    /// The message, in the account's folders here; `None`: none sent from here goes by the ids the
    /// report gives.
    pub sent: Option<MessageKey>,
    /// Its subject.
    pub subject: String,
    /// Those it was sent to (lower case), Bcc too when its copy says them.
    to: HashSet<String>,
    /// The copy here says who was in Bcc, or that nobody was.
    bcc_said: bool,
}

impl AboutSent {
    /// Whether the message was sent to `address`: what the report says of any other is no news of it
    /// (a list's member, an address it was passed on to; or a report made up).
    pub fn went_to(&self, address: &str) -> bool {
        self.to.contains(&address.trim().to_lowercase())
    }

    /// Whether the message may have been sent to `address` in Bcc, all the same: the copy here says nothing of
    /// one.
    pub fn may_have_gone_to(&self, address: &str) -> bool {
        !self.bcc_said && !self.went_to(address)
    }
}

impl Session {
    /// The delivery report `key` is, read as it was shown; `None` for any other message.
    pub fn about_sent(&self, key: &MessageKey) -> Option<&AboutSent> {
        self.reported.iter().find(|(k, _)| k == key).map(|(_, a)| a)
    }

    /// `raw`, the message shown at `key`, read as a delivery report if it's one, and what it's
    /// about looked for.
    pub(super) fn look_for_reported(&mut self, key: &MessageKey, raw: &[u8]) {
        self.reported.retain(|(k, _)| k != key);
        let Some(report) = mime::delivery_report(raw).or_else(|| mime::read_receipt(raw)) else { return };
        let sent = report.ids.iter().find_map(|id| self.find_sent(&key.account, id));
        let (to, bcc_said) = sent.as_ref().map(|(m, _)| self.sent_to(m)).unwrap_or_default();
        let (sent, subject) = sent.unzip();
        if self.reported.len() >= REPORTS_MAX {
            self.reported.remove(0);
        }
        self.reported.push((key.clone(), AboutSent { report, sent, subject: subject.unwrap_or_default(), to, bcc_said }));
    }

    /// Those the sent message `key` went to, as its row and its copy say, and whether that's all of them: a JMAP
    /// account's copy keeps no Bcc, and one that isn't on this computer hasn't been read.
    fn sent_to(&self, key: &MessageKey) -> (HashSet<String>, bool) {
        let row = self.cache.get(&(key.account.clone(), key.folder.clone())).and_then(|st| st.messages.iter().find(|m| m.key == *key));
        let mut to: HashSet<String> = row.iter().flat_map(|m| m.to.iter().chain(&m.cc)).map(|a| a.email.trim().to_lowercase()).collect();
        let mut bcc_said = false;
        if let Some(raw) = self.kept_or_held(key) {
            // Its header alone, whatever its files weigh.
            let end = raw.windows(4).position(|w| w == b"\r\n\r\n").map_or(raw.len(), |at| at.saturating_add(4));
            if let Some(p) = raw.get(..end).and_then(mime::parse) {
                bcc_said = !p.bcc.is_empty() || !self.account(&key.account).is_some_and(|a| a.config.jmap.is_some());
                to.extend(p.to.iter().chain(&p.cc).chain(&p.bcc).map(|a| a.email.trim().to_lowercase()));
            }
        }
        to.remove("");
        (to, bcc_said)
    }

    /// The message sent from `account` under the `Message-ID` `mid`, and its subject: in Sent, or
    /// in another of its folders read so far (the one chosen for its copy) when it's from one of
    /// the user's addresses. What came in, or was thrown away, was never sent from here, whoever it
    /// says it's from.
    fn find_sent(&mut self, account: &str, mid: &str) -> Option<(MessageKey, String)> {
        let wanted = norm_id(mid);
        if wanted.is_empty() {
            return None;
        }
        let found = |m: &Summary| (m.key.clone(), m.subject.clone());
        if let Some(sent) = self.account(account)?.folder(FolderRole::Sent).map(|f| f.path.clone())
            && let Some(m) = self.folder_state(account, &sent).messages.iter().find(|m| m.message_id == wanted)
        {
            return Some(found(m));
        }
        let me = self.me(account);
        let mine = |m: &Summary| me.iter().any(|a| a.eq_ignore_ascii_case(&m.from.email));
        let could: Vec<String> = self.account(account)?.folders.iter().filter(|f| f.role == FolderRole::Other).map(|f| f.path.clone()).collect();
        self.cache
            .iter()
            .filter(|((a, f), _)| a == account && could.contains(f))
            .find_map(|(_, st)| st.messages.iter().find(|m| m.message_id == wanted && mine(m)).map(|m| found(m)))
    }
}
