// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The lines of the column of what was shared: a section for each kind there is something of, with
//! its newest, or one kind alone, all of it. Pictures that have a preview are thumbnails, three on a
//! line; a sound is its player; another file is a line that opens it; the rest are the words of the
//! message and their links. Each says who shared it and when, and its ⋯ goes to its message.
//!
//! A line out of sight isn't drawn: its room is kept, as tall as it was, or as one of its sort is
//! until it has been seen.

use std::collections::HashMap;

use egui::{Rect, RichText, Sense, Ui, vec2};
use quatrelle_engine::model::dates;
use quatrelle_engine::model::pim::talk::{SHARED_KEPT, SharedKind};
use quatrelle_engine::model::pim::teams::{Attachment, Block, BlockKind, ChatMessage, ChatText, Run, Sender, one_line};
use quatrelle_engine::{TalkSharedList, mime};
use serde_json::json;

use crate::icons::{self, Icon};
use crate::panes::conversations::{ConversationsUi, Pane, shared_cards, shared_name, shared_note, shared_thumbnail, shared_ways, shared_words};
use crate::theme::{self, Tokens};
use crate::{Action, i18n, widgets};

/// How many pictures there are on a line, the room between them, and how tall they are at most.
const ACROSS: usize = 3;
const GAP: f32 = 6.0;
const TALLEST: f32 = 120.0;
/// The most lines of pictures, and of anything else, in a section of the first look.
const LINES: usize = 2;
const FEW: usize = 3;
/// The most characters of a message's words shown, and the most links of what is past them.
const WORDS: usize = 240;
const LINKS: usize = 5;
/// How wide ⋯ is.
const MORE: f32 = 24.0;

/// How tall the lines were drawn, at a width.
#[derive(Clone, Debug, Default)]
pub(super) struct Heights {
    width: f32,
    of: HashMap<String, f32>,
}

/// What a click asked of the column itself.
pub(super) enum Did {
    /// One kind, all of it.
    All(SharedKind),
    /// The conversation goes to a message.
    Went,
}

/// One line.
enum Line<'a> {
    /// Up to [`ACROSS`] pictures: their message and their file.
    Pictures(Vec<(&'a ChatMessage, &'a Attachment)>),
    Message(&'a ChatMessage),
}

impl Line<'_> {
    fn key(&self) -> Option<&str> {
        match self {
            Line::Pictures(l) => l.first().map(|(m, _)| m.id.as_str()),
            Line::Message(m) => Some(&m.id),
        }
    }

    /// How tall it is taken to be until it is drawn.
    fn guess(&self, width: f32) -> f32 {
        match self {
            Line::Pictures(_) => side(width) + GAP,
            Line::Message(_) => 56.0,
        }
    }
}

/// How wide a thumbnail's place is, on a line `width` wide.
fn side(width: f32) -> f32 {
    ((width - GAP * (ACROSS as f32 - 1.0)) / ACROSS as f32).max(24.0)
}

/// What there is to show: every section, or `kind` alone. What was clicked that is the column's.
pub(super) fn list(
    p: &Pane,
    c: &ConversationsUi,
    ui: &mut Ui,
    chat: &str,
    kind: Option<SharedKind>,
    heights: &mut Heights,
    acts: &mut Vec<Action>,
) -> Option<Did> {
    let shared = &p.session().talk_chats.shared;
    let dim = |ui: &mut Ui, text: &str| ui.label(RichText::new(text).color(p.t.dim));
    if let Some(error) = &shared.error {
        ui.label(RichText::new(super::why(error)).color(p.t.danger));
        if ui.button(tl!("Try again")).clicked() {
            let of = kind.map_or(json!({"chat": chat}), |k| json!({"chat": chat, "kind": k.code()}));
            acts.push(Action::Run("talk.shared", of));
        }
    }
    let shown: Vec<&TalkSharedList> = shared.lists.iter().filter(|l| !l.messages.is_empty() && kind.is_none_or(|k| k == l.kind)).collect();
    if shown.is_empty() {
        if shared.waiting.is_some() {
            dim(ui, tl!("Loading…"));
        } else if shared.told && shared.error.is_none() {
            dim(ui, tl!("Nothing was shared here yet"));
        }
        return None;
    }
    let mut did = None;
    let area = egui::ScrollArea::vertical().id_salt(("talk-shared-list", chat, kind.map(SharedKind::code))).auto_shrink([false, false]);
    area.show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        // Clear of the scroll bar.
        let width = (ui.available_width() - 8.0).max(80.0);
        if heights.width != width {
            *heights = Heights { width, of: HashMap::new() };
        }
        ui.set_max_width(width);
        for l in shown {
            let lines = lines(l);
            if kind.is_none() {
                ui.add_space(12.0);
                if heading(p, ui, l.kind) {
                    did = Some(Did::All(l.kind));
                    acts.push(Action::Run("talk.shared", json!({"chat": chat, "kind": l.kind.code()})));
                }
                let mut few = 0usize;
                for line in lines.iter().take_while(|line| {
                    few += 1;
                    few <= if matches!(line, Line::Pictures(_)) { LINES } else { FEW }
                }) {
                    did = draw(p, c, ui, chat, l.kind, line, heights, acts).or(did.take());
                }
                continue;
            }
            for line in &lines {
                did = draw(p, c, ui, chat, l.kind, line, heights, acts).or(did.take());
            }
            ui.add_space(6.0);
            if shared.waits_for(kind) {
                dim(ui, tl!("Loading…"));
            } else if l.next.is_some() {
                if ui.button(tl!("Show more")).clicked() {
                    acts.push(Action::Run("talk.shared", json!({"chat": chat, "kind": l.kind.code(), "more": true})));
                }
            } else if shared.full() {
                dim(ui, &tf!("Only the {n} newest are listed here", n = widgets::count_text(SHARED_KEPT as u64)));
            }
            ui.add_space(6.0);
        }
    });
    did
}

