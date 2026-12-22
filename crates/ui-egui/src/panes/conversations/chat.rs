// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The conversation pane (the module's right): the open chat's header (its name, the other
//! person's presence, its members, "Open in Teams", "Call": `header.rs`), then its messages by day, one sender's in a
//! row under one name and picture, the user's own on the right; system lines; the page before
//! asked for when the user scrolls to the top; opened at a search's hit, scrolled to it once and
//! the message tinted a moment, and, the newer ones left out, "Go to the newest messages" under
//! the last; after them, what the user sent that Teams doesn't have yet (`outgoing.rs`); and the
//! box to write in at the foot (`super::writing`). Only the messages in view are laid out, the
//! others keeping their place (`heights.rs`). A message's reactions are chips under it
//! (`reactions.rs`); the pointer on it shows its bar (`hover.rs`: reactions, Copy, Edit and
//! Delete), a deletion is asked first; an edit going out draws its words dimmed in the bubble, a
//! deletion dims it, and either says where it stands under it. A chat Graph won't let be read shows
//! what the list gave of it and "Open in Teams".
//!
//! What is hostile here: everything drawn came from senders (names, words, links, pictures,
//! files) or from Graph (the chat's link). "External" is drawn before the name a sender chose and
//! never cut, and beside the time of each next message of theirs; an application's message says
//! "App". A message's size is the sender's: a frame lays out the messages in view, each at most
//! `MAX_BLOCKS` blocks (`heights.rs`, `text.rs`). Names are on one line ([`one_line`]). A
//! picture kept with a message is asked for when the message is first drawn (at most
//! `HOSTED_PER_MESSAGE`); one from elsewhere only on a click (`parts.rs`). "Open in Teams" is
//! drawn only when the chat's link is one `is_teams_chat_link` takes, and asks for it through
//! `teams.openInTeams`: the engine checks it again, and the window opens it in the meetings
//! browser's window, never as a link from a message.

use egui::{Align, Color32, Layout, RichText, Sense, Ui, vec2};
use quatrelle_engine::model::dates;
use quatrelle_engine::model::pim::teams::{ChatMessage, ChatRow, MessageKind, OutKind, Outgoing, Picture, Presence, Sender, one_line};
use quatrelle_engine::{ChatMembers, Session};
use serde_json::json;

use super::ConversationsUi;
use super::pictures::{Shown, TeamsPictures};
use super::view::ChatView;
pub(super) use super::view::Service;
use crate::icons::{self, Icon};
use crate::look::portraits;
use crate::theme::{self, Tokens};
use crate::{Action, UiState, widgets};
pub(crate) use heights::Heights;
use heights::Plan;
pub(super) use parts::THUMB;
pub(super) use quote::name_of;

mod audio;
mod files;
mod header;
mod heights;
mod hover;
mod outgoing;
mod parts;
mod pinned;
mod poll;
mod previews;
mod quote;
mod reactions;
mod shared;
#[cfg(test)]
mod tests;
mod text;

/// How near the top (in points) the chat is scrolled for the page before to be asked for.
const TOP: f32 = 40.0;
/// How long the message a search found stays tinted once it's scrolled to, in seconds.
const FOUND_TINT: f64 = 2.0;
/// How much what goes out is dimmed (a message, an edit's words, a bubble being deleted).
const DIMMED: f32 = 0.6;
/// A bubble's margins left and right of its text, and a tag's ([`tag`]: its frame and stroke).
const BUBBLE_MARGINS: f32 = 20.0;
const TAG_MARGINS: f32 = 12.0;

/// What every part of the pane reads.
pub(crate) struct Pane<'a> {
    /// The colours.
    pub(crate) t: Tokens,
    s: &'a Session,
    /// The chats as the service gives them: the messages, those going out, what it offers.
    pub(crate) view: ChatView<'a>,
    pics: &'a TeamsPictures,
    /// The user's own id, and their organisation's.
    me: &'a str,
    tenant: &'a str,
    /// The chat's link, when it's one "Open in Teams" may open.
    teams_link: Option<&'a str>,
    /// The chat takes changes: the user is still in it (and Teams lets it be read).
    writable: bool,
    /// The open chat's members (Talk's are not kept: none).
    members: &'a ChatMembers,
}

