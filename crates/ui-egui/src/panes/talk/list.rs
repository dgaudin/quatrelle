// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Talk's list (the module's left pane): "New conversation" at its head, and beside it the one with a
//! customer; where the copy stands, the invitations from other
//! servers ("<who> invites you to <room> (<server>)", Accept and Decline), then one row per room,
//! newest activity first, drawn only for the rows on screen, whose avatars alone are asked for
//! (`talk.avatar`). A row: the picture (`list/picture.rs`), the name, the
//! time, and under them the marks (a call going on, public, from another server, a guest's last
//! words, the account when there are several) before the last line, which follows the threads' icon
//! when it was written in one. The threads followed lead there from over the rooms, and take their
//! place (`threads/followed.rs`).
//!
//! What is hostile here: every name, line and server came from Nextcloud servers or from people
//! on them: drawn on one line, cut to the pane, the marks drawn first and whole.
//!
//! The rows are the engine's filtered list (`Session::talk_listed`: All, Unread, Favorites or
//! Archived, picked in the box at the head of the list), favourites first. A secondary click on
//! a row opens its menu (`conversations/menus.rs`) without opening the conversation: nothing is
//! read; a star marks a favourite and a box an archived one.

use egui::{Color32, Rect, Sense, Ui, pos2, vec2};
use quatrelle_engine::model::dates;
use quatrelle_engine::model::pim::talk::TalkInvitation;
use quatrelle_engine::model::pim::teams::ChatFilter;
use quatrelle_engine::model::pim::teams::{ChatKind, ChatRow, Sender, Status, one_line};
use quatrelle_engine::{ChatService, Session};
use serde_json::json;

use crate::icons::{self, Icon};
use crate::panes::conversations::{self, TeamsPictures, tag};
use crate::theme::{self, Tokens};
use crate::{Action, UiState, widgets};

mod picture;

pub(crate) use picture::picture;

/// A row's height.
const ROW_H: f32 = 60.0;

/// The list: where the copy stands, the invitations, and the rows.
pub(crate) fn list(s: &Session, ui_state: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = ui_state.tokens;
    let menu_now = std::mem::take(&mut ui_state.conversations.menu_on_open);
    if s.talk_can_chat() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if widgets::accent_button(ui, Icon::NewMail, "New conversation", &t, true).clicked() {
                conversations::open_new_talk(s, &mut ui_state.conversations);
            }
            let more = widgets::bar_icon_button(ui, Icon::ChevronDown, "New items", &t);
            egui::Popup::menu(&more).show(|ui| super::new::items(s, ui, acts));
        });
    }
    super::status::button(s, ui_state, ui, acts);
    super::search::bar(s, ui_state, ui, acts);
    states(s, ui, &t);
    invitations(s, ui, &t, acts);
    // A search that is on takes the place of the rooms.
    if s.talk_chats.search.is_some() {
        super::search::results(s, ui_state, ui, acts);
        return;
    }
    // So do the threads followed, once asked for: the way to them is over the rooms.
    if super::threads::followed::on(s) {
        super::threads::followed::list(s, ui_state, ui, several_accounts(s), acts);
        return;
    }
    super::threads::followed::entry(s, ui_state, ui, acts);
    let chats = &s.talk_chats;
    filter_box(s, ui, &t, acts);
    let listed = s.talk_listed();
    if chats.rows.is_empty() {
        if matches!(chats.status, Status::UpToDate | Status::NoKeychain | Status::Offline) {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| ui.label(egui::RichText::new(tl!("No conversations yet")).color(t.dim)));
        }
        return;
    }
    if listed.is_empty() {
        ui.add_space(24.0);
        ui.vertical_centered(|ui| ui.label(egui::RichText::new(tl!("No conversation found")).color(t.dim)));
        return;
    }
    let several = several_accounts(s);
    let pics = &ui_state.teams_queue.pictures;
    let open_at = chats.open.as_deref().and_then(|o| listed.iter().position(|r| r.id == o));
    widgets::solid_scroll_bars(ui);
    ui.spacing_mut().item_spacing.y = 0.0;
    egui::ScrollArea::vertical().id_salt("talk-list").auto_shrink([false, false]).show_rows(ui, ROW_H, listed.len(), |ui, range| {
        for i in range {
            let Some(r) = listed.get(i) else { continue };
            if row(s, pics, ui, &t, r, open_at == Some(i), several, menu_now && open_at == Some(i), acts).clicked() {
                acts.push(Action::Run("talk.open", json!({"chat": r.id})));
            }
        }
    });
}