/// The lines of a list, the newest first: pictures that follow one another share theirs.
fn lines(l: &TalkSharedList) -> Vec<Line<'_>> {
    let mut out: Vec<Line> = Vec::new();
    for m in &l.messages {
        let picture = m.attachments.iter().find(|a| matches!(a, Attachment::Shared { preview: Some(_), .. })).filter(|_| l.kind == SharedKind::Media);
        match (picture, out.last_mut()) {
            (Some(a), Some(Line::Pictures(row))) if row.len() < ACROSS => row.push((m, a)),
            (Some(a), _) => out.push(Line::Pictures(vec![(m, a)])),
            (None, _) => out.push(Line::Message(m)),
        }
    }
    out
}

/// A section's title and its "Show all"; whether that was clicked.
fn heading(p: &Pane, ui: &mut Ui, kind: SharedKind) -> bool {
    let mut all = false;
    let title = tl!(kind.title());
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).font(theme::bold(13.0)).color(p.t.text));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let link = ui.link(RichText::new(tl!("Show all")).size(12.5));
            widgets::named(ui, &link, &format!("{}: {title}", tl!("Show all")), true, None);
            all = link.clicked();
        });
    });
    ui.add_space(4.0);
    all
}

/// One line, or its room when it is out of sight.
#[allow(clippy::too_many_arguments)]
fn draw(
    p: &Pane,
    c: &ConversationsUi,
    ui: &mut Ui,
    chat: &str,
    kind: SharedKind,
    line: &Line,
    heights: &mut Heights,
    acts: &mut Vec<Action>,
) -> Option<Did> {
    let key = line.key()?;
    let width = heights.width;
    let was = heights.of.get(key).copied();
    let tall = was.unwrap_or_else(|| line.guess(width));
    let top = ui.cursor().top();
    let clip = ui.clip_rect();
    if top > clip.bottom() || top + tall < clip.top() {
        ui.add_space(tall);
        return None;
    }
    let drawn = ui.push_id(("talk-shared", kind.code(), key), |ui| {
        ui.set_width(width);
        match line {
            Line::Pictures(row) => pictures(p, c, ui, chat, row, acts),
            Line::Message(m) => message(p, c, ui, chat, kind, m, acts),
        }
    });
    let tall = drawn.response.rect.height();
    if was != Some(tall) {
        heights.of.insert(key.to_string(), tall);
    }
    drawn.inner
}

/// Who shared `m` and when.
fn about(p: &Pane, m: &ChatMessage) -> String {
    let name = p.sender_name(&m.sender);
    // A guest is always marked as one, whatever name they gave.
    let who = if matches!(m.sender, Sender::Guest { .. }) { tf!("{name} (guest)", name = name) } else { name };
    let when = i18n::date(&dates::list_time(m.created / 1000, &p.session().clock));
    if who.is_empty() { when } else { format!("{who} · {when}") }
}

/// "Go to the message", in a ⋯: the conversation comes back to it.
fn go(ui: &mut Ui, chat: &str, m: &ChatMessage, acts: &mut Vec<Action>) -> Option<Did> {
    if !ui.button(tl!("Go to the message")).clicked() {
        return None;
    }
    ui.close();
    acts.push(Action::Run("talk.openAt", json!({"chat": chat, "message": m.id})));
    Some(Did::Went)
}

/// What a file's ⋯ has: the ways its card has, then its message.
fn ways(p: &Pane, ui: &mut Ui, chat: &str, m: &ChatMessage, a: &Attachment, acts: &mut Vec<Action>) -> Option<Did> {
    if shared_ways(p, ui, (m, a), acts) {
        ui.close();
    }
    go(ui, chat, m, acts)
}

