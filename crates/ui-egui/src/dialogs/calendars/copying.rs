// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Folder › Copy calendar: which of the user's own calendars takes a copy of another's
//! appointments, how many go, and what a copy leaves behind (its guests: nobody is told);
//! `calendar.copy` does it. And Folder › Calendar properties: what Quatrelle knows of a calendar.

use quatrelle_engine::CopyRefusal;
use quatrelle_engine::model::pim::{CalendarInfo, LOCAL, teams::one_line};

use super::*;

/// The calendar copied, and the one chosen to take the copies.
#[derive(Clone, Debug)]
pub struct CopyCalendarForm {
    pub account: String,
    pub calendar: String,
    pub name: String,
    /// The calendars that take copies (account, calendar id, name as listed).
    pub targets: Vec<(String, String, String)>,
    pub target: usize,
    pub error: Option<String>,
}

/// A calendar's name as a dialog says it (one line; "Calendar" for the one on this computer).
fn shown_name(c: &CalendarInfo) -> String {
    if c.id == LOCAL { tl!("Calendar").to_string() } else { one_line(crate::i18n::calendar(&c.name)) }
}

/// Why the copy can't be made, as the dialog says it.
fn refusal_text(r: CopyRefusal) -> &'static str {
    match r {
        CopyRefusal::Same => tl!("Choose another calendar to copy into"),
        CopyRefusal::Target => tl!("Appointments are copied only into a calendar of your own that takes new ones"),
        CopyRefusal::Empty => tl!("This calendar has no appointment to copy"),
        CopyRefusal::TooMany => tl!("This calendar has too many appointments to copy at once"),
    }
}

impl Dialog {
    /// Copy calendar: `c`'s appointments, into one of the user's own calendars that takes them.
    pub fn copy_calendar(s: &Session, account: &str, c: &CalendarInfo) -> Dialog {
        let several = s.accounts.len() > 1;
        let mut targets = Vec::new();
        for a in &s.accounts {
            for t in s.ordered_calendars(&a.config.id) {
                if (a.config.id == account && t.id == c.id) || !s.calendar_takes_copies(&a.config.id, &t.id) {
                    continue;
                }
                let name = shown_name(t);
                targets.push((a.config.id.clone(), t.id.clone(), if several { format!("{name} · {}", a.config.email) } else { name }));
            }
        }
        Dialog::CopyCalendar(Box::new(CopyCalendarForm {
            account: account.to_string(),
            calendar: c.id.clone(),
            name: shown_name(c),
            targets,
            target: 0,
            error: None,
        }))
    }
}

pub(in crate::dialogs) fn draw_copy(ui: &mut Ui, f: &mut CopyCalendarForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(440.0);
    title(ui, t, "Copy calendar");
    ui.label(RichText::new(tf!("The appointments of {calendar} go into:", calendar = f.name)).color(t.dim));
    ui.add_space(4.0);
    let chosen = f.targets.get(f.target).cloned();
    let name = chosen.as_ref().map(|c| c.2.clone()).unwrap_or_else(|| tl!("No calendar of your own takes new appointments").to_string());
    egui::ComboBox::from_id_salt("copy-calendar-into").width(320.0).selected_text(name).show_ui(ui, |ui| {
        for (i, c) in f.targets.iter().enumerate() {
            ui.selectable_value(&mut f.target, i, &c.2);
        }
    });
    let can = chosen.as_ref().map(|(a, c, _)| s.calendar_copy((&f.account, &f.calendar), (a, c)));
    ui.add_space(6.0);
    match &can {
        Some(Ok(n)) => {
            ui.label(RichText::new(tf!("{n} appointments", n = n)).color(t.text));
        }
        Some(Err(r)) => {
            ui.label(RichText::new(refusal_text(*r)).color(t.danger).small());
        }
        None => {}
    }
    let about = tl!(
        "Each copy is an appointment of your own, without its guests: nobody is invited or told. A series keeps its rule; occurrences changed one by one come back as the rule has them."
    );
    ui.add(egui::Label::new(RichText::new(about).color(t.faint).small()).wrap());
    if let Some(e) = &f.error {
        ui.add(egui::Label::new(RichText::new(e.as_str()).color(t.danger).small()).wrap());
    }
    let ready = matches!(can, Some(Ok(_)));
    let (ok, cancel) = buttons(ui, t, "Copy", ready);
    if ok
        && ready
        && let Some((account, calendar, _)) = chosen
    {
        f.error = None;
        acts.push(Action::Submit(
            "calendar.copy",
            json!({"account": f.account, "calendar": f.calendar, "toAccount": account, "toCalendar": calendar}),
        ));
    }
    !cancel
}

/// Calendar properties: its name, account, whose it is, its group, whether it can be changed
/// here, how many appointments this computer keeps of it, and where its colour comes from.
pub(in crate::dialogs) fn draw_properties(ui: &mut Ui, account: &str, calendar: &str, s: &Session, t: &Tokens) -> bool {
    ui.set_width(400.0);
    let Some((p, c)) = s.pim.get(account).and_then(|p| p.calendars.iter().find(|c| c.id == calendar).map(|c| (p, c))) else {
        title(ui, t, "Calendar properties");
        ui.label(RichText::new(tl!("This calendar is no longer listed.")).color(t.dim));
        return close_row(ui);
    };
    title(ui, t, &tf!("{folder} Properties", folder = shown_name(c)));
    let kind = if c.id == LOCAL {
        tl!("Kept on this computer")
    } else if quatrelle_engine::model::pim::is_web_calendar(&c.id) {
        tl!("Subscribed to by its link")
    } else if c.id.starts_with("public:") {
        tl!("A public folder's")
    } else if c.not_own || quatrelle_engine::model::pim::shared_calendar_owner(&c.id).is_some() {
        tl!("Someone else's, shared with you")
    } else {
        tl!("Your own")
    };
    let events = p.events.iter().filter(|e| e.calendar == c.id && e.event.recurrence_id.is_none()).count();
    let color = if s.chosen_color(account, &c.id).is_some() { tl!("Chosen on this computer") } else { tl!("Automatic") };
    let rows = [
        (tl!("Account"), s.account(account).map(|a| a.config.email.clone()).unwrap_or_default()),
        (tl!("Whose"), kind.to_string()),
        (tl!("Calendar group"), if c.group.is_empty() { tl!("My calendars").to_string() } else { one_line(&c.group) }),
        (tl!("Changes"), if c.read_only { tl!("Read only") } else { tl!("Can be changed") }.to_string()),
        (tl!("Appointments on this computer"), events.to_string()),
        (tl!("Color"), color.to_string()),
    ];
    egui::Grid::new("calendar-props").num_columns(2).spacing(vec2(16.0, 6.0)).show(ui, |ui| {
        for (label, value) in rows {
            ui.label(RichText::new(label).color(t.dim));
            ui.label(value);
            ui.end_row();
        }
    });
    ui.add_space(8.0);
    close_row(ui)
}
