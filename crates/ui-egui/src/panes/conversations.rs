// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Conversations: Teams' chats, read in Quatrelle. Only the Teams worker talks to Graph and keeps
//! the copy; the engine holds bounded windows of it (`Session::teams`), and the window takes the
//! worker's events a few a frame ([`TeamsQueue`]) so a burst of them never holds a frame up; what
//! the engine announces of new messages goes to the desktop's notifications ([`announce`]).
//! The module is shown with Teams on and signed in (File › Options › Teams); its list
//! ([`list`]) is where the folders are in Mail, the open chat ([`chat`]) where the messages are,
//! with the box to write in at its foot (`writing.rs`: the people offered after "@", the edit of
//! one's own message, the files and pictures going with a message, which the window picks or
//! writes when the box asks: [`TeamsAct`]); a message the pointer is on offers
//! its bar (reactions, Copy, Edit, Delete and ⋯, which opens the menu of its right-click), a
//! deletion is asked first. A new conversation is
//! written in the open chat's place (`new_chat.rs`: people from the directory, picked in
//! `people_row.rs`, its first message in the same box). Pictures are decoded on a thread of their
//! own (`pictures.rs`).

use std::collections::{HashMap, HashSet};

use egui::{RichText, Ui};
use quatrelle_engine::Session;
use quatrelle_engine::model::pim::teams::{Picture, Status};
use serde_json::json;

use crate::Action;
use crate::rich_edit::Picker;
use crate::theme::Tokens;

mod chat;
mod events;
mod list;
pub(crate) mod menus;
pub(crate) mod new_chat;
pub(crate) mod people_row;
mod pictures;
mod view;
pub(crate) mod writing;

pub use menus::Pick;
#[cfg(test)]
pub(crate) use menus::entries as menu_entries;
#[cfg(test)]
pub(crate) use menus::local_texts;
pub(crate) use menus::{
    PrivateDraft, begin_private_chat, chat_menu, draw_asks, each_frame as prepared_each_frame, icon_of, notifications_items, pick_of, picked,
    row_menu, shown,
};
pub(crate) use menus::{STAR, filter_label, first_local_note, label_of, local_notifications_items, mark};
pub(crate) use view::ChatView;

pub(crate) use chat::{Pane, Reader, chat, show as show_chat, tag as chat_tag};
#[cfg(test)]
pub(crate) use events::title_of;
pub(crate) use events::{TEAMS_EVENTS_A_FRAME, TeamsQueue, announce};
pub(crate) use events::{body_of, looked_at, repaint_in};
pub(crate) use list::{list, list_not_drawn, picture_of, presence_color, tag};
#[cfg(test)]
pub(crate) use new_chat::{NEW, NEW_TALK};
pub(crate) use new_chat::{NewChat, NewTalk, open_talk as open_new_talk};
pub(crate) use new_chat::{each_frame as new_chat_each_frame, escape as escape_new_chat, leave as leave_new_chat, open as open_new_chat};
#[cfg(test)]
pub(crate) use pictures::{Decoder, IMAGES_BYTES, MAX_PIXELS, Shown, THUMB_SIDE, TeamsPictures, pixels};
pub use writing::SoundAct;
pub(crate) use writing::SoundUi;
pub(crate) use writing::{ChatDraft, add_files, add_picture, draft, refused};
#[cfg(test)]
pub(crate) use writing::{paste_into, pasted_dir};

/// What a conversation's box asks of the window, which has the system's file dialog and writes
/// files (`app/actions/teams.rs`): files to go with `chat`'s message, or a screenshot pasted in it
/// (`png`, the picture egui handed over, encoded).
#[derive(Clone, Debug)]
pub enum TeamsAct {
    Attach {
        chat: String,
    },
    Paste {
        chat: String,
        png: Vec<u8>,
    },
    /// A file shared in a Talk conversation, to be saved where the user says: the system's Save
    /// dialog, then `talk.download`.
    SaveShared {
        message: String,
        attachment: String,
        name: String,
    },
}

