// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Home › Email calendar: which of the user's own calendars, and which days (typed, picked in a
//! month, or one of a few stretches from today), private appointments and the appointments' notes
//! in or not (out at first). OK writes a new message with the calendar file attached
//! (`calendar.sendByMail`), for the user to address and send: nothing goes by itself.

use quatrelle_engine::model::pim::{LOCAL, teams::one_line};

use super::super::pim_dialogs::pickers;
use super::*;

/// The calendar and the days to send.
#[derive(Clone, Debug)]
pub struct SendCalendarForm {
    /// The calendars that may be sent: account, calendar id, name as listed (its account's
    /// address after it when there are several), and its name alone.
    pub calendars: Vec<(String, String, String, String)>,
    pub calendar: usize,
    /// The first and the last day, `YYYY-MM-DD`, both included.
    pub from: String,
    pub to: String,
    /// Private appointments go too, and the appointments' notes and links to join them online.
    pub private: bool,
    pub notes: bool,
    pub error: Option<String>,
}

impl Dialog {
    /// Email calendar: the user's own calendars to choose from (the first one shown first), the
    /// days the calendar shows.
    pub fn send_calendar(s: &Session) -> Dialog {
        let several = s.accounts.len() > 1;
        let mut calendars = Vec::new();
        for a in &s.accounts {
            for c in s.ordered_calendars(&a.config.id) {
                if !s.calendar_mailable(&a.config.id, &c.id) || s.calendar_removed(&a.config.id, &c.id) {
                    continue;
                }
                let name = if c.id == LOCAL { tl!("Calendar").to_string() } else { one_line(crate::i18n::calendar(&c.name)) };
                let listed = if several { format!("{name} · {}", a.config.email) } else { name.clone() };
                calendars.push((a.config.id.clone(), c.id.clone(), listed, name));
            }
        }
        let calendar = calendars.iter().position(|(a, c, _, _)| s.calendar_shown(a, c)).unwrap_or(0);
        let (d0, d1) = s.cal_days();
        Dialog::SendCalendar(Box::new(SendCalendarForm {
            calendars,
            calendar,
            from: pickers::text_of(d0),
            to: pickers::text_of((d1 - 1).max(d0)),
            private: false,
            notes: false,
            error: None,
        }))
    }
}

/// The dialog itself.
pub(in crate::dialogs) fn draw_send(ui: &mut Ui, f: &mut SendCalendarForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(460.0);
    title(ui, t, "Email calendar");
    let about = tl!("Your appointments on the days chosen go in a calendar file, on a new message for you to address and send.");
    ui.add(egui::Label::new(RichText::new(about).color(t.dim)).wrap());
    ui.add_space(8.0);
    let today = quatrelle_engine::model::dates::today(&s.clock);
    egui::Grid::new("send-calendar").num_columns(2).spacing(vec2(12.0, 8.0)).show(ui, |ui| {
        ui.label(RichText::new(tl!("Calendar")).color(t.dim));
        let name = f.calendars.get(f.calendar).map(|c| c.2.clone()).unwrap_or_default();
        egui::ComboBox::from_id_salt("send-calendar-which").width(300.0).selected_text(name).show_ui(ui, |ui| {
            for (i, c) in f.calendars.iter().enumerate() {
                ui.selectable_value(&mut f.calendar, i, &c.2);
            }
        });
        ui.end_row();
        ui.label(RichText::new(tl!("From")).color(t.dim));
        pickers::date(ui, t, "send-calendar-from", &mut f.from, today);
        ui.end_row();
        ui.label(RichText::new(tl!("To")).color(t.dim));
        pickers::date(ui, t, "send-calendar-to", &mut f.to, today);
        ui.end_row();
    });
    // A few stretches from today, as Outlook's date range offers them.
    ui.horizontal_wrapped(|ui| {
        for (label, first, last) in [("Today", 0, 0), ("Tomorrow", 1, 1), ("Next 7 days", 0, 6), ("Next 30 days", 0, 29)] {
            if ui.small_button(tl!(label)).clicked() {
                f.from = pickers::text_of(today + first);
                f.to = pickers::text_of(today + last);
            }
        }
    });
    ui.add_space(4.0);
    ui.checkbox(&mut f.private, tl!("Include private appointments"));
    ui.checkbox(&mut f.notes, tl!("Include their notes and the links to join them online"));
    ui.label(RichText::new(tl!("No guest's address goes with the appointments.")).color(t.faint).small());
    let days = pickers::day_of(&f.from).zip(pickers::day_of(&f.to));
    let wrong = match days {
        None => Some(tl!("Type the days as YYYY-MM-DD")),
        Some((a, b)) if b < a => Some(tl!("The last day comes before the first")),
        Some((a, b)) if b - a >= quatrelle_engine::CALENDAR_MAIL_DAYS => Some(tl!("Choose three years at most")),
        Some(_) => None,
    };
    if let Some(w) = wrong {
        ui.label(RichText::new(w).color(t.danger).small());
    }
    if let Some(e) = &f.error {
        ui.add(egui::Label::new(RichText::new(e.as_str()).color(t.danger).small()).wrap());
    }
    let chosen = f.calendars.get(f.calendar).cloned();
    let ready = wrong.is_none() && chosen.is_some();
    let (ok, cancel) = buttons(ui, t, "Write message", ready);
    if ok
        && ready
        && let Some((account, calendar, _, name)) = chosen
    {
        f.error = None;
        let subject = if f.from == f.to {
            tf!("{calendar}, {day}", calendar = name, day = f.from)
        } else {
            tf!("{calendar}, {from} to {to}", calendar = name, from = f.from, to = f.to)
        };
        acts.push(Action::Submit(
            "calendar.sendByMail",
            json!({"account": account, "calendar": calendar, "from": f.from.trim(), "to": f.to.trim(), "private": f.private, "notes": f.notes, "subject": subject}),
        ));
    }
    !cancel
}
