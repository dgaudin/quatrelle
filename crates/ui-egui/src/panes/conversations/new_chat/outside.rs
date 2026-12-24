// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! People outside the organisation under "To:" of a new Teams conversation: how each is reached ([`said_of`]),
//! a personal address, and the ways out when Teams refuses (Teams itself, a mail).
//!
//! * "External" is someone in their own Teams: met already, their address after their name, or known by
//!   the address typed alone, which is their name then. "Guest" is an account the organisation's directory
//!   has for someone: they only see what is written to it by going to the user's organisation in Teams,
//!   which is said.
//! * Nothing tells beforehand whether an address can be written to, since asking would send its owner a
//!   request: it is said once Teams refused ([`refusal`]), with its two causes, as Teams doesn't say which.
//!   The people, the text and the files stay in the pane, whatever is chosen.
//! * A personal address ([`personal`]) can't be picked: nothing begins a conversation with one from here.
//!
//! What is hostile here: the names and the addresses, drawn by `people_row.rs`; the ways out are for whole addresses
//! only ([`outside_address`]), the ones the pane shows. Neither sends anything by itself.

use egui::{RichText, Ui};
use quatrelle_engine::Session;
use quatrelle_engine::model::pim::teams::{NEW_CHAT_PEOPLE, NotCreated, Person, outside_address, person_key, personal_address};
use serde_json::json;

use super::super::people_row::{Answer, Found};
use super::{NewChat, line, why_not};
use crate::Action;
use crate::theme::Tokens;

/// The most addresses a refusal names.
const NAMED: usize = 3;

/// What is said of a person under "To:" and on their chip.
pub(super) fn said_of(p: &Person) -> Found {
    let (tag, note) = match (p.outside(), p.guest) {
        (true, _) => (Some(tl!("External")), None),
        (false, true) => (Some(tl!("Guest")), Some(tl!("They must switch to your organization in Teams to see this conversation"))),
        (false, false) => (None, None),
    };
    // Known by their address alone, it is their name.
    let (name, detail) = if p.id.is_empty() { (&p.address, tl!("In their own Teams")) } else { (&p.name, p.address.as_str()) };
    Found { key: person_key(p), name: name.clone(), detail: detail.to_string(), tag, note }
}

/// A way out of Teams' refusal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Way {
    /// Teams' own page to begin a conversation, which can reach whom Graph can't.
    Teams,
    Mail,
}

/// Someone's way out, chosen: which, and the addresses it is for.
pub(super) type Chosen = Option<(Way, Vec<String>)>;

/// The whole addresses of these people, once each: those a link to Teams and a mail take.
fn addresses(people: &[Person]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for a in people.iter().filter_map(|p| outside_address(&p.address)) {
        if !out.iter().any(|o| o.eq_ignore_ascii_case(a.as_str())) {
            out.push(a.as_str().to_string());
        }
    }
    out.truncate(NEW_CHAT_PEOPLE);
    out
}

/// The two ways out for `to`, side by side, or one under the other where they don't fit; a mail only when
/// there is an account to write it from, and Teams' own page not from the sample, which has no server.
fn ways(s: &Session, to: Vec<String>, ui: &mut Ui) -> Chosen {
    if to.is_empty() {
        return None;
    }
    let mut chosen = None;
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        if !s.sample_teams() && ui.button(tl!("Open in Teams")).clicked() {
            chosen = Some(Way::Teams);
        }
        if !s.accounts.is_empty() && ui.button(tl!("Write an e-mail instead")).clicked() {
            chosen = Some(Way::Mail);
        }
    });
    chosen.map(|way| (way, to))
}

/// The conversation the pane asked for wasn't created: in the danger colour, with whom Teams didn't let the
/// user write to when it is about them; why; and, when someone outside was among the people and Teams
/// answered, the ways out.
pub(super) fn refusal(s: &Session, n: &NewChat, why: NotCreated, code: Option<&str>, ui: &mut Ui, t: &Tokens) -> Chosen {
    let outside: Vec<Person> = n.asked_of.iter().filter(|p| p.outside()).cloned().collect();
    let theirs = why == NotCreated::Outside && !outside.is_empty();
    let headline = if theirs {
        let named: Vec<String> = addresses(&outside);
        let more = if named.len() > NAMED { "…" } else { "" };
        let said = named.into_iter().take(NAMED).collect::<Vec<_>>().join(", ") + more;
        tf!("Teams didn't let you write to {address}", address = said)
    } else {
        tl!("Teams didn't create the conversation").to_string()
    };
    line(ui, &headline, t.danger);
    line(ui, &why_not(why, code), t.dim);
    let answered = matches!(why, NotCreated::Outside | NotCreated::Refused) && !outside.is_empty();
    if answered { ways(s, addresses(&n.asked_of), ui) } else { None }
}

/// Whether "To:" holds a whole personal address nobody is found at.
pub(super) fn personal(n: &NewChat, answer: Option<&Answer<'_, Person>>) -> bool {
    n.picked.len() < NEW_CHAT_PEOPLE && personal_address(&n.to).is_some() && !n.offers(answer)
}

/// In place of the people found, for a [`personal`] address: that Teams alone reaches it, and the ways to it
/// (with the people picked already).
pub(super) fn personal_ways(s: &Session, n: &NewChat, ui: &mut Ui, t: &Tokens) -> Chosen {
    let address = personal_address(&n.to)?;
    ui.add(egui::Label::new(RichText::new(address.as_str()).size(13.5).color(t.text)).wrap());
    line(ui, tl!("A personal address can be reached from Teams only"), t.dim);
    let theirs = Person { address: address.as_str().to_string(), ..Person::default() };
    let people: Vec<Person> = n.picked.iter().cloned().chain([theirs]).collect();
    ways(s, addresses(&people), ui)
}

/// The way out chosen, taken: the pane stays as it is, with all that was typed (`text`).
pub(super) fn take(s: &Session, chosen: Chosen, text: &str, acts: &mut Vec<Action>) {
    match chosen {
        Some((Way::Teams, people)) => acts.push(Action::Run("teams.newInTeams", json!({"people": people}))),
        Some((Way::Mail, people)) => {
            acts.push(Action::Run("teams.mailInstead", json!({"people": people, "text": text})));
            if !s.prefs.new_mail_window {
                acts.push(Action::Run("view.module", json!({"name": "mail"})));
            }
        }
        None => {}
    }
}
