// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The File page: Options, one section at a time (the column on the left, see `sections.rs`).
//! Each section's cards are in a piece of their own under `options/`.

use super::sections::Section;
use super::*;

mod agents;
mod assistant;
mod calendar;
mod data;
mod general;
mod junk;
mod mail;
mod notifications;
mod safety;
mod scam;
mod search;
mod teams;
mod webex;
mod webex_rooms;
mod week_start;
mod work_days;
mod work_hours;

pub(super) use agents::log as agents_log;
pub(crate) use notifications::silent_until;
pub(crate) use teams::{forget_sign_out, sign_out_asked};
pub(crate) use webex::{asked as webex_asked, forget as forget_webex};

/// The sections of Options, in the order of the column. Teams signs in with a browser on this
/// computer, so it has no section in the web app, where Webex's has its rooms alone.
pub(super) fn sections() -> Vec<Section> {
    let mut out = vec![
        Section { id: "general", title: tl!("General"), icon: None },
        Section { id: "mail", title: tl!("Mail"), icon: None },
        Section { id: "calendar", title: tl!("Calendar"), icon: None },
        Section { id: "notifications", title: tl!("Notifications"), icon: None },
    ];
    if !cfg!(target_arch = "wasm32") {
        out.push(Section { id: "teams", title: tl!("Teams"), icon: None });
    }
    out.extend([
        Section { id: "webex", title: tl!("Webex"), icon: None },
        Section { id: "assistant", title: tl!("Assistant"), icon: None },
        Section { id: "search", title: tl!("Search"), icon: None },
        Section { id: "junk", title: tl!("Junk Email"), icon: None },
        Section { id: "security", title: tl!("Security and privacy"), icon: None },
        Section { id: "agents", title: tl!("AI agents"), icon: Some(Icon::Sparkle) },
        Section { id: "data", title: tl!("Data"), icon: None },
    ]);
    out
}

/// The page's title and the cards of the section `at`.
pub(super) fn options(s: &Session, st: &UiState, ui: &mut Ui, at: &str, acts: &mut Vec<Action>) {
    heading(ui, &st.tokens, "Options");
    ui.set_max_width(ui.available_width().min(760.0));
    match at {
        "mail" => mail::mail(s, st, ui, acts),
        "calendar" => calendar::calendar(s, st, ui, acts),
        "notifications" => notifications::notifications(s, st, ui, acts),
        "teams" => teams::teams(s, st, ui, acts),
        "webex" => webex::webex(s, st, ui, acts),
        "assistant" => assistant::assistant(s, &st.tokens, ui, acts),
        "search" => search::search(s, st, ui, acts),
        "junk" => junk::junk(s, st, ui, acts),
        "security" => safety::safety(s, st, ui, acts),
        "agents" => agents::agents(s, &st.tokens, ui, acts),
        "data" => data::data(s, st, ui, acts),
        _ => general::general(s, st, ui, acts),
    }
}

/// A card per subject, one setting per row (the helpers Info and Open & Export use too), as
/// every section's piece draws them.
struct Rows<'a>(&'a Tokens);

impl Rows<'_> {
    fn group(&self, ui: &mut Ui, title: &str, about: Option<&str>, body: &mut dyn FnMut(&mut Ui)) {
        card(ui, self.0, title, about, |ui| body(ui));
    }

    fn setting(&self, ui: &mut Ui, first: bool, label: &str, about: Option<&str>, control: &mut dyn FnMut(&mut Ui)) {
        setting_row(ui, self.0, first, name(self.0, label), about.map(|a| note(self.0, a)), |ui| control(ui));
    }

    fn switch(&self, ui: &mut Ui, on: bool, label: &str, id: &'static str, acts: &mut Vec<Action>) {
        let mut v = on;
        if widgets::switch(ui, self.0, &mut v, label).changed() {
            acts.push(Action::Run(id, json!({"on": v})));
        }
    }
}
