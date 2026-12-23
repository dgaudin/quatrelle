// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a conversation offers, one list for Talk, Teams and Webex: [`Session::chat_actions`] gives the
//! entries of a conversation's menu in their order, the ribbon's Home tab and Shift+F10 read the
//! same list, and so do `talk.actions`, `teams.actions` and `webex.actions`. Each entry names the command it runs
//! (none for what only the screen does: a new conversation's box, copying a text) with its params,
//! its group (the menu draws a line between two groups, the ribbon makes one group of each), and
//! whether the conversation allows it now (`possible`).
//!
//! The list gives every entry the service can have; the menu shows only the possible ones, the
//! ribbon greys the others, so that each keeps its place. An entry the service never has is not
//! listed (Talk's description, never Teams'). Of two entries that undo each other (read and
//! unread, favourite or not, archived or not), the one the conversation's state calls for is
//! listed. An entry's `params` are run as they are, except for those that need a choice of the
//! user: the screen sets the level of Notifications, the filter of Filter, the name of Rename and
//! the text of Describe, given there as they are now.
//!
//! The filters of the list ([`ChatFilter`]) are shown by `talk_listed`, `teams_listed` and `webex_listed`, the
//! favourites first then by activity (the rows' own order). "All" leaves the archived out.
//!
//! What is hostile here: a room's rights and the server's capabilities are hints for showing an
//! entry, never a permission (the server's refusal decides); a link is made only from the
//! account's own server and a token that passes [`quatrelle_model::pim::talk::valid_token`], or,
//! for Teams, a link that passes the check of a Teams chat link.

use quatrelle_model::pim::teams::{ChatFilter, ChatRow};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::super::*;
use super::ChatService;

mod talk;
mod teams;
mod webex;

/// An entry of a conversation's or a message's menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChatActionId {
    MarkRead,
    MarkUnread,
    Favorite,
    Unfavorite,
    Notifications,
    Calls,
    Mute,
    Unmute,
    Archive,
    Unarchive,
    Rename,
    Describe,
    People,
    Settings,
    Scheduled,
    CopyLink,
    MailLink,
    SharedItems,
    Threads,
    JoinCall,
    Call,
    OpenInTeams,
    OpenInWebex,
    CallInWebex,
    Hide,
    Unhide,
    ClearHistory,
    Leave,
    DeleteConversation,
    NewChat,
    NewMeeting,
    Filter,
    Reply,
    ReplyPrivately,
    React,
    CopyText,
    CopyMessageLink,
    Forward,
    Pin,
    Unpin,
    Remind,
    Unremind,
    UnreadFrom,
    Edit,
    Delete,
    Undelete,
}

impl ChatActionId {
    pub const ALL: [ChatActionId; 46] = [
        ChatActionId::MarkRead,
        ChatActionId::MarkUnread,
        ChatActionId::Favorite,
        ChatActionId::Unfavorite,
        ChatActionId::Notifications,
        ChatActionId::Calls,
        ChatActionId::Mute,
        ChatActionId::Unmute,
        ChatActionId::Archive,
        ChatActionId::Unarchive,
        ChatActionId::Rename,
        ChatActionId::Describe,
        ChatActionId::People,
        ChatActionId::Settings,
        ChatActionId::Scheduled,
        ChatActionId::CopyLink,
        ChatActionId::MailLink,
        ChatActionId::SharedItems,
        ChatActionId::Threads,
        ChatActionId::JoinCall,
        ChatActionId::Call,
        ChatActionId::OpenInTeams,
        ChatActionId::OpenInWebex,
        ChatActionId::CallInWebex,
        ChatActionId::Hide,
        ChatActionId::Unhide,
        ChatActionId::ClearHistory,
        ChatActionId::Leave,
        ChatActionId::DeleteConversation,
        ChatActionId::NewChat,
        ChatActionId::NewMeeting,
        ChatActionId::Filter,
        ChatActionId::Reply,
        ChatActionId::ReplyPrivately,
        ChatActionId::React,
        ChatActionId::CopyText,
        ChatActionId::CopyMessageLink,
        ChatActionId::Forward,
        ChatActionId::Pin,
        ChatActionId::Unpin,
        ChatActionId::Remind,
        ChatActionId::Unremind,
        ChatActionId::UnreadFrom,
        ChatActionId::Edit,
        ChatActionId::Delete,
        ChatActionId::Undelete,
    ];