impl<'a> Pane<'a> {
    /// "Open in Teams", when the chat's link is one: asked of the engine, which hands the window
    /// the link to open in the meetings browser's window.
    fn open_in_teams(&self, ui: &mut Ui, acts: &mut Vec<Action>) {
        if self.view.can.open_in_web && self.teams_link.is_some() && ui.button(tl!("Open in Teams")).clicked() {
            acts.push(Action::Run("teams.openInTeams", json!({})));
        }
    }

    /// A message's sender's name, as the chat's members have it when they're one. In Talk a
    /// guest without a name is "Guest", a user of another server has theirs after the name
    /// ("name (server)"), and a user whose account is gone is "Deleted user".
    fn sender_name(&self, sender: &Sender) -> String {
        quote::name_of(self.view.service, self.members, sender)
    }

    /// The edit or deletion of message `id` going out.
    fn change_of(&self, id: &str) -> Option<&'a Outgoing> {
        match self.view.service {
            Service::Teams => self.s.teams.change_of(id),
            Service::Talk => self.view.change_of(id),
        }
    }

    /// The chat the commands on `m` name: the open room's id in Talk (its messages carry the
    /// server's token), the message's own in Teams.
    fn chat_of(&self, m: &'a ChatMessage) -> &'a str {
        self.view.open.filter(|_| self.view.service == Service::Talk).unwrap_or(&m.chat)
    }

    fn is_own(&self, m: &ChatMessage) -> bool {
        matches!(&m.sender, Sender::User { id, .. } if !self.me.is_empty() && id.eq_ignore_ascii_case(self.me))
    }
}

/// Who the open chat is read by: the user's own id (their messages are on the right), their
/// organisation (Teams), and what is known of the chat's members and link.
pub(crate) struct Reader<'a> {
    pub me: &'a str,
    pub tenant: &'a str,
    pub members: &'a ChatMembers,
    pub teams_link: Option<&'a str>,
}

/// The open Teams chat: its header, then its messages (or, Graph refusing them, what's known of it).
pub(crate) fn chat(s: &Session, ui_state: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    super::draw_asks(ui, &mut ui_state.conversations, s, &ui_state.tokens, acts);
    // A new conversation is written in the open chat's place.
    if ui_state.conversations.new_chat.is_some() {
        super::new_chat::pane(s, &mut ui_state.conversations, ui, &ui_state.tokens, acts);
        return;
    }
    let view = ChatView::of_teams(s);
    let Some(open) = view.open else { return };
    let Some(row) = s.teams.row(open) else { return };
    let reader =
        Reader { me: &s.prefs.teams.object_id, tenant: &s.prefs.teams.tenant_id, members: s.teams.members(), teams_link: s.teams.teams_link() };
    show(s, ui_state, ui, view, row, &reader, |pane, ui, acts| header::header(pane, ui, row, acts), acts);
}

/// A chat of `view`'s service, `row` the open one: `header` drawn at its top (what it offers is
/// the service's), then the messages and the box to write in.
pub(crate) fn show(
    s: &Session,
    ui_state: &mut UiState,
    ui: &mut Ui,
    view: ChatView,
    row: &ChatRow,
    reader: &Reader,
    header: impl FnOnce(&Pane, &mut Ui, &mut Vec<Action>),
    acts: &mut Vec<Action>,
) {
    let Some(open) = view.open else { return };
    let UiState { conversations: c, teams_queue, tokens, .. } = ui_state;
    // Another chat: what was asked for the last one doesn't hold.
    if c.hosted_for.as_deref() != Some(open) {
        c.hosted_for = Some(open.to_string());
        c.hosted_asked.clear();
        c.older_asked = None;
        c.chat_view = None;
        c.chat_scroll_to = None;
        c.viewing = None;
        c.went_to = None;
        c.hovered = None;
        c.deleting = None;
        c.forget_gestures();
        c.heights = Heights::default();
    }
    // Pictures let go for room: their messages ask for them again once on screen (all of them,
    // when some let go were too many to remember).
    let (let_go, lost) = teams_queue.pictures.take_let_go();
    if lost {
        c.hosted_asked.clear();
    }
    for gone in let_go {
        if let Picture::Hosted { message, .. } = gone {
            c.hosted_asked.remove(&message);
        }
    }
    // The picture opened big, decoded whole; its file let go, it's asked for again.
    if teams_queue.pictures.view(c.viewing.as_ref())
        && let Some(picture) = &c.viewing
    {
        acts.extend(view.service.act("picture", picture_params(picture)));
    }
    let writable = !row.left && !row.unreadable;
    let pane = Pane {
        s,
        view,
        t: *tokens,
        pics: &teams_queue.pictures,
        me: reader.me,
        tenant: reader.tenant,
        teams_link: reader.teams_link,
        writable,
        members: reader.members,
    };
    // A header too wide for the pane is cut: it doesn't push what is under it out of the pane (the
    // mark of a microphone open, in the box's place, least of all).
    let room = ui.available_rect_before_wrap();
    let mut top = ui.new_child(egui::UiBuilder::new().max_rect(room));
    egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 10)).show(&mut top, |ui| header(&pane, ui, acts));
    ui.advance_cursor_after_rect(egui::Rect::from_min_max(room.min, egui::pos2(room.right(), top.min_rect().bottom())));
    let line = ui.available_rect_before_wrap();
    ui.painter().hline(line.x_range(), line.top(), egui::Stroke::new(1.0, pane.t.border));
    pinned::pinned_band(ui, s, pane.view.service.chat_service(), &pane.t, acts);
    if row.unreadable {
        unreadable(&pane, ui, row, acts);
    } else {
        // The box first: it takes the foot of the pane, the messages the rest.
        super::writing::writing(s, &pane.view, c, ui, &pane.t, open, acts);
        messages(&pane, c, ui, open, acts);
    }
    viewer(&pane, c, ui.ctx());
    hover::questions(&pane, c, ui.ctx(), acts);
}

