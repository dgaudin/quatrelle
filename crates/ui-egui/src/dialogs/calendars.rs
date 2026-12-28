// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Add calendar › From Address Book (Outlook's Open Calendar): the address book above, and its
//! "Calendar ->" row, a contacts field taking several people. Open waits for the names still being
//! checked (`app/sending.rs`, `dialog_ok`), then opens each person's calendar: one that opened
//! leaves the field, one that couldn't stays, red, with why.
//!
//! And a calendar's menu in the side pane asks here for a new calendar's name, another name for
//! one, or whether to delete one ([`CalendarForm`]); a group's, for a group made, renamed,
//! deleted or made of the calendars shown ([`CalendarGroupForm`]). Beside this file: a calendar
//! sent by mail (`sending`), copied, and its properties (`copying`).

use quatrelle_engine::model::Addressee;

use super::names::{self, AddressSearch};
use super::people_field::{DIALOG_WINDOWS, PeopleFields, accepts_of, dialog_field};
use super::*;

mod account;
mod copying;
mod sending;
pub use account::OpenWith;
pub use copying::CopyCalendarForm;
pub(super) use copying::{draw_copy, draw_properties};
pub use sending::SendCalendarForm;
pub(super) use sending::draw_send;

/// The address book, and the people whose calendars to open (the field's text).
#[derive(Clone, Debug, Default)]
pub struct CalendarsForm {
    /// Whose calendars, contacts or tasks are opened.
    pub what: OpenWhat,
    /// The account they're opened with.
    pub with: OpenWith,
    pub search: AddressSearch,
    pub text: String,
    /// What the wait came to when it isn't about one entry (the directory not answering).
    pub error: Option<String>,
}

/// What of other people's the window opens: their calendars, contacts or tasks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OpenWhat {
    #[default]
    Calendar,
    Contacts,
    Tasks,
}

impl OpenWhat {
    /// Contacts or tasks: fewer accounts open them ([`Session::sharing_accounts`]).
    pub(crate) fn folders(self) -> bool {
        self != OpenWhat::Calendar
    }

    /// The command that opens one.
    pub fn command(self) -> &'static str {
        match self {
            OpenWhat::Calendar => "calendar.openShared",
            OpenWhat::Contacts => "contacts.openShared",
            OpenWhat::Tasks => "tasks.openShared",
        }
    }
}

pub(super) fn draw(ui: &mut Ui, f: &mut CalendarsForm, s: &Session, people: &mut PeopleFields, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(620.0);
    let (heading, intro, pick) = match f.what {
        OpenWhat::Calendar => (
            "Open a shared calendar",
            tl!("Whose calendar? It opens read-only beside yours, when they've shared it with you in Exchange."),
            "Calendar ->",
        ),
        OpenWhat::Contacts => (
            "Open shared contacts",
            tl!("Whose contacts? They open read-only among your address books, when they've shared them with you in Exchange."),
            "Contacts ->",
        ),
        OpenWhat::Tasks => (
            "Open shared tasks",
            tl!("Whose tasks? They open read-only under your account in My Tasks, when they've shared them with you in Exchange."),
            "Tasks ->",
        ),
    };
    title(ui, t, heading);
    ui.add(egui::Label::new(RichText::new(intro).color(t.dim)).wrap());
    ui.add_space(8.0);
    f.with.draw(ui, t, s, f.what.folders(), people.holding(DIALOG_WINDOWS));
    let mut add = names::search(ui, egui::Id::unique("add-calendar"), &mut f.search, t, acts);
    ui.add_space(8.0);
    let field = dialog_field(0, "calendar");
    let (account, directory) = (f.with.id(), s.own_directory(&f.with.account).is_some());
    let drawn = people.draw(ui, t, field, account.as_deref(), accepts_of(field.name), pick, "", &mut f.text, false, directory, true, acts);
    // The person picked in the book goes in, as Select Names' `To ->` does.
    add |= drawn.book;
    if add && let Some(a) = f.search.picked() {
        people.add(field, Addressee::from(a.clone()));
        // Found in an account's own book: it's the one to ask, unless the address says better.
        if let Some(from) = f.search.account().filter(|id| s.sharing_accounts(f.what.folders()).any(|a| a.config.id == *id)) {
            f.with.propose(from);
        }
    }
    people.choice_dialog(ui.ctx(), t, s, DIALOG_WINDOWS, &["calendar"], acts);
    if let Some(e) = &f.error {
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new(e.as_str()).color(t.danger).small()).wrap());
    }
    let held = people.holding(DIALOG_WINDOWS);
    if held {
        ui.add_space(4.0);
        ui.label(RichText::new(tl!("Checking names…")).color(t.faint).small());
    }
    let something = people.pieces(field).iter().any(|p| !p.is_red()) || !people.typing(field).trim().is_empty();
    let ready = something && !held;
    let (ok, cancel) = buttons(ui, t, "Open", ready);
    if ok {
        acts.push(Action::DialogOk);
    }
    !cancel
}

