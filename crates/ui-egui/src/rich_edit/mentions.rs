// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The mention list in the message text (and the subject, `reading::compose::subject`): `@`
//! followed by a letter opens, under the cursor, the same list of people the To field offers.
//! The arrows and Enter choose, Escape closes, and a space or a punctuation without a choice
//! leaves the text as it is (the token no longer ends at the cursor). The choice replaces the
//! `@…` typed with `@Name` (a `mailto:` link in the text, plain text in the subject), and adds
//! the person to To when they aren't in it or Cc.

use std::hash::Hash;

use egui::{Pos2, Rect, Sense, Ui, pos2, vec2};
use quatrelle_engine::mime::rich;
use quatrelle_engine::{Compose, Suggestion};

use super::{Editor, body_id, is_standalone, set_selection};
use crate::look::people_field::kind_icon;
use crate::theme::{self, Tokens};
use crate::{icons, widgets};

/// A row's height in the list.
const ROW_H: f32 = 34.0;
/// The list's width.
const W: f32 = 320.0;

/// A mention list's state for one field, kept between frames.
#[derive(Clone, Default)]
pub(crate) struct Mentions {
    pub open: Option<Open>,
}

/// The list while it's open.
#[derive(Clone)]
pub(crate) struct Open {
    /// Where the `@` stands (in characters).
    pub start: usize,
    /// What was typed after it.
    pub typed: String,
    /// The people offered for it, best first.
    pub list: Vec<Suggestion>,
    /// The row highlighted.
    pub hi: usize,
    /// Escape was pressed for this token: the list stays closed until the typed text changes.
    pub dismissed: bool,
}

impl Mentions {
    /// The list's width.
    pub(crate) const WIDTH: f32 = W;

    /// Whether the list shows: open, and not closed by Escape.
    pub(crate) fn showing(&self) -> bool {
        self.open.as_ref().is_some_and(|o| !o.dismissed)
    }

    /// The keys the open list takes, before the text box sees them: the arrows move in it,
    /// Enter takes the highlighted row (its number is returned), Escape closes it (until the
    /// text changes). Anything else goes to the text, so a space or punctuation without a
    /// choice leaves the text as it is.
    pub(crate) fn keys(&mut self, ui: &mut Ui) -> Option<usize> {
        enum K {
            Esc,
            Down,
            Up,
            Enter,
        }
        // Nothing to take while no list shows: Escape then goes to the rest (a menu's, egui's).
        if !self.showing() {
            return None;
        }
        let n = self.open.as_ref().map_or(0, |o| o.list.len());
        let mut pressed = None;
        ui.input_mut(|i| {
            if i.consume_key(egui::Modifiers::NONE, egui::Key::Escape) {
                pressed = Some(K::Esc);
            } else if n > 0 && i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                pressed = Some(K::Down);
            } else if n > 0 && i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                pressed = Some(K::Up);
            } else if n > 0 && i.consume_key(egui::Modifiers::NONE, egui::Key::Enter) {
                pressed = Some(K::Enter);
            }
        });
        let o = self.open.as_mut()?;
        match pressed? {
            K::Esc => o.dismissed = true,
            K::Down => o.hi = (o.hi + 1).min(n.saturating_sub(1)),
            K::Up => o.hi = o.hi.saturating_sub(1),
            K::Enter => return Some(o.hi),
        }
        None
    }

    /// Follow `text` and its cursor (`cursor`, in characters): the `@…` ending at the cursor
    /// opens the list (unless Escape closed it for this very token), anything else closes it.
    /// `suggest` asks the session for the people the typed text fits (the To field's own list).
    pub(crate) fn follow(&mut self, text: &str, cursor: usize, focused: bool, suggest: Option<&mut dyn FnMut(&str) -> Vec<Suggestion>>) {
        if !focused {
            // The keyboard went elsewhere: the list goes with it, unless Escape just closed it
            // for this token (it stays closed until the typed text changes).
            if self.showing() {
                self.open = None;
            }
            return;
        }
        let token = rich::mention::at_token(text, cursor);
        let same = matches!((&self.open, &token), (Some(o), Some((start, typed))) if o.start == *start && o.typed == *typed);
        if !same {
            self.open = token.map(|(start, typed)| Open { start, typed: typed.to_string(), list: Vec::new(), hi: 0, dismissed: false });
        }
        if let (Some(suggest), Some(o)) = (suggest, &mut self.open) {
            o.list = suggest(&o.typed).into_iter().take(quatrelle_engine::MAX_SUGGESTIONS).collect();
            if o.hi >= o.list.len() {
                o.hi = o.list.len().saturating_sub(1);
            }
        }
    }

    /// Draw the list with its top left at `at`, over everything (`salt` tells it from another
    /// field's); the row clicked.
    pub(crate) fn list(&self, ui: &mut Ui, t: &Tokens, at: Pos2, salt: impl Hash + std::fmt::Debug) -> Option<usize> {
        let o = self.open.as_ref().filter(|o| !o.dismissed && !o.list.is_empty())?;
        let mut pick = None;
        egui::Area::new(egui::Id::unique(("mention-list", salt))).order(egui::Order::Foreground).fixed_pos(at).show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).inner_margin(egui::Margin::same(4)).show(ui, |ui| {
                ui.set_width(W);
                ui.spacing_mut().item_spacing.y = 0.0;
                for (n, s) in o.list.iter().enumerate() {
                    let (rect, resp) = ui.allocate_exact_size(vec2(W - 8.0, ROW_H), Sense::click());
                    let name = s.who.display().to_string();
                    widgets::named(ui, &resp, &name, true, None);
                    let on = n == o.hi;
                    if on || resp.hovered() {
                        ui.painter().rect_filled(rect, 4.0, if on { t.accent_soft } else { t.hover_row });
                    }
                    let p = ui.painter();
                    let icon = Rect::from_center_size(pos2(rect.left() + 16.0, rect.center().y), vec2(16.0, 16.0));
                    icons::paint(p, icon, kind_icon(s.who.kind), t.accent);
                    let left = icon.right() + 8.0;
                    let g = widgets::one_line(ui, &name, theme::regular(13.0), t.text, rect.right() - 8.0 - left);
                    p.galley(pos2(left, rect.center().y - g.size().y / 2.0 - 5.0), g, t.text);
                    if !s.who.address.is_empty() {
                        let a = widgets::one_line(ui, &s.who.address, theme::regular(11.5), t.dim, rect.right() - 8.0 - left);
                        p.galley(pos2(left, rect.center().y + 3.0), a, t.dim);
                    }
                    if resp.clicked() {
                        pick = Some(n);
                    }
                }
            });
        });
        pick
    }

    /// The person on row `k`: their address, and the name the list shows for them (their
    /// address when it has no name).
    pub(crate) fn person(&self, k: usize) -> Option<(String, String)> {
        let s = self.open.as_ref()?.list.get(k)?;
        Some((s.who.address.trim().to_string(), s.who.display().trim().to_string()))
    }
}

