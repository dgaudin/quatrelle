// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The File page: Options › Calendar: meetings (who comes in to the Teams meetings to come, and who
//! presents in them), the reminders of new events, how the weeks are shown, working hours, and a
//! second time zone.

use super::*;

mod reminders;
mod second_zone;

/// Who comes in to the Teams meetings made from now on, and who presents: a list each, the organisation's
/// own choice first.
#[cfg(not(target_arch = "wasm32"))]
fn teams_access(ui: &mut Ui, s: &Session, t: &Tokens, acts: &mut Vec<Action>) {
    use crate::pim_dialogs::teams_meeting::choices::{lobbies, presenters};
    use quatrelle_engine::model::pim::teams::MeetingAccess;
    fn list<T: Copy + PartialEq>(ui: &mut Ui, name: &str, salt: &str, of: &[(Option<T>, &str)], now: Option<T>) -> Option<Option<T>> {
        let shown = of.iter().find(|(v, _)| *v == now).map_or("", |(_, label)| *label);
        let mut picked = None;
        egui::ComboBox::from_id_salt(salt)
            .width(260.0)
            .selected_text(shown)
            .show_ui(ui, |ui| {
                for (value, label) in of {
                    if ui.selectable_label(*value == now, *label).clicked() && *value != now {
                        picked = Some(*value);
                    }
                }
            })
            .response
            // The setting's name is beside it in the row, which doesn't hand it on.
            .accessible_name(name);
        picked
    }
    let now = s.prefs.teams_meeting_access;
    let mut set = |a: MeetingAccess| acts.push(Action::Run("calendar.teamsMeetingAccess", json!(a)));
    let about = tl!("For the Teams meetings you make from now on; a Microsoft 365 calendar's are set once they are saved");
    let title = tl!("Who comes in to your Teams meetings");
    setting_row(ui, t, false, name(t, title), Some(note(t, about)), |ui| {
        if let Some(lobby) = list(ui, title, "teams-meetings-lobby", &lobbies(), now.lobby) {
            set(MeetingAccess { lobby, ..now });
        }
    });
    let title = tl!("Who can present");
    setting_row(ui, t, false, name(t, title), None, |ui| {
        if let Some(presenters) = list(ui, title, "teams-meetings-presenters", &presenters(), now.presenters) {
            set(MeetingAccess { presenters, ..now });
        }
    });
}

pub(super) fn calendar(s: &Session, st: &UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let o = Rows(&t);
    // Online meetings: a Teams meeting for every meeting with guests (not in the browser, where
    // none is made).
    o.group(ui, tl!("Calendar"), None, &mut |ui| {
        let about = tl!("Also a cancellation once its meeting is removed from the calendar, and the meeting's earlier invitations.");
        o.setting(ui, true, tl!("Move meeting invitations to Deleted Items once answered"), Some(about), &mut |ui| {
            o.switch(
                ui,
                s.prefs.tidy_answered_invites,
                tl!("Move meeting invitations to Deleted Items once answered"),
                "view.tidyAnsweredInvites",
                acts,
            );
        });
        let about = tl!(
            "A new invitation goes in unanswered, and nothing is sent until you answer. Not for Exchange, Microsoft 365 and grommunio accounts: their server does it."
        );
        o.setting(ui, false, tl!("Put invitations in the calendar and record answers as they arrive"), Some(about), &mut |ui| {
            o.switch(
                ui,
                s.prefs.process_meetings,
                tl!("Put invitations in the calendar and record answers as they arrive"),
                "calendar.processMeetings",
                acts,
            );
        });
        if !cfg!(target_arch = "wasm32") {
            let about = tl!("An appointment you organize gets a Teams meeting with its first guest");
            o.setting(ui, false, tl!("Make every meeting with guests a Teams meeting"), Some(about), &mut |ui| {
                o.switch(
                    ui,
                    s.prefs.teams_meeting_for_guests,
                    tl!("Make every meeting with guests a Teams meeting"),
                    "calendar.teamsMeetingForGuests",
                    acts,
                );
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        teams_access(ui, s, &t, acts);
        reminders::reminders(ui, s, &t, acts);
        o.setting(ui, false, tl!("Show week numbers"), None, &mut |ui| {
            o.switch(ui, s.prefs.calendar_look.week_numbers, tl!("Show week numbers"), "calendar.weekNumbers", acts);
        });
        super::week_start::week_start(ui, s, &t, acts);
        super::work_days::work_days(ui, s, &t, acts);
        super::work_hours::work_hours(ui, s, &t, acts);
        second_zone::second_zone(ui, s, &t, acts);
    });
}
