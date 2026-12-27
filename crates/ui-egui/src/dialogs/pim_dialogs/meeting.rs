// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! An appointment or a meeting in a window of its own, as Outlook opens one: a ribbon (the
//! Appointment or Meeting tab, and the Scheduling Assistant), then its title, guests, times and
//! place, and its notes taking the rest of the window. The form is the dialog's ([`EventForm`]);
//! only where it's shown differs. Its Required, Optional and Rooms lines are the contacts field
//! (`required`, `optional`, `rooms` of the window, made ready by [`prepare`] before it's drawn).

use quatrelle_engine::model::ical::ShowAs;

mod answering;
mod cancelling;
mod forward;
mod propose;
pub use answering::{ANSWERS, AnswerForm, answer_choices, answer_note, answer_said};
pub use cancelling::{CancelForm, cancel};
pub(crate) use forward::FORWARD_FIELD;
pub use forward::{ForwardForm, forward};
pub use propose::{AcceptProposalAsk, ProposeForm, accept_proposal, accepted_proposal, propose};

use super::event::{reminder_choice, repeat_options};
use super::*;
use crate::dialogs::people_field::{MEETING_FIELDS, MEETING_WINDOWS, PeopleFields, accepts_of, meeting_field};
use crate::widgets::Groups;

/// The window's contacts fields made ready before it's drawn (where the session can be changed:
/// the window only reads it). Its account's rooms are asked once it invites, finds rooms or opens
/// Select Attendees and Resources, so that a room is known as one in every line. Required,
/// Optional and Rooms are read from the form's texts; a room entered among the guests is booked,
/// with a word under its line (or kept there, with why, when Rooms can't take it). While Select
/// Attendees and Resources is open, its rows too, a room among their guests going to its
/// Resources.
pub(crate) fn prepare(f: &mut EventForm, s: &mut Session, people: &mut PeopleFields) {
    if !f.can_invite {
        return;
    }
    let account = f.account_id();
    // The rooms are asked for where they're used, a meeting, the Room Finder or Select Attendees
    // and Resources (on Exchange, a request to the server): an appointment opened asks nothing.
    if (f.inviting || f.finder.is_some() || f.attendees_book.is_some()) && s.rooms_now(&account).is_none() {
        let _ = s.request_rooms(&account, false);
    }
    let a = Some(account.as_str());
    let (required, optional) = (meeting_field(f.window, "required"), meeting_field(f.window, "optional"));
    people.prepare(s, required, a, accepts_of("required"), &f.guests);
    people.prepare(s, optional, a, accepts_of("optional"), &f.optional);
    for field in [required, optional] {
        for who in people.take_moved(field) {
            if f.add_room(&who.name, &who.address) {
                people.say(field, moved_note(&who));
            } else {
                // Rooms can't take it (the meeting books as many as it can): it stays a guest,
                // as typed, saying why, rather than being lost.
                people.keep_unbooked(field, &who, super::event::MAX_ROOMS);
            }
        }
    }
    people.prepare(s, meeting_field(f.window, "rooms"), a, accepts_of("rooms"), &f.rooms_line);
    let Some(st) = f.attendees_book.as_deref() else { return };
    let rows = [("att-required", &st.required), ("att-optional", &st.optional), ("att-rooms", &st.resources)];
    for (name, text) in rows {
        people.prepare(s, meeting_field(f.window, name), a, accepts_of(name), text);
    }
    let resources = meeting_field(f.window, "att-rooms");
    for field in [meeting_field(f.window, "att-required"), meeting_field(f.window, "att-optional")] {
        for who in people.take_moved(field) {
            people.say(field, moved_note(&who));
            people.add(resources, who);
        }
    }
}

/// Where an appointment window's ribbon fit is kept from one frame to the next: one per window,
/// as each has its own width.
fn fit_id(window: u64) -> egui::Id {
    egui::Id::unique(("event-window-ribbon-fit", window))
}

/// What a line says of a room taken out of it.
fn moved_note(who: &quatrelle_engine::model::Addressee) -> String {
    tf!("{room} was moved to Rooms", room = who.display())
}

