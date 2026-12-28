// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The event and contact forms: what they share (their rows, fields and headings), the event
//! form in `event` (with its Room Finder in `rooms`, its Scheduling Assistant in `scheduling`,
//! its address book in `attendees`, its Webex meeting in `webex`, its Webex rooms in
//! `webex_rooms` and its Teams meeting in `teams_meeting`), the meeting window's boxes in
//! `meeting` (a meeting's cancellation, asked about first, in `meeting::cancelling`), the
//! contact form in `contact`; the
//! files kept with either in `files`; People's address books made, renamed, deleted and
//! described in `collections::books`; Tasks' lists made, renamed and deleted, and a task
//! deleted, in `collections::task_lists`.

use egui::{Margin, RichText, Sense, Ui, vec2};
use quatrelle_engine::Session;
use quatrelle_engine::model::dates;
use serde_json::{Value, json};

use super::Dialog;
use crate::icons::{self, Icon};
use crate::theme::{self, Tokens};
use crate::{Action, widgets};

mod attendees;
mod collections;
mod contact;
mod event;
pub(crate) mod files;
mod group;
mod guests;
mod meeting;
pub(crate) mod pickers;
pub(crate) mod recurrence;
pub(crate) mod rooms;
pub(crate) mod scheduling;
mod snooze;
pub(crate) mod teams_meeting;
#[cfg(test)]
mod tests;
pub(crate) mod webex;
pub(crate) use event::talk;
pub(crate) use webex::webex_rooms;

pub use attendees::{AttendeesUi, Line, line_button_id};
#[cfg(test)]
pub use collections::BookAsk;
pub use collections::BookForm;
#[cfg(test)]
pub use collections::TaskListAsk;
pub use collections::TaskListForm;
pub(crate) use collections::{draw_book_change, draw_book_properties};
pub(crate) use collections::{draw_delete_task, draw_task_list_change};
pub use contact::{ContactForm, contact};
pub(crate) use contact::{HeaderPhotoAsk, header_photo_made, header_pixels, keep_header_photo, keep_header_photos, picture_for_contact};
pub(crate) use event::TeamsPrompt;
pub(crate) use event::own_copy::open_own;
pub use event::{EventCopy, EventForm, event};
pub use files::{FilesOf, ItemFile};
pub use group::GroupForm;
pub(crate) use group::{GROUP_FIELD, group};
pub use guests::Guest;
pub(crate) use meeting::FORWARD_FIELD;
pub use meeting::meeting;
pub use meeting::{
    ANSWERS, AcceptProposalAsk, AnswerForm, CancelForm, ForwardForm, ProposeForm, accept_proposal, accepted_proposal, answer_choices, answer_note,
    answer_said, cancel, forward, propose,
};
pub(crate) use meeting::{prepare, show_as_label};
pub use rooms::RoomFinderUi;
pub use scheduling::SchedDrag;
pub use snooze::{SnoozeForm, snooze};

/// The reminders offered, in minutes before the start (Outlook's list).
pub const REMINDER_CHOICES: [i64; 18] = [0, 5, 10, 15, 30, 60, 120, 180, 240, 480, 720, 1080, 1440, 2880, 4320, 5760, 10080, 20160];

/// A reminder as the list shows it: `None`, `15 minutes`, `2 hours`, `1 day`, `2 weeks`.
pub fn reminder_label(m: Option<i64>) -> String {
    match m {
        None => tl!("None").to_string(),
        Some(m) if m >= 10080 && m % 10080 == 0 => {
            if m == 10080 {
                tl!("1 week").to_string()
            } else {
                tf!("{n} weeks", n = m / 10080)
            }
        }
        Some(m) if m >= 1440 && m % 1440 == 0 => {
            if m == 1440 {
                tl!("1 day").to_string()
            } else {
                tf!("{n} days", n = m / 1440)
            }
        }
        Some(m) if m >= 60 && m % 60 == 0 => {
            if m == 60 {
                tl!("1 hour").to_string()
            } else {
                tf!("{n} hours", n = m / 60)
            }
        }
        Some(m) => {
            if m == 1 {
                tl!("1 minute").to_string()
            } else {
                tf!("{n} minutes", n = m)
            }
        }
    }
}

pub(super) fn local_date(t: i64, s: &Session) -> String {
    let c = dates::civil(t, &s.clock);
    format!("{:04}-{:02}-{:02}", c.year, c.month, c.day)
}

