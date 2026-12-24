// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the engine asks of the Teams worker, and what it answers: carried by
//! [`crate::Job::Teams`] and [`crate::Event::Teams`].

use serde::{Deserialize, Serialize};

use super::{
    ChatMessage, ChatRow, ChatSetting, FileOutcome, LocalChat, MeetingAccess, MeetingRef, Member, News, NotCreated, Op, Outcome, Outgoing, Person,
    Picture, PinnedMessage, Presence, Removal, Status, TeamsMeeting, TeamsMeetingError, TeamsMeetingFields, TeamsSettings,
};

/// A job for the Teams worker.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "teams", rename_all = "camelCase")]
pub enum Job {
    /// Start (or go on) with these settings: signed in, the copy opened and kept up to date.
    Start { settings: TeamsSettings },
    /// Sign in through the browser with the application `client_id`, to organisation `tenant`;
    /// `meetings`: asking for the permission to make Teams meetings too.
    SignIn {
        client_id: String,
        tenant: String,
        #[serde(default)]
        meetings: bool,
        /// Ask for the permission to leave group chats ([`super::LEAVE_SCOPE`]) too.
        #[serde(default)]
        leave: bool,
    },
    /// Forget the sign-in; `delete_copy`: delete the local copy too.
    SignOut { delete_copy: bool },
    /// Stop: Teams was switched off.
    Stop,
    /// The chat now open (none: the list only), read more often.
    Open { chat: Option<String> },
    /// The chat's messages created before `before` (milliseconds since 1970).
    Page { chat: String, before: i64 },
    /// The users now shown, whose presence is wanted.
    Visible { users: Vec<String> },
    /// Look `query` up in the chats' names and the copy's messages.
    Search { query: String },
    /// Read a picture; answered by [`Event::Picture`]. One from elsewhere ([`Picture::Outside`]) says the chat it
    /// is asked for in, `chat`: nothing is fetched for a stranger's.
    Picture {
        picture: Picture,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        chat: Option<String>,
    },
    /// Delete the copy [`Event::SetAside`] said was set aside at `path` (the user's choice); a
    /// path that isn't one the worker sets a copy aside under is refused.
    DeleteSetAside { path: String },
    /// An operation for the outbox: a send, kept until Teams has it ([`Event::Outbox`] tells
    /// where it stands), or a chat to mark read.
    Op { op: Op },
    /// Send again the message `seq` that wasn't sent; nothing for one in any other state.
    Retry { seq: u64 },
    /// Delete the message `seq` from the outbox; refused while it's being sent.
    Discard { seq: u64 },
    /// Delete from the outbox the message it said "Not sent" without its number though it keeps
    /// it (one read back with files not shared yet, to be attached again), by its `local` id;
    /// nothing for any other.
    DiscardUnnumbered { local: String },
    /// Open `chat` at its message `message` (a search's hit): answered by that message's page
    /// and those after it, then [`Event::Placed`].
    Find { chat: String, message: String },
    /// Save the file `attachment` of the message `message` (created at `created`) of `chat`;
    /// answered by [`Event::File`].
    File { chat: String, message: String, created: i64, attachment: String },
    /// Look `query` up in the directory, among the people of other organisations the copy has, and as an
    /// address typed; answered by [`Event::People`].
    Directory { query: String },
    /// Create the conversation `local` with `people` (and `topic` for a group); answered by
    /// [`Event::Created`] or [`Event::NotCreated`]. Someone outside the organisation gets a request to
    /// talk even if nothing is ever said: only what the user sends asks this, once, never on its own.
    Create { local: String, people: Vec<Person>, topic: Option<String> },
    /// Make a Teams meeting of `fields` for the appointment's window that asked (`ask`); answered
    /// by [`Event::MeetingCreated`].
    MeetingCreate { ask: u64, fields: TeamsMeetingFields },
    /// Change the meeting `id` from `before` (what was sent last) to `after`, sending only what
    /// changed; answered by [`Event::MeetingUpdated`].
    MeetingUpdate { id: String, before: TeamsMeetingFields, after: TeamsMeetingFields },
    /// Delete the meeting `id`; answered by [`Event::MeetingDeleted`].
    MeetingDelete { id: String },
    /// A setting of `chat` for the user that Teams keeps (read, unread, read up to, its name, hidden,
    /// a message pinned): the last value wanted waits in the copy while Teams can't be asked, and
    /// goes once; answered by [`Event::SettingDone`]. Those Teams doesn't keep are refused here.
    Setting { chat: String, setting: ChatSetting },
    /// Leave `chat` ([`Removal::Leave`]; the others are Talk's): now or not at all, never kept to
    /// go later; answered by [`Event::RemovalDone`].
    Remove { chat: String, what: Removal },
    /// Read the pinned messages of `chat`, [`super::MAX_PINNED`] at most; answered by
    /// [`Event::Pinned`].
    Pinned { chat: String },
    /// A setting of `chat` that Teams doesn't keep, kept on this computer only (a favourite, its
    /// notifications, a mute, archived, a message's reminder): at once, with no network; answered
    /// by [`Event::LocalSettings`], or [`Event::LocalRefused`]. The others are refused.
    Local { chat: String, setting: ChatSetting },
    /// The user accepts whoever wrote to them from outside the organisation in `chat`: kept in the copy
    /// at once, with no network and nothing said to anyone; answered by the chat's row, no longer a
    /// stranger's ([`ChatRow::stranger`]). Nothing for a chat that isn't one.
    Vet { chat: String },
    /// Who comes in to `meeting` directly and who may present: read (`set` none), or changed to `set`,
    /// where only what is chosen is sent; for the window that asked (`ask`), answered by
    /// [`Event::MeetingAccess`].
    MeetingAccess { ask: u64, meeting: MeetingRef, set: Option<MeetingAccess> },
}