/// The window's content. `false` once it's done with from its ribbon (Close, for one that can't
/// be changed); saving, sending and deleting close it once the engine has done them. `people`
/// draws its contacts fields, made ready by [`prepare`].
pub fn meeting(ui: &mut Ui, f: &mut EventForm, s: &Session, people: &mut PeopleFields, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    tabs(ui, t, f);
    ui.add_space(2.0);
    let mut keep = true;
    // Its Send held while its lines' names are checked, or a Webex, Teams or Talk meeting on its way:
    // Send is off, and the window says so. The Teams meeting File › Options › Calendar's option
    // asked for leaves Send on, a press waiting for it (D11).
    let checking = people.holding(MEETING_WINDOWS | f.window);
    let creating = f.webex_wait.is_some() || f.teams_wait.is_some() || f.talk.wait.is_some();
    let send_off = checking || (creating && !super::teams_meeting::option_creating(f));
    // Too narrow for every group's large buttons: its last groups drawn compact, then folded, as
    // the main window's (worked out from this frame for the next, one fit per window).
    let fit = ui.ctx().data(|d| d.get_temp::<crate::widgets::RibbonGroups>(fit_id(f.window))).unwrap_or_default();
    let gid = crate::widgets::group_fit_id();
    let room_right = ui.max_rect().right();
    ui.ctx().data_mut(|d| d.insert_temp(gid, crate::widgets::GroupFit::start(fit.compact_from, fit.folded_from, fit.columns.clone())));
    crate::widgets::floating_scroll_bars(ui);
    egui::ScrollArea::horizontal().id_salt("meeting-ribbon").show(ui, |ui| {
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Min), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            keep = ribbon(ui, t, f, s, checking || creating, send_off, acts);
        });
    });
    let gfit = ui.ctx().data_mut(|d| std::mem::take(d.get_temp_mut_or_default::<crate::widgets::GroupFit>(gid)));
    let next = gfit.next(room_right);
    if !fit.draws_as(&next, gfit.groups.len()) {
        ui.ctx().request_repaint();
    }
    ui.ctx().data_mut(|d| d.insert_temp(fit_id(f.window), next));
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, t.border);
    ui.add_space(8.0);
    if f.cancelled {
        ui.label(RichText::new(tl!("This event was cancelled.")).color(t.danger));
        ui.add_space(4.0);
    } else if let Some(said) = f.answer.as_deref().and_then(answer_said) {
        ui.label(RichText::new(tl!(said)).color(t.dim));
        ui.add_space(4.0);
    }
    let waits = [
        (checking, tl!("Checking names…")),
        (f.webex_wait.is_some(), tl!("Creating the Webex meeting…")),
        (f.teams_wait.is_some(), tl!("Creating the Teams meeting…")),
        (f.talk.wait.is_some(), tl!("Creating the Talk meeting…")),
    ];
    for (busy, said) in waits {
        if busy {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(12.0).color(t.accent));
                ui.label(RichText::new(said).color(t.dim).small());
            });
            ui.add_space(4.0);
        }
    }
    // What Teams needs before it makes the meeting: its permission, or a new sign-in.
    super::teams_meeting::prompt(ui, t, f, s, acts);
    // Outlook's Appointment Recurrence, over the window while it's open.
    if let Some(st) = f.recurrence.as_mut() {
        match super::recurrence::dialog(ui.ctx(), st, t, f.window, dates::today(&s.clock)) {
            Some(super::recurrence::Closed::Rule(r)) => {
                // Outlook moves the appointment to the first day the repeat falls on.
                if let Some(day) = super::pickers::day_of(&f.date) {
                    let shift = r.first_from(day) - day;
                    if shift != 0 {
                        f.date = super::pickers::text_of(day + shift);
                        if let Some(end) = super::pickers::day_of(&f.end_date) {
                            f.end_date = super::pickers::text_of(end + shift);
                        }
                    }
                }
                f.repeat = r.rule();
                f.recurrence = None;
            }
            Some(super::recurrence::Closed::Removed) => {
                f.repeat.clear();
                f.recurrence = None;
            }
            Some(super::recurrence::Closed::Cancelled) => f.recurrence = None,
            None => {}
        }
    }
    // Outlook's Select Attendees and Resources, over the window while it's open.
    if let Some(mut st) = f.attendees_book.take() {
        let account = f.account_id();
        match super::attendees::dialog(ui.ctx(), &mut st, s, people, t, f.window, &account, acts) {
            // People added make it a meeting (from the Scheduling Assistant, an appointment).
            Some(true) if st.apply(f, people) => f.inviting |= !f.guests.is_empty() || !f.optional.is_empty(),
            Some(false) => {}
            _ => f.attendees_book = Some(st),
        }
    }
    if f.scheduling && !f.all_day {
        // Why its Send stopped, here too: the header with the lines isn't drawn.
        if let Some(e) = &f.error {
            ui.label(RichText::new(e).color(t.danger));
        }
        super::scheduling::view(ui, f, s, t, acts);
        ui.add_space(8.0);
        // Outlook's assistant keeps the times under it.
        ui.add_enabled_ui(!f.read_only, |ui| times(ui, t, f, s));
    } else {
        header(ui, t, f, s, people, acts);
        super::files::event_strip(ui, t, f, acts);
        body(ui, t, f, acts);
    }
    // A name several people fit in one of its lines: which one, over the window.
    if f.attendees_book.is_none() {
        people.choice_dialog(ui.ctx(), t, s, MEETING_WINDOWS | f.window, &MEETING_FIELDS, acts);
    }
    // File › Options › Calendar's Teams meeting for guests, the lines above having taken what was
    // typed in them; not while its Send is held or a meeting is on its way (the held Send asks for
    // it as it goes), nor in the browser, where no Teams meeting is made.
    #[cfg(not(target_arch = "wasm32"))]
    if !f.read_only && !checking && !creating {
        super::teams_meeting::auto_each_frame(ui, f, s, acts);
    }
    keep
}

