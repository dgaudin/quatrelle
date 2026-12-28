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
//! own (`pictures.rs`). What the messages and the box keep between frames of the conversation they
//! are drawn for is one [`Reading`] (`reading.rs`): with another put in its place, they are drawn
//! again beside it in the same frame.

use std::collections::{HashMap, HashSet};

use egui::{RichText, Ui};
use quatrelle_engine::model::pim::teams::{Picture, Status};
use quatrelle_engine::{ChatService, Session};
use serde_json::json;

use crate::Action;
use crate::theme::Tokens;

mod chat;
mod events;
mod list;
pub(crate) mod menus;
pub(crate) mod new_chat;
pub(crate) mod people_row;
mod pictures;
mod read_marks;
mod reading;
mod stranger;
mod threads;
mod view;
pub(crate) mod writing;

pub use menus::Pick;
#[cfg(test)]
pub(crate) use menus::entries as menu_entries;
#[cfg(test)]
pub(crate) use menus::local_texts;
pub(crate) use menus::{STAR, filter_label, first_local_note, label_of, local_notifications_items, mark};
pub(crate) use menus::{
    begin_private_chat, bell, chat_menu, draw_asks, each_frame as prepared_each_frame, icon_of, notifications_items, pick_of, picked, row_menu,
};
pub(crate) use threads::draft_key as thread_draft;
pub(crate) use threads::{
    ROW as THREAD_ROW, begin as begin_thread, dot as thread_dot, list as thread_list, pane as thread_pane, place as thread_place, row as thread_row,
    widths as thread_widths,
};
#[cfg(test)]
pub(crate) use view::ThreadView;
pub(crate) use view::{ChatView, Service};

pub(crate) use chat::where_it_stands;
pub(crate) use chat::{Pane, Reader, chat, more_button, poll_voters, show as show_chat, tag as chat_tag};
pub(crate) use chat::{shared_cards, shared_name, shared_note, shared_thumbnail, shared_ways, shared_words};
pub(crate) use events::{TEAMS_EVENTS_A_FRAME, TeamsQueue, announce};
pub(crate) use events::{body_of, buttons, looked_at, repaint_in, say_end_shown, without_words};
#[cfg(test)]
pub(crate) use events::{buttons_of, title_of};
pub(crate) use list::{list, list_not_drawn, name_of as name_of_row, picture_of, presence_color, rows_pane, tag};
pub(crate) use new_chat::{NEW, NEW_TALK, NEW_WEBEX};
pub(crate) use new_chat::{NewChat, NewTalk, NewWebex, open_talk as open_new_talk, open_webex as open_new_webex};
pub(crate) use new_chat::{each_frame as new_chat_each_frame, escape as escape_new_chat, leave as leave_new_chat, open as open_new_chat};
pub(crate) use pictures::TeamsPictures;
#[cfg(test)]
pub(crate) use pictures::{Decoder, IMAGES_BYTES, MAX_PIXELS, Shown, THUMB_SIDE, pixels};
pub use reading::{Reading, Scrolled};
pub(crate) use stranger::careful;
pub use writing::SoundAct;
pub(crate) use writing::{
    ChatDraft, add_files, add_picture, draft, files_stay, from_threads_left, give_back, keyboard_to, pasted, refused, unshared,
};
pub(crate) use writing::{Sendings, SoundUi};
#[cfg(test)]
pub(crate) use writing::{paste_into, pasted_dir};