/// ⋯ in `rect`, drawn over a picture when `on_picture`.
fn more(ui: &mut Ui, t: &Tokens, rect: Rect, of: &str, on_picture: bool, id: &str) -> egui::Response {
    let resp = ui.interact(rect, ui.scope_id().with(("more", id)), Sense::click());
    widgets::named(ui, &resp, &format!("{}: {of}", tl!("More actions")), true, None);
    let lit = resp.hovered() || resp.has_focus();
    if on_picture || lit {
        ui.painter().rect_filled(rect.shrink(1.0), 4.0, if on_picture { t.surface } else { t.hover });
    }
    for dx in [-5.0, 0.0, 5.0] {
        ui.painter().circle_filled(rect.center() + vec2(dx, 0.0), 1.6, if lit { t.text } else { t.dim });
    }
    focus(ui, t, &resp);
    resp
}

/// A line around what has the keyboard.
fn focus(ui: &Ui, t: &Tokens, resp: &egui::Response) {
    if resp.has_focus() {
        ui.painter().rect_stroke(resp.rect, 4.0, egui::Stroke::new(1.5, t.accent), egui::StrokeKind::Inside);
    }
}

/// Opens the file `id` of `m`, as its card's Open does; not again while it comes.
fn open(p: &Pane, m: &ChatMessage, id: &str, acts: &mut Vec<Action>) {
    if !p.session().talk_downloading(&m.id, id) {
        acts.push(Action::Run("talk.download", json!({"message": m.id, "attachment": id})));
    }
}

/// A line of thumbnails: a click opens the picture, ⋯ has the rest.
fn pictures(p: &Pane, c: &ConversationsUi, ui: &mut Ui, chat: &str, row: &[(&ChatMessage, &Attachment)], acts: &mut Vec<Action>) -> Option<Did> {
    let t = &p.t;
    let mut did = None;
    let side = side(ui.max_rect().width());
    let size = vec2(side, side.min(TALLEST));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        for (m, a) in row {
            let Attachment::Shared { id, name, path, .. } = a else { continue };
            let here = path.as_deref().is_some_and(|p| !p.is_empty());
            let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
            let said = format!("{}, {}", shared_name(name), about(p, m));
            widgets::named(ui, &resp, &said, here, None);
            ui.painter().rect_filled(rect, 4.0, t.hover);
            if !shared_thumbnail(p, c, ui, id, rect, acts) {
                icons::paint(ui.painter(), Rect::from_center_size(rect.center(), vec2(22.0, 22.0)), Icon::Image, t.faint);
            }
            focus(ui, t, &resp);
            let corner = Rect::from_min_size(egui::pos2(rect.right() - MORE, rect.top()), vec2(MORE, MORE));
            let over = ui.rect_contains_pointer(rect);
            // There for the keyboard and a screen reader too; painted once the pointer or the keyboard comes.
            let dots = if over || ui.memory(|x| x.has_focus(ui.scope_id().with(("more", m.id.as_str())))) {
                more(ui, t, corner, &shared_name(name), true, &m.id)
            } else {
                let quiet = ui.interact(corner, ui.scope_id().with(("more", m.id.as_str())), Sense::click());
                widgets::named(ui, &quiet, &format!("{}: {}", tl!("More actions"), shared_name(name)), true, None);
                quiet
            };
            for menu in [egui::Popup::menu(&dots), egui::Popup::context_menu(&resp)] {
                if let Some(shown) = menu.show(|ui| ways(p, ui, chat, m, a, acts)) {
                    did = shown.inner.or(did.take());
                }
            }
            if here && resp.on_hover_text(said).clicked() {
                open(p, m, id, acts);
            }
        }
    });
    ui.add_space(GAP);
    did
}

