// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The subject's row: its field, and, as in Outlook, `@` followed by a letter in it opens, under
//! the `@`, the same list of people the To field offers ([`Mentions`]). The choice writes
//! `@Name` in the subject, plain text, and adds the person to To when they aren't in it or Cc.

use quatrelle_engine::model::addr::Accepts;

use super::*;
use crate::rich_edit::Mentions;

/// Where the subject's mention list is kept between frames (egui's memory, by the field).
fn kept(subject: egui::Id) -> egui::Id {
    subject.with("mentions")
}

/// The subject's row of the message `c` being written, its spelling checked as `check` says and
/// the characters `lit` lit (what Find found there).
pub(super) fn row(
    ui: &mut Ui,
    s: &mut Session,
    t: &Tokens,
    c: &mut quatrelle_engine::Compose,
    check: &crate::spellcheck::Check,
    lit: Option<std::ops::Range<usize>>,
) {
    let id = find::subject_id(c.id);
    let ctx = ui.ctx().clone();
    let mut m: Mentions = ctx.data_mut(|d| d.get_temp(kept(id))).unwrap_or_default();
    // The open list takes the arrows, Enter and Escape before the field sees them.
    if let Some(k) = m.keys(ui) {
        take(&ctx, &mut m, c, id, k);
    }
    let cursor = |c: &quatrelle_engine::Compose| crate::rich_edit::caret(&ctx, id).map_or(c.subject.chars().count(), |(_, to)| to);
    // While an `@…` is at the cursor, Escape acts on its list, not on egui's focus.
    let popup = m.showing() || quatrelle_engine::mime::rich::mention::at_token(&c.subject, cursor(c)).is_some();
    let r = ui
        .horizontal(|ui| {
            let l = ui.add_sized(vec2(label_w(ui), ROW_H), egui::Label::new(RichText::new(tl!("Subject")).color(t.dim)));
            // Named by its label, for a screen reader (it read "edit", nothing more).
            underlined_spelling(ui, t, id, &mut c.subject, "Add a subject", check, lit, popup).labelled_by(l.id)
        })
        .inner;
    let focused = ui.memory(|mem| mem.has_focus(id));
    let account = c.account.clone();
    let window = c.id;
    let mut suggest = |typed: &str| s.people_suggest(FieldId { window, name: "to" }, Some(&account), &Accepts::RECIPIENTS, typed);
    let at = cursor(c);
    m.follow(&c.subject, at, focused, Some(&mut suggest));
    if let Some(start) = m.open.as_ref().filter(|_| m.showing()).map(|o| o.start) {
        // Under the field, from its `@` (as far as the field's end lets the list go).
        let before: String = c.subject.chars().take(start).collect();
        let font = egui::TextStyle::Body.resolve(ui.style());
        let x = ui.fonts_mut(|f| f.layout_no_wrap(before, font, t.text).size().x);
        let left = (r.rect.left() + 4.0 + x).min(r.rect.right() - Mentions::WIDTH).max(r.rect.left());
        if let Some(k) = m.list(ui, t, egui::pos2(left, r.rect.bottom() + 2.0), ("subject", c.id)) {
            take(&ctx, &mut m, c, id, k);
        }
    }
    ctx.data_mut(|d| d.insert_temp(kept(id), m));
}

/// Take the suggestion `k`: the `@…` typed in the subject becomes `@Name`, and they go in To
/// when they aren't in it or Cc. The cursor goes just after it.
fn take(ctx: &egui::Context, m: &mut Mentions, c: &mut quatrelle_engine::Compose, id: egui::Id, k: usize) {
    let Some((email, name)) = m.person(k) else { return };
    m.open = None;
    let at = crate::rich_edit::caret(ctx, id).map_or(c.subject.chars().count(), |(_, to)| to);
    if let Ok(end) = c.insert_subject_mention(&email, &name, at) {
        crate::rich_edit::set_caret(ctx, id, end, end);
    }
}

/// A one-line field whose misspelt words are underlined in red, as the message's are (the
/// subject: the words people read first), checked as `check` says (the message's language).
/// With a list open under it (`popup`: the subject's mentions), Escape is the list's.
#[allow(clippy::too_many_arguments)]
fn underlined_spelling(
    ui: &mut Ui,
    t: &Tokens,
    id: egui::Id,
    value: &mut String,
    hint: &str,
    check: &crate::spellcheck::Check,
    lit: Option<std::ops::Range<usize>>,
    popup: bool,
) -> egui::Response {
    let colour = t.danger;
    let mut layouter = move |ui: &egui::Ui, buf: &dyn egui::TextBuffer, wrap: f32| {
        let text = buf.as_str().to_string();
        let font = egui::TextStyle::Body.resolve(ui.style());
        let mut job = egui::text::LayoutJob::simple(text.clone(), font, ui.visuals().text_color(), wrap);
        crate::spellcheck::underline_with(&mut job, &text, colour, check);
        if let Some(r) = &lit {
            find::light(&mut job, &text, r, ui.visuals().selection.bg_fill.gamma_multiply(0.45));
        }
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let edit = egui::TextEdit::singleline(value).id(id).hint_text(tl!(hint));
    let mut filter = edit.get_event_filter();
    filter.escape = popup;
    underlined(ui, t, edit.event_filter(filter).layouter(&mut layouter))
}
