// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The menu a right click on an appointment opens, anywhere in the grid: open it, join its
//! meeting; from a guest's copy of the user's own meeting, open the user's; in a calendar the
//! user can write, answer it, how it shows, its categories, private, delete it; a meeting its organizer called off, remove it from the calendar. How it shows,
//! its categories and private tell no one (`"send": false`); on a series they change the series,
//! as its window does.

use egui::{Button, RichText, Ui};
use quatrelle_engine::model::ical::{CalEvent, ShowAs};
use quatrelle_engine::{AgendaItem, Session, forwarding_allowed, proposals_allowed};
use serde_json::json;

use super::pick;
use super::{Pick, open};
use crate::dialogs::pim_dialogs::{AnswerForm, EventCopy, ForwardForm, ProposeForm, all_categories, answer_choices, open_own, show_as_label};
use crate::icons::Icon;
use crate::{Action, Dialog, theme, widgets};

/// Whether the user may change `item` here: its calendar isn't read-only. The commands name the
/// item's calendar ([`EventCopy`]): a colleague's copy of a meeting the user also has changes,
/// not the user's.
pub(super) fn changeable(s: &Session, item: &AgendaItem) -> bool {
    // A colleague's private one, of which only the time is known here, isn't changed.
    let withheld = item.private && s.find_event_copy(&item.account, &item.calendar, &item.uid).is_some_and(|(a, e)| s.withheld(a, e));
    !withheld && s.pim.get(&item.account).and_then(|p| p.calendars.iter().find(|c| c.id == item.calendar)).is_some_and(|c| !c.read_only)
}

/// The action that deletes `item` (one `occurrence` of a series, or the series itself when
/// `None`): a meeting the user organizes with guests goes through the box asking how the guests
/// are told, unless their server tells them itself (issue #235).
pub(super) fn delete_action(s: &Session, item: &AgendaItem, occurrence: Option<i64>) -> Action {
    let copy = EventCopy::of(item);
    if item.organized && !s.server_tells_guests(&item.account) {
        Action::Dialog(Dialog::CancelMeeting(crate::pim_dialogs::CancelForm::new(&item.uid, &item.summary, occurrence, &copy)))
    } else {
        let mut p = json!({ "uid": item.uid });
        if let Some(at) = occurrence {
            p["occurrence"] = json!(at);
        }
        Action::Run("event.delete", copy.named(p))
    }
}

/// The menu a right click on empty time opens, over the half hour or the days selected: a new
/// appointment there (as Ctrl+N opens it), or a new meeting over it (as Enter does).
pub(super) fn selection_menu(ui: &mut Ui, s: &Session, selection: Option<&Pick>, acts: &mut Vec<Action>) {
    let Some(selection) =
        selection.filter(|p| matches!(p, Pick::Slot { .. } | Pick::Strip { .. } | Pick::Day { .. } | Pick::Days { .. } | Pick::Lane { .. }))
    else {
        return;
    };
    if ui.button((widgets::menu_icon(Some(Icon::CalendarAdd)), tl!("New event"))).clicked() {
        acts.push(pick::new_event(s, Some(selection)));
        ui.close();
    }
    if let Some(meeting) = pick::new_meeting(s, Some(selection))
        && ui.button((widgets::menu_icon(Some(Icon::Video)), tl!("New meeting"))).clicked()
    {
        acts.push(meeting);
        ui.close();
    }
}

