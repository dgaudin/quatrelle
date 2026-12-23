// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! "To:", a line people are picked in from a directory ([`PeopleRow`]), whatever the service: the
//! window that has one keeps it with what else it asks (`new_chat.rs`: Teams' new conversation).
//! It holds the people picked as chips (their tag first, "External" for a guest; a cross that takes
//! one away, Backspace in the empty field the last one), then a field whose text is looked up
//! [`SEARCH_WAIT`] after the last key, once for each text; the people found are listed under it
//! ([`PeopleRow::list`], where the window wants them), those picked left out: ↑ and ↓ choose, Enter
//! or a click picks. At most [`NEW_CHAT_PEOPLE`], unless the window says otherwise ([`Takes`]): one alone,
//! or someone named by what is typed itself, listed first.
//!
//! The row asks nothing itself: [`PeopleRow::line`] and [`PeopleRow::list`] return the text to look
//! up, which the window asks its service for, and are given what the directory last answered
//! ([`Answer`]). The people are kept as the service knows them (`P`), each drawn as a [`Found`].
//!
//! What is hostile here: the directory's names and details, drawn on one line through [`one_line`]
//! (no control or bidi character) and as text, never as markup. A name may be, or look like,
//! someone else's: an entry of Talk's always has its id beside it, which no name pushes out, and a
//! chip has it in its tip. Only the people the directory gave
//! are listed, and whoever the window reads in what is typed. What the row asks is bounded: [`PEOPLE_QUERY_CHARS`] characters, a look-up once for
//! each text and only after the pause; what it draws by [`PEOPLE_FOUND`] and [`NEW_CHAT_PEOPLE`].

use std::borrow::Cow;

use egui::{Color32, Id, Key, Modifiers, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use quatrelle_engine::model::pim::talk::{TalkPick, TalkSource};
use quatrelle_engine::model::pim::teams::{NEW_CHAT_PEOPLE, PEOPLE_FOUND, PEOPLE_QUERY_CHARS, one_line};

use crate::icons::{self, Icon};
use crate::theme::{self, Tokens};
use crate::widgets;

/// The pause after the last key in "To:" before the directory is asked, in seconds.
const SEARCH_WAIT: f64 = 0.3;
/// A person found's row, and the widest the rows are.
const ROW_H: f32 = 30.0;
const ROW_W: f32 = 560.0;
/// The narrowest "To:"'s field is beside the chips (else it starts a line of its own).
const FIELD_MIN: f32 = 180.0;
/// How tall a chip is.
const CHIP_H: f32 = 30.0;
/// The widest a chip's name is drawn.
const CHIP_NAME: f32 = 220.0;

/// Someone the directory gave, as the row draws them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Found {
    /// What tells them from the others: the same key is the same person.
    pub(crate) key: String,
    pub(crate) name: String,
    /// Said dim after the name in the list (an address); nothing when empty.
    pub(crate) detail: String,
    /// Framed before the name, in the interface's language ("External").
    pub(crate) tag: Option<&'static str>,
}

/// An entry of a Nextcloud server's directory: its kind before the name unless it is a person of
/// the server, so that a group named as a colleague isn't taken for them; its id first in what is
/// said after it.
impl From<&TalkPick> for Found {
    fn from(p: &TalkPick) -> Found {
        let tag = match p.source {
            TalkSource::Group => Some(tl!("Group")),
            TalkSource::Team => Some(tl!("Team")),
            TalkSource::Email => Some(tl!("E-mail")),
            TalkSource::Federated => Some(tl!("Other server")),
            TalkSource::User | TalkSource::Guest | TalkSource::Other => None,
        };
        let (id, said) = (one_line(&p.id), one_line(&p.detail));
        let parts = [id.as_str(), said.as_str()].into_iter().filter(|x| !x.is_empty() && *x != p.name);
        let mut parts: Vec<&str> = parts.collect();
        parts.dedup();
        Found { key: format!("{}:{}", p.source.code(), p.id), name: p.name.clone(), detail: parts.join(" · "), tag }
    }
}