/// `teams.picture`'s params for a picture.
fn picture_params(p: &Picture) -> serde_json::Value {
    match p {
        Picture::Hosted { chat, message, hosted } => json!({"kind": "hosted", "chat": chat, "message": message, "hosted": hosted}),
        Picture::Photo { user } => json!({"kind": "photo", "user": user}),
        Picture::Outside { url } => json!({"kind": "outside", "url": url}),
        // A Talk preview is never asked for as a Teams picture, nor opened big.
        Picture::Shared { file, .. } => json!({"kind": "shared", "file": file}),
    }
}

/// A framed tag ("External", "App") in the line: drawn whole.
pub(crate) fn tag(ui: &mut Ui, t: &Tokens, text: &str) -> egui::Response {
    egui::Frame::new()
        .stroke(egui::Stroke::new(1.0, t.border))
        .corner_radius(4)
        .inner_margin(egui::Margin::symmetric(5, 1))
        .show(ui, |ui| ui.label(RichText::new(text).size(11.0).color(t.dim)))
        .response
}

/// A presence's word and colour; none when it isn't known.
fn presence(p: Presence, t: &Tokens) -> Option<(&'static str, Color32)> {
    let word = match p {
        Presence::Available => "Available",
        Presence::Busy => "Busy",
        Presence::Away => "Away",
        Presence::DoNotDisturb => "Do not disturb",
        Presence::Offline => "Offline",
        Presence::Unknown => return None,
    };
    let color = match p {
        Presence::Available => t.ok,
        Presence::Away => t.warn,
        Presence::Offline => t.faint,
        _ => t.danger,
    };
    Some((crate::i18n::tc("presence", word), color))
}

/// A chat Graph won't let be read: what the list gave of it, and "Open in Teams".
fn unreadable(p: &Pane, ui: &mut Ui, row: &ChatRow, acts: &mut Vec<Action>) {
    let t = &p.t;
    ui.add_space(48.0);
    ui.vertical_centered(|ui| {
        ui.set_max_width(520.0);
        let (r, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
        icons::paint(ui.painter(), r, Icon::Info, t.dim);
        ui.add_space(8.0);
        ui.label(RichText::new(tl!("Teams doesn't let this conversation be read here")).size(15.0).color(t.text));
        let last = one_line(&row.last_line);
        if !last.is_empty() {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                // Centred: the tag's width (its text and frame) and the line's, measured first.
                let mark =
                    row.last_external.then(|| ui.painter().layout_no_wrap(tl!("External").to_string(), theme::regular(11.0), t.dim).size().x + 10.0);
                let room = ui.available_width() - mark.map_or(0.0, |w| w + ui.spacing().item_spacing.x);
                let g = widgets::one_line(ui, &last, theme::regular(13.0), t.dim, room);
                let wide = g.size().x + mark.map_or(0.0, |w| w + ui.spacing().item_spacing.x);
                ui.add_space(((ui.available_width() - wide) / 2.0).max(0.0));
                if row.last_external {
                    tag(ui, t, tl!("External")).on_hover_text(tl!("This sender is outside your organisation."));
                }
                ui.label(g);
            });
        }
        ui.add_space(14.0);
        p.open_in_teams(ui, acts);
    });
}