/// The keys the open list of the message's text takes, before its text box sees them; Enter
/// takes the highlighted person.
pub(crate) fn keys(ui: &mut Ui, ed: &mut Editor, c: &mut Compose) {
    if let Some(k) = ed.mentions.keys(ui) {
        let ctx = ui.ctx().clone();
        take(&ctx, ed, c, k);
    }
}

/// Follow the message's text: its own body only (not a signature, not the original under a
/// reply).
pub(crate) fn update(ed: &mut Editor, c: &Compose, focused: bool, suggest: Option<&mut dyn FnMut(&str) -> Vec<Suggestion>>) {
    if is_standalone(c.id) || ed.in_quote {
        ed.mentions.open = None;
        return;
    }
    let cursor = ed.sel.end;
    ed.mentions.follow(&c.body, cursor, focused, suggest);
}

/// Draw the list under the cursor; a click on a row takes it.
pub(crate) fn show(ui: &mut Ui, t: &Tokens, ed: &mut Editor, c: &mut Compose, galley: &egui::Galley, origin: Pos2) {
    if !ed.mentions.showing() {
        return;
    }
    let row = galley.pos_from_cursor(egui::text::CCursor::new(ed.sel.end.min(c.body.chars().count())));
    let at = (origin.to_vec2() + row.min.to_vec2() + vec2(0.0, row.height() + 2.0)).to_pos2();
    if let Some(k) = ed.mentions.list(ui, t, at, c.id) {
        let ctx = ui.ctx().clone();
        take(&ctx, ed, c, k);
    }
}

/// Take the suggestion `k`: the `@…` typed becomes `@Name`, linked to their address, and they
/// go in To when they aren't in it or Cc. The cursor goes just after the mention.
fn take(ctx: &egui::Context, ed: &mut Editor, c: &mut Compose, k: usize) {
    let Some((email, name)) = ed.mentions.person(k) else { return };
    ed.mentions.open = None;
    if let Ok(end) = c.insert_mention(&email, &name, ed.sel.end) {
        ed.sel = end..end;
        set_selection(ctx, body_id(c), end..end);
    }
}

#[cfg(test)]
mod tests {
    use egui::{Key, Modifiers, RawInput, Rect, vec2};
    use quatrelle_engine::model::{Addressee, AddresseeKind};
    use quatrelle_engine::{
        Source,
        mime::rich::{Style, Styles},
    };

    use super::*;
    use crate::rich_edit::body;
    use crate::theme::Tokens;

    fn people() -> Vec<Suggestion> {
        vec![
            Suggestion { who: Addressee::new("Jean Alic", "jean@x.example", AddresseeKind::Unknown), source: Source::Contacts },
            Suggestion { who: Addressee::new("Jeanne Bô", "jeanne@y.example", AddresseeKind::Unknown), source: Source::Recent },
        ]
    }

