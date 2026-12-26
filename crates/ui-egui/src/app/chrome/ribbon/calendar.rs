// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The Calendar's ribbon: Home (new appointments and meetings, the days gone to and how many are
//! shown, the calendars opened and grouped, a calendar sent by mail, someone found), Folder
//! (`calendar/folder.rs`: calendars made, renamed, copied, moved, deleted, their properties) and
//! View (`calendar/view.rs`: the arrangement, the time scale, overlaid or side by side, the
//! working hours, the colours, the tasks due).

use quatrelle_engine::model::pim::{CalendarInfo, LOCAL, teams::one_line};

use super::*;

mod folder;
mod view;
pub(super) use folder::folder;
pub(super) use view::view;

/// Home: new appointments and meetings, the days to go to and how many are shown, the calendars
/// opened and grouped, a calendar sent by mail, and someone found. Too narrow a window draws the
/// last groups compact, then folds them, from the right, as Outlook's.
pub(super) fn home(s: &Session, st: &mut UiState, ui: &mut Ui, groups: &mut widgets::Groups, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let any = !s.accounts.is_empty();
    // New: over the time or the days selected, as Ctrl+N (Outlook's New Appointment), or a
    // meeting there.
    if widgets::big_accent(ui, Icon::Calendar, "New event", &t, any).clicked() {
        acts.push(crate::calendar::new_event(s, st.cal_pick.as_ref()));
    }
    if widgets::big_button(ui, Icon::People, "New meeting", &t, any).on_hover_text(tl!("An appointment you invite people to")).clicked() {
        acts.push(crate::calendar::meeting_asked(s, st.cal_pick.as_ref()));
    }
    let r = widgets::big_more(ui, "New items", &t);
    egui::Popup::menu(&r).show(|ui| {
        ui.add_enabled_ui(any, |ui| {
            if ui.button(tl!("Event")).clicked() {
                acts.push(crate::calendar::new_event(s, st.cal_pick.as_ref()));
                ui.close();
            }
            if ui.button(tl!("Meeting")).clicked() {
                acts.push(crate::calendar::meeting_asked(s, st.cal_pick.as_ref()));
                ui.close();
            }
            if ui.button(tl!("Email message")).clicked() {
                acts.push(Action::Run("mail.new", json!({})));
                // Written in the reading pane: Mail shows it.
                if !s.prefs.new_mail_window {
                    acts.push(Action::Run("view.module", json!({"name": "mail"})));
                }
                ui.close();
            }
            if ui.button(tl!("Contact")).clicked() {
                acts.push(Action::Dialog(Dialog::new_contact()));
                ui.close();
            }
        });
    });
    groups.end(ui, &t, "New");
    groups.fold(ui, &t, "Go to", Icon::CalendarToday, |ui| {
        if widgets::big_button(ui, Icon::CalendarToday, "Today", &t, true).clicked() {
            acts.push(Action::Run("calendar.goto", json!({"date": "today"})));
        }
        // Seven days from today, whatever day of the week it is.
        if widgets::big_toggle(ui, Icon::DelayDelivery, "Next 7 days", &t, s.cal_mode == CalMode::SevenDays).clicked() {
            acts.push(Action::Run("calendar.view", json!({"mode": "sevenDays", "date": "today"})));
        }
    });
    groups.end(ui, &t, "Go to");
    groups.fold(ui, &t, "Arrange", Icon::CalendarWeek, |ui| arrangement(s, &t, ui, acts));
    groups.end(ui, &t, "Arrange");
    groups.fold(ui, &t, "Manage calendars", Icon::CalendarAdd, |ui| {
        open_calendar(s, &t, ui, acts);
        calendar_groups(s, &t, ui, acts);
    });
    groups.end(ui, &t, "Manage calendars");
    groups.fold(ui, &t, "Share", Icon::People, |ui| {
        // A calendar of the user's own, over the days chosen, in a file on a new message.
        let own = !mailable(s).is_empty();
        let r = widgets::big_button(ui, Icon::Send, "Email calendar", &t, own);
        let r = if own { r.on_hover_text(tl!("A file of your appointments on the days chosen, on a new message to address and send")) } else { r };
        if r.clicked() {
            acts.push(Action::Dialog(Dialog::send_calendar(s)));
        }
        let (items, why) = permission_calendars(s);
        sharing::button(ui, &t, Icon::People, "Share calendar", &items, why, true, false, acts);
        widgets::small_stack(ui, |ui| sharing::button(ui, &t, Icon::Lock, "Calendar permissions", &items, why, false, true, acts));
    });
    groups.end(ui, &t, "Share");
    groups.fold(ui, &t, "Find", Icon::Search, |ui| widgets::small_stack(ui, |ui| shared::find_people(s, st, ui, acts)));
    groups.last(ui, &t, "Find");
}

/// Day, Work week, Week, Month and Schedule view, the one shown lit (Home's Arrange, View's
/// Arrangement).
fn arrangement(s: &Session, t: &theme::Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    for (mode, icon, label) in [
        (CalMode::Day, Icon::CalendarDay, "Day"),
        (CalMode::WorkWeek, Icon::CalendarWorkWeek, "Work week"),
        (CalMode::Week, Icon::CalendarWeek, "Week"),
        (CalMode::Month, Icon::CalendarMonth, "Month"),
        (CalMode::Schedule, Icon::DistributionList, "Schedule view"),
    ] {
        let r = widgets::big_toggle(ui, icon, label, t, s.cal_mode == mode);
        let r = if mode == CalMode::Schedule { r.on_hover_text(tl!("Each calendar shown a row, the day across")) } else { r };
        if r.clicked() {
            acts.push(Action::Run("calendar.view", json!({"mode": mode.code()})));
        }
    }
}