/// What's asked of a calendar from its menu in the side pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CalendarAsk {
    /// A new calendar in the account.
    New,
    /// This calendar's new name.
    Rename { calendar: String },
    /// Whether to delete this calendar.
    Delete { calendar: String },
}

/// A calendar made, renamed or deleted: the account, what's asked, the name typed (the
/// calendar's own when it's deleted) and what the server or the engine said against it.
#[derive(Clone, Debug)]
pub struct CalendarForm {
    pub account: String,
    pub ask: CalendarAsk,
    pub name: String,
    pub error: Option<String>,
}

impl CalendarForm {
    /// A question to answer before going on (read as an alert).
    pub fn deleting(&self) -> bool {
        matches!(self.ask, CalendarAsk::Delete { .. })
    }
}

impl Dialog {
    pub fn new_calendar(account: &str) -> Dialog {
        Dialog::CalendarChange(Box::new(CalendarForm { account: account.to_string(), ask: CalendarAsk::New, name: String::new(), error: None }))
    }

    /// Rename `c`, its name as the server gave it made plain to start from.
    pub fn rename_calendar(account: &str, c: &quatrelle_engine::model::pim::CalendarInfo) -> Dialog {
        let mut name = quatrelle_engine::model::pim::plain_name(&c.name);
        if let Some((cut, _)) = name.char_indices().nth(quatrelle_engine::model::pim::MAX_CALENDAR_NAME) {
            name.truncate(cut);
        }
        let ask = CalendarAsk::Rename { calendar: c.id.clone() };
        Dialog::CalendarChange(Box::new(CalendarForm { account: account.to_string(), ask, name, error: None }))
    }

    /// Whether to delete `c`, named on one line as the side pane shows it.
    pub fn delete_calendar(account: &str, c: &quatrelle_engine::model::pim::CalendarInfo) -> Dialog {
        let name = quatrelle_engine::model::pim::teams::one_line(&c.name);
        let ask = CalendarAsk::Delete { calendar: c.id.clone() };
        Dialog::CalendarChange(Box::new(CalendarForm { account: account.to_string(), ask, name, error: None }))
    }
}