/// The two tabs: the appointment (a meeting once guests are invited) and the Scheduling
/// Assistant (for one with times).
fn tabs(ui: &mut Ui, t: &Tokens, f: &mut EventForm) {
    ui.horizontal(|ui| {
        let first = if f.inviting { "Meeting" } else { "Appointment" };
        for (assistant, label) in [(false, first), (true, "Scheduling Assistant")] {
            if assistant && f.all_day {
                continue;
            }
            let on = f.scheduling == assistant;
            let text =
                RichText::new(tl!(label)).color(if on { t.accent } else { t.dim }).font(if on { theme::bold(13.5) } else { theme::regular(13.5) });
            let r = ui.add(egui::Button::new(text).frame_when_inactive(false));
            if on {
                let rect = r.rect;
                ui.painter().line_segment(
                    [egui::pos2(rect.left() + 6.0, rect.bottom() + 1.0), egui::pos2(rect.right() - 6.0, rect.bottom() + 1.0)],
                    egui::Stroke::new(2.0, t.accent),
                );
            }
            if r.clicked() {
                f.scheduling = assistant;
                f.sched_day = None;
            }
        }
    });
}

/// Ask the engine to keep it (a meeting's guests are sent the invitation or the update).
fn submit(f: &mut EventForm, acts: &mut Vec<Action>) {
    f.error = None;
    acts.push(Action::Submit(if f.uid.is_some() { "event.update" } else { "event.create" }, f.params()));
}

