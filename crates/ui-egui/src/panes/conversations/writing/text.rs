// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The box's text: the text box and how it's laid out ([`edit`]: bold, italic and the people
//! @mentioned), Ctrl+B and Ctrl+I ([`toggle`]), and going between its characters and its bytes
//! ([`Chars`], [`runs`]).

use egui::text::{LayoutJob, TextFormat};
use egui::{Key, KeyboardShortcut, Modifiers, Ui};
use quatrelle_engine::mime::rich;

use super::*;

/// The text's size.
const SIZE: f32 = 14.0;

/// Where each character of a text starts, to go between characters and bytes.
pub(super) struct Chars {
    starts: Vec<usize>,
    len: usize,
}

impl Chars {
    pub(super) fn of(text: &str) -> Chars {
        Chars { starts: text.char_indices().map(|(b, _)| b).collect(), len: text.len() }
    }

    /// The character a byte starts (the text's end too).
    fn at(&self, b: usize) -> Option<usize> {
        if b == self.len { Some(self.starts.len()) } else { self.starts.binary_search(&b).ok() }
    }

    /// A byte range's characters, both ends on characters' starts.
    pub(super) fn range(&self, r: &Range<usize>) -> Option<Range<usize>> {
        let (from, to) = (self.at(r.start)?, self.at(r.end)?);
        (from <= to).then_some(from..to)
    }

    /// The first byte of character `c` (the text's end too).
    pub(super) fn byte(&self, c: usize) -> Option<usize> {
        if c == self.starts.len() { Some(self.len) } else { self.starts.get(c).copied() }
    }
}

/// The byte character `c` of `text` starts at; past the text, its end.
pub(super) fn byte_at(text: &str, c: usize) -> usize {
    text.char_indices().nth(c).map_or(text.len(), |(b, _)| b)
}

/// The byte ranges of `text` in bold and in italic, as `teams.send` takes them.
pub(super) fn runs(text: &str, styles: &Styles) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    let looks: Vec<(bool, bool)> = styles.palette.iter().map(|s| (s.bold, s.italic)).collect();
    let (mut bold, mut italic) = (Vec::new(), Vec::new());
    let (mut b, mut i) = (None, None);
    for (k, (at, _)) in text.char_indices().enumerate() {
        let (is_b, is_i) = styles.chars.get(k).and_then(|&p| looks.get(usize::from(p))).copied().unwrap_or_default();
        span(&mut bold, &mut b, is_b, at);
        span(&mut italic, &mut i, is_i, at);
    }
    span(&mut bold, &mut b, false, text.len());
    span(&mut italic, &mut i, false, text.len());
    (bold, italic)
}

/// A run of a style opened at `at` (`on`), or closed there.
fn span(out: &mut Vec<Range<usize>>, open: &mut Option<usize>, on: bool, at: usize) {
    match (*open, on) {
        (None, true) => *open = Some(at),
        (Some(from), false) => {
            out.push(from..at);
            *open = None;
        }
        _ => {}
    }
}

/// Bold or italic (`get`, `set`) on the selection, off when all of it has it already; with
/// nothing selected, for what's typed next.
pub(super) fn toggle(d: &mut ChatDraft, get: fn(&Style) -> bool, set: fn(&mut Style, bool)) {
    d.styles.fit(&d.text);
    let sel = d.sel.clone();
    if sel.is_empty() {
        let mut next = d.typing.clone().unwrap_or_else(|| rich_edit::typing_style(&d.text, &d.styles, sel.start));
        let on = !get(&next);
        set(&mut next, on);
        d.typing = Some(next);
        return;
    }
    let on = !rich::all(&d.text, &d.styles, sel.clone(), get);
    d.styles.restyle(&d.text, sel, |s| {
        let mut s = s.clone();
        set(&mut s, on);
        s
    });
    d.said = None;
    d.weigh();
}

/// The text box: its bold and italic drawn from the styles, which follow each change as the mail
/// editor's do, and its mentions as a bubble draws them, which follow it too. `hint`: what is written
/// there, while it is empty.
pub(super) fn edit(ui: &mut Ui, t: &Tokens, d: &mut ChatDraft, id: egui::Id, hint: &str) {
    d.styles.fit(&d.text);
    let before = d.text.clone();
    let styles = d.styles.clone();
    let typing = d.typing.clone().unwrap_or_else(|| rich_edit::typing_style(&before, &styles, d.sel.start));
    let sel = d.sel.clone();
    let marks = d.mentions.clone();
    let t = *t;
    let mut layouter = |ui: &Ui, buf: &dyn egui::TextBuffer, wrap: f32| {
        let text = buf.as_str();
        let followed;
        let marks = if text == before {
            &marks
        } else {
            let mut m = marks.clone();
            mentions::follow(&mut m, &before, text);
            followed = m;
            &followed
        };
        ui.painter().layout_job(job(text, &rich_edit::following(&before, text, &styles, &typing, &sel), marks, &t, wrap))
    };
    let out = egui::TextEdit::multiline(&mut d.text)
        .id(id)
        .frame(egui::Frame::NONE)
        .hint_text(hint)
        .desired_width(f32::INFINITY)
        .desired_rows(1)
        .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter))
        .layouter(&mut layouter)
        .show(ui);
    let cursor = out.cursor_range.map(|r| {
        let r = r.as_sorted_char_range();
        r.start.0..r.end.0
    });
    if d.text != before {
        d.styles.edit_at(&before, &d.text, &typing, cursor.as_ref().map(|r| r.end));
        mentions::follow(&mut d.mentions, &before, &d.text);
        d.changed();
        ui.ctx().request_repaint();
    } else if cursor.as_ref().is_some_and(|r| *r != d.sel) {
        // The cursor moved: what Ctrl+B or Ctrl+I set for typing no longer applies.
        d.typing = None;
    }
    if let Some(r) = cursor {
        d.sel = r;
    }
}

/// `text` laid out in its bold and italic, its `mentions` (in the text's order) in the accent on
/// its soft tint, as a bubble draws them.
fn job(text: &str, styles: &Styles, mentions: &[BoxMention], t: &Tokens, wrap: f32) -> LayoutJob {
    let looks: Vec<(bool, bool)> = styles.palette.iter().map(|s| (s.bold, s.italic)).collect();
    let format = |(bold, italics, mention): (bool, bool, bool)| TextFormat {
        font_id: if bold { theme::bold(SIZE) } else { theme::regular(SIZE) },
        color: if mention { t.accent } else { t.text },
        background: if mention { t.accent_soft } else { egui::Color32::TRANSPARENT },
        italics,
        ..Default::default()
    };
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap;
    let mut marks = mentions.iter().map(|m| &m.chars).peekable();
    let mut start = 0;
    let mut look = None;
    for (k, (at, _)) in text.char_indices().enumerate() {
        while marks.peek().is_some_and(|r| r.end <= k) {
            marks.next();
        }
        let (bold, italic) = styles.chars.get(k).and_then(|&p| looks.get(usize::from(p))).copied().unwrap_or_default();
        let here = (bold, italic, marks.peek().is_some_and(|r| r.contains(&k)));
        if look != Some(here) {
            if let (Some(was), Some(part)) = (look, text.get(start..at)) {
                job.append(part, 0.0, format(was));
            }
            (start, look) = (at, Some(here));
        }
    }
    match (look, text.get(start..)) {
        (Some(was), Some(part)) => job.append(part, 0.0, format(was)),
        // Empty: the box still has a line's height.
        _ => job.append("", 0.0, format((false, false, false))),
    }
    job
}