/// A day's heading: "Today", "Yesterday", else the date.
fn day_label(s: &Session, day: i64) -> String {
    match dates::today(&s.clock) - day {
        0 => tl!("Today").to_string(),
        1 => tl!("Yesterday").to_string(),
        _ => crate::i18n::date(&dates::day_label(day)),
    }
}

/// Seconds since 1970 from a message's milliseconds.
fn secs(ms: i64) -> i64 {
    ms.div_euclid(1000)
}

/// Who sent it, to group one sender's messages in a row: none for a system line. A user, a
/// guest and a user of another server are three senders even with the same id: a guest's
/// message after a user's gets its own name line, marked as a guest's.
fn sender_key(m: &ChatMessage) -> Option<String> {
    match &m.sender {
        _ if m.kind == MessageKind::System => None,
        Sender::User { id, .. } => Some(format!("u:{}", id.to_ascii_lowercase())),
        Sender::Guest { id, .. } => Some(format!("g:{}", id.to_ascii_lowercase())),
        Sender::Federated { id, server, .. } => Some(format!("f:{}@{}", id.to_ascii_lowercase(), server.to_ascii_lowercase())),
        Sender::App { id, .. } => Some(format!("a:{id}")),
        Sender::Nobody | Sender::Deleted => Some(String::new()),
    }
}

