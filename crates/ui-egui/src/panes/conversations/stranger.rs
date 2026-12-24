// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The barrier over a Teams conversation someone outside the organisation begins: who they are, by the
//! address and the domain Teams vouches for, and Accept or Ignore in place of the box.
//!
//! What is hostile here: their name and their organisation's are theirs to choose. The name is never said
//! alone: their address is under it, the one Graph gives, when it's a sound one, or that Teams gives none; and
//! what doesn't add up
//! (an address that looks like a known one, the name of a colleague, an organisation without a domain of
//! its own, an address at the user's own) is said in words. Past the first ones, how many more there are is said;
//! until Teams said who is there, nobody can be accepted (the engine refuses it too), and when it won't say, that is
//! said in their place. What it protects: nothing is sent to them by looking, by
//! accepting or by
//! ignoring; blocking and reporting are done in Teams, opened on a click. However many they are and however
//! long what is said of them, the buttons stay in the pane: the people scroll.

use egui::{RichText, Sense, Ui, vec2};
use quatrelle_engine::model::lookalike::SenderWarning;
use quatrelle_engine::model::pim::teams::{ChatKind, ChatRow, NO_NAME};
use quatrelle_engine::{Session, TeamsOutsider};
use serde_json::json;

use crate::icons::{self, Icon};
use crate::theme::{self, Tokens};
use crate::{Action, i18n, widgets};

/// How much of the pane the people take at most, and the least they're given (points).
const PEOPLE_PART: f32 = 0.4;
const PEOPLE_MIN: f32 = 56.0;

/// The barrier at the foot of the pane, in the box's place, over `row`, a stranger's conversation.
/// `in_teams`: Teams can be opened at it.
pub(super) fn barrier(s: &Session, t: &Tokens, ui: &mut Ui, row: &ChatRow, in_teams: bool, acts: &mut Vec<Action>) {
    let room = (ui.available_height() * PEOPLE_PART).max(PEOPLE_MIN);
    let outer = egui::Frame::new().fill(t.surface).inner_margin(egui::Margin { left: 16, right: 16, top: 6, bottom: 10 });
    egui::Panel::bottom("teams-stranger").resizable(false).show_separator_line(false).frame(outer).show(ui, |ui| {
        let card = egui::Frame::new().fill(t.warn.gamma_multiply(0.10)).stroke(egui::Stroke::new(1.0, t.border));
        card.corner_radius(8).inner_margin(egui::Margin::symmetric(12, 10)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::ScrollArea::vertical().id_salt("teams-stranger-people").max_height(room).show(ui, |ui| who(s, t, ui, row));
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                let accept = RichText::new(i18n::tc("stranger", "Accept")).color(t.on_accent).strong();
                if ui.add_enabled(!waited_for(s, row), egui::Button::new(accept).fill(t.accent)).clicked() {
                    acts.push(Action::Run("teams.accept", json!({"chat": row.id})));
                }
                if ui.button(i18n::tc("stranger", "Ignore")).clicked() {
                    acts.push(Action::Run("teams.hide", json!({"chat": row.id, "on": true})));
                }
                if in_teams && ui.button(tl!("Block or report in Teams")).clicked() {
                    acts.push(Action::Run("teams.openInTeams", json!({})));
                }
            });
        });
    });
}

/// Whether who is there isn't known yet: Teams hasn't answered, or the window hasn't been told of those it named.
fn waited_for(s: &Session, row: &ChatRow) -> bool {
    !row.members_said || (row.members > 0 && s.teams.members().is_empty())
}

/// Who waits: each person outside by their address, what is wrong with them, and what stays off.
fn who(s: &Session, t: &Tokens, ui: &mut Ui, row: &ChatRow) {
    ui.horizontal_top(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
        icons::paint(ui.painter(), r, Icon::Warning, t.warn);
        ui.vertical(|ui| {
            let title = match row.kind {
                ChatKind::OneOnOne => tl!("This person is outside your organization"),
                _ => tl!("Someone in this conversation is outside your organisation"),
            };
            ui.label(RichText::new(title).font(theme::bold(14.0)).color(t.text));
            let group = row.kind != ChatKind::OneOnOne;
            let there = s.teams_outsiders();
            if waited_for(s, row) {
                said(ui, tl!("Waiting for Teams to say who this is"), t.warn);
            } else if there.people.is_empty() && !group && row.name != NO_NAME {
                said(ui, &no_address(&widgets::shorten(&row.name, 40)), t.danger);
            } else {
                there.people.iter().for_each(|o| person(t, ui, o, group));
                if there.more > 0 {
                    said(ui, &tf!("and {n} more", n = there.more), t.warn);
                }
                if !there.whole && (group || there.people.is_empty()) {
                    said(ui, tl!("Teams doesn't say who else is here"), t.warn);
                }
            }
            said(ui, tl!("Links and files stay off until you accept"), t.dim);
        });
    });
}

/// One person outside: their address (after their name where the conversation's isn't theirs), or that there is
/// none, then what doesn't add up.
fn person(t: &Tokens, ui: &mut Ui, o: &TeamsOutsider, named: bool) {
    let name = widgets::shorten(&o.name, 40);
    if o.address.is_empty() {
        said(ui, &no_address(&name), t.danger);
    } else {
        let line = if named { format!("{name} \u{b7} {}", o.address) } else { o.address.clone() };
        ui.add(egui::Label::new(RichText::new(line).size(13.0).color(t.text)).wrap());
    }
    if o.no_domain {
        said(ui, tl!("Their organization has no domain of its own"), t.dim);
    }
    if o.own_domain {
        said(ui, tl!("Their address is at your organization's domain, but they aren't in your organization"), t.danger);
    }
    if o.colleagues_name {
        said(ui, tl!("They have the name of someone you know, at another address"), t.danger);
    }
    if let Some(w) = o.warning.as_ref().and_then(careful) {
        said(ui, &w, t.danger);
    }
}

fn no_address(name: &str) -> String {
    tf!("Teams gives no address for {name}", name = name)
}

/// A sentence after its dot, on as many lines as it needs.
fn said(ui: &mut Ui, what: &str, color: egui::Color32) {
    ui.add(egui::Label::new(RichText::new(format!("\u{b7} {what}")).size(12.5).color(color)).wrap());
}

/// The sender check's word, as the mail says it. What only a mail has (its signature, its server's word)
/// is said of no one here.
pub(crate) fn careful(w: &SenderWarning) -> Option<String> {
    Some(match w {
        SenderWarning::Lookalike { domain, like } => {
            tf!("Careful: this comes from {domain}, which looks like {like} but isn't it.", domain = domain, like = like)
        }
        SenderWarning::NameShowsOther { shown, real } => {
            tf!("Careful: the sender's name shows {shown}, but this comes from {real}.", shown = shown, real = real)
        }
        SenderWarning::NameOfKnownPerson { name, known, real } => {
            tf!("Careful: you know {name} as {known}, but this comes from {real}.", name = name, known = known, real = real)
        }
        SenderWarning::SignatureShowsOther { .. } | SenderWarning::NotConfirmed { .. } => return None,
    })
}