pub(super) fn local_time(t: i64, s: &Session) -> String {
    let c = dates::civil(t, &s.clock);
    format!("{:02}:{:02}", c.hour, c.minute)
}

pub(crate) fn writable_calendars(s: &Session) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    for a in &s.accounts {
        if let Some(p) = s.pim.get(&a.config.id) {
            // Not one removed from the list on this computer.
            for c in p.calendars.iter().filter(|c| !c.read_only && !s.calendar_removed(&a.config.id, &c.id)) {
                let name = if c.id == quatrelle_engine::model::pim::LOCAL {
                    tl!("Calendar").to_string()
                } else {
                    crate::i18n::calendar(&c.name).to_string()
                };
                out.push((a.config.id.clone(), c.id.clone(), format!("{name} · {}", a.config.email)));
            }
        }
    }
    out
}

/// The categories to pick from (name, colour): the ones made in Quatrelle, and any an event
/// already has from elsewhere.
pub(crate) fn all_categories(s: &Session, has: &[String]) -> Vec<(String, u8)> {
    let mut out: Vec<(String, u8)> = s.prefs.categories.iter().map(|c| (c.name.clone(), c.color)).collect();
    for c in has {
        if !out.iter().any(|(n, _)| n.eq_ignore_ascii_case(c)) {
            out.push((c.clone(), s.category_color_of(c)));
        }
    }
    out
}

pub(super) fn partstat_label(p: &str) -> &'static str {
    match p {
        "ACCEPTED" => "Accepted",
        "DECLINED" => "Declined",
        "TENTATIVE" => "Tentative",
        _ => "No answer yet",
    }
}

/// Width of the forms' label column.
pub(super) const LABEL_W: f32 = 104.0;
/// Height of a one-line field.
pub(super) const FIELD_H: f32 = 30.0;

/// A form's heading: a round badge (an icon, or a person's initials) and the title.
pub(super) fn form_header(ui: &mut Ui, t: &Tokens, badge: Result<Icon, String>, title: &str) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
        ui.painter().circle_filled(r.center(), 20.0, t.accent_soft);
        match badge {
            Ok(icon) => icons::paint(ui.painter(), icons::centered(r, 20.0), icon, t.accent),
            Err(initials) => {
                ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, initials, theme::bold(15.0), t.accent);
            }
        }
        ui.add_space(6.0);
        ui.label(RichText::new(tl!(title)).font(theme::bold(19.0)).color(t.text));
    });
    ui.add_space(12.0);
}

/// [`form_header`] with a person's picture where the initials' badge would be (upstream issue
/// #307).
pub(super) fn form_header_photo(ui: &mut Ui, t: &Tokens, photo: &crate::look::portraits::Portrait, title: &str) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
        photo.round(ui, r.center(), 20.0);
        ui.add_space(6.0);
        ui.label(RichText::new(tl!(title)).font(theme::bold(19.0)).color(t.text));
    });
    ui.add_space(12.0);
}

/// A labelled row of a form: an optional icon and the label in a column of their own, the
/// field (or fields) after, lined up with the field's first line.
/// `icons_used`: the form puts icons before labels, so a row without one is indented to match.
pub(super) fn form_row(ui: &mut Ui, t: &Tokens, icons_used: bool, icon: Option<Icon>, label: &str, add: impl FnOnce(&mut Ui)) {
    ui.horizontal_top(|ui| {
        // A label longer than its column (French's "Téléphone professionnel") goes on two
        // lines inside it, the row as tall: the field after it never runs over its end.
        let indent = if icons_used { 24.0 } else { 0.0 };
        let galley = ui.painter().layout(tl!(label).to_string(), theme::regular(13.0), t.dim, (LABEL_W - indent - 8.0).max(24.0));
        let tall = FIELD_H.max(galley.size().y + 8.0);
        let (r, words) = ui.allocate_exact_size(vec2(LABEL_W, tall), Sense::hover());
        // Said too: the field's name, to a screen reader (`a11y/names.rs`).
        words.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, tl!(label)));
        let line = egui::Rect::from_min_size(r.min, vec2(LABEL_W, FIELD_H));
        if let Some(icon) = icon {
            icons::paint(ui.painter(), egui::Rect::from_center_size(egui::pos2(r.left() + 8.0, line.center().y), vec2(16.0, 16.0)), icon, t.dim);
        }
        // One line: centred on the field's first line, as before; two: from the row's top.
        let top = if galley.rows.len() <= 1 { line.center().y - galley.size().y / 2.0 } else { r.top() + 4.0 };
        ui.painter().galley(egui::pos2(r.left() + indent, top), galley, t.dim);
        add(ui);
    });
    ui.add_space(8.0);
}

