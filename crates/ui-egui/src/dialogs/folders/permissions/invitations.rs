// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Dialogs: the calendars shared with an account's owner that its CalDAV server holds until they
//! answer (Calendar › Home › Open calendar): who shares which, their whole address, whether it
//! could be changed too; accepted or declined one by one.

use quatrelle_engine::model::job::ShareInvitation;

use super::*;

/// Who shares it, and which calendar.
fn invited_text(i: &ShareInvitation) -> String {
    let from = if i.from.is_empty() || i.from.eq_ignore_ascii_case(&i.address) { i.address.clone() } else { format!("{} <{}>", i.from, i.address) };
    if i.calendar.is_empty() {
        tf!("{who} shares a calendar with you", who = from)
    } else {
        tf!("{who} shares the calendar “{calendar}” with you", who = from, calendar = i.calendar)
    }
}

/// Open the window, the account's server asked.
pub(crate) fn open_invitations(account: &str, acts: &mut Vec<Action>) {
    acts.push(Action::Run("calendar.invitations", json!({"account": account})));
    acts.push(Action::Dialog(Dialog::Invitations));
}

pub(crate) fn draw_invitations(ui: &mut Ui, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(520.0_f32.min(ui.ctx().content_rect().width() - 80.0));
    title(ui, t, "Calendars shared with me");
    let Some(v) = &s.invitations else {
        ui.label(RichText::new(tl!("The invitations aren't open any more.")).color(t.dim));
        return close_row(ui);
    };
    let email = s.account(&v.account).map(|a| a.config.email.clone()).unwrap_or_default();
    ui.label(RichText::new(email).color(t.dim));
    ui.add_space(6.0);
    let busy = v.loading || v.answering.is_some();
    if busy {
        ui.horizontal(|ui| {
            ui.spinner();
            let what = if v.loading { tl!("Reading the invitations on the server…") } else { tl!("Giving the server your answer…") };
            ui.label(RichText::new(what).color(t.dim));
        });
    }
    said(ui, t, v.error.as_ref());
    if let Some(a) = &v.answered {
        let what = if a.accept {
            tl!("Accepted: the calendar comes with the sync that just started.")
        } else {
            tl!("Declined: the server has your answer.")
        };
        ui.add(egui::Label::new(RichText::new(what).color(t.text)).wrap());
        ui.add_space(4.0);
    }
    if let Some(read) = &v.read {
        if read.by_itself {
            let what = tl!("This server doesn't wait for an answer: a calendar shared with you shows up at the next sync.");
            ui.add(egui::Label::new(RichText::new(what).color(t.dim)).wrap());
        } else if read.waiting.is_empty() && read.unread == 0 {
            ui.label(RichText::new(tl!("No calendar waits for your answer.")).color(t.dim));
        }
        if !read.waiting.is_empty() {
            let what =
                tl!("Once accepted, a calendar's name says who it's from, and the reminders of its appointments ring here like those of your own.");
            ui.add(egui::Label::new(RichText::new(what).color(t.dim)).wrap());
            ui.add_space(4.0);
        }
        egui::ScrollArea::vertical().max_height(320.0).auto_shrink([false, true]).show(ui, |ui| {
            for i in &read.waiting {
                egui::Frame::new().fill(t.hover).corner_radius(6.0).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    let who = invited_text(i);
                    ui.add(egui::Label::new(RichText::new(who.as_str()).strong()).wrap());
                    let what = if i.write { tl!("You could read it and change it.") } else { tl!("You could read it, not change it.") };
                    ui.label(RichText::new(what).color(t.dim));
                    ui.horizontal(|ui| {
                        for (label, accept) in [(crate::i18n::tc("share", "Accept"), true), (crate::i18n::tc("share", "Decline"), false)] {
                            let r = ui.add_enabled(!busy, egui::Button::new(label));
                            // Each button says which calendar it answers for.
                            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, !busy, format!("{label}: {who}")));
                            if r.clicked() {
                                acts.push(Action::Run("calendar.answerInvitation", json!({"id": i.uid, "accept": accept})));
                            }
                        }
                    });
                });
                ui.add_space(4.0);
            }
        });
        if read.more {
            ui.add(egui::Label::new(RichText::new(tl!("The server holds more: answer these, then read again.")).color(t.dim).small()).wrap());
        }
        if read.unread > 0 {
            let what = tf!("Invitations that can't be read here: {n}. Answer them on the server's own page.", n = read.unread);
            ui.add(egui::Label::new(RichText::new(what).color(t.warn)).wrap());
        }
    }
    button_row(ui, |ui| {
        let shut = ui.button(tl!("Close")).clicked();
        if ui.add_enabled(!busy, egui::Button::new(tl!("Read again"))).clicked() {
            acts.push(Action::Run("calendar.invitations", json!({"account": v.account})));
        }
        if shut {
            acts.push(Action::Run("calendar.closeInvitations", json!({})));
        }
        !shut
    })
}
