// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Proposing a new time for a meeting the user is invited to (issue #238), from its card or its
//! menu in the calendar: the new start and end, and the answer that goes with them (tentative, or
//! a decline). `invite.propose` sends the organizer the proposal rather than the answer. Also the
//! organizer's side: a guest's proposal taken opens the meeting at that time, to be sent as any
//! change is.

use quatrelle_engine::Proposal;
use quatrelle_engine::model::MessageKey;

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
    /// What was last sent: a refusal is said until the time or the answer changes from it.
    pub sent: Option<Value>,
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
            sent: None,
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
    // A refusal is for what was sent: gone once the time or the answer is changed.
    if f.error.is_some() && f.sent.as_ref() != Some(&f.params()) {
        f.error = None;
    }
    if let Some(e) = &f.error {
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new(e.as_str()).color(t.danger).small()).wrap());
    }
    footer_rule(ui, t);
    let mut keep = true;
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 32.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if widgets::accent_button(ui, Icon::Clock, "Propose new time", t, true).clicked() || crate::dialogs::enter(ui) {
            f.sent = Some(f.params());
            acts.push(Action::Submit("invite.propose", f.params()));
        }
        if ui.button(tl!("Cancel")).clicked() {
            keep = false;
        }
    });
    keep
}

/// Accept proposal on the card of a guest's proposal (`key`'s), as Outlook takes one: the
/// user's meeting opened in its form at the time proposed, for its organizer to send as an
/// update (the proposal's message then goes the way of an answered invitation). One occurrence
/// of a series, which its form doesn't change alone, or a meeting the form would find in another
/// of the user's accounts, is asked about first instead, naming the meeting, its new time and
/// who is told. Nothing moves nor goes before either.
pub fn accepted_proposal(s: &Session, key: &MessageKey, proposal: &Proposal) -> Dialog {
    if proposal.occurrence.is_none()
        && let Some(kept) = proposal.kept.as_deref()
        && let Some((account, stored)) = s.find_event(kept)
        && account == proposal.account
        && let all_day = stored.event.all_day
        && let Some(Dialog::Event(mut form)) = Dialog::open_event(s, kept, stored.event.start)
    {
        // An all-day meeting's end is the day after its last, where its form has the last.
        let (start, end) = if all_day { (s.clock.utc(proposal.start), s.clock.utc(proposal.end - 86_400)) } else { (proposal.start, proposal.end) };
        form.set_times(s, start, end);
        form.proposal_mail = Some(key.clone());
        return Dialog::Event(form);
    }
    let when = format!("{} – {}", crate::i18n::date(&dates::full_time(proposal.start, &s.clock)), crate::calendar::hm(proposal.end, s));
    Dialog::AcceptProposal(Box::new(AcceptProposalAsk {
        key: key.clone(),
        meeting: proposal.meeting.clone(),
        when,
        occurrence: proposal.occurrence.is_some(),
        guests: proposal.guests.clone(),
        error: None,
    }))
}

/// Accept proposal asked about first ([`accepted_proposal`]).
#[derive(Clone, Debug)]
pub struct AcceptProposalAsk {
    /// The proposal's message: taken only while it's the one open (its window's, or the reading
    /// pane's).
    pub key: MessageKey,
    pub meeting: String,
    /// The time proposed, as the card writes it.
    pub when: String,
    /// One occurrence of a series moves, not all of it.
    pub occurrence: bool,
    /// Who is told of the change.
    pub guests: Vec<String>,
    pub error: Option<String>,
}

/// The question; whether it stays open. Yes runs `invite.acceptProposal`.
pub fn accept_proposal(ui: &mut Ui, f: &mut AcceptProposalAsk, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(460.0);
    form_header(ui, t, Ok(Icon::Done), "Accept proposal");
    let line = if f.occurrence {
        tf!("This occurrence of “{meeting}” moves to {when}.", meeting = f.meeting, when = f.when)
    } else {
        tf!("“{meeting}” moves to {when}.", meeting = f.meeting, when = f.when)
    };
    ui.add(egui::Label::new(RichText::new(line).color(t.text)).wrap());
    if !f.guests.is_empty() {
        ui.add_space(4.0);
        egui::ScrollArea::vertical().max_height(120.0).show(ui, |ui| {
            let told = tf!("Its guests are told of the change: {guests}", guests = f.guests.join("; "));
            ui.add(egui::Label::new(RichText::new(told).color(t.dim)).wrap());
        });
    }
    if let Some(e) = &f.error {
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new(e.as_str()).color(t.danger).small()).wrap());
    }
    footer_rule(ui, t);
    let mut keep = true;
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 32.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if widgets::accent_button(ui, Icon::Done, "Accept proposal", t, true).clicked() || crate::dialogs::enter(ui) {
            if s.reading.as_ref().is_some_and(|r| r.key == f.key) {
                acts.push(Action::Submit("invite.acceptProposal", json!({})));
            } else {
                f.error = Some(crate::i18n::error("this message proposes no new time"));
            }
        }
        if ui.button(tl!("Cancel")).clicked() {
            keep = false;
        }
    });
    keep
}
