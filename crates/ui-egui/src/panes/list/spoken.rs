// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! What a list row says aloud to a screen reader.

use super::*;

/// To a screen reader a row is one item of the list: who, the subject, when, and what its
/// markers show (a sender to check, external, unread, flagged or completed, what the message is
/// or was done with, attachments), its categories, and what the columns added to the table (`cols`;
/// none for a card) have of it, each under its heading's name; last, the
/// names of the person's rules that change its look (`rules`), as a colour says nothing here. `count`:
/// the messages of the conversation it stands for.
pub(super) fn row_spoken(
    s: &Session,
    m: &Summary,
    marks: &quatrelle_engine::SenderMarks,
    (unread, count): (bool, usize),
    sent_view: bool,
    cols: &[(Col, f32, f32)],
    rules: &[String],
) -> String {
    let mut who = if sent_view { m.to.first().map(|a| a.display().to_string()).unwrap_or_default() } else { m.from.display().to_string() };
    if marks.address {
        who = format!("{who} <{}>", m.from.email.trim());
    }
    let subject = if m.subject.is_empty() { tl!("(no subject)") } else { m.subject.as_str() };
    let mut spoken = vec![who, subject.to_string(), crate::i18n::date(&dates::list_time(m.received_at(), &s.clock))];
    // A conversation: how many messages its row stands for.
    if count > 1 {
        spoken.push(tf!("{n} messages", n = count));
    }
    // One waiting in the Outbox: why it hasn't gone, which its row shows in its preview's place.
    if s.view == quatrelle_engine::View::Outbox && !m.preview.trim().is_empty() {
        spoken.push(m.preview.trim().to_string());
    }
    if let Some(score) = marks.scam {
        spoken.push(crate::reading::scam_headline(score).to_string());
    }
    for (on, word) in [
        (marks.warning, "Check who sent it"),
        (marks.external, "External"),
        (unread, "Unread"),
        (m.flags.flagged, "Flagged"),
        (m.flags.follow_up_complete(), "Completed"),
        (m.mentioned, "Mentioned"),
        (has_expired(s, m), "Expired"),
    ] {
        if on {
            spoken.push(tl!(word).to_string());
        }
    }
    // What it is and what was done with it, everything true of it, not only its one icon.
    spoken.extend(s.list_said(m).into_iter().map(icon_column::label).filter(|w| !w.is_empty()).map(str::to_string));
    if m.has_attachments {
        spoken.push(tl!("Has attachments").to_string());
    }
    // Its categories by name, whether the list shows them as dots or as names (#356).
    spoken.extend(s.categories_of(m).iter().map(|c| crate::i18n::category(&c.name).to_string()));
    for (c, _, _) in cols {
        if let Some(said) = added_text(s, m, *c) {
            spoken.push(format!("{}: {said}", column_name(*c, false)));
        }
    }
    spoken.extend(rules.iter().cloned());
    spoken.join(", ")
}

/// Whether the message has expired, as its sender set it: its subject is struck, and nothing else
/// happens to it.
pub(super) fn has_expired(s: &Session, m: &Summary) -> bool {
    quatrelle_engine::model::expired(m.expires, s.clock.now)
}

/// The line through the subject of a message that has expired, `size` drawn at `at`.
pub(super) fn strike(p: &egui::Painter, at: egui::Pos2, size: egui::Vec2, color: Color32) {
    p.hline(at.x..=at.x + size.x, at.y + size.y * 0.55, egui::Stroke::new(1.0, color));
}
