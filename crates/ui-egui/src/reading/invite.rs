// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A meeting invitation in the open message (or an answer to one, or a cancellation): its card,
//! with what can be done with it, and how it fits the calendar.

use super::*;

mod for_someone;
pub(crate) use for_someone::whole_name;

/// The day an all-day invitation falls on, as the interface writes it. The weekday and the day
/// are cut out of the English text before it is translated: a translated day can hold spaces
/// (Korean writes `2026. 10. 14.`).
pub(crate) fn all_day_label(clock: &dates::Clock, start: i64) -> String {
    let english = dates::full_time(clock.utc(start), clock);
    crate::i18n::date(&english.split(' ').take(2).collect::<Vec<_>>().join(" "))
}

/// A meeting invitation (or an answer to one, or a cancellation) carried by the message.
pub(super) fn invite_card(s: &Session, st: &mut UiState, ui: &mut Ui, key: &MessageKey, acts: &mut Vec<Action>) {
    // Only its text is here: the invitation, in the whole message to come, can't be read yet, and
    // a "none" kept now would outlast its coming, until the calendar next changed.
    if s.text_first(key) {
        return;
    }
    // Worked out once per message (the reading pane's and each window's) and calendar change.
    let kept = st.invite.iter().find(|(k, rev, _)| k == key && *rev == s.pim_revision).map(|(_, _, i)| i.clone());
    let invite = match kept {
        Some(i) => i,
        None => {
            let i = s.invite();
            st.invite.retain(|(k, _, _)| k != key);
            if st.invite.len() >= 8 {
                st.invite.remove(0);
            }
            st.invite.push((key.clone(), s.pim_revision, i.clone()));
            i
        }
    };
    let Some(inv) = invite else { return };
    let t = st.tokens;
    let e = &inv.event;
    egui::Frame::new().fill(t.accent_soft).corner_radius(8).inner_margin(Margin::same(12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
            icons::paint(ui.painter(), r, Icon::Calendar, t.accent);
            ui.vertical(|ui| {
                ui.label(RichText::new(&e.summary).font(theme::bold(15.0)).color(t.text));
                let when = if e.all_day {
                    all_day_label(&s.clock, e.start)
                } else {
                    format!("{} – {}", crate::i18n::date(&dates::full_time(e.start, &s.clock)), crate::calendar::hm(e.end, s))
                };
                ui.label(RichText::new(when).color(t.dim));
                if !e.location.is_empty() {
                    ui.label(RichText::new(&e.location).color(t.dim));
                }
            });
        });
        ui.add_space(6.0);
        // Received for someone else: for whom, first, and only what can be done in their name.
        if !inv.organized && !for_someone::whose_card(ui, &inv, key, &t, acts) {
            return;
        }
        // One that can't be taken in says why, and offers nothing to do.
        if let Some(why) = inv.problem {
            let text = match why {
                InviteProblem::NotFromOrganizer => tl!("This update wasn't sent by the meeting's organizer, so it can't change your calendar."),
                InviteProblem::NotFromGuest => tl!("This answer wasn't sent by the guest it's from, so it can't be recorded."),
                InviteProblem::OutOfDate => tl!("This invitation is out of date: your calendar has a newer version."),
            };
            ui.label(RichText::new(text).color(t.danger));
            return;
        }
        match inv.method.as_str() {
            "REQUEST" => {
                sent_by(ui, &inv, &t);
                ui.horizontal_wrapped(|ui| {
                    // The user's own meeting (an invitation they sent): nothing to answer,
                    // forward or propose; it changes in its form.
                    if !inv.organized {
                        if let Some(c) = crate::pim_dialogs::answer_said(&inv.answer) {
                            ui.label(RichText::new(tl!(c)).color(t.text));
                        }
                        for (label, code, icon) in crate::pim_dialogs::ANSWERS {
                            let r = widgets::pill_button(ui, icon, label, &t);
                            egui::Popup::menu(&r).show(|ui| {
                                let form = crate::pim_dialogs::AnswerForm::invitation(key, &e.summary, code);
                                crate::pim_dialogs::answer_choices(ui, &form, false, acts);
                            });
                        }
                        // Passed on to someone else, where the organizer allows it (issue #234).
                        if quatrelle_engine::forwarding_allowed(e) && widgets::pill_button(ui, Icon::Forward, "Forward", &t).clicked() {
                            let form =
                                crate::pim_dialogs::ForwardForm::new(&e.uid, &crate::pim_dialogs::EventCopy::at(&key.account, ""), &e.summary, None);
                            acts.push(Action::Dialog(crate::Dialog::ForwardMeeting(form)));
                        }
                        // A new time proposed to the organizer, with a maybe or a decline (issue #238),
                        // for one meeting or one occurrence: never a whole series, as in Outlook.
                        let series = quatrelle_engine::model::ical::is_series(e) && e.recurrence_id.is_none();
                        if quatrelle_engine::proposals_allowed(e) && !series {
                            ui.menu_button((widgets::menu_icon(Some(Icon::Clock)), tl!("Propose new time")), |ui| {
                                for (label, answer) in [("Tentative", "tentative"), ("Decline", "declined")] {
                                    if ui.button(tl!(label)).clicked() {
                                        let form = crate::pim_dialogs::ProposeForm::new(None, &e.summary, answer, e.all_day, e.start, e.end, s);
                                        acts.push(Action::Dialog(crate::Dialog::ProposeTime(form)));
                                        ui.close();
                                    }
                                }
                            });
                        }
                    }
                    if inv.in_calendar && ui.link(tl!("Show in calendar")).clicked() {
                        show_day(e.start, s, acts);
                    }
                });
            }
            "CANCEL" => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(tl!("This event was cancelled.")).color(t.danger));
                    if inv.in_calendar {
                        if widgets::pill_button(ui, Icon::Delete, "Remove from calendar", &t).clicked() {
                            acts.push(Action::Run("invite.apply", json!({})));
                        }
                    } else if !inv.organized && s.cancellation_goes(key) {
                        // Out of the calendar already: said, and its mail put away all the same.
                        ui.label(RichText::new(tl!("The meeting isn't in your calendar.")).color(t.dim));
                        if widgets::pill_button(ui, Icon::Delete, "Delete", &t).clicked() {
                            acts.push(Action::Run("invite.apply", json!({})));
                        }
                    }
                });
            }
            // A guest's proposal of a new time for the user's meeting: taken, the meeting is opened at
            // that time, to be sent as any change is (nothing goes before).
            "COUNTER" => {
                let who = inv.proposal.as_ref().map(|p| p.who.clone()).or_else(|| inv.replier.as_ref().map(|r| r.email.clone())).unwrap_or_default();
                let Some(p) = &inv.proposal else {
                    ui.label(RichText::new(tf!("{name} answered.", name = who)).color(t.text));
                    return;
                };
                let when = if e.all_day {
                    all_day_label(&s.clock, p.start)
                } else {
                    format!("{} – {}", crate::i18n::date(&dates::full_time(p.start, &s.clock)), crate::calendar::hm(p.end, s))
                };
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(tf!("{name} proposes a new time: {when}", name = who, when = when)).color(t.text));
                    if inv.recorded {
                        ui.label(RichText::new(tl!("The meeting is at that time already.")).color(t.dim));
                    } else if !inv.in_calendar {
                        // Deleted since, or never this account's: nothing to move, and why.
                        ui.label(RichText::new(tl!("The meeting isn't in your calendar.")).color(t.dim));
                    } else if widgets::pill_button(ui, Icon::Done, "Accept proposal", &t).clicked() {
                        // The meeting's form at that time, or a question first: nothing moves
                        // nor goes before the user has seen it.
                        acts.push(Action::Dialog(crate::pim_dialogs::accepted_proposal(s, key, p)));
                    }
                });
            }
            // The organizer turned the user's proposal down: said, nothing to do.
            "DECLINECOUNTER" => {
                ui.label(RichText::new(tl!("The organizer didn't take the new time you proposed.")).color(t.text));
            }
            _ => {
                if let Some(who) = &inv.replier {
                    let line = guests_answer(who);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(line).color(t.text));
                        // The calendar has it already (recorded as it arrived): nothing to do.
                        if inv.recorded {
                            ui.label(RichText::new(tl!("Recorded in your calendar.")).color(t.dim));
                        } else if inv.in_calendar && widgets::pill_button(ui, Icon::Calendar, "Record the answer", &t).clicked() {
                            acts.push(Action::Run("invite.apply", json!({})));
                        }
                    });
                }
            }
        }
    });
    ui.add_space(10.0);
}