/// The messages, scrolled to the newest at first, or, opened at a search's hit, to its message
/// once the window holds it (the scroll is the user's after), that message tinted
/// [`FOUND_TINT`] seconds; scrolled to the top, the page before is asked for (once a page), and
/// when it comes in above the view stays where it was.
fn messages(p: &Pane, c: &mut ConversationsUi, ui: &mut Ui, chat: &str, acts: &mut Vec<Action>) {
    let window = p.view.window;
    let now = ui.input(|i| i.time);
    let teams = p.view.service == Service::Teams;
    let (go_to, opening) = if teams { (p.s.teams.go_to.clone(), p.s.teams.go_to_opening) } else { quote::target(p, c) };
    let go_to = go_to.as_deref();
    if go_to.is_none() {
        c.went_to = None;
    }
    // When this opening was gone to, if it was.
    let gone = c.went_to.filter(|(n, _)| *n == opening).map(|(_, at)| at);
    // The hit's message to scroll to now: once for each opening at it, as soon as the window that
    // opening loaded holds it (a click draws the window it leaves first).
    let scroll = go_to.filter(|g| gone.is_none() && window.iter().any(|m| m.id == *g));
    let tint = go_to.filter(|_| scroll.is_some() || gone.is_some_and(|at| now - at < FOUND_TINT));
    let front = window.front().map(|m| m.id.clone());
    // Older messages came in above what was on screen (the view isn't going to the hit).
    let above = scroll.is_none()
        && match (&c.chat_view, &front) {
            (Some((was_chat, was_front, ..)), Some(now)) => was_chat == chat && was_front != now && window.iter().any(|m| m.id == *was_front),
            _ => false,
        };
    let mut area = egui::ScrollArea::vertical().id_salt(("teams-chat", chat)).stick_to_bottom(true).auto_shrink([false, false]);
    if let Some(y) = c.chat_scroll_to.take().filter(|_| scroll.is_none()) {
        area = area.vertical_scroll_offset(y);
    }
    let first_pass = ui.ctx().current_pass_index() == 0;
    let out = area.show(ui, |ui| {
        egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            c.heights.begin(ui.available_width(), first_pass);
            let view_top = ui.clip_rect().top();
            let mut day = None;
            let mut group: Option<Option<String>> = None;
            for m in window {
                let d = p.s.clock.local_day(secs(m.created));
                if day != Some(d) {
                    day = Some(d);
                    group = None;
                    day_heading(p, ui, d);
                }
                let key = sender_key(m);
                let first = group.as_ref() != Some(&key);
                group = Some(key.clone());
                // The hit's message: its tint painted behind it once its place is known.
                let behind = (tint == Some(m.id.as_str())).then(|| (ui.painter().add(egui::Shape::Noop), ui.cursor().top()));
                if key.is_none() {
                    system(p, ui, m);
                    group = None;
                } else {
                    // The message gone to is laid out wherever it is: it's scrolled to.
                    match c.heights.plan(ui, m, first, tint == Some(m.id.as_str())) {
                        Plan::Skip(h) => {
                            ui.add_space(h);
                            // The ids after it stay those they have when it's drawn.
                            ui.skip_ahead_auto_ids(1);
                        }
                        plan => {
                            let top = ui.cursor().top();
                            ui.push_id(&m.id, |ui| {
                                if plan == Plan::Measure {
                                    ui.set_invisible();
                                }
                                message(p, c, ui, m, first, acts);
                            });
                            c.heights.laid(m, first, top, ui.cursor().top() - top, view_top);
                        }
                    }
                }
                if let Some((at, top)) = behind {
                    let r = egui::Rect::from_x_y_ranges(ui.max_rect().x_range(), top..=ui.min_rect().bottom()).expand2(vec2(8.0, 3.0));
                    ui.painter().set(at, egui::Shape::rect_filled(r, 6.0, p.t.hover_row));
                    if scroll == Some(m.id.as_str()) {
                        ui.scroll_to_rect_animation(r, Some(Align::Center), egui::style::ScrollAnimation::none());
                    }
                }
            }
            if p.view.newer_left_out {
                newest_link(ui, &p.t, p.view.service, chat, acts);
            }
            outgoing::outgoing(p, c, ui, chat, acts);
            ui.add_space(8.0);
        });
    });
    // Gone to once the heights around it are known: until then it's scrolled to again.
    if scroll.is_some() {
        if c.heights.settled() {
            c.went_to = Some((opening, now));
        } else {
            ui.ctx().request_repaint();
        }
    } else {
        c.heights.idle();
    }
    // The tint goes once its time is up.
    if let Some((_, at)) = &c.went_to {
        let left = FOUND_TINT - (now - *at);
        if left > 0.0
            && let Ok(wait) = std::time::Duration::try_from_secs_f64(left)
        {
            ui.ctx().request_repaint_after(wait);
        }
    }
    let (height, offset, view) = (out.content_size.y, out.state.clamped_offset().y, out.inner_rect.height());
    let grew = c.heights.above();
    c.heights.end(window.iter());
    if above && let Some((_, _, was_height, was_offset)) = c.chat_view.clone() {
        c.chat_scroll_to = Some(was_offset + (height - was_height).max(0.0));
        ui.ctx().request_discard("older messages came in above");
    } else if grew != 0.0 && scroll.is_none() {
        // Heights above the view became known: what's on screen stays where it is (at the
        // newest, the scroll stays there by itself), and the frame is laid out again before it's
        // drawn.
        if height - view - offset > 1.0 {
            c.chat_scroll_to = Some(offset + grew);
        }
        ui.ctx().request_discard("heights above the view became known");
    } else if c.chat_view.as_ref().is_some_and(|v| v.0 == chat)
        && height > view + 1.0
        && offset <= TOP
        && let Some(first) = window.front()
        && c.older_asked != Some(first.created)
    {
        c.older_asked = Some(first.created);
        acts.extend(p.view.service.act("older", json!({"chat": chat})));
    }
    c.chat_view = front.map(|f| (chat.to_string(), f, height, offset));
    // Messages out of view still guessed at: a next frame measures more of them.
    if c.heights.guessed() {
        ui.ctx().request_repaint();
    }
}

/// Newer messages left out (opened at an older one): the way to them, under the last message
/// received, which opens the chat again at its newest.
fn newest_link(ui: &mut Ui, t: &Tokens, service: Service, chat: &str, acts: &mut Vec<Action>) {
    ui.add_space(12.0);
    ui.vertical_centered(|ui| {
        // In the accent: the window's text colour would make it read as a line of the chat.
        if ui.link(RichText::new(tl!("Go to the newest messages")).size(13.0).color(t.accent)).clicked() {
            acts.extend(service.act("open", json!({"chat": chat})));
        }
    });
}

/// A day's heading, centred between two lines.
fn day_heading(p: &Pane, ui: &mut Ui, day: i64) {
    let t = &p.t;
    ui.add_space(12.0);
    let label = day_label(p.s, day);
    let g = ui.painter().layout_no_wrap(label, theme::bold(12.0), t.dim);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y + 4.0), Sense::hover());
    let (mid, w) = (r.center(), g.size().x);
    let stroke = egui::Stroke::new(1.0, t.border);
    ui.painter().hline(r.left()..=(mid.x - w / 2.0 - 10.0), mid.y, stroke);
    ui.painter().hline((mid.x + w / 2.0 + 10.0)..=r.right(), mid.y, stroke);
    ui.painter().galley(mid - g.size() / 2.0, g, t.dim);
    ui.add_space(4.0);
}

