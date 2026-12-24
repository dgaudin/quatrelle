// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The conversation's header: "External" first when someone is from outside, the name, a
//! one-to-one chat's other person's presence, then, on the right, the members' button, the notifications' bell, "Open in
//! Teams" when the chat's link is one and "Call" (audio or video) when the chat can be called
//! (`TeamsState::callable`). A call is asked of the engine (`teams.call`), which hands the window
//! Teams' call link; the window opens it in the meetings browser's window, as it does the meeting of a
//! meeting's conversation ("Join", when its link is one of Teams' own). Under the name, that someone
//! outside may have to accept before they can answer, until they do.

use egui::{Align, Layout, RichText, Sense, Ui, vec2};
use quatrelle_engine::model::pim::teams::outside::{assumed, outside_address_ok};
use quatrelle_engine::model::pim::teams::{ChatKind, ChatRow, Member, MessageKind, Sender, is_internal, mentionable, one_line, teams_meeting_url};
use serde_json::json;

use super::{Pane, Service, presence, tag};
use crate::conversations::bell;
use crate::icons::Icon;
use crate::theme;
use crate::{Action, widgets};

/// The header: "External" first when someone is from outside, the name, a one-to-one chat's
/// other person's presence, the members (their list on a click) and "Open in Teams" when the
/// chat's link is one; a chat the user is no longer in says so under it.
pub(super) fn header(p: &Pane, ui: &mut Ui, row: &ChatRow, acts: &mut Vec<Action>) {
    let t = &p.t;
    ui.horizontal(|ui| {
        if row.external {
            tag(ui, t, tl!("External")).on_hover_text(tl!("Someone in this conversation is outside your organisation"));
        }
        // Room for the members' button, and for "Open in Teams" and "Call" beside it.
        let callable = p.view.can.meetings && !p.stranger && p.s.teams.callable(p.me).is_some();
        let join = row.join_url.as_deref().filter(|u| p.view.can.meetings && !p.stranger && teams_meeting_url(u));
        let buttons =
            176.0 + if p.teams_link.is_some() { 120.0 } else { 0.0 } + if callable { 100.0 } else { 0.0 } + if join.is_some() { 100.0 } else { 0.0 };
        let room = (ui.available_width() - buttons).max(60.0);
        let g = widgets::one_line(ui, &one_line(&row.name), theme::bold(17.0), t.text, room);
        ui.label(g);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            members(p, ui, row);
            bell(ui, p.s, t, p.view.service.chat_service(), row, acts);
            p.open_in_teams(ui, acts);
            if callable {
                call(ui, acts);
            }
            if let Some(url) = join
                && ui.button((widgets::menu_icon(Some(Icon::Video)), tl!("Join"))).clicked()
            {
                acts.push(Action::OpenMeeting(url.to_string()));
            }
        });
    });
    let shown = row
        .person
        .as_deref()
        .filter(|_| p.view.can.presence && row.kind == ChatKind::OneOnOne)
        .and_then(|u| p.s.teams.presence.get(u))
        .and_then(|&pr| presence(pr, t));
    if let Some((word, color)) = shown {
        ui.horizontal(|ui| {
            let (dot, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
            ui.painter().circle_filled(dot.center(), 4.5, color);
            ui.label(RichText::new(word).size(12.5).color(t.dim));
        });
    }
    if waits_for_them(p, row) {
        ui.label(RichText::new(tl!("They may have to accept in Teams before they can answer")).size(12.5).color(t.dim));
    }
    if row.left {
        ui.label(RichText::new(tl!("You're no longer in this conversation")).size(12.5).color(t.dim));
    }
}

/// Whether the user wrote to someone of another organisation who hasn't answered: they may have to accept
/// first ([`assumed::MAY_HAVE_TO_ACCEPT`]). Told by the messages in the window; not of someone the members
/// don't give.
fn waits_for_them(p: &Pane, row: &ChatRow) -> bool {
    let outside = || p.members.as_slice().iter().any(|m| !m.user_id.eq_ignore_ascii_case(p.me) && !mentionable(m, p.tenant));
    let written = || p.view.window.iter().filter(|m| m.kind == MessageKind::Message);
    assumed::MAY_HAVE_TO_ACCEPT
        && row.kind == ChatKind::OneOnOne
        && row.external
        && !(p.stranger || row.left || row.unreadable)
        && outside()
        && written().next().is_some()
        && written().all(|m| p.is_own(m))
}

/// The address of `sender`, when the chat's members have them as someone outside the organisation and Graph
/// gives a sound one: a name is theirs to choose, the address isn't.
pub(super) fn address_outside<'a>(p: &Pane<'a>, sender: &Sender) -> Option<&'a str> {
    match (p.view.service, sender) {
        (Service::Teams, Sender::User { id, .. }) => p.members.get(id).and_then(|m| address_of(p, m)),
        _ => None,
    }
}

fn address_of<'a>(p: &Pane, m: &'a Member) -> Option<&'a str> {
    (!is_internal(m, p.tenant) && outside_address_ok(&m.address)).then_some(m.address.as_str())
}

/// "Call": "Audio call" and "Video call", each asked of the engine (`teams.call`), which opens
/// Teams' call link in the window's own time.
fn call(ui: &mut Ui, acts: &mut Vec<Action>) {
    ui.menu_button((widgets::menu_icon(Some(Icon::Phone)), tl!("Call")), |ui| {
        for (label, video) in [(tl!("Audio call"), false), (tl!("Video call"), true)] {
            if ui.button(label).clicked() {
                acts.push(Action::Run("teams.call", json!({"video": video})));
                ui.close();
            }
        }
    });
}

/// "Members: n", and on a click their list, each from outside marked "External", their address after their
/// name. A list the user isn't in isn't whole, which is said under it.
fn members(p: &Pane, ui: &mut Ui, row: &ChatRow) {
    let t = &p.t;
    let list = p.members.as_slice();
    let n = if list.is_empty() { row.members as usize } else { list.len() };
    let known = !p.me.is_empty() && !row.left && (row.foreign || !list.is_empty());
    let some = known && !list.iter().any(|m| m.user_id.eq_ignore_ascii_case(p.me));
    ui.menu_button(tf!("Members: {n}", n = n), |ui| {
        ui.set_min_width(if row.external { 340.0 } else { 240.0 });
        egui::ScrollArea::vertical().max_height(320.0).show_rows(ui, 24.0, list.len(), |ui, range| {
            for m in list.get(range).unwrap_or_default() {
                ui.horizontal(|ui| {
                    ui.set_height(22.0);
                    if !is_internal(m, p.tenant) {
                        tag(ui, t, tl!("External"));
                    }
                    let address = address_of(p, m);
                    // The name gives way to the address: that one says who they are.
                    let room = ui.available_width() * if address.is_some() { 0.5 } else { 1.0 };
                    let g = widgets::one_line(ui, &one_line(&m.name), theme::regular(13.0), t.text, room);
                    ui.label(g);
                    if let Some(address) = address {
                        let g = widgets::one_line(ui, address, theme::regular(12.0), t.dim, ui.available_width());
                        ui.label(g).on_hover_text(address);
                    }
                });
            }
        });
        if some {
            ui.label(RichText::new(tl!("Teams doesn't say who else is here")).size(12.5).color(t.dim));
        }
    });
}
