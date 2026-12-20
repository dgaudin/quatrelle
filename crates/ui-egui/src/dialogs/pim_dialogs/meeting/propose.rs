// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Proposing a new time for a meeting the user is invited to (issue #238), from its card or its
//! menu in the calendar: the new start and end, and the answer that goes with them (tentative, or
//! a decline). `invite.propose` sends the organizer the proposal rather than the answer. Also the
//! organizer's side: a guest's proposal taken opens the meeting at that time, to be sent as any
//! change is.

use quatrelle_engine::Proposal;

use super::*;

/// The new time being asked of the user.
#[derive(Clone, Debug)]
pub struct ProposeForm {
    /// The meeting in the calendar; `None`: the invitation open in the reading pane.
    pub uid: Option<String>,
    pub summary: String,
    /// `tentative` or `declined`: the answer the proposal goes with.
    pub answer: &'static str,
    /// An all-day meeting is proposed a day, and keeps its length.
    pub all_day: bool,
    /// Local `YYYY-MM-DD` and `HH:MM`, as the date and time boxes keep them.
    pub date: String,
    pub start: String,
    pub end_date: String,
    pub end: String,
    pub error: Option<String>,
}

impl ProposeForm {
    /// The form for the meeting held `start` to `end`, to begin with at its own time.
    pub fn new(uid: Option<&str>, summary: &str, answer: &'static str, all_day: bool, start: i64, end: i64, s: &Session) -> Box<ProposeForm> {
        // An all-day meeting's end is the day after its last.
        let (start, end) = if all_day { (s.clock.utc(start), s.clock.utc(end - 86_400)) } else { (start, end) };
        Box::new(ProposeForm {
            uid: uid.map(str::to_string),
            summary: summary.to_string(),
            answer,
            all_day,
            date: local_date(start, s),
            start: local_time(start, s),
            end_date: local_date(end, s),
            end: local_time(end, s),
            error: None,
        })
    }

    /// The parameters of `invite.propose`.
    pub fn params(&self) -> Value {
        let mut p = json!({"answer": self.answer});
        if self.all_day {
            p["start"] = json!(self.date.trim());
        } else {
            p["start"] = json!(format!("{}T{}", self.date.trim(), self.start.trim()));
            p["end"] = json!(format!("{}T{}", self.end_date.trim(), self.end.trim()));
        }
        if let Some(uid) = &self.uid {
            p["uid"] = json!(uid);
        }
        p
    }
}

/// The dialog; whether it stays open.
pub fn propose(ui: &mut Ui, f: &mut ProposeForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(460.0);
    form_header(ui, t, Ok(Icon::Clock), "Propose new time");
    ui.add(egui::Label::new(RichText::new(f.summary.as_str()).color(t.dim)).truncate());
    ui.add_space(6.0);
    let today = dates::today(&s.clock);
    form_row(ui, t, true, Some(Icon::Clock), "Starts", |ui| {
        super::super::pickers::date(ui, t, "propose-date", &mut f.date, today);
        if !f.all_day {
            super::super::pickers::time(ui, t, &mut f.start);
        }
    });
    if !f.all_day {
        form_row(ui, t, true, None, "Ends", |ui| {
            super::super::pickers::date(ui, t, "propose-end-date", &mut f.end_date, today);
            super::super::pickers::time(ui, t, &mut f.end);
        });
    }
    ui.horizontal(|ui| {
        ui.label(RichText::new(tl!("Your answer:")).color(t.dim));
        ui.selectable_value(&mut f.answer, "tentative", tl!("Tentative"));
        ui.selectable_value(&mut f.answer, "declined", tl!("Decline"));
    });
    if let Some(e) = &f.error {
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new(e.as_str()).color(t.danger).small()).wrap());
    }
    footer_rule(ui, t);
    let mut keep = true;
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 32.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if widgets::accent_button(ui, Icon::Clock, "Propose new time", t, true).clicked() || crate::dialogs::enter(ui) {
            acts.push(Action::Submit("invite.propose", f.params()));
        }
        if ui.button(tl!("Cancel")).clicked() {
            keep = false;
        }
    });
    keep
}

/// The user's meeting `uid` opened at the time a guest proposes, for the organizer to send as an
/// update; nothing is sent or changed until then. `None` when the calendar has no such meeting.
pub fn accepted_proposal(s: &Session, uid: &str, proposal: &Proposal) -> Option<Dialog> {
    let (_, kept) = s.find_event(uid)?;
    let all_day = kept.event.all_day;
    let Some(Dialog::Event(mut form)) = Dialog::open_event(s, uid, kept.event.start) else { return None };
    // An all-day meeting's end is the day after its last, where its form has the last.
    let (start, end) = if all_day { (s.clock.utc(proposal.start), s.clock.utc(proposal.end - 86_400)) } else { (proposal.start, proposal.end) };
    form.set_times(s, start, end);
    Some(Dialog::Event(form))
}