/// A system line (someone added, the chat renamed): one centred dim line; none when it says
/// nothing.
fn system(p: &Pane, ui: &mut Ui, m: &ChatMessage) {
    let line = text::system_line(&m.body.plain());
    if line.is_empty() {
        return;
    }
    ui.add_space(6.0);
    ui.vertical_centered(|ui| {
        let g = widgets::one_line(ui, &line, theme::regular(12.0), p.t.dim, ui.available_width());
        ui.label(g);
    });
}

/// A message's time, and "(edited)" after it when it was; "External" before it on the next
/// messages of an outsider's row (`external`: the first has it before the name).
fn time_line(p: &Pane, ui: &mut Ui, m: &ChatMessage, external: bool) {
    if let Some(read) = tick_state(p, m) {
        ui.horizontal(|ui| {
            ticks(ui, &p.t, read);
            time_label(p, ui, m, false);
        });
        return;
    }
    time_label(p, ui, m, external);
}

/// Whether the others have read the user's own Talk message `m`: none when the room says nothing of
/// it (the server can't, the message isn't the user's own, or it isn't a message shown).
fn tick_state(p: &Pane, m: &ChatMessage) -> Option<bool> {
    let mark = p.view.read_mark?;
    if p.view.service != Service::Talk || !p.is_own(m) || m.kind != MessageKind::Message || m.deleted.is_some() || m.unshowable {
        return None;
    }
    let id = m.id.parse::<i64>().ok().filter(|id| *id > 0)?;
    Some(id <= mark)
}

/// One tick (sent) or two (read), drawn as lines, with "Sent" or "Read" on hover.
fn ticks(ui: &mut Ui, t: &Tokens, read: bool) {
    let (rect, response) = ui.allocate_exact_size(vec2(if read { 17.0 } else { 11.0 }, 11.0), Sense::hover());
    let stroke = egui::Stroke::new(1.5, if read { t.accent } else { t.dim });
    let at = rect.left_center();
    for dx in if read { vec![0.0, 6.0] } else { vec![0.0] } {
        ui.painter().add(egui::Shape::line(
            vec![egui::pos2(at.x + dx + 1.0, at.y), egui::pos2(at.x + dx + 4.0, at.y + 3.5), egui::pos2(at.x + dx + 10.0, at.y - 3.5)],
            stroke,
        ));
    }
    response.on_hover_text(crate::i18n::tc("tick", if read { "Read" } else { "Sent" }));
}

fn time_label(p: &Pane, ui: &mut Ui, m: &ChatMessage, external: bool) {
    let c = dates::civil(secs(m.created), &p.s.clock);
    if m.edited.is_some() && m.deleted.is_none() {
        ui.label(RichText::new(tl!("(edited)")).size(11.0).color(p.t.dim));
    }
    let time = RichText::new(format!("{:02}:{:02}", c.hour, c.minute)).size(11.0).color(p.t.dim);
    if external {
        ui.horizontal(|ui| {
            external_tag(p, ui);
            ui.label(time);
        });
    } else {
        ui.label(time);
    }
}

/// How wide a message's time column is: its time, "External" before it (`external`), "(edited)"
/// above it.
fn time_width(p: &Pane, ui: &Ui, m: &ChatMessage, external: bool) -> f32 {
    let wide = |text: &str| ui.painter().layout_no_wrap(text.to_string(), theme::regular(11.0), p.t.dim).size().x;
    let mut row = wide("00:00");
    if external {
        row += wide(tl!("External")) + TAG_MARGINS + ui.spacing().item_spacing.x;
    }
    let edited = if m.edited.is_some() && m.deleted.is_none() { wide(tl!("(edited)")) } else { 0.0 };
    row.max(edited)
}

/// Whether `m`'s sender is a person not proven of the organisation: one the chat's members don't
/// have, or who isn't of it ([`quatrelle_engine::ChatMembers::sender_internal`]).
fn outsider(p: &Pane, m: &ChatMessage) -> bool {
    p.view.service == Service::Teams && matches!(m.sender, Sender::User { .. }) && !p.members.sender_internal(&m.sender, p.tenant)
}