/// What the directory last answered, or is asked: `query` is the text it's for.
pub(crate) struct Answer<'a, P> {
    pub(crate) query: &'a str,
    pub(crate) people: &'a [P],
    /// The answer is waited for.
    pub(crate) waiting: bool,
    /// The directory couldn't be asked.
    pub(crate) failed: bool,
}

/// Whom a "To:" takes.
#[derive(Clone, Debug)]
pub(crate) struct Takes<P> {
    /// The most people picked.
    pub(crate) most: usize,
    /// The longest text typed, in characters.
    pub(crate) chars: usize,
    /// Whoever a text names by itself, whatever the directory finds (a whole address), and what their
    /// row says.
    pub(crate) whole: fn(&str) -> Option<(P, String)>,
}

/// What "To:" holds between frames.
#[derive(Clone, Debug)]
pub(crate) struct PeopleRow<P> {
    takes: Takes<P>,
    /// What's typed.
    pub(crate) to: String,
    /// The people picked, in the order picked (at most [`Takes::most`]).
    pub(crate) picked: Vec<P>,
    /// The person chosen among those listed (↑ and ↓).
    pub(crate) chosen: usize,
    /// The field is to get the keyboard.
    pub(crate) focus: bool,
    /// When what's typed is to be looked up (the window's clock, in seconds).
    search_due: Option<f64>,
    /// ↑ or ↓ chose another person: the list, where it scrolls, goes to them.
    moved: bool,
    /// The answer to what's typed was there, or on its way, at the last frame.
    seen: bool,
}

impl<P> Default for PeopleRow<P> {
    fn default() -> Self {
        PeopleRow::taking(Takes { most: NEW_CHAT_PEOPLE, chars: PEOPLE_QUERY_CHARS, whole: |_| None })
    }
}

impl<P> PeopleRow<P> {
    /// An empty one, for those that `takes` says.
    pub(crate) fn taking(takes: Takes<P>) -> PeopleRow<P> {
        PeopleRow { takes, to: String::new(), picked: Vec::new(), chosen: 0, focus: false, search_due: None, moved: false, seen: false }
    }
}