/// The box at the head of the list: which rooms it shows. A pick is `talk.filter`.
fn filter_box(s: &Session, ui: &mut Ui, t: &Tokens, acts: &mut Vec<Action>) {
    let now = s.talk_chats.filter;
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(tl!("Filter")).color(t.dim).size(12.5));
        egui::ComboBox::from_id_salt("talk-filter").selected_text(tl!(now.label())).show_ui(ui, |ui| {
            for f in [ChatFilter::All, ChatFilter::Unread, ChatFilter::Favorites, ChatFilter::Archived] {
                if ui.selectable_label(f == now, tl!(f.label())).clicked() {
                    acts.push(Action::Run("talk.filter", json!({"filter": f.code()})));
                }
            }
        });
    });
    ui.add_space(4.0);
}

/// Whether the rooms listed are of more than one account (each then says whose it is).
fn several_accounts(s: &Session) -> bool {
    let mut first: Option<&str> = None;
    for r in &s.talk_chats.rows {
        let Some(a) = s.talk_chats.account_of(&r.id) else { continue };
        match first {
            None => first = Some(a),
            Some(f) if f != a => return true,
            Some(_) => {}
        }
    }
    false
}

/// Where the copy stands, above the rows: nothing when it is up to date.
fn states(s: &Session, ui: &mut Ui, t: &Tokens) {
    let line = |ui: &mut Ui, text: &str, color: Color32| {
        ui.add(egui::Label::new(egui::RichText::new(text).color(color).size(12.5)).wrap());
        ui.add_space(4.0);
    };
    match &s.talk_chats.status {
        Status::SigningIn => line(ui, tl!("Signing in…"), t.dim),
        Status::Copying { done, of } => {
            line(ui, &tf!("Copying your conversations… {done} of {of} conversations", done = done, of = of), t.dim);
        }
        Status::Offline => line(ui, tl!("Offline"), t.dim),
        Status::SignInAgain | Status::PermissionMissing { .. } => line(ui, tl!("Sign in to Nextcloud again"), t.danger),
        Status::Failed { why } => line(ui, &super::why_text(why), t.danger),
        Status::SignedOut => line(ui, tl!("Sign in to a Nextcloud server in File › Info to use Talk"), t.dim),
        Status::UpToDate | Status::NoKeychain => {}
    }
}

/// The invitations from other servers, above the rooms.
fn invitations(s: &Session, ui: &mut Ui, t: &Tokens, acts: &mut Vec<Action>) {
    for (account, i) in &s.talk_chats.invitations {
        invitation(ui, t, account, i, acts);
    }
}

/// One invitation: who invites to which room on which server, and its two answers.
fn invitation(ui: &mut Ui, t: &Tokens, account: &str, i: &TalkInvitation, acts: &mut Vec<Action>) {
    let (inviter, room, server) = (one_line(&i.inviter), one_line(&i.room), one_line(&i.server));
    let text = tf!(
        "{inviter} invites you to {room} ({server})",
        inviter = widgets::shorten(&inviter, 60),
        room = widgets::shorten(&room, 60),
        server = widgets::shorten(&server, 60)
    );
    egui::Frame::new().fill(t.accent_soft).corner_radius(6).inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(egui::RichText::new(text).color(t.text).size(12.5)).wrap());
        ui.horizontal(|ui| {
            if ui.button(tl!("Accept")).clicked() {
                acts.push(Action::Run("talk.accept", json!({"account": account, "id": i.id})));
            }
            if ui.button(tl!("Decline")).clicked() {
                acts.push(Action::Run("talk.decline", json!({"account": account, "id": i.id})));
            }
        });
    });
    ui.add_space(6.0);
}

