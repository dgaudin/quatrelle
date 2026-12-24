// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Over the rows, what was written and didn't go where nothing else on screen shows it, so that no message
//! is lost without its writer knowing:
//!
//! * what no row leads to (`Session::webex_chats.adrift`): the first message of a conversation that was
//!   never made, or may have been, and what was written in a conversation that is gone. Each says for whom
//!   it is, its words, where it stands, and what can be done of it: sent again (a first message alone: a
//!   conversation that is gone takes none), let go, its words copied;
//! * the conversations, but the open one, where something isn't sent: each opens on a click, and says there
//!   what and why.
//!
//! What is hostile here: the names, Webex's or a stranger's, each on one line and cut to the pane; and the
//! copy the messages are read back from, whose words are drawn as text.

use egui::{Label, RichText, Ui};
use quatrelle_engine::Session;
use quatrelle_engine::model::pim::teams::{OutKind, OutState, Outgoing, one_line};
use quatrelle_engine::model::pim::webex::First;
use serde_json::json;

use crate::panes::conversations::{self, Service};
use crate::theme::Tokens;
use crate::{Action, widgets};

/// The most of each drawn: past them, how many more there are.
const SHOWN: usize = 4;
/// The most characters of a message's words, and of a name.
const WORDS: usize = 160;
const NAME: usize = 80;

/// For whom a first message is, their address after their name.
fn whom(f: &First) -> String {
    match (one_line(&f.name), one_line(&f.address)) {
        (name, address) if name.is_empty() => address,
        (name, address) if address.is_empty() || address == name => name,
        (name, address) => format!("{name} ({address})"),
    }
}

/// All of it; nothing when everything went.
pub(super) fn unsent(s: &Session, ui: &mut Ui, t: &Tokens, acts: &mut Vec<Action>) {
    let w = &s.webex_chats;
    let elsewhere = s.webex_not_sent_in();
    if w.adrift.is_empty() && elsewhere.is_empty() {
        return;
    }
    for o in w.adrift.iter().take(SHOWN) {
        one(s, ui, t, o, w.first(&o.local), acts);
        ui.add_space(4.0);
    }
    more(ui, t, w.adrift.len());
    for (row, n) in elsewhere.iter().take(SHOWN) {
        let name = widgets::shorten(&conversations::name_of_row(Service::Webex, row), NAME);
        let said = match n {
            1 => tf!("{chat}: 1 message not sent", chat = name),
            n => tf!("{chat}: {n} messages not sent", chat = name, n = n),
        };
        let button = egui::Button::new(RichText::new(said).color(t.danger).size(12.5)).frame(false).truncate();
        if ui.add(button).clicked() {
            acts.extend(Service::Webex.act("open", json!({"chat": row.id})));
        }
    }
    more(ui, t, elsewhere.len());
    ui.add_space(4.0);
}

fn more(ui: &mut Ui, t: &Tokens, n: usize) {
    if n > SHOWN {
        ui.label(RichText::new(tf!("And {n} more", n = n.saturating_sub(SHOWN))).color(t.dim).size(12.5));
    }
}

/// One that no row leads to. `first`: it is a conversation's first message, and for whom.
fn one(s: &Session, ui: &mut Ui, t: &Tokens, o: &Outgoing, first: Option<&First>, acts: &mut Vec<Action>) {
    egui::Frame::new().fill(t.accent_soft).corner_radius(6).inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let head = match first {
            Some(f) => tf!("First message to {name}", name = widgets::shorten(&whom(f), NAME)),
            None => tl!("In a conversation that is no longer listed").to_string(),
        };
        ui.add(Label::new(RichText::new(head).color(t.text).strong().size(12.5)).wrap());
        let plain = o.body.plain();
        let files = || o.parts.iter().map(|p| one_line(&p.name)).collect::<Vec<_>>().join(", ");
        let words = if plain.trim().is_empty() { files() } else { plain.clone() };
        if !words.is_empty() {
            ui.add(Label::new(RichText::new(widgets::shorten(&one_line(&words), WORDS)).color(t.dim).size(12.5)).wrap());
        }
        let (stands, wrong) = conversations::where_it_stands(Service::Webex, &s.clock, o);
        ui.add(Label::new(RichText::new(stands).color(if wrong { t.danger } else { t.dim }).size(12.5)).wrap());
        ui.horizontal_wrapped(|ui| {
            let which = || json!({"local": o.local});
            if wrong && first.is_some() && ui.button(tl!("Retry")).clicked() {
                acts.extend(Service::Webex.act("retry", which()));
            }
            // What is being sent may be there already: it isn't let go as if it weren't.
            if (wrong || (o.state == OutState::Waiting && o.seq != 0)) && ui.button(tl!("Delete")).clicked() {
                acts.extend(Service::Webex.act("discard", which()));
            }
            if o.what == OutKind::Send && !plain.trim().is_empty() && ui.button(tl!("Copy")).clicked() {
                ui.ctx().copy_text(plain);
            }
        });
    });
}