/// What the directory gave for what's typed.
enum Listed<'a, P> {
    /// Nothing typed (or no one more can be picked).
    Nothing,
    Searching,
    Failed,
    /// The people found, those picked left out.
    People(Vec<(&'a P, Found)>),
}

impl<P: Clone> PeopleRow<P>
where
    for<'p> Found: From<&'p P>,
{
    /// The people picked as chips, then the field (`id`; none once [`Takes::most`] are: it says so, of
    /// several), its own keys taken first while it has the keyboard. The text to look up, once the pause
    /// is over; an empty one when the people found are to be forgotten.
    pub(crate) fn line(&mut self, id: Id, answer: Option<&Answer<'_, P>>, ui: &mut Ui, t: &Tokens) -> Option<String> {
        let mut forget = None;
        if ui.is_enabled() && ui.memory(|m| m.has_focus(id)) {
            forget = self.keys(id, answer, ui);
        }
        let focused = ui.memory(|m| m.has_focus(id));
        let frame = egui::Frame::new()
            .fill(if t.dark { t.surface } else { Color32::WHITE })
            .stroke(Stroke::new(1.0, if focused { t.accent } else { t.border }))
            .corner_radius(6)
            .inner_margin(egui::Margin::symmetric(8, 4));
        frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                if !self.picked.is_empty() {
                    // "To:" and the field in line with the chips' names.
                    ui.set_row_height(CHIP_H);
                }
                ui.label(RichText::new(tl!("To:")).size(13.5).color(t.dim));
                // Each drawn, the one whose cross was clicked taken away after.
                let mut gone = None;
                for (i, p) in self.picked.iter().enumerate() {
                    if chip(ui, t, &Found::from(p)) {
                        gone = Some(i);
                    }
                }
                if let Some(i) = gone {
                    self.picked.remove(i);
                    self.chosen = 0;
                }
                if self.picked.len() >= self.takes.most {
                    // Of one alone, the chip says it.
                    if self.takes.most > 1 {
                        ui.label(RichText::new(tl!("At most 20 people")).size(13.0).color(t.dim));
                    }
                    return;
                }
                // (What the line has left: a wrapping layout's available width is a whole line's.)
                if ui.available_size_before_wrap().x < FIELD_MIN {
                    ui.end_row();
                }
                let listing = !matches!(self.listed(answer), Listed::Nothing);
                let field = egui::TextEdit::singleline(&mut self.to)
                    .id(id)
                    .frame(egui::Frame::NONE)
                    .hint_text(tl!("A name or an address"))
                    .char_limit(self.takes.chars)
                    .return_key(None::<egui::KeyboardShortcut>)
                    .align(egui::Align2::LEFT_CENTER)
                    .desired_width((ui.available_size_before_wrap().x - 1.0).max(1.0));
                let resp = ui.add(field);
                if std::mem::take(&mut self.focus) {
                    resp.request_focus();
                }
                // While people are listed, Esc is the field's (it empties it: `take_escape`), not
                // egui's (which would take the keyboard away).
                if listing && resp.has_focus() {
                    let filter = egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, escape: true, ..Default::default() };
                    ui.memory_mut(|m| m.set_focus_lock_filter(id, filter));
                }
                if resp.changed() {
                    self.search_due = Some(ui.input(|i| i.time) + SEARCH_WAIT);
                    self.chosen = 0;
                }
            });
        });
        // Forgotten since (its account's server was left and found again), or taken by another
        // window's: looked up again where one types, once for each time it went.
        let there = !self.to.trim().is_empty() && answer.is_some_and(|a| a.query == self.to.trim());
        if std::mem::replace(&mut self.seen, there) && !there && self.search_due.is_none() && !self.to.trim().is_empty() && focused {
            self.look_again();
        }
        self.due(answer, ui).or(forget)
    }

    /// The people found for what's typed, whoever it names by itself first: "Searching…" while the
    /// directory is asked, each person on a row (their tag first, the name, the detail dim; the one chosen on the accent's soft tint),
    /// "No one found", or the directory not searched. A click picks: then the text to look up, as
    /// [`PeopleRow::line`] returns it (`id` is the field's).
    pub(crate) fn list(&mut self, id: Id, answer: Option<&Answer<'_, P>>, ui: &mut Ui, t: &Tokens) -> Option<String> {
        let note = |ui: &mut Ui, text: &str, color: Color32| {
            ui.label(RichText::new(text).size(12.5).color(color));
        };
        let people = self.rows(answer);
        let said = match self.listed(answer) {
            Listed::Nothing => return None,
            Listed::Searching => Some((tl!("Searching…"), t.dim)),
            Listed::Failed => Some((tl!("The directory couldn't be searched"), t.danger)),
            Listed::People(_) if people.is_empty() => Some((tl!("No one found"), t.dim)),
            Listed::People(_) => None,
        };
        if people.is_empty() {
            if let Some((text, color)) = said {
                note(ui, text, color);
            }
            return None;
        }
        let chosen = self.chosen.min(people.len().saturating_sub(1));
        let mut clicked = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        let moved = std::mem::take(&mut self.moved);
        for (k, (p, f)) in people.iter().enumerate() {
            let resp = found_row(ui, t, f, k == chosen);
            if moved && k == chosen {
                ui.scroll_to_rect_animation(resp.rect, None, egui::style::ScrollAnimation::none());
            }
            if resp.clicked() {
                clicked = Some(p);
            }
        }
        // Under whoever is named by what is typed: where the directory is.
        if let Some((text, color)) = said {
            ui.add_space(4.0);
            note(ui, text, color);
        }
        clicked.and_then(|p| self.pick(id, p, ui))
    }

    /// Whoever can be picked for what's typed: the one it names by itself, unless the directory has them
    /// (their detail is the text typed), then the people found.
    fn rows<'a>(&self, answer: Option<&Answer<'a, P>>) -> Vec<(Cow<'a, P>, Found)> {
        let found = match self.listed(answer) {
            Listed::Nothing => return Vec::new(),
            Listed::People(p) => p,
            Listed::Searching | Listed::Failed => Vec::new(),
        };
        let query = self.to.trim();
        let whole = (self.takes.whole)(query).filter(|_| !found.iter().any(|(_, f)| f.detail.eq_ignore_ascii_case(query)));
        let whole = whole.map(|(p, name)| {
            let found = Found { name, ..Found::from(&p) };
            (Cow::Owned(p), found)
        });
        whole.into_iter().chain(found.into_iter().map(|(p, f)| (Cow::Borrowed(p), f))).collect()
    }

    /// Esc: with people listed (or looked for), the field is emptied, the keyboard staying there,
    /// and the people found are forgotten at the next frame. Whether there were, else Esc is the
    /// window's.
    pub(crate) fn take_escape(&mut self, answer: Option<&Answer<'_, P>>) -> bool {
        if matches!(self.listed(answer), Listed::Nothing) {
            return false;
        }
        self.to.clear();
        (self.chosen, self.search_due) = (0, Some(0.0));
        true
    }

    /// What's typed is looked up again at the next frame, if its answer isn't there: the directory is
    /// another, or was asked something else by another window.
    pub(crate) fn look_again(&mut self) {
        (self.chosen, self.search_due) = (0, Some(0.0));
    }

    /// What the directory gave for what's typed, those picked left out.
    fn listed<'a>(&self, answer: Option<&Answer<'a, P>>) -> Listed<'a, P> {
        let query = self.to.trim();
        if query.is_empty() || self.picked.len() >= self.takes.most {
            return Listed::Nothing;
        }
        // Longer than a name: the directory isn't asked.
        if query.chars().count() > PEOPLE_QUERY_CHARS {
            return Listed::People(Vec::new());
        }
        match answer.filter(|a| a.query == query) {
            None => Listed::Searching,
            Some(a) if a.waiting => Listed::Searching,
            Some(a) if a.failed => Listed::Failed,
            Some(a) => {
                let picked: Vec<String> = self.picked.iter().map(|p| Found::from(p).key).collect();
                let found = a.people.iter().take(PEOPLE_FOUND).map(|p| (p, Found::from(p)));
                Listed::People(found.filter(|(_, f)| !picked.contains(&f.key)).collect())
            }
        }
    }

    /// `p` picked: a chip, the field emptied with the keyboard kept there, and the people found to
    /// be forgotten (an empty text to look up). None past [`Takes::most`], nor one picked already.
    fn pick(&mut self, id: Id, p: &P, ui: &Ui) -> Option<String> {
        let key = Found::from(p).key;
        if self.picked.len() >= self.takes.most || self.picked.iter().any(|q| Found::from(q).key == key) {
            return None;
        }
        self.picked.push(p.clone());
        self.to.clear();
        (self.chosen, self.search_due) = (0, None);
        ui.memory_mut(|m| m.request_focus(id));
        Some(String::new())
    }

    /// The field's own keys, before it takes the frame's typing: ↑ and ↓ choose among the people
    /// found, Enter picks the one chosen (the text to look up then), Backspace in the empty field
    /// (nothing typed in the frame) takes the last chip away.
    fn keys(&mut self, id: Id, answer: Option<&Answer<'_, P>>, ui: &Ui) -> Option<String> {
        let people = self.rows(answer);
        if !people.is_empty() {
            let (up, down) = ui.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::ArrowUp), i.consume_key(Modifiers::NONE, Key::ArrowDown)));
            let last = people.len().saturating_sub(1);
            self.chosen = self.chosen.min(last);
            if up {
                self.chosen = self.chosen.saturating_sub(1);
            }
            if down {
                self.chosen = self.chosen.saturating_add(1).min(last);
            }
            self.moved |= up || down;
        }
        let mut forget = None;
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter))
            && let Some((p, _)) = people.get(self.chosen)
        {
            forget = self.pick(id, p, ui);
        }
        let typing = ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Text(_) | egui::Event::Paste(_))));
        if self.to.is_empty() && !typing && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Backspace)) && self.picked.pop().is_some() {
            self.chosen = 0;
        }
        forget
    }

    /// What's typed, to look up once the pause after the last key is over (emptied, the people
    /// found forgotten at once): once for each text, not again while the directory has it.
    fn due(&mut self, answer: Option<&Answer<'_, P>>, ui: &Ui) -> Option<String> {
        let due = self.search_due?;
        let now = ui.input(|i| i.time);
        let query = self.to.trim();
        if now < due && !query.is_empty() {
            if let Ok(wait) = std::time::Duration::try_from_secs_f64((due - now).max(0.01)) {
                ui.ctx().request_repaint_after(wait);
            }
            return None;
        }
        self.search_due = None;
        if answer.is_some_and(|a| a.query == query && !a.failed) || (query.is_empty() && answer.is_none()) {
            return None;
        }
        Some(query.to_string())
    }
}

