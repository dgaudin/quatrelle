// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A link's rights: who may change the file, downloads, its last day, a password, a note. Asked
//! before links are made when the server requires a password for them, or offers one; on their
//! own ([`draw_rights`]) for a link already made.
//!
//! The password typed or drawn stays in the form, in memory: never in a log ([`RightsForm`]'s
//! `Debug` hides it), a draft or a file.

use super::*;

/// A link's rights and password: before links are made (`link` none), or for the link `link`
/// of the message being written.
#[derive(Clone, Default)]
pub struct RightsForm {
    pub link: Option<u64>,
    /// Those who have the link may change the file; offered when the user can (`can_edit`).
    pub edit: bool,
    pub can_edit: bool,
    pub download: bool,
    /// The link's last day (`YYYY-MM-DD`), empty for none; at most `max_expires`, required with
    /// `must_expire`.
    pub expires: String,
    pub max_expires: Option<String>,
    pub must_expire: bool,
    pub note: String,
    /// Protected by `password` (kept as it is when empty, for a link made); required with
    /// `must_protect`.
    pub protect: bool,
    pub must_protect: bool,
    pub password: quatrelle_engine::model::Secret,
    pub error: Option<String>,
    /// Today, the day the date's month opens on.
    pub today: i64,
}

impl std::fmt::Debug for RightsForm {
    // The password never goes into a log or a test's message.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RightsForm")
            .field("link", &self.link)
            .field("edit", &self.edit)
            .field("download", &self.download)
            .field("expires", &self.expires)
            .field("protect", &self.protect)
            .field("password", &if self.password.0.is_empty() { "" } else { "(hidden)" })
            .finish_non_exhaustive()
    }
}

impl RightsForm {
    /// The rights of links about to be made on `account`'s Nextcloud: its defaults, its rules,
    /// and a password drawn when it requires or offers one (empty when the system gave no
    /// randomness: the user types one).
    pub(crate) fn for_new(s: &Session, account: &str, can_edit: bool) -> RightsForm {
        let policy = s.cloud_policy(account).cloned().unwrap_or_default();
        let defaults = s.cloud_default_rights(account);
        let today = dates::today(&s.clock);
        let max_expires = policy.expire_days.filter(|_| policy.expire_enforced).map(|d| dates::day_string(today.saturating_add(i64::from(d))));
        let protect = policy.password_enforced || policy.password_asked;
        RightsForm {
            link: None,
            edit: false,
            can_edit,
            download: !defaults.no_download,
            expires: defaults.expires.unwrap_or_default(),
            max_expires,
            must_expire: policy.expire_enforced,
            note: String::new(),
            protect,
            must_protect: policy.password_enforced,
            password: if protect {
                quatrelle_engine::new_link_password().map(quatrelle_engine::model::Secret::from).unwrap_or_default()
            } else {
                quatrelle_engine::model::Secret::field()
            },
            error: None,
            today,
        }
    }

    /// The rights of the message's link `l` as the server keeps them, within its server's rules;
    /// its password kept unless one is typed. None for a link not made yet.
    pub(crate) fn for_link(s: &Session, l: &quatrelle_engine::LinkAttachment) -> Option<RightsForm> {
        let shared = l.shared.as_ref()?;
        let mut f = RightsForm::for_new(s, &l.account, l.writable);
        let r = &shared.rights;
        f.link = Some(l.local);
        f.edit = r.edit && l.writable;
        f.download = !r.no_download;
        f.expires = r.expires.clone().unwrap_or_default();
        f.note = r.note.chars().take(MAX_LINK_NOTE).collect();
        f.protect = shared.protected || f.must_protect;
        // A password set stays unless one is typed; one drawn is offered for a link without.
        if shared.protected {
            f.password.0.clear();
        }
        Some(f)
    }

    /// What keeps OK from going, in words.
    pub(super) fn problem(&self) -> Option<String> {
        let day = self.expires.trim();
        if day.is_empty() {
            if self.must_expire {
                return Some(tl!("This Nextcloud server requires links to end: give a day").to_string());
            }
        } else {
            let Some(d) = pickers::day_of(day) else { return Some(tl!("The end is a day, YYYY-MM-DD").to_string()) };
            if let Some(max) = self.max_expires.as_deref().filter(|m| pickers::text_of(d).as_str() > *m) {
                return Some(tf!("This server ends links on {date} at the latest", date = max));
            }
        }
        // A link made keeps its password when none is typed.
        if self.protect && self.password.0.is_empty() && self.link.is_none() {
            return Some(tl!("Type a password, or let the link go without one").to_string());
        }
        None
    }