/// A form row whose label is a button (`id`), as Outlook's Required and Optional open the
/// address book. `true`: the button was pressed.
pub(super) fn button_row(ui: &mut Ui, t: &Tokens, id: egui::Id, label: &str, tip: &str, add: impl FnOnce(&mut Ui)) -> bool {
    let mut pressed = false;
    ui.horizontal_top(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(LABEL_W, FIELD_H), Sense::hover());
        let button = egui::Rect::from_min_size(r.min, vec2(LABEL_W - 12.0, FIELD_H));
        pressed = label_button(ui, t, button, id, label, tip).clicked();
        add(ui);
    });
    ui.add_space(8.0);
    pressed
}

/// A column for a contacts field in a form's row: room for every line the field grows to before
/// it scrolls (a row gives one line's height); only what it takes is kept.
pub(super) fn field_column(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let tall = crate::look::people_field::MAX_LINES as f32 * crate::look::people_field::CHIP_ROW_H;
    ui.allocate_ui_with_layout(vec2(ui.available_width(), tall), egui::Layout::top_down(egui::Align::Min), add);
}

/// A framed button naming a field, drawn in `rect` under `id` (the label that names a contacts
/// field with none of its own, to a screen reader too); `tip` on hover, when there's one.
pub(super) fn label_button(ui: &mut Ui, t: &Tokens, rect: egui::Rect, id: egui::Id, label: &str, tip: &str) -> egui::Response {
    let enabled = ui.is_enabled();
    let mut resp = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    widgets::named(ui, &resp, tl!(label), enabled, None);
    if !tip.is_empty() {
        resp = resp.on_hover_text(tip);
    }
    let fill = if enabled && resp.hovered() { t.hover } else { t.surface };
    ui.painter().rect(rect, 4.0, fill, egui::Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, tl!(label), theme::regular(13.0), if enabled { t.text } else { t.dim });
    resp
}

/// A one-line field of a form, `width` wide (the rest of the row when infinite).
pub(super) fn field(ui: &mut Ui, value: &mut String, hint: &str, width: f32) -> egui::Response {
    let w = if width.is_finite() { width } else { ui.available_width() };
    ui.add(
        egui::TextEdit::singleline(value)
            .hint_text(hint)
            .desired_width(w)
            .min_size(vec2(w, FIELD_H))
            .margin(Margin::symmetric(8, 6))
            .align(egui::Align2::LEFT_CENTER),
    )
}

/// A field of several lines, the rest of the row wide.
pub(super) fn area(ui: &mut Ui, value: &mut String, hint: &str, rows: usize) -> egui::Response {
    let w = ui.available_width();
    let r = ui.add(egui::TextEdit::multiline(value).hint_text(hint).desired_width(w).desired_rows(rows).margin(Margin::symmetric(8, 6)));
    super::lines(ui, r.id);
    r
}

/// The tallest the notes are shown before they scroll.
pub(super) const NOTES_MAX_H: f32 = 320.0;

/// An event's notes to read (issue #1): an invitation reads as it does in Outlook, each link
/// under its words and opened from there, long addresses shortened, the whole scrolling when
/// it's tall.
pub(super) fn notes(ui: &mut Ui, t: &Tokens, text: &str, acts: &mut Vec<Action>) {
    egui::Frame::new().stroke(egui::Stroke::new(1.0, t.border)).corner_radius(6.0).inner_margin(Margin::symmetric(10, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        egui::ScrollArea::vertical().id_salt("event-notes-read").max_height(NOTES_MAX_H).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
            let mut blank = 0;
            for line in quatrelle_engine::model::ical::note_lines(text) {
                // Runs of blank lines as one gap.
                if line.iter().all(|p| matches!(p, quatrelle_engine::model::ical::NotePart::Text(s) if s.trim().is_empty())) {
                    blank += 1;
                    if blank == 1 {
                        ui.add_space(6.0);
                    }
                    continue;
                }
                blank = 0;
                ui.horizontal_wrapped(|ui| {
                    for part in line {
                        match part {
                            quatrelle_engine::model::ical::NotePart::Text(s) => {
                                ui.label(RichText::new(s).color(t.text));
                            }
                            quatrelle_engine::model::ical::NotePart::Link { label, url } => {
                                let shown =
                                    if label == url { widgets::shorten(url.split_once("://").map_or(url.as_str(), |(_, r)| r), 56) } else { label };
                                if ui.link(shown).on_hover_text(&url).clicked() {
                                    acts.push(Action::OpenMeeting(url));
                                }
                            }
                        }
                    }
                });
            }
        });
    });
}

