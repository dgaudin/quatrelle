// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the engine asks of the Webex worker, and what it answers: carried by
//! [`crate::Job::WebexChat`] and [`crate::Event::WebexChat`]. A space is named by its id everywhere, as
//! the rows of the list are: there is one Webex sign-in. Times are milliseconds since 1970, but where
//! seconds are said.

use serde::{Deserialize, Serialize};

use super::{DirectTo, Mark, MayWrite, NewText, WebexMe};
use crate::pim::talk::PreviewAnswer;
use crate::pim::teams::{ChatMessage, ChatRow, ChatSetting, FileOutcome, LocalChat, Member, News, NotCreated, Outgoing, Part, Person, Status};

/// A job for the Webex worker.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "webex", rename_all = "camelCase")]
pub enum Job {
    /// Start for `me`, signed in with the integration `client_id`, or go on: everything is said again,
    /// from the copy first. Every event says `run`, so that what a start before this one still says is
    /// told apart.
    Start { run: u64, client_id: String, me: WebexMe },
    /// Stop; `forget`: the copy kept for `me` is deleted, what waits to be sent with it.
    Stop { me: WebexMe, forget: bool },
    /// The space now open (none: the list only); `focused`: the window has the focus. Answered by
    /// [`Event::Messages`], from the copy then from Webex, and [`Event::Opened`].
    Open { chat: Option<String>, focused: bool },
    /// The rows of the list on screen, by their spaces' ids: the members of those that have none yet are
    /// read, which says who is from outside.
    Shown { chats: Vec<String> },
    /// The space's messages created before `before`; answered by [`Event::Messages`], from the copy then
    /// from Webex.
    Older { chat: String, before: i64 },
    /// How far the space is read, kept on this computer; answered by its row.
    Mark { chat: String, mark: Mark },
    /// A setting of the space kept on this computer: a favourite, its notifications, a mute (the
    /// others are refused); answered by its row and by [`Event::Kept`].
    Keep { chat: String, setting: ChatSetting },
    /// Send `text`, as an answer to `reply_to` and with `file` if given; `local` is its id until Webex
    /// gives it one. Kept until it went, or didn't: [`Event::Outbox`] tells where it stands.
    Send { chat: String, local: String, text: NewText, reply_to: Option<String>, file: Option<Part> },
    /// The words of the user's own message `message`, created at `created`, are now `text`. In the
    /// outbox, as a send.
    Edit { chat: String, local: String, message: String, created: i64, text: NewText },
    /// Delete the user's own message `message`, created at `created`. In the outbox, as a send.
    Delete { chat: String, local: String, message: String, created: i64 },
    /// Send again what wasn't sent, or wasn't known to be.
    Retry { local: String },
    /// Take out of the outbox what wasn't sent.
    Discard { local: String },
    /// Look `query` up in the organisation's directory; answered by [`Event::People`] with the same
    /// `ask`.
    People { ask: u64, query: String },
    /// Write `text` to `to`, whose one-to-one conversation is made with it when there is none. Asked
    /// once. Answered by [`Event::Started`] with the same `local`.
    StartDirect { local: String, to: DirectTo, text: NewText },
    /// Save the file `attachment` of message `message` to `to`, or, without it, to the folder of files
    /// handed to other applications; `unscanned`: though Webex couldn't check it, which the user was
    /// told. Answered by [`Event::File`].
    File { chat: String, message: String, attachment: String, to: Option<String>, unscanned: bool },
    /// The image `attachment` of message `message` of the open space ([`super::shows_picture`]), for the
    /// window to show: kept in memory alone. Answered by [`Event::Preview`].
    Preview { chat: String, message: String, attachment: String },
}

/// Whom the first message `local` is for, while no space has it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct First {
    pub local: String,
    /// Their name, when the copy has it, and their address, when it is known.
    pub name: String,
    pub address: String,
}

/// What the Webex worker reports.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "webex", rename_all = "camelCase")]
pub enum Event {
    /// Where the connection stands; `again`: when Webex is asked next, in seconds since 1970, when it
    /// is waited for.
    Status { status: Status, again: Option<i64> },
    /// Rows of the list, new or changed; `whole`: all of them (one that isn't there is gone). The row of
    /// a one-to-one conversation gives the other person's id ([`ChatRow::person`]) and, once their
    /// address is known, the link that opens it in the Webex application ([`ChatRow::link`], by
    /// [`super::app_link`]), from which the address is read back ([`super::app_address`]). `members` is 0
    /// until they are read: until then its name is that address, not the one they chose, when a message gave
    /// it, and [`ChatRow::unchecked`] says so whatever its name is.
    Chats { rows: Vec<ChatRow>, whole: bool },
    /// The settings kept on this computer, of every space that has some: once the copy is open, and
    /// after each change.
    Kept { chats: Vec<LocalChat> },
    /// A space the user is no longer in.
    Gone { chat: String },
    /// The open space's members, and whether the user can write there: when it is opened, and again when
    /// they change.
    Opened { chat: String, members: Vec<Member>, may_write: MayWrite },
    /// Messages of a space, oldest first: `fresh`, its newest (else older ones, [`Job::Older`]);
    /// `older`: there are older ones still. One said before is put in its place; what is gone from
    /// between them is told by [`Event::Changed`].
    Messages { chat: String, messages: Vec<ChatMessage>, fresh: bool, older: bool },
    /// Messages of a space as they are now, each one said before: edited, or deleted (they then say
    /// when, and nothing else).
    Changed { chat: String, messages: Vec<ChatMessage> },
    /// Everything going out, in every space, in order: once the copy is open, and after each change.
    /// `firsts`: for whom the first message of a conversation not made yet is (its [`Outgoing::chat`] is
    /// empty).
    Outbox { outgoing: Vec<Outgoing>, firsts: Vec<First> },
    /// New messages from others, for the engine to announce.
    News { news: Vec<News> },
    /// What [`Job::People`] found; `failed`: the directory couldn't be asked.
    People { ask: u64, people: Vec<Person>, failed: bool },
    /// The space the message `local` of [`Job::StartDirect`] went to, or why it didn't.
    Started { local: String, result: Result<String, NotCreated> },
    /// How [`Job::File`] ended.
    File { chat: String, message: String, attachment: String, outcome: FileOutcome },
    /// What [`Job::Preview`] came to: at most [`super::WEBEX_PICTURE_MAX`] bytes.
    Preview { chat: String, attachment: String, answer: PreviewAnswer },
}
