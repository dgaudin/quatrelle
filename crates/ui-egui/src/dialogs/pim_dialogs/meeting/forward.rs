// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Forwarding a meeting the user is invited to (issue #234), from its card, its menu in the
//! calendar or its window's ribbon: to whom, in the contacts field every meeting form has. OK waits for the names still
//! being checked (`app/sending.rs`, `dialog_ok`), then `invite.forward` sends the organizer's
//! invitation, by the account the meeting is in.

use super::super::super::people_field::{DIALOG_WINDOWS, PeopleFields, accepts_of, dialog_field, egui_id};
use super::*;

/// The field the people go in (dialog window 0's `forward`).
pub(crate) const FORWARD_FIELD: &str = "forward";

/// Who a meeting is forwarded to.
#[derive(Clone, Debug)]
pub struct ForwardForm {
    pub uid: String,
    /// Whose copy of the meeting (the account of the event shown).
    pub account: String,
    /// The calendar of that copy (the one clicked); empty: the account's own.
    pub calendar: String,
    /// The occurrence of a series that's forwarded alone.
    pub occurrence: Option<i64>,
    pub summary: String,
    /// The contacts field's text.
    pub to: String,
    pub error: Option<String>,
}

impl ForwardForm {
    pub fn new(uid: &str, copy: &EventCopy, summary: &str, occurrence: Option<i64>) -> Box<ForwardForm> {
        Box::new(ForwardForm {
            uid: uid.to_string(),
            account: copy.account.clone(),
            calendar: copy.calendar.clone(),
            occurrence,
            summary: summary.to_string(),
            to: String::new(),
            error: None,
        })
    }

    /// The parameters of `invite.forward` for the people the field settled on.
    pub fn params(&self) -> serde_json::Value {
        let mut p = json!({"uid": self.uid, "account": self.account, "to": self.to});
        if let Some(at) = self.occurrence {
            p["occurrence"] = json!(at);
        }
        if !self.calendar.trim().is_empty() {
            p["calendar"] = json!(self.calendar);
        }
        p
    }
}

/// The dialog; whether it stays open.
pub fn forward(ui: &mut Ui, f: &mut ForwardForm, s: &Session, people: &mut PeopleFields, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(460.0);
    crate::dialogs::title(ui, t, "Forward meeting");
    ui.add(egui::Label::new(RichText::new(f.summary.as_str()).color(t.dim)).truncate());
    ui.add(
        egui::Label::new(RichText::new(tl!("They are sent the organizer's invitation, and answer to the organizer.")).color(t.dim).small()).wrap(),
    );
    ui.add_space(6.0);
    let field = dialog_field(0, FORWARD_FIELD);
    let account = Some(f.account.as_str());
    people.draw(
        ui,
        t,
        field,
        account,
        accepts_of(FORWARD_FIELD),
        "To",
        "Names <addresses>, separated by ; or ,",
        &mut f.to,
        false,
        true,
        false,
        acts,
    );
    if ui.memory(|m| m.focused().is_none()) {
        ui.memory_mut(|m| m.request_focus(crate::look::people_field::input_id(egui_id(field))));
    }
    // Which person a name means, when several fit (OK waits for the answer).
    people.choice_dialog(ui.ctx(), t, s, DIALOG_WINDOWS, &[FORWARD_FIELD], acts);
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
    let (ok, cancel) = crate::dialogs::buttons(ui, t, "Forward", something && !held);
    if ok {
        acts.push(Action::DialogOk);
    }
    !cancel
}

/// Forward meeting in the ribbon of a meeting someone else organizes, in a calendar the user can
/// write, where its organizer allows it: it asks to whom, as the meeting's menu in the calendar
/// does (a series, which part).
pub(super) fn ribbon_button(ui: &mut Ui, t: &Tokens, f: &EventForm, s: &Session, acts: &mut Vec<Action>) {
    if f.read_only || f.can_invite || f.guests_copy.is_some() {
        return;
    }
    let Some(uid) = f.uid.as_deref() else { return };
    let Some((account, stored)) = s.find_event_copy(&f.copy.account, &f.copy.calendar, uid) else { return };
    let e = &stored.event;
    if e.attendees.is_empty() || !quatrelle_engine::forwarding_allowed(e) {
        return;
    }
    let copy = EventCopy::at(account, &stored.calendar);
    let ask = |occurrence: Option<i64>| Action::Dialog(crate::Dialog::ForwardMeeting(ForwardForm::new(uid, &copy, &e.summary, occurrence)));
    let r = widgets::big_button(ui, Icon::Forward, "Forward meeting", t, true);
    if f.recurring {
        egui::Popup::menu(&r).show(|ui| {
            if ui.button(tl!("Forward this occurrence…")).clicked() {
                acts.push(ask(f.occurrence));
                ui.close();
            }
            if ui.button(tl!("Forward the series…")).clicked() {
                acts.push(ask(None));
                ui.close();
            }
        });
    } else if r.clicked() {
        acts.push(ask(None));
    }
}
