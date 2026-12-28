// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Messages saved as files: as emails (`.eml`), written at once, or as Outlook message files
//! (`.msg`), made off the window's thread and said once they're there.

use crate::*;

/// Most saves whose fate is kept for the agents that wait for it.
const MOST_KEPT: usize = 20;

impl MailApp {
    /// The message read, as a file of the type the system's window says.
    pub(crate) fn save_message(&mut self) {
        let ask = FileAsk::SaveMessage(format!("{}.eml", self.message_file_name()));
        if let Some(path) = self.file_answer_one(ask, Action::SaveMessage) {
            match self.session.run("message.saveAs", &json!({"path": path.to_string_lossy()})) {
                Ok(v) if is_pending(&v) => {}
                Ok(_) => self.session.notice(tf!("Saved {path}", path = path.display()), false),
                Err(e) => self.session.notice(e.to_string(), true),
            }
        }
    }

    /// Messages (those selected, else the open one) as files: one where the user says, of the type
    /// they say; several in a folder chosen, each under its subject, as `.msg` files or `.eml`
    /// ones; in the browser, each downloaded as an `.eml`.
    pub(crate) fn save_messages(&mut self, keys: Vec<MessageKey>, msg: bool) {
        let ids: Vec<String> = keys.iter().map(MessageKey::to_id).collect();
        let saved = if self.services.downloads() {
            let mut n = 0usize;
            for k in &keys {
                if let Some(raw) = self.session.source_of(k) {
                    self.services.download(&self.session.message_file(k, "eml"), &raw);
                    n += 1;
                }
            }
            Ok(json!({"saved": vec![Value::Null; n], "missing": keys.len() - n}))
        } else if let [k] = keys.as_slice() {
            let ask = FileAsk::SaveMessage(self.session.message_file(k, "eml"));
            let Some(path) = self.file_answer_one(ask, Action::SaveMessages(keys.clone(), msg)) else { return };
            self.session.run("messages.saveAs", &json!({"keys": ids, "path": path.to_string_lossy()})).inspect(|v| {
                if !is_pending(v) {
                    self.session.notice(tf!("Saved {path}", path = path.display()), false);
                }
            })
        } else {
            if keys.is_empty() {
                return;
            }
            let Some(dir) = self.file_answer_one(FileAsk::Folder, Action::SaveMessages(keys.clone(), msg)) else { return };
            let format = if msg { "msg" } else { "eml" };
            self.session.run("messages.saveAs", &json!({"keys": ids, "dir": dir.to_string_lossy(), "format": format})).inspect(|v| {
                if !is_pending(v) {
                    let n = v.get("saved").and_then(Value::as_array).map_or(0, Vec::len);
                    self.session.notice(tf!("Saved {n} messages in {folder}", n = n, folder = dir.display()), false);
                }
            })
        };
        match saved {
            // Said with the rest, once it's over.
            Ok(v) if is_pending(&v) => {}
            Ok(v) => self.not_here(v.get("missing").and_then(Value::as_u64).unwrap_or(0)),
            Err(e) => self.session.notice(e.to_string(), true),
        }
    }

    fn not_here(&mut self, missing: u64) {
        if missing > 0 {
            self.session.notice(tf!("{n} not saved: not on this computer yet", n = missing), true);
        }
    }

    /// The `.msg` files asked for that are there, or aren't, said once each save is over; kept for
    /// the agent that asked.
    pub(crate) fn msgs_saved(&mut self) {
        for save in std::mem::take(&mut self.session.msgs.done) {
            match save.saved.as_slice() {
                [path] if !save.folder => self.session.notice(tf!("Saved {path}", path = path), false),
                [] => {}
                all => self.session.notice(tf!("Saved {n} messages in {folder}", n = all.len(), folder = save.to), false),
            }
            self.not_here(u64::try_from(save.missing).unwrap_or(u64::MAX));
            match save.failed.as_slice() {
                [] => {}
                [why] => self.session.notice(crate::i18n::error(why), true),
                all => {
                    let why = all.first().map(|e| crate::i18n::error(e)).unwrap_or_default();
                    self.session.notice(tf!("{n} messages weren't saved: {error}", n = all.len(), error = why), true);
                }
            }
            let kept = &mut self.ui.files.msgs;
            kept.push((save.ask, save.answer()));
            kept.drain(..kept.len().saturating_sub(MOST_KEPT));
        }
    }

    /// What came of the save `ask`, for the agent that asked: none while it's going.
    pub(crate) fn msg_answer(&mut self, ask: u64) -> Option<Result<Value, String>> {
        if let Some(at) = self.ui.files.msgs.iter().position(|(n, _)| *n == ask) {
            return Some(self.ui.files.msgs.remove(at).1);
        }
        (!self.session.msgs.pending.iter().any(|m| m.ask == ask)).then(|| Err("the message wasn't saved".into()))
    }

    /// As Quatrelle closes: whether `.msg` files are still being written. The app waits a moment
    /// at most; what isn't there by then is told at the next start.
    pub(crate) fn msgs_closing(&mut self) -> bool {
        if self.session.msgs.pending.is_empty() {
            return false;
        }
        self.flush_jobs();
        self.pump();
        !self.session.msgs.pending.is_empty()
    }
}

/// Whether a command's answer says that the files come later.
fn is_pending(v: &Value) -> bool {
    v.get("pending").and_then(Value::as_bool) == Some(true)
}