/// Webex Meeting: a click schedules a meeting, and the menu beside it offers that or a Webex room,
/// a new one asked for there (`busy`: names are being checked or a meeting made, and both wait).
/// Only a meeting the appointment can keep is scheduled: one at a time, and on the user's own, as
/// the engine never follows one on someone else's event. A Teams or Talk meeting in the
/// appointment greys both, saying why.
#[cfg(not(target_arch = "wasm32"))]
fn webex_button(ui: &mut Ui, t: &Tokens, f: &mut EventForm, s: &Session, busy: bool, acts: &mut Vec<Action>) {
    use super::webex_rooms::{asking_now, rooms_menu, stop_asking, teams_holds_it};
    let teams = f.has_teams_meeting();
    let talk = super::talk::has_talk(f);
    let schedules = !busy && f.webex_id.is_none() && !teams && !talk && f.can_invite && f.webex_allowed;
    let held = if teams {
        Some(teams_holds_it())
    } else if talk {
        Some(super::webex_rooms::talk_holds_it())
    } else {
        None
    };
    let r = widgets::big_button(ui, Icon::Video, "Webex Meeting", t, schedules);
    let r = match held {
        Some(why) => r.on_disabled_hover_text(why),
        None => r,
    };
    if r.clicked() {
        super::webex::new_meeting(f, &s.prefs, acts);
    }
    let r = ui.add_enabled_ui(!busy, |ui| widgets::big_more(ui, "Webex Meeting options", t)).inner;
    let menu = egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        if !asking_now(ui, f.window) {
            let r = ui.add_enabled(schedules, egui::Button::new(tl!("New Webex meeting")));
            let r = match held {
                Some(why) => r.on_disabled_hover_text(why),
                None => r,
            };
            if r.clicked() {
                super::webex::new_meeting(f, &s.prefs, acts);
                ui.close();
                return;
            }
            ui.separator();
        }
        if rooms_menu(ui, t, f, s, acts) {
            ui.close();
        }
    });
    if menu.is_none() {
        stop_asking(ui, f.window);
    }
}

/// Webex Meeting in the browser, where no meeting is scheduled: with one room, a click puts it in;
/// otherwise it opens the rooms' menu, a new one asked for there.
#[cfg(target_arch = "wasm32")]
fn webex_button(ui: &mut Ui, t: &Tokens, f: &mut EventForm, s: &Session, _busy: bool, acts: &mut Vec<Action>) {
    let rooms = &s.prefs.webex_rooms;
    let r = widgets::big_button(ui, Icon::Video, "Webex Meeting", t, true);
    if let [room] = rooms.as_slice()
        && f.webex_id.is_none()
        && !f.has_teams_meeting()
    {
        if r.on_hover_text(&room.url).clicked() {
            super::webex_rooms::add_room(f, room, rooms);
        }
        return;
    }
    let r = if rooms.is_empty() { r.on_hover_text(tl!("Puts your Webex room in the meeting")) } else { r };
    let menu = egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        if super::webex_rooms::rooms_menu(ui, t, f, s, acts) {
            ui.close();
        }
    });
    if menu.is_none() {
        super::webex_rooms::stop_asking(ui, f.window);
    }
}