    /// The name it is written by (in `talk.actions`' answer, as serde writes it).
    pub fn code(self) -> &'static str {
        match self {
            ChatActionId::MarkRead => "markRead",
            ChatActionId::MarkUnread => "markUnread",
            ChatActionId::Favorite => "favorite",
            ChatActionId::Unfavorite => "unfavorite",
            ChatActionId::Notifications => "notifications",
            ChatActionId::Calls => "calls",
            ChatActionId::Mute => "mute",
            ChatActionId::Unmute => "unmute",
            ChatActionId::Archive => "archive",
            ChatActionId::Unarchive => "unarchive",
            ChatActionId::Rename => "rename",
            ChatActionId::Describe => "describe",
            ChatActionId::People => "people",
            ChatActionId::Settings => "settings",
            ChatActionId::Scheduled => "scheduled",
            ChatActionId::CopyLink => "copyLink",
            ChatActionId::MailLink => "mailLink",
            ChatActionId::SharedItems => "sharedItems",
            ChatActionId::Threads => "threads",
            ChatActionId::JoinCall => "joinCall",
            ChatActionId::Call => "call",
            ChatActionId::OpenInTeams => "openInTeams",
            ChatActionId::OpenInWebex => "openInWebex",
            ChatActionId::CallInWebex => "callInWebex",
            ChatActionId::Hide => "hide",
            ChatActionId::Unhide => "unhide",
            ChatActionId::ClearHistory => "clearHistory",
            ChatActionId::Leave => "leave",
            ChatActionId::DeleteConversation => "deleteConversation",
            ChatActionId::NewChat => "newChat",
            ChatActionId::NewMeeting => "newMeeting",
            ChatActionId::Filter => "filter",
            ChatActionId::Reply => "reply",
            ChatActionId::ReplyPrivately => "replyPrivately",
            ChatActionId::React => "react",
            ChatActionId::CopyText => "copyText",
            ChatActionId::CopyMessageLink => "copyMessageLink",
            ChatActionId::Forward => "forward",
            ChatActionId::Pin => "pin",
            ChatActionId::Unpin => "unpin",
            ChatActionId::Remind => "remind",
            ChatActionId::Unremind => "unremind",
            ChatActionId::UnreadFrom => "unreadFrom",
            ChatActionId::Edit => "edit",
            ChatActionId::Delete => "delete",
            ChatActionId::Undelete => "undelete",
        }
    }

    /// The English label (the screen translates it). An ellipsis says a question or a box comes
    /// before anything is done.
    pub fn label(self) -> &'static str {
        match self {
            ChatActionId::MarkRead => "Mark as read",
            ChatActionId::MarkUnread => "Mark as unread",
            ChatActionId::Favorite => "Add to Favorites",
            ChatActionId::Unfavorite => "Remove from Favorites",
            ChatActionId::Notifications => "Notifications",
            ChatActionId::Calls => "Calls",
            ChatActionId::Mute => "Mute",
            ChatActionId::Unmute => "Unmute",
            ChatActionId::Archive => "Archive",
            ChatActionId::Unarchive => "Unarchive",
            ChatActionId::Rename => "Rename…",
            ChatActionId::Describe => "Edit the description…",
            ChatActionId::People => "Manage people…",
            ChatActionId::Settings => "Conversation settings…",
            ChatActionId::Scheduled => "Scheduled messages",
            ChatActionId::CopyLink => "Copy the link",
            ChatActionId::MailLink => "Send the link by mail",
            ChatActionId::SharedItems => "Files and links",
            ChatActionId::Threads => "Threads",
            ChatActionId::JoinCall => "Join the call",
            ChatActionId::Call => "Call",
            ChatActionId::OpenInTeams => "Open in Teams",
            ChatActionId::OpenInWebex => "Open in Webex",
            ChatActionId::CallInWebex => "Call in Webex",
            ChatActionId::Hide => "Hide",
            ChatActionId::Unhide => "Show again",
            ChatActionId::ClearHistory => "Clear the history…",
            ChatActionId::Leave => "Leave the conversation…",
            ChatActionId::DeleteConversation => "Delete the conversation…",
            ChatActionId::NewChat => "New conversation",
            ChatActionId::NewMeeting => "New meeting",
            ChatActionId::Filter => "Filter",
            ChatActionId::Reply => "Reply",
            ChatActionId::ReplyPrivately => "Reply privately",
            ChatActionId::React => "React",
            ChatActionId::CopyText => "Copy the text",
            ChatActionId::CopyMessageLink => "Copy the message link",
            ChatActionId::Forward => "Forward…",
            ChatActionId::Pin => "Pin",
            ChatActionId::Unpin => "Unpin",
            ChatActionId::Remind => "Remind me",
            ChatActionId::Unremind => "Remove the reminder",
            ChatActionId::UnreadFrom => "Mark unread from here",
            ChatActionId::Edit => "Edit",
            ChatActionId::Delete => "Delete…",
            ChatActionId::Undelete => "Restore",
        }
    }
}