/// A person picked, as a chip: their tag first, the name on one line, all that is known of them in
/// its tip, and a cross that takes them away (whether it was clicked).
fn chip(ui: &mut Ui, t: &Tokens, f: &Found) -> bool {
    let name = one_line(&f.name);
    let frame = egui::Frame::new().fill(t.accent_soft).corner_radius(11).inner_margin(egui::Margin { left: 8, right: 3, top: 2, bottom: 2 });
    frame
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if let Some(tag) = f.tag {
                    super::chat::tag(ui, t, tag);
                }
                let g = widgets::one_line(ui, &name, theme::regular(13.0), t.text, CHIP_NAME);
                ui.label(g).on_hover_text(whole(f));
                let (r, x) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::click());
                widgets::named(ui, &x, &format!("{}: {name}", tl!("Remove")), true, None);
                if x.hovered() {
                    ui.painter().rect_filled(r, 9.0, t.hover);
                }
                icons::paint(ui.painter(), icons::centered(r, 9.0), Icon::Close, if x.hovered() { t.text } else { t.dim });
                x.on_hover_text(tl!("Remove")).clicked()
            })
            .inner
        })
        .inner
}

/// All that is said of someone: their tag, their name, their detail.
fn whole(f: &Found) -> String {
    let (name, detail) = (one_line(&f.name), one_line(&f.detail));
    [f.tag.unwrap_or_default(), &name, &detail].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(", ")
}