/// The Appointment (or Meeting) tab's groups (`checking`: its names are checked or a Webex or
/// Teams meeting is on its way, and the meetings' buttons wait; `send_off`: its Send is held
/// meanwhile, and off). `false`: closed from it.
fn ribbon(ui: &mut Ui, t: &Tokens, f: &mut EventForm, s: &Session, checking: bool, send_off: bool, acts: &mut Vec<Action>) -> bool {
    let t = *t;
    let mut keep = true;
    let mut groups = Groups::new(ui);
    let writable = !f.read_only;
    let meeting = f.inviting && f.can_invite;
    if writable {
        let (icon, label) = match (meeting, f.uid.is_some()) {
            (true, false) => (Icon::Send, "Send"),
            (true, true) => (Icon::Send, "Send Update"),
            _ => (Icon::Calendar, "Save & Close"),
        };
        let r = widgets::big_button(ui, icon, label, &t, !f.summary.trim().is_empty() && !send_off);
        // Greyed for want of a subject: said.
        let r = if f.summary.trim().is_empty() { r.on_disabled_hover_text(tl!("Add a subject")) } else { r };
        if r.clicked() {
            submit(f, acts);
        }
    }
    // A series asks which: this occurrence or all of it. The user's own meeting with guests:
    // how they're told is asked first (issue #235).
    if let Some(uid) = f.uid.clone().filter(|_| writable) {
        let asks = f.asks_cancel;
        let mut delete = |occurrence: Option<i64>| {
            if asks {
                acts.push(Action::Dialog(crate::Dialog::CancelMeeting(CancelForm::new(&uid, &f.summary, occurrence, &f.copy))));
            } else {
                let mut p = json!({"uid": uid});
                if let Some(at) = occurrence {
                    p["occurrence"] = json!(at);
                }
                acts.push(Action::Submit("event.delete", f.copy.named(p)));
            }
        };
        let r = widgets::big_button(ui, Icon::Delete, "Delete", &t, true);
        if f.recurring {
            egui::Popup::menu(&r).show(|ui| {
                if ui.button(tl!("Delete this occurrence")).clicked() {
                    delete(f.occurrence);
                    ui.close();
                }
                if ui.button(tl!("Delete the series")).clicked() {
                    delete(None);
                    ui.close();
                }
            });
        } else if r.clicked() {
            delete(None);
        }
    }
    forward::ribbon_button(ui, &t, f, s, acts);
    // What the form holds, saved or not (upstream issue #329).
    if widgets::big_button(ui, Icon::Print, "Print", &t, true).clicked() {
        let params = f.params();
        acts.push(Action::PrintForm(crate::PrintForm { name: f.summary.trim().to_string(), id: "event.exportPdf", params }));
    }
    if !writable && widgets::big_button(ui, Icon::Close, "Close", &t, true).clicked() {
        keep = false;
    }
    groups.end(ui, &t, "Actions");
    // An online meeting (Teams, Webex, Zoom…): Join, as Outlook has it; and while it can be
    // changed, Webex Meeting beside it, to make one or put a Webex room in (another in place of
    // the first), then Teams Meeting and Talk Meeting (not in the browser: no Teams or Nextcloud
    // sign-in there).
    // The window too narrow, this group and the next ones fold into one button each, as the
    // main window's do (Actions stays as it is).
    let join = f.join.clone();
    if join.is_some() || writable {
        groups.fold(ui, &t, "Online meeting", Icon::Video, |ui| {
            if let Some(url) = &join
                && widgets::big_button(ui, Icon::Video, "Join meeting", &t, true).on_hover_text(url).clicked()
            {
                acts.push(Action::OpenMeeting(url.clone()));
            }
            #[cfg(not(target_arch = "wasm32"))]
            super::teams_meeting::access::conversation_button(ui, &t, f, s, acts);
            if writable {
                webex_button(ui, &t, f, s, checking, acts);
                #[cfg(not(target_arch = "wasm32"))]
                super::teams_meeting::teams_button(ui, &t, f, s, checking, acts);
                super::talk::button(ui, &t, f, s, checking, acts);
            }
        });
        groups.end(ui, &t, "Online meeting");
    }
    // Someone else's invitation: the answer given is lit, and any can be given again.
    if let (Some(given), Some(uid)) = (f.answer.clone(), f.uid.clone()) {
        for (label, code, icon) in ANSWERS {
            let r = widgets::big_toggle(ui, icon, label, &t, given.eq_ignore_ascii_case(code));
            egui::Popup::menu(&r).show(|ui| answer_choices(ui, &AnswerForm::meeting(&uid, &f.summary, code, &f.copy), true, acts));
        }
        groups.end(ui, &t, "Respond");
    }
    // Called off by its organizer: taken out of the calendar from here, no one told.
    if f.cancelled
        && writable
        && let Some(uid) = f.uid.clone()
    {
        if widgets::big_button(ui, Icon::MeetingCanceled, "Remove from calendar", &t, true).clicked() {
            acts.push(Action::Submit("event.removeCancelled", f.copy.named(json!({"uid": uid, "occurrence": f.occurrence}))));
        }
        groups.end(ui, &t, "Respond");
    }
    if !writable {
        return keep;
    }
    if f.can_invite {
        groups.fold(ui, &t, "Attendees", Icon::People, |ui| {
            if widgets::big_toggle(ui, Icon::People, "Invite Attendees", &t, f.inviting).clicked() {
                f.inviting = !f.inviting;
            }
            if f.inviting {
                let r = widgets::big_button(ui, Icon::CheckNames, "Response Options", &t, true);
                egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                    ui.checkbox(&mut f.responses, tl!("Request Responses"));
                    ui.checkbox(&mut f.new_times, tl!("Allow New Time Proposals"));
                });
            }
        });
        groups.end(ui, &t, "Attendees");
    }
    groups.fold(ui, &t, "Options", Icon::Gear, |ui| {
        // Show As and the reminder stacked, as Outlook has them (their width counted in the
        // group's); how it repeats a button of its own.
        widgets::small_stack(ui, |ui| {
            let label_w = 110.0;
            for (name, show_as) in [("Show As", true), ("Reminder", false)] {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(label_w, 20.0), Sense::hover());
                    ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, tl!(name), theme::regular(13.0), t.dim);
                    if show_as {
                        show_as_choice(ui, f);
                    } else {
                        reminder_choice(ui, f, 130.0);
                    }
                });
            }
        });
        let r = widgets::big_toggle(ui, Icon::Sync, "Repeat", &t, !f.repeat.is_empty());
        egui::Popup::menu(&r).show(|ui| {
            repeat_options(ui, f);
            ui.separator();
            if ui.button(tl!("Recurrence…")).clicked() {
                f.open_recurrence(usize::from(s.first_day()));
                ui.close();
            }
        });
        if f.can_invite && !f.all_day && widgets::big_toggle(ui, Icon::Location, "Room Finder", &t, f.finder.is_some()).clicked() {
            f.finder = if f.finder.is_some() { None } else { Some(RoomFinderUi::default()) };
        }
    });
    groups.end(ui, &t, "Options");
    groups.fold(ui, &t, "Tags", Icon::Tag, |ui| {
        let r = widgets::big_button(ui, Icon::Tag, "Categorize", &t, !f.all_categories.is_empty());
        egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| categories(ui, t, f));
        if widgets::big_toggle(ui, Icon::Lock, "Private", &t, f.private)
            .on_hover_text(tl!("Others who see your calendar see only that the time is taken"))
            .clicked()
        {
            f.private = !f.private;
        }
    });
    groups.last(ui, &t, "Tags");
    keep
}