/// A message of its own: its files, each by its line or its player, or its words.
fn message(p: &Pane, c: &ConversationsUi, ui: &mut Ui, chat: &str, kind: SharedKind, m: &ChatMessage, acts: &mut Vec<Action>) -> Option<Did> {
    let t = &p.t;
    let mut did = None;
    let sound = |a: &Attachment| matches!(a, Attachment::Shared { audio, voice, .. } if *audio || *voice);
    let files: Vec<&Attachment> = m.attachments.iter().filter(|a| matches!(a, Attachment::Shared { .. })).collect();
    ui.add_space(3.0);
    if files.iter().any(|a| sound(a)) {
        shared_cards(p, c, ui, m, ui.max_rect().width(), acts);
        ui.add_space(2.0);
    } else if !files.is_empty() && !matches!(kind, SharedKind::Link) {
        for a in files {
            did = file(p, ui, chat, m, a, acts).or(did.take());
        }
        ui.add_space(3.0);
        return did;
    } else {
        for question in m.attachments.iter().filter_map(|a| if let Attachment::Poll { question, .. } = a { Some(question) } else { None }) {
            ui.label(RichText::new(shared_name(question)).size(14.0).color(t.text));
        }
        shared_words(p, ui, m, &brief(&m.body), ui.max_rect().width(), acts);
        ui.add_space(2.0);
    }
    let about = about(p, m);
    ui.horizontal(|ui| {
        let g = widgets::one_line(ui, &about, theme::regular(11.5), t.dim, (ui.available_width() - MORE - 4.0).max(20.0));
        ui.label(g);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (_, rect) = ui.allocate_space(vec2(MORE, 20.0));
            let dots = more(ui, t, rect, &about, false, &m.id);
            if let Some(shown) = egui::Popup::menu(&dots).show(|ui| go(ui, chat, m, acts)) {
                did = shown.inner.or(did.take());
            }
        });
    });
    ui.add_space(3.0);
    did
}

/// A file on a line: its icon, its name, then its size, who shared it and when. A click opens it, or,
/// for one that isn't on the user's server, nothing: its ⋯ has its link.
fn file(p: &Pane, ui: &mut Ui, chat: &str, m: &ChatMessage, a: &Attachment, acts: &mut Vec<Action>) -> Option<Did> {
    let t = &p.t;
    let Attachment::Shared { id, name, path, size, .. } = a else { return None };
    let here = path.as_deref().is_some_and(|p| !p.is_empty());
    let (whole, line) = (ui.max_rect().width(), shared_name(name));
    let (rect, resp) = ui.allocate_exact_size(vec2(whole, 42.0), if here { Sense::click() } else { Sense::hover() });
    let mut under = about(p, m);
    if let Some(size) = size {
        under = format!("{} · {under}", widgets::size_text(*size));
    }
    widgets::named(ui, &resp, &format!("{line}, {under}"), here, None);
    if here && resp.hovered() {
        ui.painter().rect_filled(rect, 4.0, t.hover_row);
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let icon = match mime::kind_of("", name) {
        mime::AttachmentKind::Image => Icon::Image,
        mime::AttachmentKind::Video => Icon::Video,
        _ => Icon::File,
    };
    icons::paint(ui.painter(), Rect::from_min_size(rect.min + vec2(4.0, 10.0), vec2(22.0, 22.0)), icon, t.accent);
    let room = (whole - 34.0 - MORE - 6.0).max(20.0);
    let title = widgets::one_line(ui, &line, theme::bold(13.0), t.text, room);
    ui.painter().galley(rect.min + vec2(34.0, 4.0), title, t.text);
    let g = widgets::one_line(ui, &under, theme::regular(11.5), t.dim, room);
    ui.painter().galley(rect.min + vec2(34.0, 23.0), g, t.dim);
    focus(ui, t, &resp);
    let dots = more(ui, t, Rect::from_min_size(rect.min + vec2(whole - MORE, 9.0), vec2(MORE, 24.0)), &line, false, id);
    let mut did = egui::Popup::menu(&dots).show(|ui| ways(p, ui, chat, m, a, acts)).and_then(|shown| shown.inner);
    if here && let Some(shown) = egui::Popup::context_menu(&resp).show(|ui| ways(p, ui, chat, m, a, acts)) {
        did = shown.inner.or(did);
    }
    if here {
        shared_note(ui, t, name);
    }
    if p.session().talk_downloading(&m.id, id) {
        ui.label(RichText::new(tl!("Downloading…")).size(11.5).color(t.dim));
    }
    if resp.clicked() {
        open(p, m, id, acts);
    }
    did
}

/// The beginning of a message's words, on few lines; the links past it are kept, a few.
fn brief(body: &ChatText) -> ChatText {
    let mut out = Vec::new();
    let (mut left, mut links) = (WORDS, 0usize);
    for block in &body.blocks {
        let mut runs: Vec<Run> = Vec::new();
        for run in &block.runs {
            let long = run.text.chars().count();
            if left > 0 {
                let mut run = run.clone();
                if long > left && run.link.is_none() {
                    run.text = run.text.chars().take(left).chain(['…']).collect();
                }
                left = left.saturating_sub(long);
                runs.push(run);
            } else if run.link.is_some() && links < LINKS {
                links += 1;
                runs.push(Run { text: format!("{} ", one_line(&run.text)), ..run.clone() });
            }
        }
        if !runs.is_empty() {
            out.push(Block { kind: if block.kind == BlockKind::Code { BlockKind::Code } else { BlockKind::Paragraph }, runs });
        }
        // Each block takes a line at least.
        left = left.saturating_sub(40);
    }
    ChatText { blocks: out }
}
