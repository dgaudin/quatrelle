// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The File page: Options › Calendar: meetings, working hours, and the Webex rooms and site.

use super::*;

pub(super) fn calendar(s: &Session, st: &UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let o = Rows(&t);
    // Online meetings: a Teams meeting for every meeting with guests (not in the browser, where
    // none is made), and the Webex rooms the appointment window's Webex Meeting offers, each box
    // saved once it's left (a link that isn't one says why and stays to be corrected).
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
        o.setting(ui, false, tl!("Show week numbers"), None, &mut |ui| {
            o.switch(ui, s.prefs.calendar_look.week_numbers, tl!("Show week numbers"), "calendar.weekNumbers", acts);
        });
        super::week_start::week_start(ui, s, &t, acts);
        super::work_days::work_days(ui, s, &t, acts);
        super::work_hours::work_hours(ui, s, &t, acts);
        super::webex_rooms::webex_rooms(ui, s, &t, acts);
    });

    super::webex::webex(s, st, ui, acts);
}
