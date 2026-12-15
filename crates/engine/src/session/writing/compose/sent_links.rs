// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The links that went with a message: its recipients have them, so Quatrelle never takes one
//! off afterwards, whatever a copy of its draft left behind does (one a removal missed, or one
//! on another computer, reopened, discarded or its link removed). Kept in [`CLOUD_SENT`] from one
//! run to the next, the latest [`SENT_MAX`]; a damaged file is read as none and never saved over.

use quatrelle_model::job::cloud::LinkId;

use super::*;

/// The file of the links sent with a message ([`SentLink`]).
pub const CLOUD_SENT: &str = "cloud-sent-links.json";
/// The most links sent kept: past it, the oldest go.
const SENT_MAX: usize = 2000;
/// The largest [`CLOUD_SENT`] read.
const SENT_FILE_MAX: u64 = 4 << 20;

/// A link that went with a message: its account, and the link on the server.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SentLink {
    pub account: String,
    pub link: LinkId,
}

impl Session {
    /// The message `c` goes: the links it carries are noted as sent.
    pub(crate) fn cloud_note_sent(&mut self, c: &Compose) {
        let mut noted = false;
        for l in &c.links {
            if let Some(shared) = &l.shared
                && !self.cloud_was_sent(&l.account, &shared.at)
            {
                self.cloud.sent.push(SentLink { account: l.account.clone(), link: shared.at.clone() });
                noted = true;
            }
        }
        if noted {
            let over = self.cloud.sent.len().saturating_sub(SENT_MAX);
            self.cloud.sent.drain(..over);
            self.save_cloud_sent();
        }
    }

    /// Whether the link `link` of `account` went with a message.
    pub(super) fn cloud_was_sent(&self, account: &str, link: &LinkId) -> bool {
        self.cloud.sent.iter().any(|s| s.account == account && s.link.id == link.id && s.link.token == link.token)
    }

    /// Reads [`CLOUD_SENT`] as the session opens.
    pub(in crate::session) fn load_cloud_sent(&mut self) {
        let Some(store) = &self.store else { return };
        match store.load_doc_within::<Vec<SentLink>>(CLOUD_SENT, SENT_FILE_MAX) {
            Ok(mut list) => {
                let over = list.len().saturating_sub(SENT_MAX);
                list.drain(..over);
                self.cloud.sent = list;
            }
            Err(e) => {
                log::warn!("{CLOUD_SENT}: {e}");
                self.docs_unread.insert(CLOUD_SENT);
            }
        }
    }

    fn save_cloud_sent(&self) {
        if self.docs_unread.contains(CLOUD_SENT) {
            return;
        }
        let Some(store) = &self.store else { return };
        if let Err(e) = store.save_doc(CLOUD_SENT, &self.cloud.sent) {
            log::warn!("{CLOUD_SENT}: {e}");
        }
    }
}