/// Where an entry stands among the others: the menu draws a line between two groups, the ribbon
/// makes one group of each (its Manage group takes Manage and Remove).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ActionGroup {
    /// A new conversation or meeting (the ribbon only).
    New,
    /// Read or unread.
    Read,
    /// Favourite, notifications, archive: what the service keeps.
    Organize,
    /// Rename, describe, its people and settings, hide.
    Manage,
    /// The link: copied, mailed, opened in Teams or in Webex; what was shared in it.
    Share,
    Call,
    /// What takes the conversation away or empties it, asked first.
    Remove,
    /// What only Quatrelle keeps, on this computer (Teams' and Webex's own settings).
    Local,
    /// A message's.
    Message,
    /// How the list is shown (the ribbon and the head of the list).
    View,
}

/// One entry of the menu.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ChatAction {
    pub id: ChatActionId,
    /// The command it runs, by id; none when only the screen acts.
    pub command: Option<&'static str>,
    /// Its params (see the module's notes for those the screen completes).
    pub params: Value,
    pub group: ActionGroup,
    /// The conversation allows it now (the menu shows only these; the ribbon greys the others).
    pub possible: bool,
    /// Only Quatrelle keeps it, on this computer: the service doesn't know of it.
    pub local: bool,
}

impl ChatAction {
    fn new(id: ChatActionId, command: Option<&'static str>, params: Value, group: ActionGroup, possible: bool) -> ChatAction {
        ChatAction { id, command, params, group, possible, local: false }
    }

    /// The same, one that only Quatrelle keeps, on this computer.
    fn kept_here(self) -> ChatAction {
        ChatAction { local: true, ..self }
    }
}

/// `params` with the conversation's id, when one is aimed at.
fn with_chat(chat: Option<&str>, mut params: Value) -> Value {
    if let (Some(c), Some(o)) = (chat, params.as_object_mut()) {
        o.insert("chat".into(), Value::String(c.to_string()));
    }
    params
}

/// Whether the list shows `row` under `filter`: "All" without the archived, "Unread" and
/// "Favorites" among those, "Archived" the archived alone, "Hidden" the hidden alone.
pub(super) fn shows(filter: ChatFilter, row: &ChatRow) -> bool {
    match filter {
        ChatFilter::All => !row.archived,
        ChatFilter::Unread => !row.archived && row.unread > 0,
        ChatFilter::Favorites => !row.archived && row.favorite,
        ChatFilter::Archived => row.archived,
        ChatFilter::Hidden => row.hidden,
    }
}

impl Session {
    /// What `chat` (a row id; none: no conversation aimed at) offers in `service`, in the order
    /// of its menu: every entry the service can have, each `possible` or not.
    pub fn chat_actions(&self, service: ChatService, chat: Option<&str>) -> Vec<ChatAction> {
        match service {
            ChatService::Talk => self.talk_actions(chat),
            ChatService::Teams => self.teams_actions(chat),
            ChatService::Webex => self.webex_actions(chat),
        }
    }

    /// What message `message` of the open conversation `chat` (a row id) offers in `service`, in
    /// the order of its menu (the bar over a message, its right-click menu), each `possible` or
    /// not: none for a conversation not open, a message the window doesn't show, a system line, a
    /// message that can't be shown or being deleted, and a message deleted (but one's own, in
    /// Teams: its restore).
    pub fn message_actions(&self, service: ChatService, chat: &str, message: &str) -> Vec<ChatAction> {
        match service {
            ChatService::Talk => self.talk_message_actions(chat, message),
            ChatService::Teams => self.teams_message_actions(chat, message),
            ChatService::Webex => self.webex_message_actions(chat, message),
        }
    }
}