/// The line above a form's buttons.
pub(super) fn footer_rule(ui: &mut Ui, t: &Tokens) {
    ui.add_space(6.0);
    let r = ui.available_rect_before_wrap();
    ui.painter().line_segment([r.left_top(), r.right_top()], egui::Stroke::new(1.0, t.border));
    ui.add_space(10.0);
}

// The appointment and contact dialogs as they open.
impl Dialog {
    /// A new event (at a time, or the next hour).
    pub fn new_event(s: &Session, at: Option<i64>) -> Dialog {
        Dialog::Event(Box::new(EventForm::new(s, at)))
    }

    /// A meeting about a message, as Outlook's Reply with Meeting: its subject, its sender and
    /// the others it went to as guests (not the user), and its text as the description.
    pub fn meeting_from(s: &Session, p: &quatrelle_engine::mime::Parsed) -> Dialog {
        let mut f = EventForm::new(s, None);
        f.summary = p.subject.clone();
        let mine = |e: &str| s.accounts.iter().any(|a| a.config.email.eq_ignore_ascii_case(e.trim()));
        let mut guests: Vec<quatrelle_engine::model::EmailAddress> = Vec::new();
        for a in std::iter::once(&p.from).chain(&p.to).chain(&p.cc) {
            if !a.email.trim().is_empty() && !mine(&a.email) && !guests.iter().any(|g| g.email.eq_ignore_ascii_case(&a.email)) {
                guests.push(a.clone());
            }
        }
        f.guests = quatrelle_engine::model::addr::format_field(&guests);
        f.description = p.text.chars().take(4000).collect();
        Dialog::Event(Box::new(f))
    }

    /// An event from a message, inviting no one (Reply with meeting invites the people on it):
    /// its subject the event's, its text the notes, as Outlook's message made into an appointment.
    pub fn event_from(s: &Session, p: &quatrelle_engine::mime::Parsed) -> Dialog {
        let mut f = EventForm::new(s, None);
        f.summary = p.subject.clone();
        f.description = p.text.chars().take(4000).collect();
        Dialog::Event(Box::new(f))
    }

    /// An event, opened at one of its occurrences.
    pub fn open_event(s: &Session, uid: &str, occurrence: i64) -> Option<Dialog> {
        EventForm::open(s, uid, occurrence).map(|f| Dialog::Event(Box::new(f)))
    }

    /// An event's `copy` (the one clicked in a calendar), opened at one of its occurrences.
    pub fn open_event_in(s: &Session, copy: &EventCopy, uid: &str, occurrence: i64) -> Option<Dialog> {
        EventForm::open_in(s, copy, uid, occurrence).map(|f| Dialog::Event(Box::new(f)))
    }

    pub fn new_contact() -> Dialog {
        Dialog::Contact(Box::default())
    }

    /// The form of the contact `who` names, whose card is `c`; a contact group's window for a
    /// group.
    pub fn edit_contact(who: &str, c: &quatrelle_engine::model::vcard::Card) -> Dialog {
        if c.is_group() {
            return Dialog::Group(Box::new(GroupForm::edit(who, c)));
        }
        Dialog::Contact(Box::new(ContactForm::edit(who, c)))
    }

    /// A new contact group, of the contacts these name.
    pub fn new_group(s: &Session, uids: &[String]) -> Dialog {
        Dialog::Group(Box::new(GroupForm::of(s, uids)))
    }

    /// A new contact for someone in a message, their name and address filled in.
    pub fn contact_from(a: &quatrelle_engine::model::EmailAddress) -> Dialog {
        Dialog::Contact(Box::new(ContactForm::from_address(a)))
    }
}
