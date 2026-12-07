// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! EWS: another mailbox whose root the account may not see (no "folder visible" right on it),
//! its Inbox alone shared, say. Exchange and grommunio refuse its root, and so the whole tree,
//! while each folder shared answers when asked for by its name in that mailbox: those are opened
//! one at a time, as Outlook opens another user's folder.

use super::*;

/// The id given to the folder named for such a mailbox: it stands for a root the server won't
/// show, is never read, and can't be taken for a server's id (those are base64).
const UNSEEN_ROOT: &str = "quatrelle:unseen-root:";

impl Client {
    /// The special folders of `sm` the account may read, asked for one at a time (one refused
    /// doesn't fail the others), each with the folders under it it may read, under a folder
    /// named `top` that isn't read. `None` when none answers: the mailbox stays refused.
    pub(super) fn special_folders_only(&self, sm: &SharedMailbox, top: &str) -> Option<Vec<Mailbox>> {
        let top_id = format!("{UNSEEN_ROOT}{}", sm.address.to_ascii_lowercase());
        let mut out = vec![Mailbox { id: top_id.clone(), name: top.to_string(), parent: None, role: FolderRole::Other, total: 0, unread: 0 }];
        let mut unreadable = HashSet::from([top_id.clone()]);
        let mut roles: Vec<(String, FolderRole)> = vec![(top_id.clone(), FolderRole::Other)];
        for (name, role) in SPECIAL {
            let named = distinguished(name, Some(&sm.address));
            let asked = self.call(&format!(
                "<m:GetFolder><m:FolderShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>\
                 <t:FieldURI FieldURI=\"folder:DisplayName\"/><t:FieldURI FieldURI=\"folder:TotalCount\"/>\
                 <t:FieldURI FieldURI=\"folder:UnreadCount\"/>{RIGHTS}</t:AdditionalProperties></m:FolderShape>\
                 <m:FolderIds>{named}</m:FolderIds></m:GetFolder>"
            ));
            let Ok(doc) = asked else { continue };
            let Some(m) = messages(&doc).first().copied().filter(|m| m.attr("ResponseClass") != Some("Error")) else { continue };
            let Some(f) = m.child("Folders").and_then(|l| l.kids.first()) else { continue };
            let Some(id) = f.child("FolderId").and_then(|i| i.attr("Id")).map(str::to_string) else { continue };
            // One it may not read is passed over; one listed already (under another) keeps its role.
            if !readable(f) {
                continue;
            }
            roles.push((id.clone(), role));
            if out.iter().any(|o| o.id == id) {
                continue;
            }
            let count = |k: &str| f.text_of(k).and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(0);
            let shown: String = f.text_of("DisplayName").map(str::trim).filter(|n| !n.is_empty()).unwrap_or(name).chars().take(255).collect();
            let folder = Mailbox {
                id: id.clone(),
                name: shown.clone(),
                parent: Some(top_id.clone()),
                role: FolderRole::Other,
                total: count("TotalCount"),
                unread: count("UnreadCount"),
            };
            // The folders under it, as far as the account may read them; refused, it alone.
            match self.mail_tree(&named, &id, &shown, &[], Some(&mut unreadable)) {
                Ok(tree) => {
                    out.push(folder);
                    out.extend(tree.into_iter().skip(1).filter(|t| t.id != id));
                }
                Err(_) => out.push(folder),
            }
        }
        if out.len() <= 1 {
            return None;
        }
        // Each once, the first kept (a special folder under another came with it).
        let mut seen = HashSet::new();
        out.retain(|m| seen.insert(m.id.clone()));
        let steps = without_unreadable(&mut out, &unreadable);
        self.shared_unread.borrow_mut().extend(steps);
        let mut kept = self.shared_roles.borrow_mut();
        for (id, role) in roles {
            kept.insert(id, (sm.address.clone(), role));
        }
        for m in &out {
            kept.entry(m.id.clone()).or_insert_with(|| (sm.address.clone(), FolderRole::Other));
        }
        Some(out)
    }
}
