// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! What is dropped on the folder pane's rows: mail moved or copied there, from any account, and
//! what the drag says while it's over one.

use egui::Ui;
use quatrelle_engine::Session;
use serde_json::json;

use crate::Action;
use crate::list::DragKeys;

/// What was dropped on `resp`, if it is a `T`. egui's `dnd_release_payload::<T>()` takes the
/// payload before it tries the type, so asking for the wrong one loses the drop for the right
/// one: every drop in this pane asks through here.
pub(super) fn dropped<T: std::any::Any + Send + Sync>(resp: &egui::Response) -> Option<std::sync::Arc<T>> {
    if egui::DragAndDrop::has_payload_of_type::<T>(&resp.ctx) { resp.dnd_release_payload::<T>() } else { None }
}

/// Whether what is dragged is copied when dropped rather than moved: Ctrl held, Option on macOS.
pub(crate) fn copy_held(m: &egui::Modifiers) -> bool {
    if cfg!(target_os = "macos") { m.alt } else { m.ctrl }
}

/// Mail dropped on a folder: moved there or copied, whatever accounts it comes from; the messages
/// grabbed, never the one read nor those selected since ([`DragKeys::onto`]). Nothing when all of it is in that
/// folder already.
pub(super) fn drop_action(dragged: &DragKeys, account: &str, folder: &str, copy: bool) -> Option<Action> {
    if dragged.0.iter().all(|k| k.account == account && k.folder == folder) {
        return None;
    }
    Some(Action::Run(if copy { "mail.copy" } else { "mail.move" }, dragged.onto(json!({"account": account, "folder": folder}))))
}

/// Mail over the row `resp`, which takes it into `folder` of `account`: the drag says so while
/// it's there, and once dropped it goes.
pub(super) fn mail_on(ui: &Ui, resp: &egui::Response, s: &Session, account: &str, folder: &str, acts: &mut Vec<Action>) {
    if let Some(keys) = resp.dnd_hover_payload::<DragKeys>() {
        let name = s.account(account).map(|a| a.shown_name().to_string()).unwrap_or_default();
        let into = s.folder(account, folder).map(crate::i18n::folder);
        let pass = ui.ctx().cumulative_pass_nr();
        let again = s.made_again(keys.0.iter().map(|k| k.account.as_str()), account);
        ui.data_mut(|d| d.insert_temp(over_id(), (pass, into.map_or(name.clone(), |f| format!("{name} › {f}")), again)));
    }
    if let Some(p) = dropped::<DragKeys>(resp) {
        let copy = ui.input(|i| copy_held(&i.modifiers));
        acts.extend(drop_action(&p.still_in(s), account, folder, copy));
    }
}

fn over_id() -> egui::Id {
    egui::Id::unique("mail-over-folder")
}

/// What dragged mail would do if it were dropped now, naming the account and the folder it's
/// over, and what it loses there ([`made_again`]); `None` away from the folder pane.
pub(crate) fn drop_label(ctx: &egui::Context) -> Option<String> {
    let pass = ctx.cumulative_pass_nr();
    // The pane may be drawn before the list or after it: said in this pass or the one before.
    let (_, target, again) = ctx.data(|d| d.get_temp::<(u64, String, bool)>(over_id())).filter(|(at, ..)| pass.saturating_sub(*at) <= 1)?;
    let copy = ctx.input(|i| copy_held(&i.modifiers));
    let does = if copy { tf!("Copy to {folder}", folder = target) } else { tf!("Move to {folder}", folder = target) };
    Some(if again { format!("{does}\n{}", made_again()) } else { does })
}

/// What mail of another account loses in Microsoft 365, said before it goes
/// ([`Session::made_again`]).
pub(crate) fn made_again() -> &'static str {
    tl!("In Microsoft 365, messages from another account lose their conversation and most of their headers.")
}

#[cfg(test)]
mod tests {
    use quatrelle_engine::model::MessageKey;

    use super::*;

    fn key(account: &str, folder: &str, uid: u32) -> MessageKey {
        MessageKey { account: account.into(), folder: folder.into(), validity: 1, uid }
    }

    fn run(a: Option<Action>) -> Option<(&'static str, serde_json::Value)> {
        match a {
            Some(Action::Run(id, params)) => Some((id, params)),
            _ => None,
        }
    }

    #[test]
    fn a_drop_in_its_own_folder_does_nothing() {
        let own = DragKeys(vec![key("a1", "Work", 1), key("a1", "Work", 2)]);
        assert!(run(drop_action(&own, "a1", "Work", false)).is_none());
        assert!(run(drop_action(&own, "a1", "Work", true)).is_none());
        // The same name in another account is another folder.
        assert!(run(drop_action(&own, "a2", "Work", false)).is_some());
    }

    #[test]
    fn ctrl_drop_copies() {
        // The one dragged is named: the message read may be another.
        let one = DragKeys(vec![key("a1", "INBOX", 1)]);
        let into = json!({"account": "a2", "folder": "INBOX", "keys": [key("a1", "INBOX", 1).to_id()]});
        assert_eq!(run(drop_action(&one, "a2", "INBOX", true)), Some(("mail.copy", into.clone())));
        assert_eq!(run(drop_action(&one, "a2", "INBOX", false)), Some(("mail.move", into)));
        let held = |ctrl, alt| copy_held(&egui::Modifiers { ctrl, alt, ..Default::default() });
        assert_eq!((held(true, false), held(false, true)), if cfg!(target_os = "macos") { (false, true) } else { (true, false) });
    }

    /// Mail of several accounts, some of it there already: all of it goes there.
    #[test]
    fn a_mixed_selection_drops() {
        let mixed = DragKeys(vec![key("a1", "INBOX", 1), key("a2", "Work", 1), key("a3", "INBOX", 7)]);
        let keys: Vec<String> = mixed.0.iter().map(MessageKey::to_id).collect();
        assert_eq!(run(drop_action(&mixed, "a2", "Work", false)), Some(("mail.move", json!({"account": "a2", "folder": "Work", "keys": keys}))));
        assert!(run(drop_action(&DragKeys(Vec::new()), "a2", "Work", false)).is_none(), "all gone meanwhile");
    }
}