/// The menu's entries for `item` (drawn only while it's open: the event is read from here).
pub(super) fn menu(ui: &mut Ui, s: &Session, item: &AgendaItem, acts: &mut Vec<Action>) {
    let copy = EventCopy::of(item);
    let found = s.find_event_copy(&item.account, &item.calendar, &item.uid);
    let event = found.map(|(_, e)| &e.event);
    if ui.button((widgets::menu_icon(Some(Icon::PopOut)), tl!("Open"))).clicked() {
        acts.extend(open(s, item));
        ui.close();
    }
    if let Some(url) = event.and_then(|e| e.join_link())
        && ui.button((widgets::menu_icon(Some(Icon::Video)), tl!("Join meeting"))).clicked()
    {
        acts.push(Action::OpenMeeting(url));
        ui.close();
    }
    // A guest's copy of the user's own meeting: it's changed, and its guests told, on theirs.
    if found.is_some_and(|(account, e)| s.guests_copy(account, e))
        && let Some(own) = open_own(s, &copy, &item.uid, item.occurrence)
        && ui.button((widgets::menu_icon(Some(Icon::Calendar)), tl!("Open in my calendar"))).clicked()
    {
        acts.push(own);
        ui.close();
    }
    if !changeable(s, item) {
        return;
    }
    let uid = item.uid.as_str();
    // Called off by its organizer: kept until removed from here, nothing else to answer or change.
    if item.cancelled() {
        ui.separator();
        if ui.button((widgets::menu_icon(Some(Icon::MeetingCanceled)), tl!("Remove from calendar"))).clicked() {
            acts.push(Action::Run("event.removeCancelled", copy.named(json!({"uid": uid, "occurrence": item.occurrence}))));
            ui.close();
        }
        return;
    }
    // Someone else's meeting: the user's answer, ticked. Another one changes it; the
    // same one goes again (it may have been kept from the organizer).
    if let Some(answer) = &item.answer {
        ui.separator();
        for (label, code, partstat, icon) in [
            ("Accept", "accepted", "ACCEPTED", Icon::Done),
            ("Tentative", "tentative", "TENTATIVE", Icon::Question),
            ("Decline", "declined", "DECLINED", Icon::Close),
        ] {
            let current = answer.eq_ignore_ascii_case(partstat);
            let button = Button::new((widgets::menu_icon(Some(icon)), tl!(label))).selected(current);
            egui::containers::menu::SubMenuButton::from_button(button)
                .ui(ui, |ui| answer_choices(ui, &AnswerForm::meeting(uid, &item.summary, code, &copy), false, acts));
        }
    }
    // Forward and Propose new time, under a line of their own when either is offered.
    let mut section = false;
    forward_entry(ui, s, item, event, &mut section, acts);
    propose_entry(ui, s, item, event, &mut section, acts);
    // Ticked as the event changed is (a series, not an occurrence changed on its own).
    let (show_as, is_private) = event.map_or((item.show_as, item.private), |e| (e.show_as, e.private));
    ui.separator();
    ui.menu_button((widgets::menu_icon(Some(Icon::Clock)), tl!("Show As")), |ui| {
        for x in ShowAs::ALL {
            if ui.add(Button::new((widgets::menu_icon(None), tl!(show_as_label(x)))).selected(show_as == x)).clicked() {
                if x != show_as {
                    acts.push(Action::Run("event.update", copy.named(json!({"uid": uid, "showAs": x.param(), "send": false}))));
                }
                ui.close();
            }
        }
    });
    let has: Vec<String> = event.map(|e| e.categories.clone()).unwrap_or_default();
    let all = all_categories(s, &has);
    ui.add_enabled_ui(!all.is_empty(), |ui| {
        ui.menu_button((widgets::menu_icon(Some(Icon::Tag)), tl!("Categorize")), |ui| {
            let dark = ui.visuals().dark_mode;
            for (name, color) in &all {
                let mut on = has.iter().any(|c| c.eq_ignore_ascii_case(name));
                let c = theme::category_color(*color, dark);
                if ui.checkbox(&mut on, RichText::new(format!("● {name}")).color(c)).changed() {
                    let mut list: Vec<String> = has.iter().filter(|x| !x.eq_ignore_ascii_case(name)).cloned().collect();
                    if on {
                        list.push(name.clone());
                    }
                    acts.push(Action::Run("event.update", copy.named(json!({"uid": uid, "categories": list, "send": false}))));
                    ui.close();
                }
            }
        });
    });
    if ui.add(Button::new((widgets::menu_icon(Some(Icon::Lock)), tl!("Private"))).selected(is_private)).clicked() {
        acts.push(Action::Run("event.update", copy.named(json!({"uid": uid, "private": !is_private, "send": false}))));
        ui.close();
    }
    ui.separator();
    // A series asks which: this occurrence or all of it.
    if item.recurring {
        ui.menu_button((widgets::menu_icon(Some(Icon::Delete)), tl!("Delete")), |ui| {
            if ui.button((widgets::menu_icon(Some(Icon::Delete)), tl!("Delete this occurrence"))).clicked() {
                acts.push(delete_action(s, item, Some(item.occurrence)));
                ui.close();
            }
            if ui.button((widgets::menu_icon(Some(Icon::Delete)), tl!("Delete the series"))).clicked() {
                acts.push(delete_action(s, item, None));
                ui.close();
            }
        });
    } else if ui.button((widgets::menu_icon(Some(Icon::Delete)), tl!("Delete"))).clicked() {
        acts.push(delete_action(s, item, None));
        ui.close();
    }
}

/// Forward meeting…, for a meeting with guests: someone else's, where its organizer allows it, asks
/// to whom (a series, which part); the user's own opens its form, to add guests there.
fn forward_entry(ui: &mut Ui, s: &Session, item: &AgendaItem, event: Option<&CalEvent>, section: &mut bool, acts: &mut Vec<Action>) {
    let Some(e) = event.filter(|e| !e.attendees.is_empty()) else { return };
    let icon = widgets::menu_icon(Some(Icon::Forward));
    let copy = EventCopy::of(item);
    let ask = |occurrence: Option<i64>| Action::Dialog(Dialog::ForwardMeeting(ForwardForm::new(&item.uid, &copy, &item.summary, occurrence)));
    if item.organized {
        line_above(ui, section);
        if ui.button((icon, tl!("Forward meeting…"))).clicked() {
            acts.extend(open(s, item));
            ui.close();
        }
    } else if item.answer.is_some() && forwarding_allowed(e) {
        line_above(ui, section);
        if item.recurring {
            ui.menu_button((icon, tl!("Forward meeting…")), |ui| {
                if ui.button(tl!("Forward this occurrence…")).clicked() {
                    acts.push(ask(Some(item.occurrence)));
                    ui.close();
                }
                if ui.button(tl!("Forward the series…")).clicked() {
                    acts.push(ask(None));
                    ui.close();
                }
            });
        } else if ui.button((icon, tl!("Forward meeting…"))).clicked() {
            acts.push(ask(None));
            ui.close();
        }
    }
}

/// Propose new time…, for a meeting someone else organizes where the organizer takes proposals
/// (a series isn't offered: a proposal names one time).
fn propose_entry(ui: &mut Ui, s: &Session, item: &AgendaItem, event: Option<&CalEvent>, section: &mut bool, acts: &mut Vec<Action>) {
    let Some(e) = event.filter(|e| !e.attendees.is_empty() && proposals_allowed(e)) else { return };
    if item.organized || item.answer.is_none() || item.recurring {
        return;
    }
    line_above(ui, section);
    if ui.button((widgets::menu_icon(Some(Icon::Clock)), tl!("Propose new time…"))).clicked() {
        let form = ProposeForm::new(Some(&item.uid), &item.summary, "tentative", e.all_day, e.start, e.end, s);
        acts.push(Action::Dialog(Dialog::ProposeTime(form)));
        ui.close();
    }
}

/// The line that opens a section of the menu, before its first entry only.
fn line_above(ui: &mut Ui, section: &mut bool) {
    if !std::mem::replace(section, true) {
        ui.separator();
    }
}