/// What Conversations keeps between frames.
#[derive(Clone, Debug, Default)]
pub struct ConversationsUi {
    /// The search box's text.
    pub query: String,
    /// The search box is to get the keyboard.
    pub focus_search: bool,
    /// The one-to-one users last told to the engine as shown (`teams.visible`), sorted.
    pub seen_users: Vec<String>,
    /// When the search typed is to go (the box's clock, in seconds): a moment after the last key.
    pub search_due: Option<f64>,
    /// The users whose photo was asked for (each once).
    pub photos_asked: HashSet<String>,
    /// The account `seen_users` and `photos_asked` were for.
    pub asked_for: String,
    /// The conversation opened from the keyboard is to be scrolled into view.
    pub scroll_to_open: bool,
    /// Where the list was scrolled to and how tall it was, at the last frame.
    pub view: (f32, f32),
    /// The list was drawn this frame (else the people it showed aren't shown any more).
    pub list_drawn: bool,
    /// The chat the following are for: its messages whose pictures were asked for (each once),
    /// and the page before last asked for (by its first message's time).
    pub hosted_for: Option<String>,
    pub hosted_asked: HashSet<String>,
    pub older_asked: Option<i64>,
    /// The chat's scroll at the last frame: (chat, its first message, how tall, where scrolled).
    pub chat_view: Option<(String, String, f32, f32)>,
    /// Where the chat is to be scrolled to (older messages came in above).
    pub chat_scroll_to: Option<f32>,
    /// The opening at a message (a search's hit, numbered by the engine) the chat was scrolled to,
    /// and when (the window's clock, in seconds): each opening scrolled to once, then its message
    /// tinted a moment.
    pub went_to: Option<(u64, f64)>,
    /// The picture shown big.
    pub viewing: Option<Picture>,
    /// The open chat's messages' heights, so only those in view are laid out (`chat/heights.rs`).
    pub(crate) heights: chat::Heights,
    /// What each chat's box holds, by chat id (at most 20 chats, in memory), and how many times
    /// a box was drawn (the one drawn longest ago goes first).
    pub(crate) drafts: HashMap<String, ChatDraft>,
    pub(crate) drafted: u64,
    /// The open chat's message to edit in the box (its id), asked for from the message itself:
    /// loaded at the next frame when it can be edited here.
    pub edit_asked: Option<String>,
    /// The message whose bar is shown (its id) and where the bar was at the last frame: the bar
    /// stays while the pointer goes from the message onto it.
    pub hovered: Option<(String, egui::Rect)>,
    /// The user's own message asked to be deleted (its id): the question is asked over the window.
    pub deleting: Option<String>,
    /// The message the user answers (Talk): its chat and its id; the quote over the box, sent as
    /// `replyTo` and forgotten.
    pub replying: Option<(String, String)>,
    /// The message of the window a quote was clicked for, scrolled to (Talk), and the going-to it
    /// numbers: the target last told and how many were (`chat/quote.rs`).
    pub quote_target: Option<String>,
    pub opening: u64,
    pub opening_for: Option<String>,
    /// The message another emoji is chosen for (Talk's "More reactions"), and the picker's state.
    pub(crate) reacting: Option<(String, Picker)>,
    /// The message whose "who reacted" was last asked for (Talk): asked once each.
    pub reactors_asked: Option<String>,
    /// The new conversation written in the open chat's place (`new_chat.rs`), while there is one;
    /// and the one set aside for a chat opened meanwhile, which New conversation brings back.
    pub(crate) new_chat: Option<NewChat>,
    pub(crate) new_chat_aside: Option<NewChat>,
    /// The same for Talk, apart: neither the people nor the texts of the two mix.
    pub(crate) new_talk: Option<NewTalk>,
    pub(crate) new_talk_aside: Option<NewTalk>,
    /// The question a conversation's menu asks before it acts (`menus/asks.rs`), and the text
    /// that menu copied, put on the clipboard at the next frame.
    pub(crate) asking: Option<menus::Ask>,
    pub(crate) to_copy: Option<String>,
    /// Shift+F10 was pressed: the open conversation's menu opens at its row.
    pub menu_on_open: bool,
    /// The message whose ⋯ menu is open (its id) and the menu's id: the bar stays while it is.
    pub(crate) more_open: Option<(String, egui::Id)>,
    /// A private reply being written in the open room's box, and the user dropped it: the engine
    /// is told at the next frame.
    pub private_draft: Option<PrivateDraft>,
    pub private_cancel: bool,
    /// The computer's sound as looked at this frame: what is recorded, what is played.
    pub(crate) sound: SoundUi,
}

