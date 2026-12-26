// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a message's sender says of it, above it: how they'd like it treated, and until when it's
//! worth reading; and, above a delivery report, what it says became of a message, with the
//! message itself when it was sent from here. A report is anyone's word: it's shown as what it
//! says, and one that matches nothing sent says that too.

use quatrelle_engine::mime::Report;
use quatrelle_engine::model::{Sensitivity, expired};

use super::*;

/// The recipients of a report shown; the others are counted.
const SHOWN: usize = 5;

/// One line above the message: its icon, and its text, in small, on as many lines as it needs.
pub(super) fn line(ui: &mut Ui, icon: Icon, tint: Color32, text: &str, color: Color32) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (ir, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
        icons::paint(ui.painter(), ir, icon, tint);
        ui.add(egui::Label::new(RichText::new(text).color(color).small()).wrap());
    });
}

/// What `s` asks of whoever reads the message, in a sentence; nothing for a normal one.
pub(in crate::reading) fn sensitivity_line(s: Sensitivity) -> Option<&'static str> {
    match s {
        Sensitivity::Normal => None,
        Sensitivity::Personal => Some(tl!("The sender marked this message as personal.")),
        Sensitivity::Private => Some(tl!("The sender marked this message as private.")),
        Sensitivity::Confidential => Some(tl!("The sender marked this message as confidential.")),
    }
}

/// What a report says of one recipient.
fn reported(action: Report, who: &str) -> String {
    match action {
        Report::Failed => tf!("Not delivered to {who}", who = who),
        Report::Delayed => tf!("Not delivered yet to {who}", who = who),
        Report::Delivered => tf!("Delivered to {who}", who = who),
        Report::Displayed => tf!("Read by {who}", who = who),
        Report::Deleted => tf!("Deleted by {who}", who = who),
    }
}

pub(super) fn about(s: &Session, t: &Tokens, ui: &mut Ui, key: &MessageKey, p: &mime::Parsed, acts: &mut Vec<Action>) {
    let mut any = false;
    if let Some(what) = sensitivity_line(p.sensitivity) {
        line(ui, Icon::Lock, t.dim, what, t.text);
        any = true;
    }
    if p.expires != 0 {
        let when = crate::i18n::date(&dates::full_time(p.expires, &s.clock));
        if expired(p.expires, s.clock.now) {
            line(ui, Icon::Clock, t.warn, &tf!("This message expired on {when}. It stays here until you delete it.", when = when), t.text);
        } else {
            line(ui, Icon::Clock, t.dim, &tf!("This message expires on {when}.", when = when), t.dim);
        }
        any = true;
    }
    if let Some(a) = s.about_sent(key) {
        report(t, ui, a, acts);
        any = true;
    }
    if any {
        ui.add_space(6.0);
    }
}

fn report(t: &Tokens, ui: &mut Ui, a: &quatrelle_engine::AboutSent, acts: &mut Vec<Action>) {
    // What it claims is worth its message: without one, only that it matches nothing.
    let Some(sent) = &a.sent else {
        let reading = a.report.recipients.iter().any(|r| matches!(r.action, Report::Displayed | Report::Deleted));
        let why = if reading {
            tl!("This read receipt matches no message found in your sent mail. It may not be about one of yours.")
        } else {
            tl!("This delivery report matches no message found in your sent mail. It may not be about one of yours.")
        };
        line(ui, Icon::Warning, t.warn, why, t.text);
        return;
    };
    for r in a.report.recipients.iter().take(SHOWN) {
        // Not vouched for: who had the message knows its id, and could name anyone.
        let unsaid = a.may_have_gone_to(&r.address);
        if !unsaid && !a.went_to(&r.address) {
            line(ui, Icon::Info, t.dim, &tf!("The report names {who}, an address this message wasn't sent to from here.", who = r.address), t.dim);
            continue;
        }
        let (icon, tint) = match r.action {
            Report::Failed => (Icon::NotDelivered, t.danger),
            Report::Delayed => (Icon::Delayed, t.warn),
            _ => (Icon::Delivered, t.dim),
        };
        line(ui, icon, tint, &reported(r.action, &r.address), t.text);
        if unsaid {
            let why = tf!("{who} is in neither To nor Cc: the copy of this message kept here doesn't say who was in Bcc.", who = r.address);
            line(ui, Icon::Info, t.dim, &why, t.dim);
        }
    }
    let more = a.report.recipients.len().saturating_sub(SHOWN).saturating_add(a.report.more);
    if more > 0 {
        ui.label(RichText::new(tf!("And {n} other recipients.", n = more)).color(t.dim).small());
    }
    let subject = if a.subject.is_empty() { tl!("(no subject)") } else { a.subject.as_str() };
    if ui.link(RichText::new(tf!("Open the message sent: {subject}", subject = subject)).small()).clicked() {
        acts.push(Action::Run("message.popOut", json!({"key": sent.to_id()})));
    }
}