/// What a Show As is called (in English: the catalogs translate it).
pub(crate) fn show_as_label(x: ShowAs) -> &'static str {
    match x {
        ShowAs::Free => "Free",
        ShowAs::WorkingElsewhere => "Working Elsewhere",
        ShowAs::Tentative => "Tentative",
        ShowAs::Busy => "Busy",
        ShowAs::OutOfOffice => "Out of Office",
    }
}

/// Outlook's Show As: how its time shows to others.
fn show_as_choice(ui: &mut Ui, f: &mut EventForm) {
    egui::ComboBox::from_id_salt("event-show-as")
        .width(130.0)
        .selected_text(tl!(show_as_label(f.show_as)))
        .show_ui(ui, |ui| {
            for x in ShowAs::ALL {
                ui.selectable_value(&mut f.show_as, x, tl!(show_as_label(x)));
            }
        })
        .response
        .accessible_name(tl!("Show As"));
}

/// The categories to tick, each in its colour (Outlook's Categorize).
fn categories(ui: &mut Ui, t: Tokens, f: &mut EventForm) {
    for (name, color) in f.all_categories.clone() {
        let mut on = f.categories.iter().any(|c| c.eq_ignore_ascii_case(&name));
        let c = theme::category_color(color, t.dark);
        if ui.checkbox(&mut on, RichText::new(format!("● {name}")).color(c)).changed() {
            if on {
                f.categories.push(name.clone());
            } else {
                f.categories.retain(|x| !x.eq_ignore_ascii_case(&name));
            }
        }
    }
}

/// A meeting's line: the contacts field in the rest of its form row, its name the row's button,
/// a word under it when it has one.
#[allow(clippy::too_many_arguments)]
fn people_line(
    ui: &mut Ui,
    t: &Tokens,
    people: &mut PeopleFields,
    field: quatrelle_engine::FieldId,
    account: &str,
    hint: &str,
    text: &mut String,
    can_expand: bool,
    acts: &mut Vec<Action>,
) {
    field_column(ui, |ui| {
        people.draw(ui, t, field, Some(account), accepts_of(field.name), "", hint, text, false, can_expand, false, acts);
    });
}