impl ConversationsUi {
    /// What was for the chat that was open: its quote, its going-to, its emoji picker.
    pub(crate) fn forget_gestures(&mut self) {
        self.replying = None;
        self.quote_target = None;
        self.opening_for = None;
        self.reacting = None;
        self.reactors_asked = None;
    }
}

/// Whether Esc is Conversations' own: the delete question's (a no), a new conversation's (a popup
/// over it closes, the people listed go, else it closes: `app/keys.rs`), or the box's (it closes
/// the offer, or lets the edit go). The window's own Esc (emptying the search) waits then.
pub(crate) fn takes_escape(ctx: &egui::Context, c: &ConversationsUi, open: Option<&str>) -> bool {
    c.deleting.is_some() || c.asking.is_some() || c.reacting.is_some() || c.new_chat.is_some() || writing::takes_escape(ctx, c, open)
}

/// What a row's picture is: a person's (their photo once it came, else their initials), a
/// group's icon, a meeting's, or a chat's initials.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RowPicture {
    Person { user: String, initials: String },
    Initials(String),
    Group,
    Meeting,
}

/// Whether the sign-in is to be tried again from where the copy stands: it no longer holds, a
/// permission is missing, or the last try failed (cancelled in the browser, say).
pub(crate) fn sign_in_again(status: &Status) -> bool {
    matches!(status, Status::SignInAgain | Status::PermissionMissing { .. } | Status::Failed { .. })
}

/// Signing in, Microsoft's page known (the engine keeps it only while signing in): the browser's
/// window may be behind another or closed, so it can be opened again, or its address copied to
/// paste in a browser by hand. Drawn on the Options card and above the list; nothing otherwise.
pub(crate) fn sign_in_waiting(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let Some(page) = s.teams.sign_in_page.as_deref().filter(|_| s.teams.status == Status::SigningIn) else { return };
    ui.add(egui::Label::new(RichText::new(tl!("A Microsoft sign-in window has opened")).color(t.dim).size(12.5)).wrap());
    ui.horizontal_wrapped(|ui| {
        if ui.button(tl!("Reopen the page")).clicked() {
            acts.push(Action::Run("teams.reopenSignIn", json!({})));
        }
        if ui.button(tl!("Copy the address")).clicked() {
            ui.ctx().copy_text(page.to_string());
        }
    });
    ui.add_space(4.0);
}

/// Why Teams stopped, as it's drawn: the worker's sentence in the interface's language, with the
/// code it may end with (" (AADSTS50058)", " (HTTP 400)") kept as it is. Any other words are
/// never drawn (they could be Microsoft's, an address in them): "Teams stopped: sign in again"
/// instead.
pub(crate) fn why_stopped(why: &str) -> String {
    let code = |tail: &str| {
        let Some(inner) = tail.strip_prefix(" (").and_then(|t| t.strip_suffix(')')) else { return false };
        let digits = |d: &str, most: usize| !d.is_empty() && d.len() <= most && d.bytes().all(|b| b.is_ascii_digit());
        inner.strip_prefix("AADSTS").is_some_and(|d| digits(d, 10)) || inner.strip_prefix("HTTP ").is_some_and(|d| d.len() == 3 && digits(d, 3))
    };
    let (sentence, suffix) = match why.rfind(" (").and_then(|i| Some((why.get(..i)?, why.get(i..)?))) {
        Some((sentence, tail)) if code(tail) => (sentence, tail),
        _ => (why, ""),
    };
    let said = match sentence {
        "Teams couldn't tell which organisation this account belongs to" => tl!("Teams couldn't tell which organisation this account belongs to"),
        "Teams didn't say who signed in" => tl!("Teams didn't say who signed in"),
        "Microsoft gave no lasting sign-in; try again" => tl!("Microsoft gave no lasting sign-in; try again"),
        "The local copy of the conversations couldn't be opened" => tl!("The local copy of the conversations couldn't be opened"),
        "The application or directory ID in the Options can't be one" => tl!("The application or directory ID in the Options can't be one"),
        "The sign-in stopped unexpectedly; try again" => tl!("The sign-in stopped unexpectedly; try again"),
        "Teams didn't give this account's chats (403): sign in with the account you use Teams with" => {
            tl!("Teams didn't give this account's chats (403): sign in with the account you use Teams with")
        }
        _ => return tl!("Teams stopped: sign in again").to_string(),
    };
    format!("{said}{suffix}")
}