/// What a conversation's box asks of the window, which has the system's file dialog and writes
/// files (`app/actions/teams.rs`): files to go with `chat`'s message, dropped, or a screenshot pasted
/// in it (`png`, the picture egui handed over, encoded). `chat` is the key of the box's draft
/// ([`Reading::key`]): the conversation's id, for the box at its own place.
#[derive(Clone, Debug)]
pub enum TeamsAct {
    Attach {
        chat: String,
    },
    Paste {
        chat: String,
        png: Vec<u8>,
    },
    /// Files dropped on the conversation, or copied in the system's files and pasted in its box, to
    /// go with the message as those picked do.
    Files {
        chat: String,
        paths: Vec<std::path::PathBuf>,
    },
    /// Ctrl+V in the box: the files the clipboard holds go with the message; without any, the text
    /// pasted goes in.
    Clipboard {
        chat: String,
    },
    /// A file shared in a conversation of Talk's or of Webex's (`service`), to be saved where the user
    /// says: the system's Save dialog, then the service's download. `unscanned`: though it couldn't be
    /// checked, which its card said (Webex).
    SaveShared {
        service: ChatService,
        message: String,
        attachment: String,
        name: String,
        unscanned: bool,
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
    /// The list was drawn this frame (else the people it showed aren't shown any more); and Webex's rows.
    pub list_drawn: bool,
    pub rows_drawn: bool,
    /// What the conversation being drawn keeps of its own (its scroll, what is being done with its
    /// messages): the open one's.
    pub reading: Reading,
    /// The picture shown big, over the window: one, wherever it was clicked.
    pub viewing: Option<Picture>,
    /// What each chat's box holds, by chat id (at most 20 chats, in memory), and how many times
    /// a box was drawn (the one drawn longest ago goes first).
    pub(crate) drafts: HashMap<String, ChatDraft>,
    pub(crate) drafted: u64,
    /// The new conversation written in the open chat's place (`new_chat.rs`), while there is one;
    /// and the one set aside for a chat opened meanwhile, which New conversation brings back.
    pub(crate) new_chat: Option<NewChat>,
    pub(crate) new_chat_aside: Option<NewChat>,
    /// The same for Talk, apart: neither the people nor the texts of the two mix.
    pub(crate) new_talk: Option<NewTalk>,
    pub(crate) new_talk_aside: Option<NewTalk>,
    /// And for Webex.
    pub(crate) new_webex: Option<NewWebex>,
    pub(crate) new_webex_aside: Option<NewWebex>,
    /// The conversation of Webex's just made, shown once the list has it.
    pub(crate) webex_made: Option<String>,
    /// Whose Webex the drafts are of (the id of who was signed in last).
    pub(crate) webex_of: String,
    /// The question a conversation's menu asks before it acts (`menus/asks.rs`), and the text
    /// that menu copied, put on the clipboard at the next frame.
    pub(crate) asking: Option<menus::Ask>,
    pub(crate) to_copy: Option<String>,
    /// Shift+F10 was pressed: the open conversation's menu opens at its row.
    pub menu_on_open: bool,
    /// The computer's sound as looked at this frame: what is recorded, what is played.
    pub(crate) sound: SoundUi,
    /// How what is written in each conversation goes, chosen once for it (Talk's: without notifying).
    pub(crate) sendings: Sendings,
    /// The column of what was shared in the open Talk conversation.
    pub(crate) shared: crate::panes::talk::shared::SharedUi,
    /// The threads beside the open conversation; and which column was there at the last frame, one of
    /// the two at a time.
    pub(crate) threads: threads::ThreadsUi,
    pub(crate) beside: crate::panes::talk::Beside,
    /// How the column of the threads was last drawn, and where the keyboard goes in it.
    pub(crate) column: crate::panes::talk::threads::ColumnUi,
}

/// Whether Esc is Conversations' own: the delete question's (a no), a new conversation's (a popup
/// over it closes, the people listed go, else it closes: `app/keys.rs`), or the box's (it closes
/// the offer, or lets the edit go). The window's own Esc (emptying the search) waits then.
pub(crate) fn takes_escape(ctx: &egui::Context, c: &ConversationsUi, open: Option<&str>) -> bool {
    let asked = |r: &Reading| r.deleting.is_some() || r.reacting.is_some();
    asked(&c.reading) || asked(&c.threads.reading) || c.asking.is_some() || c.new_chat.is_some() || writing::takes_escape(ctx, c, open)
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