/// The title, the guests' lines, the times, the place and the rooms, and the calendar a new one
/// goes in; then what's said of it (organizer, answers).
fn header(ui: &mut Ui, t: &Tokens, f: &mut EventForm, s: &Session, people: &mut PeopleFields, acts: &mut Vec<Action>) {
    let account = f.account_id();
    let can_expand = s.directory_account(Some(&account)).is_some();
    let tip = tl!("Choose from the address book");
    let id = |line| super::line_button_id(f.window, line);
    let (required, optional, rooms) = (id(super::Line::Required), id(super::Line::Optional), id(super::Line::Resources));
    // Its guests by their answers, above the fields and the notes (issue #384).
    super::guests::answers(ui, s, t, f);
    super::event::own_copy::line(ui, t, f, s, acts);
    ui.add_enabled_ui(!f.read_only, |ui| {
        form_row(ui, t, false, None, "Title", |ui| {
            field(ui, &mut f.summary, tl!("Add a title"), f32::INFINITY);
        });
        // Required and Optional open the address book, as in Outlook; each is the contacts field.
        let mut open = None;
        if f.inviting && f.can_invite {
            let hint = "Names <addresses>, separated by ; or ,";
            for (line, button, name, label) in
                [(super::Line::Required, required, "required", "Required"), (super::Line::Optional, optional, "optional", "Optional")]
            {
                let text = if line == super::Line::Required { &mut f.guests } else { &mut f.optional };
                let field = meeting_field(f.window, name);
                if button_row(ui, t, button, label, tip, |ui| people_line(ui, t, people, field, &account, hint, text, can_expand, acts)) {
                    open = Some(line);
                }
            }
        }
        times(ui, t, f, s);
        // The place, and the rooms and equipment to book at its end (Rooms…).
        form_row(ui, t, false, None, "Location", |ui| {
            if !f.can_invite {
                field(ui, &mut f.location, tl!("Add a place"), f32::INFINITY);
                return;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                super::rooms::rooms_menu(ui, f, s, t, acts);
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Min), |ui| {
                    field(ui, &mut f.location, tl!("Add a place"), f32::INFINITY);
                });
            });
        });
        // The rooms booked are its Rooms line (the address book opens on its Resources), the
        // Room Finder's toggle after it.
        if f.can_invite {
            let field = meeting_field(f.window, "rooms");
            let mut line = f.rooms_line.clone();
            if button_row(ui, t, rooms, "Rooms", tip, |ui| {
                super::rooms::with_finder_toggle(ui, f, |ui| people_line(ui, t, people, field, &account, "", &mut line, can_expand, acts));
            }) {
                open = Some(super::Line::Resources);
            }
            // What the line books, as it changed (an entry typed, removed, or settled); equipment
            // the server listed is no place.
            let booked = people.addressees(field);
            for b in booked.iter().filter(|b| s.is_equipment(Some(&account), &b.address)) {
                f.mark_equipment(&b.address);
            }
            if line != f.rooms_line || !f.books(&booked) {
                f.rooms_from_field(&booked, line);
            }
            if f.finder.is_some() {
                super::rooms::finder(ui, f, s, t, acts);
                ui.add_space(8.0);
            }
        }
        if let Some(line) = open {
            f.attendees_book = Some(Box::new(super::AttendeesUi::open(f, line)));
        }
        if f.uid.is_none() && f.calendars.len() > 1 {
            let name = f.calendars.get(f.calendar).map(|c| c.2.clone()).unwrap_or_default();
            form_row(ui, t, false, None, "Calendar", |ui| {
                egui::ComboBox::from_id_salt("meeting-calendar").width(254.0).selected_text(name).show_ui(ui, |ui| {
                    for (i, c) in f.calendars.iter().enumerate() {
                        ui.selectable_value(&mut f.calendar, i, &c.2);
                    }
                });
            });
        }
    });
    if f.recurring {
        ui.label(RichText::new(tl!("Changes apply to every occurrence.")).color(t.faint).small());
    }
    // With guests, the organizer heads their list above (issue #384).
    if let Some(o) = f.organizer.as_ref().filter(|_| f.attendees.is_empty()) {
        ui.label(RichText::new(tf!("Organizer: {name}", name = o)).color(t.dim).small());
    }
    if !f.can_invite && !f.rooms.is_empty() {
        ui.label(RichText::new(tf!("Rooms: {names}", names = f.rooms_text())).color(t.dim).small());
    }
    if let Some(e) = &f.error {
        ui.label(RichText::new(e).color(t.danger));
    }
}

