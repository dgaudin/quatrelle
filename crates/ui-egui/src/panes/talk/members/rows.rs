// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The people of a conversation, one on each row, only those in sight laid out: what they are
//! before their name (a guest, a group, someone of another server…), the name on one line, what
//! tells them from another of the same name, their role, and a ⋯ where the user can do something
//! about them. Tab goes from row to row (the next is always drawn), Enter opens the row's ⋯, as
//! does a right-click. A row someone's change is under way for is grey and still.
//!
//! What is hostile here: the names. The kind and the role are laid out first and the name takes
//! the room left, so no name, however long, pushes them off the row; two people of the same name
//! show their ids, and a name that only looks like another's is told by the row's tip and by the
//! question about them, which always have it. A row is known by who it is, not by where it stands: the list read again under
//! an open menu never makes it another's.

use egui::{Button, Color32, Id, PointerButton, Rect, Response, Sense, Stroke, Ui, pos2, vec2};
use quatrelle_engine::TalkMembers;
use quatrelle_engine::model::pim::talk::{TalkMember, TalkRole, TalkSource};
use quatrelle_engine::model::pim::teams::one_line;

use crate::icons::Icon;
use crate::panes::conversations;
use crate::theme::{self, Tokens};
use crate::widgets;

/// A row's height, and how many the list has room for: at least, so that a small conversation's
/// window can list what the directory finds, and at most.
const ROW_H: f32 = 32.0;
const ROWS: std::ops::RangeInclusive<usize> = 6..=11;
/// How much of a name is sure to be read in a row, in characters.
const READ: usize = 30;
/// The room kept for ⋯ at the end of a row.
const MORE_W: f32 = 34.0;

/// What was picked in someone's ⋯, by their number in the conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Did {
    /// Remove…: still to be asked.
    Remove(i64),
    /// A moderator from now on, or no longer.
    Moderator(i64, bool),
}

/// How tall the list of `n` people is.
pub(super) fn height_of(n: usize) -> f32 {
    n.clamp(*ROWS.start(), *ROWS.end()) as f32 * ROW_H
}

/// Someone's name on one line; their id for one without (empty for a guest: they are "Guest").
pub(super) fn name_of(p: &TalkMember) -> String {
    let name = one_line(&p.name);
    if name.is_empty() && p.source != TalkSource::Guest { one_line(&p.id) } else { name }
}

/// What someone is, said before their name; nothing for an account of this server.
fn kind_of(source: TalkSource) -> Option<&'static str> {
    Some(match source {
        TalkSource::User => return None,
        TalkSource::Group => tl!("Group"),
        TalkSource::Team => tl!("Team"),
        TalkSource::Email => tl!("E-mail"),
        TalkSource::Federated => tl!("Other server"),
        TalkSource::Guest => tl!("Guest"),
        TalkSource::Other => tl!("Unknown kind"),
    })
}

fn role_of(role: Option<TalkRole>) -> Option<&'static str> {
    match role? {
        TalkRole::Owner => Some(tl!("Owner")),
        TalkRole::Moderator | TalkRole::GuestModerator => Some(tl!("Moderator")),
        TalkRole::User | TalkRole::Guest | TalkRole::Link => None,
    }
}

/// Whether two names can't be told apart in a row: the same, or the same as far as one is sure to
/// be read, whatever the capitals.
fn reads_as(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim().chars().take(READ), b.trim().chars().take(READ));
    a.map(|c| c.to_ascii_lowercase()).eq(b.map(|c| c.to_ascii_lowercase()))
}

/// Someone as their row says them.
struct Shown {
    kind: Option<&'static str>,
    name: String,
    /// Their id, where the name isn't enough to tell them.
    detail: String,
    /// Their id; empty for a guest's, which says nothing, and when it is the name.
    id: String,
    role: Option<&'static str>,
}