/// A person found's row: their tag first, the name, the detail dim after it, which has up to half
/// of the row whatever the name; on the accent's soft tint when `chosen`, all of it in a tip when
/// something is cut.
fn found_row(ui: &mut Ui, t: &Tokens, f: &Found, chosen: bool) -> egui::Response {
    let w = ui.available_width().min(ROW_W);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, ROW_H), Sense::click());
    let name = one_line(&f.name);
    widgets::named(ui, &resp, &name, true, None);
    let painter = ui.painter();
    if chosen || resp.hovered() {
        painter.rect_filled(rect, 4.0, if chosen { t.accent_soft } else { t.hover_row });
    }
    let (mut x, mid) = (rect.left() + 8.0, rect.center().y);
    if let Some(tag) = f.tag {
        // Framed as a tag, drawn whole before the name.
        let g = painter.layout_no_wrap(tag.to_string(), theme::regular(11.0), t.dim);
        let tag = Rect::from_min_size(pos2(x, mid - g.size().y / 2.0 - 1.0), g.size() + vec2(10.0, 2.0));
        painter.rect_stroke(tag, 4.0, Stroke::new(1.0, t.border), StrokeKind::Inside);
        painter.galley(tag.min + vec2(5.0, 1.0), g, t.dim);
        x = tag.right() + 6.0;
    }
    let detail = one_line(&f.detail);
    let room = (rect.right() - 8.0 - x).max(40.0);
    // The detail takes what the name leaves it, and never less than half of the row.
    let wide = |text: &str, font: egui::FontId| painter.layout_no_wrap(text.to_string(), font, t.text).size().x;
    let kept = if detail.is_empty() { 0.0 } else { (wide(&detail, theme::regular(12.0)) + 10.0).min(room / 2.0) };
    let g = widgets::one_line(ui, &name, theme::regular(13.5), t.text, room - kept);
    let (after, mut cut) = (x + g.size().x + 10.0, g.elided);
    painter.galley(pos2(x, mid - g.size().y / 2.0), g, t.text);
    if !detail.is_empty() {
        let g = widgets::one_line(ui, &detail, theme::regular(12.0), t.dim, (rect.right() - 8.0 - after).max(24.0));
        cut |= g.elided;
        painter.galley(pos2(after, mid - g.size().y / 2.0), g, t.dim);
    }
    if cut { resp.on_hover_text(whole(f)) } else { resp }
}