/// Start and end: a date and a time each (the time gone for an all-day event). Moving the start
/// moves the end with it, the meeting keeping its length, as Outlook does.
fn times(ui: &mut Ui, t: &Tokens, f: &mut EventForm, s: &Session) {
    let today = dates::today(&s.clock);
    let before = f.times(s);
    let mut moved = false;
    form_row(ui, t, false, None, "Start time", |ui| {
        moved |= super::pickers::date(ui, t, "meeting-start", &mut f.date, today);
        if !f.all_day {
            moved |= super::pickers::time(ui, t, &mut f.start);
        }
        ui.add_space(8.0);
        ui.allocate_ui_with_layout(vec2(ui.available_width(), FIELD_H), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            if ui.checkbox(&mut f.all_day, tl!("All day event")).changed() {
                f.follow_all_day(s);
            }
        });
    });
    if moved && let (Some((a, b)), Some((start, _))) = (before, f.times(s)) {
        f.set_times(s, start, start.saturating_add(b - a));
    }
    form_row(ui, t, false, None, "End time", |ui| {
        super::pickers::date(ui, t, "meeting-end", &mut f.end_date, today);
        if !f.all_day {
            super::pickers::time(ui, t, &mut f.end);
        }
    });
    // How it repeats, in words, as Outlook says it under the times.
    if !f.repeat.is_empty() {
        let rule = match f.repeat.as_str() {
            r @ ("daily" | "weekly" | "monthly" | "yearly") => format!("FREQ={}", r.to_ascii_uppercase()),
            r => r.to_string(),
        };
        let day = super::pickers::day_of(&f.date).unwrap_or(0);
        let said = super::recurrence::Recurrence::from_rule(&rule, day).map_or_else(|| tl!("Custom").to_string(), |r| r.describe());
        ui.label(RichText::new(tf!("Occurs: {what}", what = said)).color(t.dim).small());
        ui.add_space(6.0);
    }
}

/// The notes, the rest of the window tall: to read with their links (an invitation's), or to
/// write in.
fn body(ui: &mut Ui, t: &Tokens, f: &mut EventForm, acts: &mut Vec<Action>) {
    ui.add_space(6.0);
    if f.reading_notes {
        notes(ui, t, &f.description, acts);
        if !f.read_only && ui.small_button(tl!("Edit notes")).clicked() {
            f.reading_notes = false;
        }
        return;
    }
    let links_h = if f.links.is_empty() { 0.0 } else { 28.0 };
    let h = (ui.available_height() - links_h).max(120.0);
    let rows = ((h - 16.0) / 18.0).max(4.0) as usize;
    egui::ScrollArea::vertical().id_salt("meeting-notes").max_height(h).show(ui, |ui| {
        let w = ui.available_width();
        let r = ui.add_enabled(
            !f.read_only,
            egui::TextEdit::multiline(&mut f.description).hint_text(tl!("Notes")).desired_width(w).desired_rows(rows).margin(Margin::symmetric(8, 6)),
        );
        crate::dialogs::lines(ui, r.id);
    });
    // Its links, to open (the box only edits them): a Teams invitation's "Join the meeting now".
    if !f.links.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tl!("Links:")).color(t.dim).small());
            for url in &f.links {
                let shown = url.split_once("://").map_or(url.as_str(), |(_, r)| r);
                if ui.link(RichText::new(crate::widgets::shorten(shown, 48)).small()).on_hover_text(url).clicked() {
                    acts.push(Action::OpenMeeting(url.clone()));
                }
            }
        });
    }
}
