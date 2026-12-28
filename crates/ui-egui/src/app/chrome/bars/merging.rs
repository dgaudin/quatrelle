// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The status bar's line for a mail merge on its way: how many of its messages went, of how many,
//! what makes the rest wait, and a button that keeps what hasn't gone from ever going.

use quatrelle_engine::OutboxMerge;

use crate::*;

/// The words of a merge's line.
pub(crate) fn merge_text(s: &Session, m: &OutboxMerge) -> String {
    let (sent, of) = (m.sent, m.of);
    if m.asked_back > 0 {
        return tf!("Mail merge: {n} of {of} still to be taken back from the server", n = m.asked_back, of = of);
    }
    if m.stopped {
        return tf!("Mail merge: stopping, {sent} of {of} sent", sent = sent, of = of);
    }
    if m.not_before > s.clock.now {
        let when = i18n::date(&quatrelle_engine::model::dates::full_time(m.not_before, &s.clock));
        return tf!("Mail merge: {n} of {of} to go {when}", n = m.left.saturating_add(m.held), of = of, when = when);
    }
    tf!("Mail merge: {sent} of {of} sent", sent = sent, of = of)
}

/// A line for each merge with messages still to go, in the status bar's left part; the one whose
/// Stop was clicked.
pub(crate) fn merge_lines(ui: &mut Ui, s: &Session, t: &Tokens) -> Option<u64> {
    let mut stop = None;
    for m in s.outbox_merges().iter().filter(|m| m.is_going()) {
        let text = merge_text(s, m);
        let about = match &m.waits {
            Some(why) => tf!("“{subject}” waits: {error}", subject = m.subject, error = i18n::error(why)),
            None => m.subject.clone(),
        };
        let color = if m.waits.is_some() { t.warn } else { t.accent };
        ui.label(RichText::new(&text).color(color).small()).on_hover_text(&about);
        if m.waits.is_some() {
            let said = if m.given_up { tl!("not tried again by itself") } else { tl!("waiting for the server") };
            ui.label(RichText::new(said).color(t.warn).small()).on_hover_text(&about);
        }
        progress_line(ui, t, &text, m.sent, m.of, 90.0);
        let button = ui.add_enabled(m.can_stop(), egui::Button::new(RichText::new(tl!("Stop what hasn't gone")).small()).small());
        if button
            .on_hover_text(tl!("What went stays sent; the rest is taken out of the Outbox, and back from the server that has it until its time"))
            .clicked()
        {
            stop = Some(m.id);
        }
    }
    stop
}

/// A thin bar for `done` of `of`, read as `text` by a screen reader.
pub(crate) fn progress_line(ui: &mut Ui, t: &Tokens, text: &str, done: usize, of: usize, width: f32) {
    // Counts are cast to floats for a fraction only: a thousand fit exactly.
    let fraction = if of == 0 { 0.0 } else { (done.min(of) as f32 / of as f32).clamp(0.0, 1.0) };
    let bar = ui.add(egui::ProgressBar::new(fraction).desired_width(width).desired_height(5.0).fill(t.accent));
    bar.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, text);
        info.value = Some((f64::from(fraction) * 100.0).floor());
        info
    });
}
