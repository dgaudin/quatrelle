// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the user sent in the open chat that Teams doesn't have yet, after the chat's messages, on
//! the user's side and dimmed, its files and pictures listed under its words: "Sending…" while it
//! waits or goes, with Delete while the outbox holds it waiting its turn (one stuck offline needn't
//! fail first); "Uploading… 42 %" while its files go up, with Cancel; "Not sent" in the danger
//! colour, why, and Teams' code after it as Teams gave it, with Retry and Delete. Nothing is
//! offered while it's being sent, or before the outbox has taken it: it may be in Teams already
//! (the engine refuses Delete then, and Retry acts only on a message not sent). One the outbox
//! refused with its files can't be sent again as it is (the engine kept only their names): it
//! says to attach them again, and offers Delete alone. In a Talk conversation, one written in a thread
//! that isn't open is drawn here too once it isn't sent, under the name of its thread: that one may be
//! gone. Its words can be copied.
//!
//! An edit or a deletion going out is drawn under its message the same way ([`change_state`]):
//! "Editing…" or "Deleting…", with Cancel while it waits its turn; "Not edited" or "Not deleted",
//! why, Retry and Cancel. One whose message the window doesn't hold (it went back to older
//! messages, a refusal kept for the chat) still counts in the chat's share: it is drawn here,
//! after the messages, so it can be seen and let go. A reaction going out shows on its chip only.
//!
//! In Teams, one whose file couldn't be given to someone outside the organisation says to whom, and has two
//! more ways (`outgoing/outside.rs`): the file's own page on OneDrive, and a mail.
//!
//! What waited for a day or more as Quatrelle started says when it was written, and asks.
//!
//! One that Webex may have, its answer lost, isn't said to be "Not sent": only that it isn't confirmed,
//! and the user decides, Retry or Delete.
//!
//! What is hostile here: the code came from Teams' answer (the worker keeps at most 64 characters
//! of it): drawn on one line, after the window's own sentence, never in its place. The parts'
//! names (the user's files', as the worker keeps them) are drawn on one line, without bidi
//! characters, at most [`PARTS_MAX`] of them.

use std::borrow::Cow;

use egui::{Align, Layout, RichText, Sense, Ui, vec2};
use quatrelle_engine::model::dates::{self, Clock};
use quatrelle_engine::model::pim::teams::{MessageKind, OutKind, OutPart, OutState, Outgoing, PARTS_MAX, Unsent, is_bidi, one_line};
use serde_json::json;

use super::super::view::LOCAL;
use super::{ConversationsUi, DIMMED, Pane, Service, text};
use crate::icons::{self, Icon};
use crate::panes::conversations::view::ChatView;
use crate::panes::talk::threads::within;
use crate::theme::{self, Tokens};
use crate::{Action, widgets};

mod outside;

/// The open chat's messages going out, each under the last; then the edits and deletions of
/// messages the window doesn't hold.
pub(super) fn outgoing(p: &Pane, c: &mut ConversationsUi, ui: &mut Ui, chat: &str, acts: &mut Vec<Action>) {
    let t = &p.t;
    let mine = p.view.outgoing.iter().filter(|o| o.chat == chat);
    for o in mine.clone().filter(|o| o.what == OutKind::Send) {
        ui.add_space(10.0);
        ui.with_layout(Layout::top_down(Align::Max), |ui| {
            going_out(p, ui, o, acts);
            if let Some(root) = o.thread.as_deref().and_then(|t| t.parse().ok()).filter(|_| p.view.thread.is_none()) {
                ui.add(egui::Label::new(RichText::new(within(p.s, chat, root)).size(11.5).color(t.dim)).wrap());
            }
            state(p, ui, o, acts);
            edit_waiting(p, c, ui, o);
        });
    }
    // Drawn under its message when the window holds it (as a message, not a system line).
    let held = |message: &str| p.view.window.iter().any(|m| m.id == message && m.kind != MessageKind::System);
    let elsewhere = mine.filter(|o| matches!(o.what, OutKind::Edit { .. } | OutKind::Delete { .. }) && !o.what.message().is_some_and(held));
    for o in elsewhere {
        ui.add_space(10.0);
        ui.with_layout(Layout::top_down(Align::Max), |ui| {
            if matches!(o.what, OutKind::Edit { .. }) {
                going_out(p, ui, o, acts);
            }
            change_state(p, ui, o, acts);
        });
    }
}