/// "External", whole, and what it means on hover.
fn external_tag(p: &Pane, ui: &mut Ui) {
    tag(ui, &p.t, tl!("External")).on_hover_text(tl!("This sender is outside your organisation."));
}

/// One message: the user's own on the right on the accent's tint; another's on the left, the
/// first of a row under its sender's picture and name. Its bubble and time are the row its bar
/// goes over; under them its chips, and its edit or deletion going out.
fn message(p: &Pane, c: &mut ConversationsUi, ui: &mut Ui, m: &ChatMessage, first: bool, acts: &mut Vec<Action>) {
    let t = &p.t;
    ui.add_space(if first { 10.0 } else { 3.0 });
    let width = (ui.available_width() * 0.7).clamp(180.0, 620.0);
    let change = p.change_of(&m.id);
    // Chips take a click as the engine takes a reaction: not while the message is being deleted.
    let writable = p.writable && !change.is_some_and(|o| matches!(o.what, OutKind::Delete { .. }));
    let under = |c: &mut ConversationsUi, ui: &mut Ui, row: egui::Rect, acts: &mut Vec<Action>| {
        hover::context(p, c, ui, m, row, acts);
        hover::bar(p, c, ui, m, row, acts);
        reactions::reactions(p, c, ui, m, writable, acts);
        if let Some(o) = change {
            outgoing::change_state(p, ui, o, acts);
        }
    };
    if p.is_own(m) {
        ui.with_layout(Layout::top_down(Align::Max), |ui| {
            let row = ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                bubble(p, c, ui, m, change, t.accent_soft, width, acts);
                ui.with_layout(Layout::top_down(Align::Max), |ui| time_line(p, ui, m, false));
            });
            under(c, ui, row.response.rect, acts);
        });
        return;
    }
    ui.horizontal_top(|ui| {
        let (pic, _) = ui.allocate_exact_size(vec2(32.0, if first { 32.0 } else { 1.0 }), Sense::hover());
        if first {
            avatar(p, ui, pic.center(), &m.sender);
        }
        ui.add_space(6.0);
        ui.vertical(|ui| {
            if first {
                name_line(p, ui, m);
            }
            // The time's column ("External" beside it on an outsider's next messages) is taken from
            // the text's, with the bubble's margins: the row stays in the pane, however narrow.
            let mark = !first && outsider(p, m);
            let side = time_width(p, ui, m, mark) + ui.spacing().item_spacing.x + BUBBLE_MARGINS;
            let width = width.min((ui.available_width() - side).max(60.0));
            let row = ui.horizontal_top(|ui| {
                bubble(p, c, ui, m, change, if t.dark { t.chrome } else { Color32::from_rgb(0xF3, 0xF4, 0xF6) }, width, acts);
                ui.vertical(|ui| time_line(p, ui, m, mark));
            });
            under(c, ui, row.response.rect, acts);
        });
    });
}

/// The sender's picture: their photo once it came, else their initials.
fn avatar(p: &Pane, ui: &mut Ui, at: egui::Pos2, sender: &Sender) {
    let name = p.sender_name(sender);
    let key = match sender {
        Sender::User { id, .. } | Sender::App { id, .. } | Sender::Guest { id, .. } | Sender::Federated { id, .. } => id.as_str(),
        Sender::Nobody | Sender::Deleted => "",
    };
    if let Sender::User { id, .. } = sender
        && let Some(photo) = p.pics.photo(id)
    {
        photo.round(ui, at, 16.0);
        return;
    }
    let initials: String = name.split(' ').filter_map(|w| w.chars().find(|c| c.is_alphanumeric())).take(2).flat_map(char::to_uppercase).collect();
    widgets::avatar(ui, at, 16.0, &initials, theme::avatar_color(key, p.t.dark));
}

/// Above the first of a row: "External" first when the sender isn't proven of the
/// organisation, the name, "App" after an application's.
fn name_line(p: &Pane, ui: &mut Ui, m: &ChatMessage) {
    let t = &p.t;
    ui.horizontal(|ui| {
        if outsider(p, m) {
            external_tag(p, ui);
        }
        let name = p.sender_name(&m.sender);
        let room = (ui.available_width() - 50.0).max(40.0);
        let g = widgets::one_line(ui, &name, theme::bold(12.5), t.text, room);
        ui.label(g);
        if matches!(m.sender, Sender::App { .. }) {
            tag(ui, t, tl!("App"));
        }
        // In Talk a guest is always marked as one, whatever name they gave (even a contact's).
        if p.view.service == Service::Talk && matches!(m.sender, Sender::Guest { .. }) {
            tag(ui, t, tl!("Guest")).on_hover_text(tl!("This person has no account on the server"));
        }
    });
}