/// New calendar or Rename calendar (its name, one line), or Delete calendar (a question).
pub(super) fn draw_change(ui: &mut Ui, f: &mut CalendarForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    if let CalendarAsk::Delete { calendar } = &f.ask {
        ui.set_width(380.0);
        title(ui, t, "Delete calendar");
        let text = tf!("Delete the calendar {name} and its events? It goes to Deleted Items.", name = f.name);
        ui.add(egui::Label::new(RichText::new(text).color(t.dim)).wrap());
        if let Some(e) = &f.error {
            ui.label(RichText::new(e.as_str()).color(t.danger).small());
        }
        let (ok, cancel) = danger_buttons(ui, t, "Delete", true);
        if ok {
            f.error = None;
            acts.push(Action::Submit("calendar.delete", json!({"account": f.account, "calendar": calendar})));
        }
        return !cancel;
    }
    let renaming = matches!(f.ask, CalendarAsk::Rename { .. });
    ui.set_width(360.0);
    title(ui, t, if renaming { "Rename calendar" } else { "New calendar" });
    if !renaming {
        let who = s.account(&f.account).map(|a| a.config.email.clone()).unwrap_or_default();
        ui.label(RichText::new(tf!("Made in {account}", account = who)).color(t.dim).small());
        ui.add_space(4.0);
    }
    let edit = egui::TextEdit::singleline(&mut f.name)
        .hint_text(tl!("Calendar name"))
        .char_limit(quatrelle_engine::model::pim::MAX_CALENDAR_NAME)
        .desired_width(f32::INFINITY);
    let r = ui.add(edit);
    if ui.memory(|m| m.focused().is_none()) {
        r.request_focus();
    }
    if let Some(e) = &f.error {
        ui.label(RichText::new(e.as_str()).color(t.danger).small());
    }
    let ready = !f.name.trim().is_empty();
    let (ok, cancel) = buttons(ui, t, if renaming { "Rename" } else { "Create" }, ready);
    if ok {
        f.error = None;
        let name = f.name.trim();
        match &f.ask {
            CalendarAsk::Rename { calendar } => {
                acts.push(Action::Submit("calendar.rename", json!({"account": f.account, "calendar": calendar, "name": name})));
            }
            _ => acts.push(Action::Submit("calendar.create", json!({"account": f.account, "name": name}))),
        }
    }
    !cancel
}

impl Dialog {
    /// Add calendar › From Address Book: the address book, and the people whose calendars to open.
    pub fn open_calendars() -> Dialog {
        Dialog::open_shared(OpenWhat::Calendar)
    }

    /// Open shared contacts or tasks (or calendars): the address book, and whose to open.
    pub fn open_shared(what: OpenWhat) -> Dialog {
        Dialog::OpenSharedCalendar(Box::new(CalendarsForm { what, search: AddressSearch::new(), ..Default::default() }))
    }
}

/// What's asked of a calendar group from its menu in the side pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GroupAsk {
    /// A new group in the account.
    New,
    /// This group's new name.
    Rename { group: String },
    /// Whether to delete this group.
    Delete { group: String },
    /// A new group with the account's calendars shown moved into it.
    SaveShown,
}

/// A calendar group made, renamed or deleted: the account, what's asked, the name typed (the
/// group's own when it's deleted) and what the server or the engine said against it.
#[derive(Clone, Debug)]
pub struct CalendarGroupForm {
    pub account: String,
    pub ask: GroupAsk,
    pub name: String,
    pub error: Option<String>,
}

impl CalendarGroupForm {
    /// A question to answer before going on (read as an alert).
    pub fn deleting(&self) -> bool {
        matches!(self.ask, GroupAsk::Delete { .. })
    }
}

impl Dialog {
    pub fn new_calendar_group(account: &str) -> Dialog {
        Dialog::CalendarGroupChange(Box::new(CalendarGroupForm {
            account: account.to_string(),
            ask: GroupAsk::New,
            name: String::new(),
            error: None,
        }))
    }

    /// Rename a group, its name made plain to start from.
    pub fn rename_calendar_group(account: &str, group: &str) -> Dialog {
        let mut name = quatrelle_engine::model::pim::plain_name(group);
        if let Some((cut, _)) = name.char_indices().nth(quatrelle_engine::model::pim::MAX_CALENDAR_NAME) {
            name.truncate(cut);
        }
        let ask = GroupAsk::Rename { group: group.to_string() };
        Dialog::CalendarGroupChange(Box::new(CalendarGroupForm { account: account.to_string(), ask, name, error: None }))
    }