/// One row.
#[allow(clippy::too_many_arguments)]
fn row(
    s: &Session,
    pics: &TeamsPictures,
    ui: &mut Ui,
    t: &Tokens,
    r: &ChatRow,
    open: bool,
    several: bool,
    menu_now: bool,
    acts: &mut Vec<Action>,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
    let p = ui.painter_at(rect);
    let fill = if open {
        t.accent_soft
    } else if resp.hovered() {
        t.hover_row
    } else {
        Color32::TRANSPARENT
    };
    p.rect_filled(rect.shrink2(vec2(2.0, 1.0)), 6.0, fill);
    let unread = r.unread > 0;
    let c = pos2(rect.left() + 24.0, rect.center().y);
    if s.talk_wants_avatar(&r.id) {
        acts.push(Action::Run("talk.avatar", json!({"chat": r.id})));
    }
    picture(s, pics, ui, &p, t, r, (c, 18.0));
    if s.talk_ringing().is_some_and(|g| g.chat == r.id) {
        super::ringing::dot(&p, t, c);
    }
    let (left, right) = (rect.left() + 52.0, rect.right() - 8.0);
    let (line1, line2) = (rect.top() + 10.0, rect.top() + 33.0);
    let mut said: Vec<String> = Vec::new();
    // A conversation of two: the other person's presence, at the avatar's edge.
    if let Some(status) = s.talk_chats.status_of(&r.id) {
        super::presence::dot(&p, t, c + vec2(13.0, 13.0), status.kind);
        said.push(super::presence::word(status.kind).to_string());
        said.extend(super::presence::message_of(status, s.clock.now));
    }

    // First line: the name and the time.
    let mut end = right;
    if let Some(at) = r.at {
        // The row's time is in milliseconds.
        let time = crate::i18n::date(&dates::list_time(at.div_euclid(1000), &s.clock));
        let g = p.layout_no_wrap(time.clone(), if unread { theme::bold(12.0) } else { theme::regular(12.0) }, if unread { t.accent } else { t.dim });
        end -= g.size().x;
        p.galley(pos2(end, line1 + 1.0), g, t.dim);
        end -= 8.0;
        said.push(time);
    }
    // A favourite's star and an archived room's box, before the time.
    for (on, icon, color, word) in [(r.favorite, Icon::Star, t.warn, tl!("Favorite")), (r.archived, Icon::Archive, t.dim, tl!("Archived"))] {
        if on {
            let at = Rect::from_min_size(pos2(end - 13.0, line1 + 2.0), vec2(13.0, 13.0));
            icons::paint(&p, at, icon, color);
            end -= 19.0;
            said.push(word.to_string());
        }
    }
    let name = one_line(&r.name);
    let font = if unread { theme::bold(14.0) } else { theme::regular(14.0) };
    let g = widgets::one_line(ui, &name, font, t.text, end - left);
    p.galley(pos2(left, line1), g, t.text);
    said.insert(0, name);

    // Second line: the marks, then the last line.
    let mut x = left;
    let mut mark = |text: &str, said: &mut Vec<String>| {
        let (w, _) = tag(&p, t, text, x, line2);
        x += w + 6.0;
        said.push(text.to_string());
    };
    if r.call {
        mark(tl!("Call in progress"), &mut said);
    }
    if r.kind == ChatKind::Public {
        mark(tl!("Public"), &mut said);
    }
    if r.federated {
        mark(tl!("From another server"), &mut said);
    }
    if s.talk_chats.room(&r.id).and_then(|room| room.preview.as_ref()).is_some_and(|pv| matches!(pv.sender, Sender::Guest { .. })) {
        mark(tl!("Guest"), &mut said);
    }
    if several && let Some(account) = s.talk_chats.account_of(&r.id).and_then(|a| s.account(a)) {
        mark(&widgets::shorten(&one_line(&account.config.email), 24), &mut said);
    }
    // Written in a thread: its icon before the last line. Replies the user hasn't seen, with no count to
    // say it: a dot at the end of the line.
    let threads = s.talk_can_threads(&r.id);
    let last = one_line(&r.last_line);
    if threads && !last.is_empty() && s.talk_chats.room(&r.id).and_then(|room| room.preview.as_ref()).is_some_and(|pv| pv.thread) {
        icons::paint(&p, Rect::from_min_size(pos2(x, line2 + 2.0), vec2(14.0, 14.0)), Icon::Threads, t.dim);
        x += 19.0;
        said.push(tl!("In a thread").to_string());
    }
    let mut right = right;
    if threads && !unread && super::threads::fresh(s, &r.id) {
        conversations::thread_dot(&p, t, right - 9.0, line2 + 9.0);
        right -= 16.0;
        said.push(tl!("New replies").to_string());
    }
    if !last.is_empty() {
        let g = widgets::one_line(ui, &last, theme::regular(12.5), t.dim, right - x);
        p.galley(pos2(x, line2 + 1.0), g, t.dim);
        said.push(last);
    }
    if unread {
        said.push(tf!("Unread: {n}", n = r.unread));
    }
    widgets::named(ui, &resp, &said.join(", "), true, Some(open));
    let id = r.id.clone();
    let at = menu_now.then(|| rect.left_top() + vec2(56.0, ROW_H - 8.0));
    conversations::row_menu(ui, &resp, at, |ui| conversations::chat_menu(ui, s, ChatService::Talk, &id, acts));
    resp
}