/// Edit under a message still going out, where the service takes it (its words, without files, wait for
/// the user's change): the box takes them as the edit of that message going out (`talk.edit` with
/// `local`).
fn edit_waiting(p: &Pane, c: &mut ConversationsUi, ui: &mut Ui, o: &Outgoing) {
    let waiting = !matches!(o.state, OutState::Uploading);
    if !p.view.can.edit_waiting || !p.view.can.edit || !p.writable || o.local.is_empty() || !o.parts.is_empty() || !waiting {
        return;
    }
    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
        if ui.button(tl!("Edit")).clicked() {
            c.reading.edit_asked = Some(format!("{LOCAL}{}", o.local));
        }
    });
}

/// What goes out, dimmed in a bubble on the user's side: its words, then its parts.
fn going_out(p: &Pane, ui: &mut Ui, o: &Outgoing, acts: &mut Vec<Action>) {
    let t = &p.t;
    let width = (ui.available_width() * 0.7).clamp(180.0, 620.0);
    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
        ui.multiply_opacity(DIMMED);
        egui::Frame::new().fill(t.accent_soft).corner_radius(8).inner_margin(egui::Margin::symmetric(10, 7)).show(ui, |ui| {
            ui.set_max_width(width);
            ui.with_layout(Layout::top_down(Align::Max), |ui| {
                text::body(ui, t, &o.body, &o.mentions, &p.words_of(), width - 20.0, acts);
                parts(ui, t, &o.parts, width - 20.0);
            });
        });
    });
}

/// A message's files and pictures, a line each: its icon, its name on one line, its size once the
/// worker has said it.
fn parts(ui: &mut Ui, t: &Tokens, parts: &[OutPart], width: f32) {
    for part in parts.iter().take(PARTS_MAX) {
        let name: String = one_line(&part.name).chars().filter(|&c| !is_bidi(c)).collect();
        let size = (part.size > 0).then(|| widgets::size_text(part.size));
        // On the user's side as the words are: from the right, the size, the name, the icon.
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            if let Some(size) = &size {
                ui.label(RichText::new(size).size(11.5).color(t.dim));
            }
            let room = width - 24.0 - if size.is_some() { 64.0 } else { 0.0 };
            ui.label(widgets::one_line(ui, &name, theme::regular(12.5), t.text, room));
            let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            icons::paint(ui.painter(), r, if part.picture { Icon::Image } else { Icon::File }, t.dim);
        });
    }
}

/// The day of a time in milliseconds since 1970, in the interface's words.
fn day(clock: &Clock, ms: i64) -> String {
    crate::i18n::date(&dates::day_label(clock.local_day(ms.div_euclid(1_000))))
}

/// Why a message wasn't sent, in the window's words.
fn why(service: Service, clock: &Clock, reason: Unsent) -> Cow<'static, str> {
    let said = match reason {
        Unsent::Refused => match service {
            Service::Teams => tl!("Teams refused this message"),
            Service::Talk => tl!("The server refused this message"),
            Service::Webex => tl!("Webex refused it"),
        },
        Unsent::TooLong => match service {
            Service::Teams => tl!("Too long for Teams"),
            Service::Talk => tl!("Too long for this server"),
            Service::Webex => tl!("This message is too long for Webex"),
        },
        Unsent::TooMany => tl!("Too many messages are waiting"),
        Unsent::Left => tl!("You're no longer in this conversation"),
        Unsent::Unconfirmed => match service {
            Service::Teams | Service::Talk => tl!("Quatrelle couldn't confirm it was sent"),
            Service::Webex => tl!("Not confirmed: it may be in Webex"),
        },
        Unsent::FileGone => tl!("A file is no longer there, or has changed"),
        Unsent::FileTooBig => match service {
            Service::Teams | Service::Talk => tl!("A file is bigger than Teams takes here (100 MB)"),
            Service::Webex => tl!("A file is bigger than a conversation takes (100 MB)"),
        },
        Unsent::NotShared | Unsent::OutsideNotShared => tl!("OneDrive didn't share the file with everyone in this conversation"),
        Unsent::OutsideChanged => tl!("Someone outside your organization joined before the file was shared"),
        Unsent::MembersUnknown => tl!("Teams doesn't say who is in this conversation: the file can't be shared here"),
        Unsent::NotAccepted => tl!("You haven't accepted this person yet"),
        Unsent::ThreadGone => tl!("This thread is no longer there"),
        Unsent::NotKept => tl!("It couldn't be kept on this computer"),
        Unsent::Interrupted => tl!("Quatrelle closed before it went"),
        Unsent::Old { made } => return tf!("Written on {date} and not gone yet: send it again?", date = day(clock, made)).into(),
    };
    said.into()
}

