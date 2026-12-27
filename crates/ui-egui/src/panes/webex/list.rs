// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The spaces (the module's left pane): "New conversation" at the head, where the connection stands when
//! something is amiss ([`standing`]) with the way to mend it, what was written and didn't go where nothing
//! else shows it ([`unsent`]), the note that a setting made here stays on this computer, the filter, then one row each, favourites first, then the most recently active
//! (`conversations/list.rs` draws them, as Teams'). What the desktop is told of them, and the way from a
//! notification to its message, are in [`notices`].
//!
//! What is hostile here: every name and line came from Webex, or from people of other organisations: drawn
//! on one line, cut to the pane, "External" drawn first and whole. A space Webex couldn't name is said to
//! have no title, never called by what came in its stead. Why the worker stopped is said in Quatrelle's own
//! words, never in those it gives.

use egui::{Color32, RichText, Ui};
use quatrelle_engine::model::dates;
use quatrelle_engine::model::pim::teams::{ChatFilter, ChatRow, Status};
use quatrelle_engine::model::pim::webex::{COPY_UNWRITTEN, WHOSE_UNKNOWN};
use quatrelle_engine::{ChatService, Session};
use serde_json::json;

use crate::icons::Icon;
use crate::panes::conversations::{self, ChatView, rows_pane};
use crate::theme::Tokens;
use crate::{Action, UiState, widgets};

mod notices;
mod unsent;

#[cfg(test)]
pub(crate) use notices::tell;
pub(crate) use notices::{announce, go_to};

/// The note shown once a setting of a space is made.
const NOTE: &str = "This setting stays on this computer: the Webex app and your other devices don't see it.";

/// The list: its head, then the rows of the spaces, or that there is none.
pub(crate) fn list(s: &Session, ui_state: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = ui_state.tokens;
    if widgets::accent_button(ui, Icon::NewMail, "New conversation", &t, true).clicked() {
        conversations::open_new_webex(s, &mut ui_state.conversations);
    }
    ui.add_space(2.0);
    states(s, ui, &t, acts);
    unsent::unsent(s, ui, &t, acts);
    note(s, ui, &t, acts);
    let view = ChatView::of_webex(s);
    if s.webex_chats.rows.is_empty() {
        ui_state.conversations.menu_on_open = false;
        // Not while they are still being read.
        if matches!(view.status, Status::UpToDate | Status::NoKeychain | Status::Offline) {
            empty(ui, &t, tl!("No conversations yet"));
        }
        return;
    }
    filter_box(s, ui, &t, acts);
    if view.rows.is_empty() {
        ui_state.conversations.menu_on_open = false;
        empty(ui, &t, tl!("No conversation found"));
        return;
    }
    rows_pane(s, &view, &mut ui_state.conversations, &ui_state.teams_queue.pictures, ui, &t, acts);
}

fn empty(ui: &mut Ui, t: &Tokens, text: &str) {
    ui.add_space(24.0);
    ui.vertical_centered(|ui| ui.label(RichText::new(text).color(t.dim)));
}

/// Where the connection stands, in words, and whether it is for the user to mend; none while there is
/// nothing to say. Said over the list and in File › Options › Webex.
pub(crate) fn standing(s: &Session) -> Option<(String, bool)> {
    let w = &s.webex_chats;
    // When Webex is asked next, as the computer's clock says it.
    let at = w.again.map(|again| {
        let at = dates::civil(again, &s.clock);
        format!("{:02}:{:02}", at.hour, at.minute)
    });
    Some(match (&w.status, at) {
        (Status::UpToDate, Some(time)) => (tf!("Webex asks to wait: next try at {time}", time = time), false),
        (Status::Offline, Some(time)) => (tf!("Webex can't be reached: next try at {time}", time = time), false),
        (Status::Offline, None) => (tl!("Offline").to_string(), false),
        (Status::SigningIn, _) => (tl!("Signing in…").to_string(), false),
        (Status::Copying { done, of }, _) => (tf!("Copying your conversations… {done} of {of} conversations", done = done, of = of), false),
        (Status::SignInAgain, _) => (tl!("Webex: sign in again to go on").to_string(), true),
        (Status::PermissionMissing { .. }, _) => (tl!("Allow messaging again: Webex refuses to list your spaces").to_string(), true),
        (Status::Failed { why }, Some(time)) if why == WHOSE_UNKNOWN => {
            (tf!("Webex didn't say who is signed in: next try at {time}", time = time), false)
        }
        (Status::Failed { why }, _) if why == COPY_UNWRITTEN => {
            (tl!("The copy of the conversations can't be written: what you send waits").to_string(), true)
        }
        // What stops the worker; its own words may name a file.
        (Status::Failed { .. }, _) => (tl!("The local copy of the conversations couldn't be opened").to_string(), true),
        (Status::UpToDate | Status::SignedOut | Status::NoKeychain, _) => return None,
    })
}

