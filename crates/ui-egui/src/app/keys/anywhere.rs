// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The keys that open something from any module, as classic Outlook's: a new item's form
//! (Ctrl+Shift+A, Q, C, L, K), a folder picked by its name (Ctrl+Y), the Inbox and the Outbox, the
//! advanced search, Flag for Follow Up's dates, a person looked for (F11). Each is a command's key:
//! the window asks what the command would need, then runs it.

use crate::app::chrome::SearchDrop;
use crate::*;

/// The advanced search was opened by its key: its first field takes the keyboard.
pub(crate) fn advanced_search_asked() -> egui::Id {
    egui::Id::unique("search-advanced-by-key")
}

/// Search people, on the ribbon: where F11 goes while it's drawn.
#[derive(Clone, Copy, Default)]
struct PeopleBox {
    /// The last pass it was drawn in, within reach.
    pass: u64,
    asked: bool,
}

fn people_box_id() -> egui::Id {
    egui::Id::unique("search-people-box")
}

/// Search people was drawn as `r`: it takes the keyboard when F11 asked for it.
pub(crate) fn people_box_drawn(ui: &Ui, r: &egui::Response) {
    // Drawn out of sight too, to be measured, while its group is folded; or scrolled away.
    if !ui.is_visible() || !ui.clip_rect().intersects(r.rect) {
        return;
    }
    let pass = ui.ctx().cumulative_pass_nr();
    let asked = ui.ctx().data_mut(|d| {
        let b = d.get_temp_mut_or_default::<PeopleBox>(people_box_id());
        b.pass = pass;
        std::mem::take(&mut b.asked)
    });
    if asked {
        r.request_focus();
    }
}

/// Whether the key's command opens something from any module: it does while a message is written
/// in the reading pane too, whose text has no use for it (it has one for Ctrl+Shift+L, a bulleted
/// list: `group.create` isn't among them).
pub(super) fn from_anywhere(id: &str) -> bool {
    matches!(
        id,
        "event.create"
            | "event.createMeeting"
            | "contact.create"
            | "contact.list"
            | "task.create"
            | "folder.inbox"
            | "folder.outbox"
            | "search.advanced"
            | "view.nextPane"
            | "view.previousPane"
            | "view.keyTips"
    )
}

impl MailApp {
    /// What `id`'s key does in the window when it was given no params: a form, a list to pick
    /// from. False for a command its key just runs.
    pub(super) fn opens_by_key(&mut self, ctx: &egui::Context, id: &str) -> bool {
        let no_account = self.session.accounts.is_empty();
        match id {
            "view.nextPane" => self.go_to_pane(ctx, false),
            "view.previousPane" => self.go_to_pane(ctx, true),
            // The window's own keys see to it before the shortcuts (`key_tips.rs`); by a key of
            // the user's own, from here.
            "view.keyTips" => key_tips::ask(ctx),
            // Everything else here needs a mailbox.
            "folder.open"
            | "folder.inbox"
            | "folder.outbox"
            | "event.create"
            | "event.createMeeting"
            | "contact.create"
            | "group.create"
            | "task.create"
            | "search.advanced"
            | "contact.list"
            | "mail.flagCustom"
                if no_account => {}
            "folder.open" => self.ui.dialog = Some(Dialog::go_to_folder(&self.session)),
            "folder.outbox" => {
                self.run("view.mail", json!({}));
                self.run("folder.outbox", json!({}));
            }
            "event.create" => {
                let pick = self.ui.cal_pick.as_ref().filter(|_| self.session.module == Module::Calendar);
                let new = calendar::new_event(&self.session, pick);
                self.act(new);
            }
            "event.createMeeting" => {
                let pick = self.ui.cal_pick.as_ref().filter(|_| self.session.module == Module::Calendar);
                let new = calendar::meeting_asked(&self.session, pick);
                self.act(new);
            }
            "contact.create" => self.ui.dialog = Some(Dialog::new_contact()),
            // Of the contacts picked, where they're on screen.
            "group.create" if self.session.module == Module::People => {
                let new = crate::people::picking::new_group(&self.session, &self.ui);
                self.act(new);
            }
            "group.create" => self.ui.dialog = Some(Dialog::new_group(&self.session, &[])),
            // A task's form is beside the list of tasks.
            "task.create" => {
                self.run("view.tasks", json!({}));
                self.ui.tasks.new_task();
            }
            "mail.flagCustom" => {
                if self.session.first_selected().is_some() {
                    self.act(Action::Dialog(Dialog::FollowUp(Box::new(dialogs::FollowUpForm::of(&self.session, true, None)))));
                } else {
                    self.session.notice(tl!("Select a message first.").to_string(), false);
                }
            }
            "search.advanced" => {
                self.run("view.mail", json!({}));
                let form = quatrelle_engine::model::search::Advanced::from_query(&self.ui.search_text);
                self.ui.search_drop = SearchDrop::Advanced(form);
                ctx.data_mut(|d| d.insert_temp(advanced_search_asked(), true));
            }
            "contact.list" => self.look_for_a_person(ctx),
            _ => return false,
        }
        true
    }

    /// F11: People's own search there, Search people on the ribbon where it's drawn, else the
    /// address book.
    fn look_for_a_person(&mut self, ctx: &egui::Context) {
        if self.session.module == Module::People {
            self.ui.focus_search = true;
            return;
        }
        let pass = ctx.cumulative_pass_nr();
        let drawn = ctx.data_mut(|d| {
            let b = d.get_temp_mut_or_default::<PeopleBox>(people_box_id());
            b.asked = b.pass > 0 && b.pass.saturating_add(2) > pass;
            b.asked
        });
        if !drawn {
            self.ui.dialog = Some(Dialog::AddressBook(Box::new(dialogs::AddressSearch::new())));
        }
    }
}