impl Shown {
    fn of(p: &TalkMember, all: &[TalkMember]) -> Shown {
        let name = if p.me { tl!("You").to_string() } else { name_of(p) };
        // Another whose name reads the same: their ids tell them apart. A guest's says nothing,
        // and someone of another server is always shown with theirs, which names it.
        let twin = || all.iter().any(|q| (q.attendee, q.source) != (p.attendee, p.source) && reads_as(&q.name, &p.name));
        let detail = match p.source {
            TalkSource::Guest => String::new(),
            TalkSource::Federated => one_line(&p.id),
            _ if !p.me && twin() => one_line(&p.id),
            _ => String::new(),
        };
        let detail = if detail == name { String::new() } else { detail };
        let id = if p.source == TalkSource::Guest { String::new() } else { one_line(&p.id) };
        let id = if id == name { String::new() } else { id };
        Shown { kind: kind_of(p.source), name, detail, id, role: role_of(p.role) }
    }

    /// The same with their id beside the name, whatever the others are called.
    fn told(self) -> Shown {
        Shown { detail: self.id.clone(), ..self }
    }

    /// As it is drawn, for a screen reader.
    fn whole(&self) -> String {
        self.with(&self.detail)
    }

    /// All of it, for a tip.
    fn tip(&self) -> String {
        self.with(&self.id)
    }

    fn with(&self, id: &str) -> String {
        let parts = [self.kind.unwrap_or_default(), &self.name, id, self.role.unwrap_or_default()];
        parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(", ")
    }

    /// Drawn in `rect`: the kind framed, the name, the detail dim, the role at the end. Whether
    /// something was cut.
    fn paint(&self, ui: &Ui, rect: Rect, t: &Tokens, ink: Color32) -> bool {
        let (painter, mid) = (ui.painter(), rect.center().y);
        let (mut x, mut end) = (rect.left() + 8.0, rect.right());
        if let Some(role) = self.role {
            let g = painter.layout_no_wrap(role.to_string(), theme::regular(12.5), t.dim);
            end -= g.size().x;
            painter.galley(pos2(end, mid - g.size().y / 2.0), g, t.dim);
            end -= 12.0;
        }
        if let Some(kind) = self.kind {
            x += conversations::tag(painter, t, kind, x, mid - 8.5).0 + 6.0;
        }
        // The detail has up to half of what is left: neither the name nor it hides the other.
        let room = (end - x).max(1.0);
        let detail = (!self.detail.is_empty()).then(|| widgets::one_line(ui, &self.detail, theme::regular(12.0), t.dim, room / 2.0 - 8.0));
        let kept = detail.as_ref().map_or(0.0, |g| g.size().x + 8.0);
        let g = widgets::one_line(ui, &self.name, theme::regular(13.5), ink, room - kept);
        let after = x + g.size().x + 8.0;
        let cut = g.elided || detail.as_ref().is_some_and(|d| d.elided);
        painter.galley(pos2(x, mid - g.size().y / 2.0), g, ink);
        if let Some(g) = detail {
            painter.galley(pos2(after, mid - g.size().y / 2.0), g, t.dim);
        }
        cut
    }
}

/// The list, `tall`: what was picked in someone's ⋯, if anything. Without `manages`, nobody has
/// one.
pub(super) fn list(ui: &mut Ui, m: &TalkMembers, manages: bool, tall: f32, t: &Tokens) -> Option<Did> {
    let mut did = None;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let area = egui::ScrollArea::vertical().id_salt("talk-members").max_height(tall).min_scrolled_height(tall).auto_shrink([false, false]);
        area.show_rows(ui, ROW_H, m.people.len(), |ui, range| {
            for p in m.people.get(range).unwrap_or_default() {
                did = row(ui, m, p, manages, t).or(did);
            }
        });
    });
    did
}

/// Someone's row by itself, with nothing to do about them (the question about them).
pub(super) fn alone(ui: &mut Ui, m: &TalkMembers, p: &TalkMember, t: &Tokens) {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
    let shown = Shown::of(p, &m.people).told();
    ui.painter().rect_filled(rect, 4.0, t.hover_row);
    if shown.paint(ui, rect.with_max_x(rect.right() - 8.0), t, t.text) {
        resp.on_hover_text(shown.tip());
    }
}