/// Where something going out stands, in one sentence, for where it is drawn apart from its conversation;
/// and whether it wasn't made, or may not have been.
pub(crate) fn where_it_stands(service: Service, clock: &Clock, o: &Outgoing) -> (String, bool) {
    let going = match o.what {
        OutKind::Edit { .. } => tl!("Editing…"),
        OutKind::Delete { .. } => tl!("Deleting…"),
        OutKind::Send | OutKind::React { .. } | OutKind::Undelete { .. } => tl!("Sending…"),
    };
    let OutState::NotSent { reason, code } = &o.state else { return (going.to_string(), false) };
    let why = match o.what {
        OutKind::Send => outside::refused(o).map_or_else(|| why(service, clock, *reason), Cow::Owned),
        _ => change_why(service, clock, *reason),
    };
    let why = match code.as_deref().map(one_line).filter(|c| !c.is_empty()) {
        Some(code) => format!("{why} ({code})"),
        None => why.into_owned(),
    };
    (why, true)
}

/// Why an edit or a deletion wasn't made: as a message's, but of a change.
fn change_why(service: Service, clock: &Clock, reason: Unsent) -> Cow<'static, str> {
    let said = match reason {
        Unsent::Refused => match service {
            Service::Teams => tl!("Teams refused this change"),
            Service::Talk => tl!("Talk refused this change"),
            Service::Webex => tl!("Webex refused it"),
        },
        Unsent::Unconfirmed => tl!("Quatrelle couldn't confirm the change was made"),
        Unsent::MembersUnknown => tl!("Teams doesn't say who else is here"),
        Unsent::Old { made } => return tf!("Asked for on {date} and not done yet: ask again?", date = day(clock, made)).into(),
        other => return why(service, clock, other),
    };
    said.into()
}

/// How Retry and Delete (or Cancel) name it: by its number, or by its local id for one the outbox
/// didn't take (numbered 0), or any where the service has that one alone.
fn which(view: &ChatView, o: &Outgoing) -> serde_json::Value {
    if view.can.local_ids || o.seq == 0 { json!({"seq": 0, "local": o.local}) } else { json!({"seq": o.seq}) }
}

/// How far a message's files have gone up: the bytes sent over their sizes (its pictures go
/// inside the message, not up), "Uploading… 42 %"; "Uploading…" before any size is known.
fn uploading(parts: &[OutPart]) -> String {
    let files = parts.iter().filter(|p| !p.picture);
    let total = files.clone().fold(0u64, |n, p| n.saturating_add(p.size));
    let sent = files.fold(0u64, |n, p| n.saturating_add(p.sent.min(p.size)));
    if total == 0 {
        return tl!("Uploading…").to_string();
    }
    let percent = (u128::from(sent) * 100 / u128::from(total)).min(100);
    tf!("Uploading… {percent} %", percent = percent)
}

/// Under the message: "Sending…", and Delete while the outbox holds it waiting its turn;
/// "Uploading… 42 %" and Cancel while its files go up; or "Not sent", why, and Retry and Delete.
fn state(p: &Pane, ui: &mut Ui, o: &Outgoing, acts: &mut Vec<Action>) {
    let (t, view) = (&p.t, &p.view);
    match &o.state {
        OutState::NotSent { reason, code } => {
            let headline = if view.service == Service::Webex && *reason == Unsent::Unconfirmed { "" } else { tl!("Not sent") };
            let why = match outside::refused(o) {
                Some(refused) => Cow::Owned(refused),
                None if accepted_since(p, *reason) => Cow::Borrowed(""),
                None => why(view.service, &p.s.clock, *reason),
            };
            not_made(ui, p, o, (headline, &why, code.as_deref()), tl!("Delete"), acts)
        }
        OutState::Uploading => going(ui, t, view, o, &uploading(&o.parts), tl!("Cancel"), acts),
        OutState::Waiting | OutState::Sending => going(ui, t, view, o, tl!("Sending…"), tl!("Delete"), acts),
    }
}

/// Whether it was kept back because whoever is there wasn't accepted, and they are by now: that is no reason any
/// more, and Retry is all there is to say.
fn accepted_since(p: &Pane, reason: Unsent) -> bool {
    reason == Unsent::NotAccepted && !p.stranger
}

