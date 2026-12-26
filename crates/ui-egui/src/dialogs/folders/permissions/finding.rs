// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Dialogs: sharing on a server that takes people one by one (CalDAV, Microsoft 365) — the
//! people and groups its search finds, on one that shares with its own alone; the few levels it
//! gives; a public link it made; and the notice's words, which say how the share reaches them.

use quatrelle_engine::model::job::{ShareReply, Who};
use quatrelle_engine::{AlsoShared, PermissionsView};

use super::*;

/// The most of a name shown, so that what comes after it stays in the window (characters).
const NAME_SHOWN: usize = 48;

/// Someone of a CalDAV server: their name, what the server calls them, always, and their address.
/// The name is what they chose, and on some servers the address too: only what the server calls
/// them can't be another's.
pub(crate) fn principal_text(w: &Who) -> String {
    let id = w.server_id().unwrap_or_default();
    let name = match w {
        Who::Principal { name, .. } => name.trim(),
        _ => w.shown(),
    };
    let mut one = match name.char_indices().nth(NAME_SHOWN) {
        _ if name.is_empty() => id.to_string(),
        Some((cut, _)) => format!("{}… [{id}]", name.get(..cut).unwrap_or_default()),
        None => format!("{name} [{id}]"),
    };
    if let Some(address) = w.address().filter(|a| !a.eq_ignore_ascii_case(id)) {
        one.push_str(&format!(" <{address}>"));
    }
    if matches!(w, Who::Principal { group: true, .. }) { tf!("{name} (group)", name = one) } else { one }
}

/// How someone listed answered, in words; nothing for one who has it.
pub(super) fn reply_text(read: &PermissionSet, who: &Who) -> Option<&'static str> {
    read.terms.as_ref()?.replies.get(&who.key()).map(|r| match r {
        ShareReply::Waiting => tl!("hasn't accepted yet"),
        ShareReply::Declined => tl!("declined"),
        ShareReply::Invalid => tl!("the server doesn't know them"),
    })
}

/// Said when a public link reads the folder, whoever it's shared with.
pub(super) fn public_line(ui: &mut Ui, t: &Tokens, read: &PermissionSet) {
    if read.is_public() {
        let said =
            tl!("There's a public link to this one: anyone who has it can read everything in it. It's made and removed on the server's own page.");
        ui.add(egui::Label::new(RichText::new(said).color(t.warn)).wrap());
    }
}

/// Said when more than what's named is shared: a collection of appointments and tasks goes whole.
pub(super) fn also_text(s: &Session, account: &str, folder: &PermissionFolder) -> Option<String> {
    s.also_shared(account, folder).map(|also| match also {
        AlsoShared::Appointments(calendar) => {
            tf!("This list is also the calendar “{calendar}”: its appointments are shared with the same people.", calendar = calendar)
        }
        AlsoShared::Tasks(list) => {
            tf!("This calendar also holds the task list “{list}”: its tasks are shared with the same people.", list = list)
        }
    })
}

pub(super) fn also_line(ui: &mut Ui, t: &Tokens, also: Option<&String>) {
    if let Some(also) = also {
        ui.add(egui::Label::new(RichText::new(also).color(t.warn)).wrap());
    }
}

/// The level of an entry, among those its server gives; whether it changed.
pub(super) fn level_picker(ui: &mut Ui, p: &mut Permission, read: &PermissionSet) -> bool {
    let (levels, now) = (read.levels_for(&p.who), p.level(read.calendar));
    let mut level = now;
    ui.horizontal(|ui| {
        let label = ui.label(tl!("Level"));
        let combo = egui::ComboBox::from_id_salt("permission-level").width(320.0).selected_text(tl!(level.label())).show_ui(ui, |ui| {
            for &l in levels {
                ui.selectable_value(&mut level, l, tl!(l.label()));
            }
        });
        combo.response.labelled_by(label.id);
    });
    match level.rights().filter(|_| level != now) {
        Some(rights) => {
            (p.rights, p.unreadable, p.said) = (rights, false, None);
            true
        }
        None => false,
    }
}

/// Part of a name typed, looked for on the server, and the people and groups found; the one
/// clicked.
pub(super) fn search(ui: &mut Ui, t: &Tokens, text: &mut String, v: &PermissionsView, picked: Option<&Who>, acts: &mut Vec<Action>) -> Option<Who> {
    ui.horizontal(|ui| {
        let r = ui.add(egui::TextEdit::singleline(text).hint_text(tl!("A name on the server")).desired_width(320.0));
        let entered = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let ready = !text.trim().is_empty() && !v.finding;
        if (ui.add_enabled(ready, egui::Button::new(tl!("Find"))).clicked() || entered) && ready {
            acts.push(Action::Run("folder.findPeople", json!({"text": text.trim()})));
        }
        if v.finding {
            ui.spinner();
        }
    });
    let found = v.found.as_ref().filter(|_| !v.finding)?;
    if found.people.is_empty() {
        ui.label(RichText::new(tl!("The server finds nobody by that name.")).color(t.dim));
    }
    let mut chosen = None;
    egui::ScrollArea::vertical().id_salt("sharees-found").max_height(140.0).auto_shrink([false, true]).show(ui, |ui| {
        for w in &found.people {
            if ui.selectable_label(picked.is_some_and(|p| p.key() == w.key()), principal_text(w)).clicked() {
                chosen = Some(w.clone());
            }
        }
    });
    if found.more {
        ui.label(RichText::new(tl!("The server found more people: type more of the name.")).color(t.dim).small());
    }
    chosen
}

/// The subject and words of a share's notice on a CalDAV or CardDAV server: it comes by itself
/// where the server knows its people, or waits for their answer.
pub(super) fn notice(calendar: bool, what: &str, level: &str, me: &str, by_itself: bool) -> (String, String) {
    let subject =
        if calendar { tf!("Calendar shared with you: {calendar}", calendar = what) } else { tf!("Contacts shared with you: {book}", book = what) };
    let body = if by_itself {
        tf!(
            "Hello,\n\nI've shared \"{what}\" with you ({level}). It shows up beside your own the next time your program synchronises.\n\n{name}\n",
            what = what,
            level = level,
            name = me
        )
    } else {
        tf!(
            "Hello,\n\nI've shared \"{what}\" with you ({level}). Your calendar program, or the server's own page, asks you to accept it first.\n\n{name}\n",
            what = what,
            level = level,
            name = me
        )
    };
    (subject, body)
}