/// Open calendar: someone's shared with an Exchange account (from the address book), or one
/// published at a link (from the Internet, issue #7).
fn open_calendar(s: &Session, t: &theme::Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let exchange = s.accounts.iter().any(|a| a.config.graph.is_some() || a.config.ews.is_some());
    let r = widgets::big_button(ui, Icon::CalendarAdd, "Open calendar", t, !s.accounts.is_empty());
    egui::Popup::menu(&r).show(|ui| {
        if exchange && ui.button(tl!("From address book…")).on_hover_text(tl!("Open someone's calendar shared with you in Exchange")).clicked() {
            acts.push(Action::Dialog(Dialog::open_calendars()));
            ui.close();
        }
        // A CalDAV server that waits for an answer before showing a calendar shared there.
        if let Some(account) = s.invited_account() {
            let r = ui.add_enabled(s.invitations_refused(account).is_none(), egui::Button::new(tl!("Calendars shared with me…")));
            let r = match s.invitations_refused(account) {
                Some(why) => r.on_disabled_hover_text(tl!(why)),
                None => r.on_hover_text(tl!("Accept or decline the calendars other people of your server share with you")),
            };
            if r.clicked() {
                crate::dialogs::open_invitations(account, acts);
                ui.close();
            }
        }
        if ui.button(tl!("From the Internet…")).clicked() {
            acts.push(Action::Dialog(Dialog::SubscribeCalendar { url: String::new(), name: String::new(), google: None, error: None }));
            ui.close();
        }
    });
}

/// Calendar groups: a new one, or the calendars shown saved as one, in an account whose server
/// keeps them (by the account, when several do).
fn calendar_groups(s: &Session, t: &theme::Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let grouped: Vec<&quatrelle_engine::AccountState> = s.accounts.iter().filter(|a| s.calendar_groups_change(&a.config.id).is_ok()).collect();
    let r = widgets::big_button(ui, Icon::Folder, "Calendar groups", t, !grouped.is_empty());
    let r = match s.accounts.first().and_then(|a| s.calendar_groups_change(&a.config.id).err()) {
        Some(why) if grouped.is_empty() => r.on_disabled_hover_text(crate::calendar::group_refusal_text(why)),
        _ => r,
    };
    let entries = |ui: &mut Ui, account: &str, acts: &mut Vec<Action>| {
        if ui.button((widgets::menu_icon(Some(Icon::CalendarAdd)), tl!("New calendar group…"))).clicked() {
            acts.push(Action::Dialog(Dialog::new_calendar_group(account)));
            ui.close();
        }
        let why = match s.calendar_group_move(account) {
            Err(r) => Some(crate::calendar::group_refusal_text(r)),
            Ok(()) if s.calendars_for_new_group(account).is_empty() => Some(tl!("Show the calendars to put in it first")),
            Ok(()) => None,
        };
        let r = ui.add_enabled(why.is_none(), egui::Button::new((widgets::menu_icon(Some(Icon::Folder)), tl!("Save as new calendar group…"))));
        let r = match why {
            Some(why) => r.on_disabled_hover_text(why),
            None => r.on_hover_text(tl!("A group with the calendars shown in it")),
        };
        if r.clicked() {
            acts.push(Action::Dialog(Dialog::save_calendar_group(account)));
            ui.close();
        }
    };
    egui::Popup::menu(&r).show(|ui| {
        if let [one] = grouped.as_slice() {
            entries(ui, &one.config.id, acts);
            return;
        }
        for a in &grouped {
            ui.menu_button(a.config.email.as_str(), |ui| entries(ui, &a.config.id, acts));
        }
    });
}

/// Every calendar listed in the side pane, by account (not those removed from the list).
fn listed(s: &Session) -> Vec<(&str, &CalendarInfo)> {
    s.accounts
        .iter()
        .flat_map(|a| {
            s.ordered_calendars(&a.config.id).into_iter().map(move |c| (a.config.id.as_str(), c)).filter(|(a, c)| !s.calendar_removed(a, &c.id))
        })
        .collect()
}

/// The user's own calendars on a server that shares them, whose permissions can be read now, and
/// why none can when that's so.
fn permission_calendars(s: &Session) -> (Vec<sharing::Offered>, Option<&'static str>) {
    let own = listed(s).into_iter().filter(|(_, c)| c.is_own());
    let candidates = own.map(|(a, c)| sharing::Offered {
        account: a.to_string(),
        folder: quatrelle_engine::model::job::PermissionFolder::Calendar { id: c.id.clone() },
        name: menu_name(s, a, c),
    });
    sharing::offered(s, candidates.collect())
}

/// The user's own calendars, the ones sent by mail.
fn mailable(s: &Session) -> Vec<(&str, &CalendarInfo)> {
    listed(s).into_iter().filter(|(a, c)| s.calendar_mailable(a, &c.id)).collect()
}

/// A calendar's name as a menu lists it: on one line, its account's address after it when
/// there are several.
fn menu_name(s: &Session, account: &str, c: &CalendarInfo) -> String {
    let name = if c.id == LOCAL { tl!("Calendar").to_string() } else { one_line(crate::i18n::calendar(&c.name)) };
    match s.account(account) {
        Some(a) if s.accounts.len() > 1 => format!("{name} ({})", a.config.email),
        _ => name,
    }
}