/// The bubble: the text (or what became of it), its pictures, files and cards; `change` its edit
/// going out (its words drawn dimmed instead) or its deletion (the bubble dimmed).
#[allow(clippy::too_many_arguments)]
fn bubble(
    p: &Pane,
    c: &mut ConversationsUi,
    ui: &mut Ui,
    m: &ChatMessage,
    change: Option<&Outgoing>,
    fill: Color32,
    width: f32,
    acts: &mut Vec<Action>,
) {
    let t = &p.t;
    let edit = change.filter(|o| matches!(o.what, OutKind::Edit { .. }));
    let deleting = change.is_some_and(|o| matches!(o.what, OutKind::Delete { .. }));
    ui.scope(|ui| {
        if deleting {
            ui.multiply_opacity(DIMMED);
        }
        egui::Frame::new().fill(fill).corner_radius(8).inner_margin(egui::Margin::symmetric(10, 7)).show(ui, |ui| {
            ui.set_max_width(width);
            // The user's own hug the right, others' the left.
            let align = if p.is_own(m) { Align::Max } else { Align::Min };
            ui.with_layout(Layout::top_down(align), |ui| {
                let said = if m.deleted.is_some() {
                    Some(tl!("This message was deleted"))
                } else if m.unshowable {
                    Some(tl!("This message can't be shown"))
                } else {
                    None
                };
                if let Some(said) = said {
                    ui.label(RichText::new(said).italics().color(t.dim));
                    return;
                }
                let cx = text::Context { me: p.me, members: p.members, color: t.text, clean_links: p.s.prefs.clean_links };
                quote::quote(p, c, ui, m, width - 20.0, acts);
                let (body, mentions) = edit.map_or((&m.body, &m.mentions), |o| (&o.body, &o.mentions));
                // Files alone: no room is left for words over them.
                if !body.blocks.is_empty() {
                    ui.scope(|ui| {
                        if edit.is_some() {
                            ui.multiply_opacity(DIMMED);
                        }
                        text::body(ui, t, body, mentions, &cx, width - 20.0, acts);
                    });
                }
                parts::pictures(p, c, ui, m, acts);
                files::files(p, ui, m, width - 20.0, acts);
                shared::cards(p, c, ui, m, width - 20.0, acts);
                poll::cards(p, c, ui, m, width - 20.0, acts);
                parts::cards(p, ui, m, acts);
            });
        });
    });
}

/// The picture clicked, big, over the window: Escape, a click outside or Close puts it away.
fn viewer(p: &Pane, c: &mut ConversationsUi, ctx: &egui::Context) {
    let Some(picture) = c.viewing.clone() else { return };
    let Some(Shown::Ready(thumb)) = p.pics.image(&picture) else {
        c.viewing = None;
        return;
    };
    // Whole once decoded; until then the thumbnail.
    let whole = p.pics.whole(&picture);
    let t = &p.t;
    let modal = egui::Modal::new(egui::Id::unique("teams-picture")).frame(crate::dialogs::dialog_frame(t)).show(ctx, |ui| {
        let w = (ctx.content_rect().width() * 0.75).clamp(320.0, 1200.0);
        let h = (ctx.content_rect().height() * 0.7).max(240.0);
        let size = whole.map_or_else(|| thumb.size(), |tex| tex.size_vec2());
        let at = size * (w / size.x.max(1.0)).min(h / size.y.max(1.0)).min(1.0);
        ui.vertical_centered(|ui| {
            let Some(tex) = whole else {
                let (rect, _) = ui.allocate_exact_size(at, Sense::hover());
                return thumb.framed(ui, rect, 0.0);
            };
            // Shrunk to about the pixels it covers, off the window's thread, from its file.
            let small = portraits::reduced(ctx, tex.size(), at).and_then(|px| portraits::file_fit(ctx, p.pics.source(&picture)?, px));
            ui.add(egui::Image::new(small.as_ref().unwrap_or(tex)).maintain_aspect_ratio(false).fit_to_exact_size(at));
        });
        ui.add_space(8.0);
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| ui.button(tl!("Close")).clicked()).inner
    });
    if modal.inner || modal.should_close() {
        c.viewing = None;
    }
}