/// Who wrote an invitation that isn't from its organizer, by their addresses (a name is anyone's to
/// choose).
fn sent_by(ui: &mut Ui, inv: &quatrelle_engine::Invite, t: &Tokens) {
    if let (Some(from), Some(o)) = (&inv.sent_by, &inv.event.organizer) {
        let (sender, organizer) = (widgets::shorten(from, 80), widgets::shorten(o.email.trim(), 80));
        let line = tf!("Sent by {sender}, not by the organizer, {organizer}.", sender = sender, organizer = organizer);
        ui.add(egui::Label::new(RichText::new(line).color(t.text)).wrap());
        ui.add_space(4.0);
    }
}

/// What a guest answered, said.
fn guests_answer(who: &quatrelle_engine::model::ical::Attendee) -> String {
    let name = if who.name.is_empty() { who.email.clone() } else { who.name.clone() };
    match who.partstat.as_str() {
        "ACCEPTED" => tf!("{name} accepted.", name = name),
        "DECLINED" => tf!("{name} declined.", name = name),
        "TENTATIVE" => tf!("{name} said maybe.", name = name),
        _ => tf!("{name} answered.", name = name),
    }
}

/// Show the calendar on the day of a time.
fn show_day(t: i64, s: &Session, acts: &mut Vec<Action>) {
    let c = dates::civil(t, &s.clock);
    acts.push(Action::Run("view.module", json!({"name": "calendar"})));
    acts.push(Action::Run("calendar.view", json!({"mode": "day"})));
    acts.push(Action::Run("calendar.goto", json!({"date": format!("{:04}-{:02}-{:02}", c.year, c.month, c.day)})));
}
