// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Where a sent message's copy goes when its sender chose: another folder of the account, or
//! none. By now the message has gone: whatever fails here is said, and nothing here sends it
//! again.

use quatrelle_model::job::{COPY_IN_SENT, COPY_STAYED};

use super::*;

/// The message `raw`, gone to `recipients`, as the user's own copy keeps it: whoever was in Bcc named, as in
/// Outlook's Sent Items, and that its delivery was to be reported (`receipt`), which its envelope alone said.
/// What went out, `raw`, never says either.
pub(super) fn own_copy(raw: &[u8], recipients: &[String], receipt: bool) -> Vec<u8> {
    let noted = if receipt { quatrelle_mime::note_delivery_receipt(raw) } else { raw.to_vec() };
    crate::exchange::delayed::with_bcc(&noted, recipients).unwrap_or(noted)
}

/// What's said when a sent copy couldn't be saved.
pub(super) fn no_copy(copy: &SentCopy, e: &NetError) -> String {
    match copy {
        SentCopy::Folder(_) => format!("sent, but no copy was saved in the folder chosen: {e}"),
        _ => format!("sent, but no copy was saved in Sent Items: {e}"),
    }
}

impl Worker {
    /// The server's id of the folder `options` chose for the copy, on Exchange and Microsoft 365.
    /// The account's second connection, which sends, keeps no numbering on Exchange, and has
    /// Microsoft 365's as it was when it started: it looks in what the main one kept since. (Not
    /// looked for there, no folder chosen ever took a copy: each was said to be gone.)
    pub(super) fn chosen_folder(&self, options: &SendOptions) -> Option<String> {
        let path = options.copy.folder()?;
        let kept = self.main.is_some().then(|| jmap::State::kept_mailbox(&self.store, &self.acc.id, path)).flatten();
        kept.or_else(|| self.jstate.mailbox(path).ok().map(str::to_string))
    }

    /// The copy the server filed itself (`elsewhere`: in Sent, the folder chosen being gone), put
    /// where the user chose: Exchange and JMAP were told as the message went; Microsoft 365 is told
    /// now. The folder it's in, when it isn't the usual one.
    pub(super) fn settle(&mut self, raw: &[u8], options: &SendOptions, elsewhere: bool) -> Option<String> {
        if options.copy.is_usual() {
            return None;
        }
        let chosen = options.copy.folder().map(str::to_string);
        if elsewhere {
            self.notice(COPY_IN_SENT);
            return None;
        }
        if self.files_itself() && !self.acc.is_api() {
            self.notice(COPY_STAYED);
            return None;
        }
        if self.acc.graph.is_none() {
            return chosen;
        }
        let settled = match &self.conn {
            Some(Conn::Graph(c)) => {
                crate::graph::settle_copy(c, raw, &options.copy, self.chosen_folder(options).as_deref())
            }
            _ => Err(NetError::Closed("not connected".into())),
        };
        match settled {
            Ok(true) => chosen,
            r => {
                log::info!("{}: a sent copy stays in Sent Items: {r:?}", self.acc.id);
                self.notice(COPY_STAYED);
                None
            }
        }
    }

    /// A sent message's copy put on the IMAP server: the folder it's in; `None`, none was wanted,
    /// or there's no Sent folder for it. A folder chosen that the server refuses (deleted
    /// meanwhile, read-only) gives way to Sent, which is said.
    pub(super) fn append_copy(
        &mut self,
        raw: &[u8],
        recipients: &[String],
        sent_folder: Option<String>,
        options: &SendOptions,
    ) -> Result<Option<String>> {
        let copy = &options.copy;
        if *copy == SentCopy::None {
            return Ok(None);
        }
        let raw = &own_copy(raw, recipients, options.delivery_receipt);
        let mut given = sent_folder;
        let mut refused = false;
        if let Some(chosen) = copy.folder() {
            if self.conn.is_none() {
                self.connect()?;
            }
            match self.client()?.append(chosen, "\\Seen", raw) {
                Ok(_) => return Ok(Some(chosen.to_string())),
                Err(NetError::No(m) | NetError::Bad(m)) => {
                    log::info!("{}: the folder chosen for a sent copy won't take it ({m}): Sent instead", self.acc.id);
                    (given, refused) = (None, true);
                }
                Err(e) => return Err(e),
            }
        }
        let Some(folder) = self.sent_folder(given)? else { return Ok(None) };
        if self.conn.is_none() {
            self.connect()?;
        }
        self.client()?.append(&folder, "\\Seen", raw)?;
        if refused {
            self.notice(COPY_IN_SENT);
        }
        Ok(Some(folder))
    }

    /// The folder of this computer a POP account's sent copy goes in; `None`: none is wanted.
    pub(super) fn local_copy_folder(&self, sent_folder: Option<String>, copy: &SentCopy) -> Option<String> {
        let usual = || self.folders.iter().find(|f| f.role == FolderRole::Sent).map_or_else(|| "Sent Items".into(), |f| f.path.clone());
        match copy {
            SentCopy::None => None,
            SentCopy::Usual => Some(sent_folder.unwrap_or_else(|| "Sent Items".into())),
            SentCopy::Folder(f) if self.folders.iter().any(|x| x.path == *f) => Some(f.clone()),
            SentCopy::Folder(_) => {
                self.notice(COPY_IN_SENT);
                Some(usual())
            }
        }
    }
}
