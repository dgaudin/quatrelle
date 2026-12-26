// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The ribbon's sharing buttons, as each module has them: a folder's permissions on its
//! server, a calendar or contacts shared with someone. A button opens the window for the one
//! folder it can, or a menu of those it can; greyed, with why, where none can be.

use quatrelle_engine::PermissionsRefusal;
use quatrelle_engine::model::job::PermissionFolder;

use super::*;

/// A folder the ribbon offers: its account, the folder, and how a menu names it.
pub(super) struct Offered {
    pub account: String,
    pub folder: PermissionFolder,
    pub name: String,
}

/// `candidates` as the ribbon offers them: those whose permissions can be read now, and, when
/// none can, why the first one can't.
pub(super) fn offered(s: &Session, candidates: Vec<Offered>) -> (Vec<Offered>, Option<&'static str>) {
    let mut why = None;
    let mut ok = Vec::new();
    for c in candidates {
        match s.permissions_refused(&c.account, &c.folder) {
            None => ok.push(c),
            // One on this computer, or on a server that doesn't share, says less than one that
            // could be shared otherwise.
            Some(r) if why.is_none_or(|w| matches!(w, PermissionsRefusal::NoServer | PermissionsRefusal::NoSharing | PermissionsRefusal::Local)) => {
                why = Some(r)
            }
            Some(_) => {}
        }
    }
    let why = ok.is_empty().then(|| tl!(why.unwrap_or(PermissionsRefusal::NoServer).reason()));
    (ok, why)
}

/// A button opening the permissions (or, with `share`, the sharing) of one of `items`: at once
/// when there's one, else from a menu of them. Greyed with `why` when there's none. `small`: a
/// small button, for a stack.
#[allow(clippy::too_many_arguments)]
pub(super) fn button(
    ui: &mut Ui,
    t: &theme::Tokens,
    icon: Icon,
    label: &str,
    items: &[Offered],
    why: Option<&str>,
    share: bool,
    small: bool,
    acts: &mut Vec<Action>,
) {
    let enabled = !items.is_empty();
    let r = if small { widgets::small_button(ui, icon, label, t, enabled) } else { widgets::big_button(ui, icon, label, t, enabled) };
    let r = match why {
        Some(why) if !enabled => r.on_disabled_hover_text(why),
        _ => r,
    };
    match items {
        [one] => {
            if r.clicked() {
                crate::dialogs::open_permissions(&one.account, one.folder.clone(), &one.name, share, acts);
            }
        }
        several => {
            egui::Popup::menu(&r).show(|ui| {
                egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                    for o in several {
                        if ui.button(o.name.as_str()).clicked() {
                            crate::dialogs::open_permissions(&o.account, o.folder.clone(), &o.name, share, acts);
                            ui.close();
                        }
                    }
                });
            });
        }
    }
}