    /// The rights as the commands take them.
    pub(super) fn rights(&self) -> Value {
        let expires = pickers::day_of(&self.expires).map(pickers::text_of);
        let note: String = self.note.chars().take(MAX_LINK_NOTE).collect();
        json!({"edit": self.edit && self.can_edit, "download": self.download, "expires": expires, "note": note})
    }
}

/// A link's rights: who may change the file, downloads, its last day, a password, a note.
pub(super) fn rights_fields(ui: &mut Ui, f: &mut RightsForm, t: &Tokens) {
    egui::Grid::new("link-rights").num_columns(2).spacing(vec2(12.0, 8.0)).show(ui, |ui| {
        ui.label(tl!("Access"));
        ui.horizontal(|ui| {
            ui.radio_value(&mut f.edit, false, tl!("Read only"));
            let r = ui.add_enabled_ui(f.can_edit, |ui| ui.radio_value(&mut f.edit, true, tl!("Can edit"))).response;
            if !f.can_edit {
                f.edit = false;
                let _ = r.on_disabled_hover_text(tl!("You can't change this file yourself"));
            }
        });
        ui.end_row();
        ui.label(tl!("Download"));
        ui.checkbox(&mut f.download, tl!("Allowed"));
        ui.end_row();
        ui.label(tl!("Ends on"));
        ui.horizontal(|ui| {
            pickers::date(ui, t, "link-ends", &mut f.expires, f.today);
            if let Some(max) = &f.max_expires {
                ui.label(RichText::new(tf!("at the latest {date}", date = max)).color(t.dim).small());
            }
        });
        ui.end_row();
        ui.label(tl!("Password"));
        ui.vertical(|ui| {
            ui.add_enabled_ui(!f.must_protect, |ui| ui.checkbox(&mut f.protect, tl!("Protect with a password")));
            if f.must_protect {
                f.protect = true;
            }
            if f.protect {
                ui.horizontal(|ui| {
                    let hint = if f.link.is_some() { tl!("Unchanged") } else { "" };
                    ui.add(egui::TextEdit::singleline(&mut *f.password.0).desired_width(220.0).char_limit(256).hint_text(hint));
                    if ui.add_enabled(!f.password.0.is_empty(), egui::Button::new(tl!("Copy"))).clicked() {
                        ui.ctx().copy_text(f.password.0.to_string());
                    }
                });
                ui.label(RichText::new(tl!("Send it to them apart from the message.")).color(t.dim).small());
            }
        });
        ui.end_row();
        ui.label(tl!("Note"));
        let note = ui.add(
            egui::TextEdit::multiline(&mut f.note)
                .desired_rows(2)
                .desired_width(320.0)
                .char_limit(MAX_LINK_NOTE)
                .hint_text(tl!("For those who open the link")),
        );
        lines(ui, note.id);
        ui.end_row();
    });
    if let Some(p) = f.problem() {
        ui.add_space(4.0);
        ui.label(RichText::new(p).color(t.dim).small());
    }
}

/// A link's rights on their own, for a link of the message (from its piece): OK changes them on
/// the server, the window kept with the server's refusal.
pub(in crate::dialogs::writing) fn draw_rights(ui: &mut Ui, f: &mut RightsForm, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(560.0);
    title(ui, t, "Link Rights");
    rights_fields(ui, f, t);
    error_line(ui, t, f.error.as_deref());
    let (ok, cancel) = buttons(ui, t, "OK", f.problem().is_none() && f.link.is_some());
    if ok && let Some(link) = f.link {
        let mut p = f.rights();
        p["link"] = json!(link);
        // Taken off, set anew, or (none typed) kept as it is.
        if !f.protect {
            p["password"] = Value::Null;
        } else if !f.password.0.is_empty() {
            p["password"] = Value::String(f.password.0.to_string());
        }
        f.error = None;
        acts.push(Action::Submit("compose.linkRights", p));
    }
    !cancel
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rights are checked before OK: a day, the server's last one, a password before links
    /// are made; and the password never shows in `Debug`.
    #[test]
    fn the_rights_say_what_keeps_ok_from_going() {
        let mut r = RightsForm { download: true, ..RightsForm::default() };
        assert_eq!(r.problem(), None);
        r.expires = "soon".into();
        assert!(r.problem().is_some());
        r.expires = "2027-01-20".into();
        r.max_expires = Some("2027-01-10".into());
        assert!(r.problem().is_some(), "past the server's last day");
        r.expires = "2027-01-09".into();
        assert_eq!(r.problem(), None);
        r.protect = true;
        assert!(r.problem().is_some(), "a password to type");
        r.password = quatrelle_engine::model::Secret::from("Secret-Pw-42");
        assert_eq!(r.problem(), None);
        assert!(!format!("{r:?}").contains("Secret"), "hidden in Debug");
        assert_eq!(r.rights(), json!({"edit": false, "download": true, "expires": "2027-01-09", "note": ""}));
    }
}
