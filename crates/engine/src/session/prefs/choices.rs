// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The settings' choices among a few: what Ctrl+Enter does, the To-Do bar's parts, where the
//! reading pane is, when pictures load, when a sender's address shows, how the list and the
//! notes are laid out, when a message read in the pane is marked read.

use quatrelle_model::pim::teams::{Lobby, MeetingAccess, Presenters};

use super::*;

/// What Ctrl+Enter does in a message being written: it sent at once, and a slip of the keys
/// sent a message unfinished. It asks first, as Outlook does the first time, until the answer is
/// kept ("Don't ask again", or File › Options › Mail); Alt+S and Send are as ever.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CtrlEnter {
    #[default]
    Ask,
    Send,
    Nothing,
}

/// What the To-Do bar beside the mail holds: the calendar, People and Tasks, each on or off
/// (`View › To-Do Bar`). `{"on": true}` from before it had parts reads as the calendar alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TodoBar {
    pub calendar: bool,
    pub people: bool,
    pub tasks: bool,
}

impl Default for TodoBar {
    fn default() -> Self {
        TodoBar { calendar: true, people: false, tasks: false }
    }
}

impl TodoBar {
    /// Any part shown.
    pub fn any(&self) -> bool {
        self.calendar || self.people || self.tasks
    }
}

impl<'de> Deserialize<'de> for TodoBar {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            /// `true`: the calendar, as the bar was before it had parts; `false`: off.
            On(bool),
            Parts {
                #[serde(default)]
                calendar: bool,
                #[serde(default)]
                people: bool,
                #[serde(default)]
                tasks: bool,
            },
        }
        Ok(match Raw::deserialize(d)? {
            Raw::On(on) => TodoBar { calendar: on, people: false, tasks: false },
            Raw::Parts { calendar, people, tasks } => TodoBar { calendar, people, tasks },
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReadingPane {
    #[default]
    Right,
    Bottom,
    Off,
}

/// When a message's pictures from the web load without being asked for. Whatever it says, mail
/// in Junk Email waits to be asked, tracking pictures never load and encrypted mail never reaches
/// the web.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PictureLoading {
    /// Only when asked: for the message, or for everything from its sender.
    Ask,
    /// Also from the people known: saved in Contacts or written to, and the safe senders. A
    /// stranger doesn't learn that the message was opened.
    #[default]
    Known,
    /// Always, as Outlook can.
    Always,
}

impl PictureLoading {
    pub const ALL: [PictureLoading; 3] = [PictureLoading::Ask, PictureLoading::Known, PictureLoading::Always];

    pub fn code(self) -> &'static str {
        match self {
            PictureLoading::Ask => "ask",
            PictureLoading::Known => "known",
            PictureLoading::Always => "always",
        }
    }

    pub fn from_code(s: &str) -> Option<PictureLoading> {
        PictureLoading::ALL.into_iter().find(|p| p.code() == s)
    }
}

/// When the message list shows a sender's address after their name (issue #29).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SenderAddresses {
    /// Names only, as Outlook.
    #[default]
    Never,
    /// For senders the user doesn't know (not a contact, never written to, not in the
    /// directory's answers): where an unknown address hides behind a familiar name.
    Strangers,
    Always,
}

impl SenderAddresses {
    pub const ALL: [SenderAddresses; 3] = [SenderAddresses::Never, SenderAddresses::Strangers, SenderAddresses::Always];

    pub fn code(self) -> &'static str {
        match self {
            SenderAddresses::Never => "never",
            SenderAddresses::Strangers => "strangers",
            SenderAddresses::Always => "always",
        }
    }

    pub fn from_code(code: &str) -> Option<SenderAddresses> {
        let code = code.trim();
        SenderAddresses::ALL.into_iter().find(|a| a.code().eq_ignore_ascii_case(code))
    }
}

/// How the message list lays out its messages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ListLayout {
    /// A table when the reading pane is at the bottom or off (the list is wide then), else
    /// cards, as Outlook switches.
    #[default]
    Auto,
    /// Each message on lines of its own: the sender, the subject, a preview.
    Cards,
    /// One line per message, in columns that sort the list when their heading is clicked.
    Table,
}

/// How notes are listed (Outlook's Arrange by for notes).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NotesOrder {
    /// The last changed first.
    #[default]
    Modified,
    /// A to Z by their first line.
    Title,
    /// By colour, then A to Z.
    Color,
}

/// When a message shown in the reading pane is marked read (with `Prefs::mark_read_on_open`),
/// as Outlook's Reading Pane options have it. Opened in its own window, it always is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReadInPane {
    /// When it's shown (after `Prefs::read_after_secs`).
    #[default]
    Shown,
    /// When another message is chosen (or the folder left).
    Left,
}

/// Who comes in to a new Teams meeting and who presents, read back: what isn't one of the choices is none
/// made, so that a file a hand or a later version wrote never opens a meeting to everyone.
pub(super) fn checked_access<'de, D: serde::Deserializer<'de>>(d: D) -> Result<MeetingAccess, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    let word = |k: &str| v.get(k).and_then(serde_json::Value::as_str);
    Ok(MeetingAccess { lobby: word("lobby").and_then(Lobby::of_id), presenters: word("presenters").and_then(Presenters::of_id) })
}