    /// Save as new calendar group: its name, the account's calendars shown going into it.
    pub fn save_calendar_group(account: &str) -> Dialog {
        Dialog::CalendarGroupChange(Box::new(CalendarGroupForm {
            account: account.to_string(),
            ask: GroupAsk::SaveShown,
            name: String::new(),
            error: None,
        }))
    }

    /// Whether to delete a group, named on one line as the side pane shows it.
    pub fn delete_calendar_group(account: &str, group: &str) -> Dialog {
        let name = quatrelle_engine::model::pim::teams::one_line(group);
        let ask = GroupAsk::Delete { group: group.to_string() };
        Dialog::CalendarGroupChange(Box::new(CalendarGroupForm { account: account.to_string(), ask, name, error: None }))
    }
}

/// New, Rename or Delete a calendar group.
pub(super) fn draw_group_change(ui: &mut Ui, f: &mut CalendarGroupForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    if let GroupAsk::Delete { group } = &f.ask {
        ui.set_width(400.0);
        title(ui, t, "Delete calendar group");
        let text = tf!("Delete the calendar group {name}?", name = f.name);
        ui.add(egui::Label::new(RichText::new(text).color(t.dim)).wrap());
        if let Some(e) = &f.error {
            ui.label(RichText::new(e.as_str()).color(t.danger).small());
        }
        let (ok, cancel) = danger_buttons(ui, t, "Delete", true);
        if ok {
            f.error = None;
            acts.push(Action::Submit("calendar.group.delete", json!({"account": f.account, "group": group})));
        }
        return !cancel;
    }
    let renaming = matches!(f.ask, GroupAsk::Rename { .. });
    let saving = matches!(f.ask, GroupAsk::SaveShown);
    ui.set_width(380.0);
    title(
        ui,
        t,
        if renaming {
            "Rename calendar group"
        } else if saving {
            "Save as new calendar group"
        } else {
            "New calendar group"
        },
    );
    if !renaming {
        let who = s.account(&f.account).map(|a| a.config.email.clone()).unwrap_or_default();
        ui.label(RichText::new(tf!("Made in {account}", account = who)).color(t.dim).small());
        ui.add_space(4.0);
    }
    // The calendars that go into it, as they'll be moved (a dozen named, the rest counted).
    if saving {
        let going = s.calendars_for_new_group(&f.account);
        ui.label(RichText::new(tl!("The calendars shown move into it:")).color(t.dim));
        for c in going.iter().take(12) {
            ui.label(RichText::new(format!("• {}", quatrelle_engine::model::pim::teams::one_line(&c.name))).color(t.text));
        }
        if going.len() > 12 {
            ui.label(RichText::new(tf!("{n} more", n = going.len() - 12)).color(t.dim).small());
        }
        ui.add_space(4.0);
    }
    let edit = egui::TextEdit::singleline(&mut f.name)
        .hint_text(tl!("Group name"))
        .char_limit(quatrelle_engine::model::pim::MAX_CALENDAR_NAME)
        .desired_width(f32::INFINITY);
    let r = ui.add(edit);
    if ui.memory(|m| m.focused().is_none()) {
        r.request_focus();
    }
    if let Some(e) = &f.error {
        ui.label(RichText::new(e.as_str()).color(t.danger).small());
    }
    let ready = !f.name.trim().is_empty();
    let (ok, cancel) = buttons(ui, t, if renaming { "Rename" } else { "Create" }, ready);
    if ok {
        f.error = None;
        let name = f.name.trim();
        match &f.ask {
            GroupAsk::Rename { group } => {
                acts.push(Action::Submit("calendar.group.rename", json!({"account": f.account, "group": group, "name": name})));
            }
            GroupAsk::SaveShown => acts.push(Action::Submit("calendar.group.save", json!({"account": f.account, "name": name}))),
            _ => acts.push(Action::Submit("calendar.group.create", json!({"account": f.account, "name": name}))),
        }
    }
    !cancel
}
