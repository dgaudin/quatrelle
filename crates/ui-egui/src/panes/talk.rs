// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Talk: Nextcloud Talk's conversations, read and written in Quatrelle. Only the Talk worker talks
//! to the Nextcloud server and keeps the copy; the engine holds a bounded window of it
//! (`Session::talk_chats`). The module is shown while an account is signed in to a Nextcloud
//! server (File › Info). Its list ([`list`]) is where the folders are in Mail: the invitations
//! from other servers first (Accept, Decline), then one row per room with its marks (a call going
//! on, public, from another server, the account when there are several); the open room is drawn
//! by the screen Teams' chats use (`conversations/chat.rs`, through [`ChatView::of_talk`]), under
//! its own bar (`bar.rs`: its name and marks, Copy the link, Join the call, the participants'
//! menu, and a line when the room is read-only or in a waiting room). A new conversation is written
//! in its place (`conversations/new_chat/talk.rs`), one with a customer named in a small window
//! ([`new`]). The presence of the people
//! ([`presence`]) is a dot on the row of a conversation of two, a status line under its name in
//! the bar, and the participants' menu; one's own ([`status`]) is a button at the top of the list
//! with a menu and a window for a message; the search of the messages ([`search`]) is a box under it.
//! A conversation's settings ([`rules`]), its messages to be sent later ([`later`]) and the open
//! conversations to join ([`entering`]) have a window each; what was shared in it ([`shared`]) and its
//! threads ([`threads`]) are a column beside its messages, one of the two at a time.
//!
//! What is hostile here: every name, line and server came from the Nextcloud server or from
//! people on other servers: drawn on one line, cut to the pane, never able to push a mark off its
//! row. A guest is always marked as one beside their name, whatever name they gave (even a
//! contact's); a user of another server shows the server after their name; the words of a server's
//! error are never drawn except the few [`why_text`] knows, and the status code.

use egui::Ui;
use quatrelle_engine::model::job::Secret;
use quatrelle_engine::model::pim::talk::{
    ENTER_SAID, LATER_SAID, MEMBERS_HIDDEN, PARCEL_SAID, POLL_SAID, ROOM_PASSWORD, RULE_PASSWORD_REFUSED, RULE_SAID, RuleError, THREAD_SAID,
    VOICE_KEPT,
};
use quatrelle_engine::sample::SAMPLE_NO_SERVER;
use quatrelle_engine::{Announced, ChatActionId, ChatMembers, ChatService, Session, TeamsAnnouncement};

use super::conversations::{self, ChatView, Pick, Reader};
use crate::{Action, ChatSpot, Services, UiState, widgets};

mod bar;
pub(crate) mod entering;
pub(crate) mod later;
mod list;
pub(crate) mod members;
pub(crate) mod new;
pub(crate) mod poll;
pub(crate) mod presence;
pub(crate) mod ringing;
pub(crate) mod rules;
mod saved;
pub(crate) mod search;
pub(crate) mod shared;
pub(crate) mod status;
pub(crate) mod threads;

pub(crate) use list::{list, picture};
pub(crate) use saved::{file_why_text, one as file_saved};

/// The open room (the right pane of the module): its bar, its messages and the box to write in;
/// asking to open a room when none is.
pub(crate) fn chat(s: &Session, ui_state: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    conversations::draw_asks(ui, &mut ui_state.conversations, s, &ui_state.tokens, acts);
    // A new conversation is written in the open one's place.
    if ui_state.conversations.new_talk.is_some() {
        conversations::new_chat::talk_pane(s, &mut ui_state.conversations, ui, &ui_state.tokens, acts);
        return;
    }
    let view = ChatView::of_talk(s);
    let Some(open) = view.open else {
        ui.add_space(48.0);
        ui.vertical_centered(|ui| ui.label(egui::RichText::new(tl!("Choose a conversation")).color(ui_state.tokens.dim)));
        return;
    };
    let Some(row) = s.talk_chats.row(open) else { return };
    let user = s.talk_chats.account_of(open).and_then(|a| s.talk_user(a)).unwrap_or_default();
    let members = ChatMembers::default();
    let reader = Reader { me: user, tenant: "", members: &members, teams_link: None };
    let room = s.talk_chats.room(open);
    one_beside(s, &mut ui_state.conversations, acts);
    // What was shared in it, or one of its threads, at its right, or in its place.
    if shared::column(s, ui_state, ui, &reader, acts) || threads::column(s, ui_state, ui, row, &reader, acts) {
        return;
    }
    conversations::show_chat(s, ui_state, ui, view, row, &reader, |pane, ui, acts| bar::bar(s, pane, ui, row, room, acts), acts);
}