/// That `n` messages, in memory alone, are lost with the messaging whatever becomes of its copy.
pub(crate) fn lost_anyway(n: u32) -> String {
    if n == 1 {
        return tl!("1 message not sent isn't in the copy: it is held in memory only and will be lost. Copy its text first to keep it.").to_string();
    }
    tf!("{n} messages not sent aren't in the copy: they are held in memory only and will be lost. Copy their text first to keep it.", n = n)
}

/// What the button that opens Webex's sign-in says, the messaging on: that it signs in, again or not, or that
/// it asks for the messaging's permissions; none while neither is needed.
pub(crate) fn sign_in_word(s: &Session) -> Option<&'static str> {
    let chat = &s.prefs.webex_chat;
    match &s.webex_chats.status {
        _ if !chat.on => None,
        // Signed out: nothing is allowed because no one is signed in.
        _ if !s.prefs.webex_signed_in => Some(tl!("Sign in to Webex")),
        _ if !chat.allowed => Some(tl!("Allow messaging")),
        Status::PermissionMissing { .. } => Some(tl!("Allow messaging")),
        Status::SignInAgain => Some(tl!("Sign in to Webex")),
        _ => None,
    }
}

/// Where the connection stands, over the rows, and the way to mend it: signed in again, the copy stays.
fn states(s: &Session, ui: &mut Ui, t: &Tokens, acts: &mut Vec<Action>) {
    let Some((text, wrong)) = standing(s) else { return };
    let line = |ui: &mut Ui, text: &str, color: Color32| {
        ui.add(egui::Label::new(RichText::new(text).color(color).size(12.5)).wrap());
    };
    line(ui, &text, if wrong { t.danger } else { t.dim });
    if let Some(word) = sign_in_word(s) {
        if s.webex.signing_in {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new(tl!("Waiting for the browser…")).color(t.dim).size(12.5));
            });
        } else if ui.button(word).clicked() {
            acts.push(Action::Run("webex.signIn", json!({})));
        }
        if let Some(why) = sign_in_failed(s) {
            line(ui, &why, t.danger);
        }
    }
    ui.add_space(4.0);
}

/// Why the last sign-in didn't go through, in words; none when it only is to be done again, which is said
/// already.
fn sign_in_failed(s: &Session) -> Option<String> {
    use quatrelle_engine::model::WebexError;
    s.webex.sign_in_error.as_ref().filter(|e| **e != WebexError::SignIn).map(crate::pim_dialogs::webex::error_text)
}

/// The note that a space's settings stay on this computer: from the first one made until "Got it" is
/// clicked, once for good.
fn note(s: &Session, ui: &mut Ui, t: &Tokens, acts: &mut Vec<Action>) {
    let w = &s.webex_chats;
    let set = |r: &ChatRow| r.favorite || r.muted || w.local(&r.id).is_some_and(|l| !l.is_plain());
    if s.prefs.webex_chat.noted || !w.rows.iter().any(set) {
        return;
    }
    egui::Frame::new().fill(t.accent_soft).corner_radius(6).inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(RichText::new(tl!(NOTE)).color(t.text).size(12.5)).wrap());
        if ui.button(tl!("Got it")).clicked() {
            acts.push(Action::Run("webex.localNoted", json!({})));
        }
    });
    ui.add_space(4.0);
}

/// The box at the head of the rows: which spaces it shows. A pick is `webex.filter`.
fn filter_box(s: &Session, ui: &mut Ui, t: &Tokens, acts: &mut Vec<Action>) {
    let now = s.webex_chats.filter;
    let name = |f: ChatFilter| tl!(conversations::filter_label(ChatService::Webex, f));
    ui.horizontal(|ui| {
        ui.label(RichText::new(tl!("Filter")).color(t.dim).size(12.5));
        egui::ComboBox::from_id_salt("webex-filter").selected_text(name(now)).show_ui(ui, |ui| {
            for f in [ChatFilter::All, ChatFilter::Unread, ChatFilter::Favorites] {
                if ui.selectable_label(f == now, name(f)).clicked() {
                    acts.push(Action::Run("webex.filter", json!({"filter": f.code()})));
                }
            }
        });
    });
    ui.add_space(4.0);
}