/// What the Teams worker reports.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "teams", rename_all = "camelCase")]
pub enum Event {
    Status {
        status: Status,
    },
    /// Who signed in.
    Account {
        name: String,
        address: String,
        object_id: String,
        tenant_id: String,
        drive_host: Option<String>,
    },
    /// Rows of the list, new or changed.
    Chats {
        rows: Vec<ChatRow>,
    },
    /// A chat's messages: `fresh`, the newest (else older ones, [`Job::Page`]); `older`: there are
    /// older ones still.
    Messages {
        chat: String,
        messages: Vec<ChatMessage>,
        fresh: bool,
        older: bool,
    },
    /// The open chat's members and its link (`webUrl`), from the copy: when it's opened, and
    /// again when they change. A chat of more than [`super::EVENT_ITEMS`] members comes in
    /// several events; `first`: its members begin here (those said before are replaced).
    Members {
        chat: String,
        members: Vec<Member>,
        web_url: Option<String>,
        first: bool,
    },
    /// People's presence, by user id.
    Presence {
        presences: Vec<(String, Presence)>,
    },
    /// What [`Job::Search`] found: (chat id, message id; empty for a chat's name);
    /// `indexing`: the index isn't complete yet; `partial`: some of the copy wasn't searched.
    Found {
        query: String,
        hits: Vec<(String, String)>,
        indexing: bool,
        partial: bool,
    },
    /// A picture [`Job::Picture`] asked for.
    Picture {
        picture: Picture,
        bytes: Vec<u8>,
    },
    /// A chat gone from the copy.
    Removed {
        chat: String,
    },
    /// A copy made for another account (or one that didn't say whose it was) was in the way: it
    /// was set aside unread, at `path`, and is the user's to keep or to delete.
    SetAside {
        path: String,
    },
    /// The messages going out to `chat`, all of them, in order (said when they change and when
    /// the chat is opened); `took`: the engine's id ([`Outgoing::local`]) of the message the
    /// worker has just answered for, kept or refused.
    Outbox {
        chat: String,
        items: Vec<Outgoing>,
        took: Option<String>,
    },
    /// How many messages to send the outbox holds in all (changes to messages already there
    /// apart): waiting, being sent or not sent.
    Unsent {
        count: u32,
    },
    /// New messages from others, for the engine to announce.
    News {
        news: Vec<News>,
    },
    /// The page to sign in to Teams on, for the browser: opened only when it's Microsoft's own
    /// ([`crate::ical::is_microsoft_sign_in`]).
    SignInPage {
        url: String,
    },
    /// A picture [`Job::Picture`] asked for that can't be had while Quatrelle runs: not asked
    /// again until it's restarted.
    NoPicture {
        picture: Picture,
    },
    /// What [`Job::Find`] found: `message`'s page and those after it were said in `chat`'s
    /// [`Event::Messages`]; `newest`: they reach its newest message.
    Placed {
        chat: String,
        message: String,
        newest: bool,
    },
    /// How [`Job::File`] ended.
    File {
        chat: String,
        message: String,
        attachment: String,
        outcome: FileOutcome,
    },
    /// What [`Job::Directory`] found; `failed`: the directory couldn't be asked. There may be people all
    /// the same: those the copy knew, and the address typed, need no network.
    People {
        query: String,
        people: Vec<Person>,
        failed: bool,
    },
    /// The conversation `local` was created as `chat`.
    Created {
        local: String,
        chat: String,
    },
    /// The conversation `local` wasn't created; `code` is Teams' answer when it gave one.
    NotCreated {
        local: String,
        why: NotCreated,
        code: Option<String>,
    },
    /// How [`Job::MeetingCreate`] `ask` ended: the meeting made, or why there is none.
    MeetingCreated {
        ask: u64,
        meeting: Option<TeamsMeeting>,
        error: Option<TeamsMeetingError>,
    },
    /// How [`Job::MeetingUpdate`] of `id` ended: the meeting as it now is, or why it wasn't changed.
    MeetingUpdated {
        id: String,
        meeting: Option<TeamsMeeting>,
        error: Option<TeamsMeetingError>,
    },
    /// How [`Job::MeetingDelete`] of `id` ended.
    MeetingDeleted {
        id: String,
        error: Option<TeamsMeetingError>,
    },
    /// Whether Teams meetings are allowed: the permission given, or found missing.
    Meetings {
        allowed: bool,
    },
    /// Whether leaving group chats is allowed after a sign-in that asked for it, or no longer
    /// (a renewal Microsoft refused with it): the permission ([`super::LEAVE_SCOPE`]) given or not.
    Leaving {
        allowed: bool,
    },
    /// How [`Job::Setting`] ended: done, refused (the screen goes back to Teams' own), `Gone` (the
    /// chat is no longer there), or `Offline` (never: it waits instead).
    SettingDone {
        chat: String,
        setting: ChatSetting,
        outcome: Outcome,
    },
    /// How [`Job::Remove`] ended: `Offline` when nothing could be asked (nothing was done).
    RemovalDone {
        chat: String,
        what: Removal,
        outcome: Outcome,
    },
    /// The pinned messages of `chat`, newest first, [`super::MAX_PINNED`] at most.
    Pinned {
        chat: String,
        messages: Vec<PinnedMessage>,
    },
    /// Every conversation's settings kept on this computer (the plain ones left out): once the
    /// copy is open, after each change, and after conversations are forgotten.
    LocalSettings {
        chats: Vec<LocalChat>,
        /// The answer to a [`Job::Local`] (one for each, in order); `false`: said unasked (the
        /// file opened, conversations forgotten), answering none.
        #[serde(default)]
        answered: bool,
    },
    /// A [`Job::Local`] refused, with why, in English (nothing was changed).
    LocalRefused {
        chat: String,
        why: String,
    },
    /// How [`Job::MeetingAccess`] `ask` ended: who comes in and who presents now, or why it isn't known or
    /// wasn't changed. A value none there is one Quatrelle doesn't offer, set elsewhere.
    MeetingAccess {
        ask: u64,
        access: Option<MeetingAccess>,
        error: Option<TeamsMeetingError>,
    },
}