/// The column at the right of the open conversation, which has room for one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Beside {
    #[default]
    Nothing,
    /// What was shared in it ([`shared`]).
    Shared,
    /// One of its threads, or their list ([`threads`]).
    Threads,
}

impl Beside {
    /// Which of the two has the place, `self` having it at the last frame, when what was `shared` and
    /// the `threads` are each to be shown or not: of both, the one that wasn't there, which was opened
    /// since, whichever way (a button, a menu, a click on a notification, a command).
    pub(crate) fn next(self, shared: bool, threads: bool) -> Beside {
        match (shared, threads) {
            (false, false) => Beside::Nothing,
            (true, false) => Beside::Shared,
            (false, true) => Beside::Threads,
            (true, true) if self == Beside::Threads => Beside::Shared,
            (true, true) => Beside::Threads,
        }
    }
}

/// One column at a time beside the open conversation: the other is put away.
fn one_beside(s: &Session, c: &mut conversations::ConversationsUi, acts: &mut Vec<Action>) {
    let shared = s.talk_chats.open.as_deref().is_some_and(|o| c.shared.chat.as_deref() == Some(o) && s.talk_can_shared(o));
    let threads = threads::shown(s, c);
    c.beside = c.beside.next(shared, threads);
    match c.beside {
        Beside::Shared if threads => threads::close(s, c, acts),
        Beside::Threads => c.shared.chat = None,
        _ => {}
    }
}

/// An empty box for a conversation's password, with room for the longest, in letters of four bytes:
/// what is typed is never moved to a bigger one, which would leave a copy behind.
fn room_password() -> Secret {
    Secret::from(String::with_capacity(ROOM_PASSWORD * 4))
}

/// The entry `id` of conversation `chat`'s menu, picked from elsewhere than the menu.
fn pick(chat: &str, id: ChatActionId) -> Action {
    Action::ChatPick(Pick {
        service: ChatService::Talk,
        chat: chat.to_string(),
        message: None,
        place: String::new(),
        id,
        params: serde_json::json!({}),
    })
}

/// Talk's new messages, as the engine decides, shown as desktop notifications; what went wrong
/// with a room made or an invitation answered is said as a notice. Called every wake, with the
/// engine told first whether the window is looked at (`away`: nobody looks at the module).
pub(crate) fn announce(s: &mut Session, services: &mut dyn Services, ctx: &egui::Context, away: bool) {
    s.talk_focus(conversations::looked_at(ctx, away));
    let own = s.prefs.chat_notify(ChatService::Talk);
    for a in s.take_talk_announcements() {
        // A missed call has the new message sound while calls ring with one.
        let sound = own.sound || (a.kind == Announced::MissedCall && s.prefs.talk_rings());
        let a = if own.text { a } else { conversations::without_words(a) };
        let thread = a.thread.as_ref().map(|(root, _)| root.clone());
        let about = ChatSpot { service: ChatService::Talk, chat: a.chat.clone(), message: a.message.clone(), thread };
        services.notify_chat(&title_of(&a), &body_of(&a), &about, conversations::buttons(&about).as_ref(), sound);
    }
    if let Some(why) = s.take_talk_error() {
        s.notice(why_text(&why), true);
    }
    saved::handle(s, services);
    for due in s.talk_next_announcement().into_iter().chain(s.talk_next_expiry()) {
        ctx.request_repaint_after(conversations::repaint_in(due, s.clock.now));
    }
}

/// A notification's title: who sent it, "(guest)" after a guest's name, and where (a group's name);
/// "Talk" for the summary of a burst.
pub(crate) fn title_of(a: &TeamsAnnouncement) -> String {
    if a.chats > 1 || matches!(a.kind, Announced::Waiting { .. }) {
        return tl!("Talk").to_string();
    }
    let name = widgets::shorten(&a.sender, 60);
    // In a thread, where is the conversation and the thread.
    let place = a.thread.as_ref().map(|(_, title)| widgets::shorten(title, 60)).map(|title| match &a.chat_name {
        Some(chat) => tf!("{conversation} › {thread}", conversation = chat, thread = title),
        None => title,
    });
    let place = place.or_else(|| a.chat_name.clone());
    let who = if a.guest { tf!("{name} (guest)", name = name) } else { name };
    let who = who.trim();
    if who.is_empty() {
        return place.unwrap_or_else(|| tl!("Talk").to_string());
    }
    match (a.kind, &a.chat_name) {
        (Announced::MissedCall, _) => return tf!("Missed call from {name}", name = who),
        (Announced::Reply, _) => return tf!("{name} replied to your message", name = who),
        (Announced::Invitation, Some(chat)) => return tf!("{name} added you to {chat}", name = who, chat = chat),
        (Announced::Invitation, None) => return tf!("{name} added you to {chat}", name = who, chat = tl!("Talk")),
        _ => {}
    }
    match (&place, a.mentioned) {
        (Some(chat), true) => tf!("{sender} mentioned you in {chat}", sender = who, chat = chat),
        (None, true) => tf!("{sender} mentioned you", sender = who),
        (Some(chat), false) => tf!("{sender} in {chat}", sender = who, chat = chat),
        (None, false) => who.to_string(),
    }
}

