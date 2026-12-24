// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! File › Options › Calendar: a second time zone in the Day and Week views (`calendar.secondZone`):
//! shown or not, which (found by its place, or by the name Windows gives it), and the name over its
//! hours.

use quatrelle_engine::ZONE_LABEL_MAX;
use quatrelle_engine::model::zone::{Zone, choices, utc_text};

use super::*;

/// The setting's rows: the zone and its name once it's shown.
pub(super) fn second_zone(ui: &mut Ui, s: &Session, t: &Tokens, acts: &mut Vec<Action>) {
    let z = &s.prefs.defaults.second_zone;
    let shown = z.shown();
    let label = tl!("Show a second time zone");
    setting_row(ui, t, false, name(t, label), Some(note(t, tl!("Its hours beside yours in the Day and Week views"))), |ui| {
        let mut on = shown.is_some();
        if widgets::switch(ui, t, &mut on, label).changed() {
            // Nothing chosen yet: UTC, until a place is.
            let params = if z.zone.is_empty() { json!({"on": on, "zone": "UTC"}) } else { json!({"on": on}) };
            acts.push(Action::Run("calendar.secondZone", params));
        }
    });
    let Some(zone) = shown else { return };
    let label = tl!("Second time zone");
    setting_row(ui, t, false, name(t, label), None, |ui| zone_choice(ui, s, t, label, zone, acts));
    let label = tl!("Name shown over its hours");
    setting_row(ui, t, false, name(t, label), None, |ui| zone_name(ui, &z.label, &zone.place(), label, acts));
}

/// A zone as the list has it: its offset now, its place, and the region it's in.
fn zone_text(zone: Zone, now: i64) -> String {
    let offset = utc_text(zone.offset_at(now));
    match zone.name().and_then(|n| n.split_once('/')) {
        Some((region, _)) => format!("{} — {region} ({offset})", zone.place()),
        None => offset,
    }
}

/// Whether `zone` is one looked for with `words` (lower case): in its name, or Windows' for it.
fn found(zone: Zone, words: &[String]) -> bool {
    let all = format!("{} {}", zone.id(), zone.windows_name().unwrap_or_default()).replace(['_', '/'], " ").to_lowercase();
    words.iter().all(|w| all.contains(w.as_str()))
}

/// The zones, those that hold what's typed in the box over them.
fn zone_choice(ui: &mut Ui, s: &Session, t: &Tokens, label: &str, now: Zone, acts: &mut Vec<Action>) {
    let typed_id = ui.scope_id().with("second-zone-typed");
    let r = egui::ComboBox::from_id_salt("second-zone")
        .width(300.0)
        .height(360.0)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .selected_text(widgets::shorten(&zone_text(now, s.clock.now), 60))
        .show_ui(ui, |ui| {
            let mut typed: String = ui.data(|d| d.get_temp(typed_id)).unwrap_or_default();
            let hint = tl!("Look for a city or region");
            let field = ui.add(egui::TextEdit::singleline(&mut typed).hint_text(hint).char_limit(60).desired_width(280.0));
            let field = field.accessible_name(hint);
            if !field.has_focus() && ui.memory(|m| m.focused().is_none()) {
                field.request_focus();
            }
            let words: Vec<String> = typed.to_lowercase().split_whitespace().map(str::to_string).collect();
            ui.data_mut(|d| d.insert_temp(typed_id, typed));
            let mut none = true;
            for zone in choices().into_iter().filter(|z| found(*z, &words)) {
                none = false;
                if ui.selectable_label(zone == now, zone_text(zone, s.clock.now)).clicked() {
                    acts.push(Action::Run("calendar.secondZone", json!({"zone": zone.id()})));
                    ui.close();
                }
            }
            if none {
                ui.label(RichText::new(tl!("Nothing found")).color(t.dim));
            }
        });
    if r.inner.is_none() {
        // Closed: the next look starts afresh.
        ui.data_mut(|d| d.remove::<String>(typed_id));
    }
    // The setting's name is beside it in the row, which doesn't hand it on.
    r.response.accessible_name(label);
}

/// Its name: kept once the box is left, or with Enter; empty, its place's.
fn zone_name(ui: &mut Ui, now: &str, place: &str, label: &str, acts: &mut Vec<Action>) {
    let id = ui.scope_id().with("second-zone-name");
    let mut text: String = ui.data(|d| d.get_temp(id)).unwrap_or_else(|| now.to_string());
    let field = ui.add(egui::TextEdit::singleline(&mut text).hint_text(place).char_limit(ZONE_LABEL_MAX).desired_width(180.0));
    let field = field.accessible_name(label);
    if field.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, text));
        return;
    }
    if field.lost_focus() && text.trim() != now {
        acts.push(Action::Run("calendar.secondZone", json!({"label": text.trim()})));
    }
    ui.data_mut(|d| d.remove::<String>(id));
}
