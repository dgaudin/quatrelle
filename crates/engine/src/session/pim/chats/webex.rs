// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Webex's spaces and messages, as the engine keeps them, beside Teams' (`teams.rs`) and Talk's
//! (`talk.rs`): the rows of the list, the open space's last messages, what is going out, and what is
//! announced of new messages (the announcer of `announce.rs`, an instance of its own). Only the Webex
//! worker (`net`, one thread) asks Webex and holds the copy; the engine sends it jobs and applies what it
//! reports, in ignoring what belongs to a start before the last ([`Session::webex_apply`]).
//!
//! * `running.rs`: whether the chat runs: its switch, its permissions, the worker started and ended.
//! * `apply.rs`: what the worker reports.
//! * `reading.rs`: the list, the space opened, how far it is read.
//! * `announcing.rs`: the desktop's notifications.
//! * `keeping.rs`: a space's settings, which Webex doesn't know of: kept on this computer.
//! * `writing.rs`, `starting.rs`, `files.rs`: what is written, a new conversation, the files. `pictures.rs`: the images shown.
//! * `asked.rs`: what a command an agent asks for would do.
//!
//! What is hostile here: everything an event carries came from Webex, or from a member of a space (the
//! worker checked it, the engine still bounds it): rows, members and messages by count, names and texts
//! on one line and cut before they're announced or said.

use std::collections::VecDeque;

use quatrelle_model::pim::teams::{ChatFilter, ChatMessage, ChatRow, Outgoing, Status};
use quatrelle_model::pim::webex::{self, First, MayWrite, WebexMe};

use super::super::*;
use super::ChatMembers;
use super::announce::{Announcer, TeamsAnnouncement};

mod announcing;
mod apply;
mod asked;
mod files;
mod keeping;
mod pictures;
mod reading;
mod running;
mod starting;
mod writing;

pub(crate) use files::WantedFile;
pub use starting::{WEBEX_NEEDS_NETWORK, WebexFound, WebexStarting};
pub use writing::{NewSend, WEBEX_MAY_BE_THERE, WEBEX_MODERATORS, WEBEX_TEN_EDITS, WEBEX_TOO_LONG};

/// Webex's chat in the engine: bounded windows over the worker's copy.
#[derive(Default)]
pub struct WebexChats {
    /// Where the connection stands. [`Status::UpToDate`] with [`WebexChats::again`]: Webex asks to wait.
    pub status: Status,
    /// When Webex is asked next, in Unix seconds, while that is waited for.
    pub again: Option<i64>,
    /// The rows of the list, favourites first, then the most recently active first. The list shows those
    /// of the `filter` ([`Session::webex_listed`]).
    pub rows: Vec<ChatRow>,
    /// Which spaces the list shows (`webex.filter`).
    pub filter: ChatFilter,
    /// The open space (its id, which is its row's).
    pub open: Option<String>,
    /// Its messages, in the order they were made, at most [`quatrelle_model::pim::teams::WINDOW_MAX`].
    pub window: VecDeque<ChatMessage>,
    /// The newest end was dropped: messages newer than the window's last aren't taken.
    pub newer_left_out: bool,
    /// There are messages before the window's first.
    pub more_before: bool,
    /// Its members; empty until they are read.
    pub members: ChatMembers,
    /// Whether the user can write there.
    pub may_write: MayWrite,
    /// The open space's messages going out, and the changes to those there.
    pub outgoing: Vec<Outgoing>,
    /// How many messages wait to go out, in every space.
    pub unsent: u32,
    /// What goes out and no row of the list leads to: the first message of a conversation not made yet
    /// ([`WebexChats::first`]), and what was written in a space that is gone.
    pub adrift: Vec<Outgoing>,
    /// The open space, once the user marked it unread: being on screen doesn't mark it read again until
    /// it is opened again.
    pub unread_kept: Option<String>,
    /// The people the directory found for the query last asked (`webex.people`).
    pub found: Option<WebexFound>,
    /// The first message of a new conversation going (`webex.startWith`), or why it didn't.
    pub starting: Option<WebexStarting>,
    /// The start whose events are obeyed; 0: none.
    run: u64,
    /// The first of those made for the same person since it last stopped: what one of them still answers
    /// is taken.
    first_run: u64,
    /// What the worker was started with: the integration, and whose copy it keeps.
    running: Option<(String, WebexMe)>,
    /// The window is in the background, as it last said.
    background: bool,
    /// Whether the open space's last messages are on screen, as it last said.
    pub(super) end: super::common::EndShown,
    announcer: Announcer,
    // What each part keeps for itself.
    reading: reading::Reading,
    keeping: keeping::Keeping,
    writing: writing::Writing,
    starts: starting::Starts,
    files: files::Files,
    /// The images shared in the open space.
    previews: super::previews::Previews,
}

impl WebexChats {
    /// A row, by its space's id.
    pub fn row(&self, id: &str) -> Option<&ChatRow> {
        self.rows.iter().find(|r| r.id == id)
    }

    /// For whom `local`, the first message of a conversation not made yet, is.
    pub fn first(&self, local: &str) -> Option<&First> {
        self.reading.firsts.iter().find(|f| f.local == local)
    }

    /// A message of the open space's window.
    pub fn message(&self, id: &str) -> Option<&ChatMessage> {
        self.window.iter().find(|m| m.id == id)
    }
}

#[cfg(test)]
pub(crate) mod tests;
