// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The named signatures, kept from their dialog, which closes only once they are; and one chosen
//! in the message being written, as one step its Undo takes back.

use quatrelle_engine::NamedSignature;

use super::*;

impl MailApp {
    /// Keep what the signatures' dialog holds, and close it; with `insert`, the one it shows goes
    /// into the message. Refused (a picture too large, the disk), the dialog stays, saying why.
    /// One it didn't change is left as it is by now: its pictures from the web may have come in.
    pub(crate) fn save_signatures(&mut self, insert: bool) {
        let Some(Dialog::Signature(f)) = self.ui.dialog.as_mut() else { return };
        let shown = f.entry().map(|e| e.name.clone());
        let blank = f.entry().is_none_or(|e| matches!(e.signature(), Ok(None)));
        let (mut list, mut uses) = match f.kept() {
            Ok(kept) => kept,
            Err(e) => return self.refused(&e.to_string()),
        };
        let known = f.opened_with();
        let now = self.session.signatures();
        for sig in &mut list {
            if let Some(was) = known.iter().find(|w| w.id == sig.id) {
                if let Some(kept) = now.iter().find(|n| n.id == sig.id).filter(|_| was.same_content(sig)) {
                    *sig = NamedSignature { name: sig.name.clone(), ..kept.clone() };
                }
                continue;
            }
            // Made here: an id of its own, in the accounts' choices too.
            let id = self.session.signature_id(&now);
            for (_, u) in &mut uses {
                for choice in [&mut u.new, &mut u.replies] {
                    if choice.as_ref() == Some(&sig.id) {
                        *choice = Some(id.clone());
                    }
                }
            }
            sig.id = id;
        }
        // One added meanwhile (by a command) stays.
        list.extend(now.iter().filter(|n| !known.iter().any(|k| k.id == n.id)).cloned());
        if let Err(e) = self.session.save_signatures(list, &uses) {
            return self.refused(&e.to_string());
        }
        self.ui.dialog = None;
        if insert && !blank {
            self.choose_signature(shown.as_deref());
        }
    }

    /// The signature `name` (`None`: none) in the message being written, in place of its own or
    /// at the cursor. Undo brings back the one there was, with its pictures.
    pub(crate) fn choose_signature(&mut self, name: Option<&str>) {
        let at = self.picture_at();
        let Some((text, styles)) = self.session.compose.as_ref().map(|c| (c.body.clone(), c.styles.clone())) else { return };
        match self.session.change_signature(name, at) {
            Ok((put, was)) => {
                let cursor = put.get("cursor").and_then(serde_json::Value::as_u64).and_then(|c| usize::try_from(c).ok()).unwrap_or(at);
                if let Some(ed) = self.ui.editor.as_mut() {
                    ed.remember_signature(text, styles, at, was);
                    ed.refocus = Some(cursor..cursor);
                }
            }
            Err(e) => self.refused(&e.to_string()),
        }
    }
}