/// Under an edit or a deletion going out (`o`): "Editing…" or "Deleting…", and Cancel while the
/// outbox holds it waiting its turn; or "Not edited" or "Not deleted", why, and Retry and Cancel.
pub(super) fn change_state(p: &Pane, ui: &mut Ui, o: &Outgoing, acts: &mut Vec<Action>) {
    let edit = matches!(o.what, OutKind::Edit { .. });
    let OutState::NotSent { reason, code } = &o.state else {
        going(ui, &p.t, &p.view, o, if edit { tl!("Editing…") } else { tl!("Deleting…") }, tl!("Cancel"), acts);
        return;
    };
    let headline = if edit { tl!("Not edited") } else { tl!("Not deleted") };
    let why = if accepted_since(p, *reason) { Cow::Borrowed("") } else { change_why(p.view.service, &p.s.clock, *reason) };
    not_made(ui, p, o, (headline, &why, code.as_deref()), tl!("Cancel"), acts);
}

/// `said` ("Sending…"), and `let_go` (Delete, Cancel) while the outbox holds it waiting its turn
/// or its files go up: not yet taken (numbered 0), or being sent, it may be in Teams already.
fn going(ui: &mut Ui, t: &Tokens, view: &ChatView, o: &Outgoing, said: &str, let_go: &str, acts: &mut Vec<Action>) {
    ui.label(RichText::new(said).size(11.0).color(t.dim));
    if o.seq != 0 && matches!(o.state, OutState::Waiting | OutState::Uploading) {
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            if ui.button(let_go).clicked() {
                acts.extend(view.service.act("discard", which(view, o)));
            }
        });
    }
}

/// What wasn't made: its headline ("Not sent") in the danger colour (none: why is said in it), why with
/// Teams' code after it, then `let_go` (Delete, Cancel) and Retry, and Copy for the words of a message where the service
/// has it (`Abilities::copy_unsent`). A message the outbox refused with its files (numbered 0) isn't
/// sent again as it is: it says to attach them again, and has no Retry; nor has one in a stranger's chat, until
/// they are accepted. One whose file couldn't be given
/// to someone outside has its other ways beside them ([`outside::ways`]).
fn not_made(ui: &mut Ui, p: &Pane, o: &Outgoing, (headline, why, code): (&str, &str, Option<&str>), let_go: &str, acts: &mut Vec<Action>) {
    let (t, view) = (&p.t, &p.view);
    let ways = outside::ways(p, o);
    let why = match code.map(one_line).filter(|c| !c.is_empty()) {
        Some(code) => format!("{why} ({code})"),
        None => why.to_string(),
    };
    if ways.any() {
        // Longer than a line: people are named, or what to do is said.
        ui.label(RichText::new(headline).size(11.5).strong().color(t.danger));
        ui.add(egui::Label::new(RichText::new(why).size(11.5).color(t.dim)).wrap());
    } else {
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            if !why.is_empty() {
                ui.label(RichText::new(why).size(11.5).color(if headline.is_empty() { t.danger } else { t.dim }));
            }
            if !headline.is_empty() {
                ui.label(RichText::new(headline).size(11.5).strong().color(t.danger));
            }
        });
    }
    let attach_again = match view.service {
        Service::Teams | Service::Talk => o.seq == 0 && !o.parts.is_empty(),
        // The engine keeps it with its files.
        Service::Webex => false,
    };
    // Who is there isn't known: the same files would be refused again.
    let unknown = matches!(o.state, OutState::NotSent { reason: Unsent::MembersUnknown, .. });
    if attach_again && !unknown {
        ui.label(RichText::new(tl!("Attach the files again to send it")).size(11.5).color(t.dim));
    }
    ways.said(ui, t);
    let which = which(view, o);
    // From the right; in a narrow pane, on the next line.
    ui.with_layout(Layout::right_to_left(Align::Min).with_main_wrap(ways.any()), |ui| {
        if ui.button(let_go).clicked() {
            acts.extend(view.service.act("discard", which.clone()));
        }
        // Not to a stranger: the barrier says what is to be done first.
        if !attach_again && !p.stranger && ui.button(tl!("Retry")).clicked() {
            acts.extend(view.service.act("retry", which.clone()));
        }
        ways.buttons(ui, &which, acts);
        let words = (view.can.copy_unsent && o.what == OutKind::Send).then(|| o.body.plain()).filter(|w| !w.trim().is_empty());
        if words.is_some() && ui.button(tl!("Copy")).clicked() {
            ui.ctx().copy_text(words.unwrap_or_default());
        }
    });
}