    /// One frame of the body text box, typing `events` into it, with the To field's
    /// suggestions. The first frame gives the text box the keyboard (`start`), as a click in it
    /// does.
    fn frame(ctx: &egui::Context, t: &Tokens, ed: &mut Editor, c: &mut Compose, events: Vec<egui::Event>, start: Option<usize>) {
        let input = RawInput { events, screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 600.0))), ..Default::default() };
        let mut acts = Vec::new();
        let mut suggest = |_q: &str| people();
        let mut out = ctx.run_ui(input, |ui| body(ui, t, ed, c, start, &mut acts, Some(&mut suggest)));
        out.textures_delta.clear();
    }

    fn key(k: Key) -> egui::Event {
        egui::Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
    }

    fn text(s: &str) -> egui::Event {
        egui::Event::Text(s.into())
    }

    #[test]
    fn at_opens_the_list_and_enter_takes_the_highlighted_person() {
        let ctx = egui::Context::default();
        let t = Tokens::light();
        let mut c = Compose { body: "Salut ".into(), ..Default::default() };
        c.styles = Styles::plain(&c.body);
        let mut ed = Editor::new(c.id);
        frame(&ctx, &t, &mut ed, &mut c, vec![], Some(6));
        // `@` alone opens nothing; the letter after it does.
        frame(&ctx, &t, &mut ed, &mut c, vec![text("@")], None);
        assert!(ed.mentions.open.is_none(), "a bare @ opens nothing");
        frame(&ctx, &t, &mut ed, &mut c, vec![text("j")], None);
        let o = ed.mentions.open.as_ref().expect("the list is open on @j");
        assert_eq!((o.start, o.typed.as_str()), (6, "j"));
        assert_eq!(o.list.len(), 2);
        // Down then Enter takes the second person.
        frame(&ctx, &t, &mut ed, &mut c, vec![key(Key::ArrowDown)], None);
        assert_eq!(ed.mentions.open.as_ref().unwrap().hi, 1);
        frame(&ctx, &t, &mut ed, &mut c, vec![key(Key::Enter)], None);
        assert_eq!(c.body, "Salut @Jeanne Bô");
        assert!(ed.mentions.open.is_none(), "the list closed");
        assert_eq!(c.styles.style(6).link.as_deref(), Some("mailto:jeanne@y.example"));
        assert!(c.to.contains("Jeanne Bô <jeanne@y.example>"), "to: {}", c.to);
        assert_eq!(ed.sel, 6 + "@Jeanne Bô".chars().count()..6 + "@Jeanne Bô".chars().count());
    }

    #[test]
    fn escape_closes_and_an_address_or_a_space_leaves_the_text_alone() {
        let ctx = egui::Context::default();
        let t = Tokens::light();
        let mut c = Compose { body: String::new(), ..Default::default() };
        c.styles = Styles::plain("");
        let mut ed = Editor::new(c.id);
        frame(&ctx, &t, &mut ed, &mut c, vec![], Some(0));
        frame(&ctx, &t, &mut ed, &mut c, vec![text("@")], None);
        frame(&ctx, &t, &mut ed, &mut c, vec![text("j")], None);
        assert!(ed.mentions.open.is_some());
        // An idle frame, as between two keys: the text box's filter then lets Escape act on the
        // list instead of surrendering the focus.
        frame(&ctx, &t, &mut ed, &mut c, vec![], None);
        frame(&ctx, &t, &mut ed, &mut c, vec![key(Key::Escape)], None);
        assert!(ed.mentions.open.as_ref().is_some_and(|o| o.dismissed), "Escape closed it");
        // The text is untouched, no recipient added.
        assert_eq!(c.body, "@j");
        assert!(c.to.is_empty());
        // A space ends the token: the list closes, the text stays.
        frame(&ctx, &t, &mut ed, &mut c, vec![text(" ")], None);
        assert!(ed.mentions.open.is_none(), "the space left the text as it was");
        assert_eq!(c.body, "@j ");
        // An email address being typed never opens the list.
        let mut c = Compose { body: String::new(), ..Default::default() };
        c.styles = Styles::plain("");
        let mut ed = Editor::new(c.id);
        frame(&ctx, &t, &mut ed, &mut c, vec![], Some(0));
        frame(&ctx, &t, &mut ed, &mut c, vec![text("me@x.example")], None);
        assert!(ed.mentions.open.is_none(), "an address typed opens nothing");
        assert_eq!(c.body, "me@x.example");
    }

    #[test]
    fn a_taken_mention_can_be_removed_without_losing_the_recipient() {
        let ctx = egui::Context::default();
        let t = Tokens::light();
        let mut c = Compose { body: "Salut @j".into(), ..Default::default() };
        c.styles = Styles::plain(&c.body);
        let mut ed = Editor::new(c.id);
        frame(&ctx, &t, &mut ed, &mut c, vec![], Some(8));
        assert!(ed.mentions.open.is_some());
        frame(&ctx, &t, &mut ed, &mut c, vec![key(Key::Enter)], None);
        assert_eq!(c.body, "Salut @Jean Alic");
        assert!(c.to.contains("jean@x.example"));
        // The mention taken out of the text: the recipient stays in To.
        c.set_text("Salut ".to_string());
        assert!(c.to.contains("jean@x.example"), "to: {}", c.to);
        // The link style is gone with the text.
        assert_eq!(c.styles.style(0).link, None);
        let _ = Style::default();
    }
}