/// A notification's text: the message's first line; for a missed call or an invitation, the
/// conversation; for the summary of waiting news, how many.
pub(crate) fn body_of(a: &TeamsAnnouncement) -> String {
    match a.kind {
        Announced::Waiting { count } => tf!("{count} mentions and missed calls in Talk", count = count),
        Announced::MissedCall | Announced::Invitation => a.chat_name.clone().unwrap_or_default(),
        _ => conversations::body_of(a),
    }
}

/// Why Talk stopped or a request failed, in the interface's language: the sentences the worker
/// and the engine say, and the status of a server's refusal; any other words are never drawn (they
/// could be a server's, or carry an address).
pub(crate) fn why_text(why: &str) -> String {
    let said = match why {
        quatrelle_engine::TALK_NO_CHAT => tl!("This Nextcloud server's Talk can't be used for conversations here: it needs a newer version of Talk"),
        SAMPLE_NO_SERVER => tl!("Not available: the sample mailbox has no server."),
        "Sign in to Nextcloud again" => tl!("Sign in to Nextcloud again"),
        "This Nextcloud server doesn't have Talk" | "Talk isn't installed on this Nextcloud server" => {
            tl!("Talk isn't installed on this Nextcloud server")
        }
        "Nextcloud can't be reached right now" => tl!("Nextcloud can't be reached right now"),
        quatrelle_engine::model::pim::talk::SEARCH_MISSING => tl!("Search isn't available on this server"),
        quatrelle_engine::model::pim::talk::SEARCH_NO_ANSWER => tl!("The server didn't answer the search"),
        "This conversation is no longer there" => tl!("This conversation is no longer there"),
        "This message is older than the page loaded" => tl!("This message is older than the page loaded"),
        "This message is longer than the server takes" => tl!("This message is longer than the server takes"),
        "The Nextcloud server is busy; try again in a moment" => tl!("The Nextcloud server is busy; try again in a moment"),
        "Talk answered with a conversation that can't be used" => tl!("Talk answered with a conversation that can't be used"),
        w if said_whole(w) => tl!(w),
        w if w.starts_with("Nextcloud refused this user name or password") => tl!(
            "Nextcloud refused this user name or password. If your account has two-step verification, use Sign in, or an app password from Nextcloud's security settings"
        ),
        w => {
            let code = w.strip_prefix("Nextcloud answered ").and_then(|r| r.split(':').next());
            return match code.filter(|c| c.len() == 3 && c.bytes().all(|b| b.is_ascii_digit())) {
                Some(code) => tf!("Nextcloud answered with an error ({status})", status = code),
                None => tl!("Talk stopped: try again later").to_string(),
            };
        }
    };
    said.to_string()
}

/// Whether `why` is one of the sentences the model has for what Talk refuses, said as it is.
fn said_whole(why: &str) -> bool {
    let known = [&POLL_SAID[..], &PARCEL_SAID, &LATER_SAID, &RULE_SAID, &ENTER_SAID, &THREAD_SAID];
    matches!(why, VOICE_KEPT | MEMBERS_HIDDEN) || (why != RULE_PASSWORD_REFUSED && known.iter().any(|l| l.contains(&why)))
}

/// Why a setting of a conversation wasn't changed: a password refused with the server's own words, which
/// the model made safe to show between quotes.
pub(crate) fn rule_text(why: &RuleError) -> String {
    match why {
        RuleError::PasswordRefused { words } if !words.is_empty() => tf!("The server refused this password: “{words}”", words = words),
        _ => tl!(why.said()).to_string(),
    }
}

/// The sentence that goes before a Talk link in a mail, in the interface's language (given to
/// the commands, which compose the body).
pub(crate) fn link_intro() -> &'static str {
    tl!("Let's continue this conversation on Talk:")
}
