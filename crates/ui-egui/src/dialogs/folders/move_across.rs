// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! *Move to* across accounts: IMAP mail can go to the Archives account on this computer (archiving
//! it, whichever folder is picked: it lands in the folder it came from), and archived mail to a
//! folder of an IMAP account (put back on the server).

use super::*;

/// The folders of other accounts offered below the account's own, for a selection from `account`:
/// the Archives account's for IMAP mail, the IMAP accounts' for archived mail. Their words
/// matching `needle` only. A click picks one into `picked`, as the account's own folders are picked;
/// every row shown is pushed to `shown`. Returns true when one is double-clicked (moved at once).
pub(super) fn other_accounts(
    ui: &mut Ui,
    s: &Session,
    t: &Tokens,
    account: &str,
    needle: &str,
    picked: &mut Option<(String, String)>,
    shown: &mut Vec<(String, String)>,
) -> bool {
    let matches = |f: &Folder| quatrelle_engine::model::utf7::decode(&f.path).to_lowercase().contains(needle);
    let mut twice = false;
    let mut row = |ui: &mut Ui, label: egui::RichText, target: (String, String), hover: Option<String>| {
        shown.push(target.clone());
        let on = picked.as_ref().is_some_and(|p| *p == target);
        let r = ui.selectable_label(on, label);
        let r = if let Some(h) = hover { r.on_hover_text(h) } else { r };
        if r.clicked() {
            *picked = Some(target.clone());
        }
        twice |= r.double_clicked();
    };
    if s.is_imap(account) {
        let archives = s.archives_id().and_then(|id| s.account(&id));
        let name = archives.map_or("Archives", |a| a.config.name.as_str());
        let target = archives.map_or("archives", |a| a.config.id.as_str());
        let folders: Vec<&Folder> = archives.map(|a| a.folders.iter().filter(|f| f.selectable && matches(f)).collect()).unwrap_or_default();
        if needle.is_empty() || name.to_lowercase().contains(needle) || !folders.is_empty() {
            ui.add_space(6.0);
            row(ui, RichText::new(name).strong(), (target.to_string(), "-".to_string()), Some(tl!("Archive on this computer").to_string()));
            for f in folders {
                let indent = "    ".repeat(f.depth());
                row(ui, format!("{indent}{}", crate::i18n::folder(f)).into(), (target.to_string(), "-".to_string()), None);
            }
        }
    } else if s.archives_id().as_deref() == Some(account) {
        for other in s.accounts.iter().filter(|a| s.is_imap(&a.config.id)) {
            let folders: Vec<&Folder> = other.folders.iter().filter(|f| f.selectable && f.mailbox.is_none() && matches(f)).collect();
            if folders.is_empty() {
                continue;
            }
            ui.add_space(6.0);
            ui.label(RichText::new(&other.config.email).strong().color(t.dim));
            for f in folders {
                let indent = "    ".repeat(f.depth());
                row(ui, format!("{indent}{}", crate::i18n::folder(f)).into(), (other.config.id.clone(), f.path.clone()), None);
            }
        }
    }
    twice
}