fn row(ui: &mut Ui, m: &TalkMembers, p: &TalkMember, manages: bool, t: &Tokens) -> Option<Did> {
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), ROW_H));
    let id = Id::unique(("talk-member", p.attendee, p.source.code(), p.id.as_str()));
    let resp = ui.interact(rect, id, Sense::click());
    let shown = Shown::of(p, &m.people);
    let changing = m.changing.contains(&p.attendee);
    let menu = manages && !changing && super::acted_on(p);
    widgets::named(ui, &resp, &shown.whole(), !changing, None);
    if resp.has_focus() || resp.hovered() || resp.context_menu_opened() {
        ui.painter().rect_filled(rect, 4.0, t.hover_row);
    }
    if resp.has_focus() {
        ui.painter().rect_stroke(rect.shrink(1.0), 4.0, Stroke::new(1.0, t.accent), egui::StrokeKind::Inside);
    }
    if resp.gained_focus() {
        // With the rows beside it, so that Tab always has one to go to.
        ui.scroll_to_rect_animation(rect.expand2(vec2(0.0, ROW_H)), None, egui::style::ScrollAnimation::none());
    }
    // The roles stay in line whether or not a row has its ⋯.
    let end = if manages { rect.right() - MORE_W } else { rect.right() - 8.0 };
    let cut = shown.paint(ui, rect.with_max_x(end), t, if changing { t.faint } else { t.text });
    let place = Rect::from_center_size(pos2(rect.right() - MORE_W / 2.0, rect.center().y), vec2(26.0, 24.0));
    if manages && changing {
        egui::Spinner::new().size(14.0).paint_at(ui, Rect::from_center_size(place.center(), vec2(14.0, 14.0)));
    }
    let did = if menu { more(ui, &resp, place, p, &shown, t) } else { None };
    if cut || shown.id != shown.detail {
        resp.on_hover_text(shown.tip());
    }
    did
}

/// Someone's ⋯ at `place` and its menu, which their row `resp` opens too (right-click, Enter).
fn more(ui: &Ui, resp: &Response, place: Rect, p: &TalkMember, shown: &Shown, t: &Tokens) -> Option<Did> {
    let dots = ui.interact(place, resp.id.with("more"), Sense::CLICK);
    widgets::named(ui, &dots, &format!("{}: {}", tl!("More actions"), shown.name), true, None);
    if dots.hovered() {
        ui.painter().rect_filled(place, 4.0, t.hover);
    }
    let ink = if dots.hovered() || resp.hovered() || resp.has_focus() { t.text } else { t.dim };
    for dx in [-5.0, 0.0, 5.0] {
        ui.painter().circle_filled(place.center() + vec2(dx, 0.0), 1.5, ink);
    }
    // Enter, or Space, on the row; the pointer has the ⋯.
    let key = resp.clicked() && !resp.clicked_by(PointerButton::Primary);
    let open_at = (key || dots.clicked() || dots.secondary_clicked()).then(|| place.left_bottom());
    let mut did = None;
    conversations::row_menu(ui, resp, open_at, |ui| {
        ui.set_min_width(200.0);
        let mut first = None;
        if let Some(on) = p.moderator_next() {
            let label = if on { tl!("Make a moderator") } else { tl!("Take back moderator rights") };
            let r = ui.add(Button::new((widgets::menu_icon(Some(Icon::Person)), label)));
            if r.clicked() {
                did = Some(Did::Moderator(p.attendee, on));
                ui.close();
            }
            first = Some(r);
        }
        let r = ui.add(Button::new((widgets::menu_icon(Some(Icon::Delete)), tl!("Remove…"))));
        if r.clicked() {
            did = Some(Did::Remove(p.attendee));
            ui.close();
        }
        if key {
            first.unwrap_or(r).request_focus();
        }
    });
    did
}
