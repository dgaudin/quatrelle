// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the engine asks of the Talk worker, and what it answers: carried by
//! [`crate::Job::Talk`] and [`crate::Event::Talk`]. `account` is always the account's id.

use serde::{Deserialize, Serialize};

use super::{
    AvatarLook, LaterError, Left, ListedRoom, MemberError, NewLater, NewParcel, NewPoll, NewRoom, NotEntered, NotStarted, ParcelLeft, Place,
    Predefined, RoomRule, RuleError, SharedAnswer, SharedKind, StartedRoom, StatusChange, TalkCreated, TalkHit, TalkInvitation, TalkLater,
    TalkMember, TalkNotice, TalkOwn, TalkPerson, TalkPick, TalkPoll, TalkReactors, TalkRoom, TalkSuggestion, ThreadPage,
};
use crate::job::Secret;
use crate::pim::teams::{
    ChatMessage, ChatSetting, NotifyLevel, OutKind, Outcome, Outgoing, PinnedMessage, Removal, SetReminder, Status, ThreadSummary,
};

/// A job for the Talk worker.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "talk", rename_all = "camelCase")]
pub enum Job {
    /// Start (or go on) with the account's server `base` and user; `threads`: its threads are kept
    /// apart (the server has them, and the window shows them). Nothing of them is asked otherwise.
    Start {
        account: String,
        base: String,
        user: String,
        #[serde(default)]
        threads: bool,
    },
    /// Stop; `forget`: forget the account's copy too.
    Stop { account: String, forget: bool },
    /// The room now open (none: the list only); `focused`: the window has the focus.
    Open { account: String, room: Option<String>, focused: bool },
    /// The room's messages before the message `before`.
    Older { account: String, room: String, before: i64 },
    /// The room's messages around the message `message` (one a quote names): answered by
    /// [`Event::Around`].
    OpenAt { account: String, room: String, message: i64 },
    /// Say again what the open room shows, from its message `from` on when the copy goes back to it, else
    /// its last page: its threads are others than when it was said. Answered by [`Event::Retold`]; a room
    /// that wasn't open is opened, as by [`Job::Open`].
    Retell { account: String, room: String, from: Option<i64> },
    /// Send `text` to `room`; `local` is its id until the server numbers it; `place`: what it
    /// answers, and whether anyone is notified.
    Send {
        account: String,
        room: String,
        local: String,
        text: String,
        #[serde(default)]
        place: Place,
    },
    /// Edit (`what` is `Edit`, `text` the new text), delete or react to a message of `room`, in the
    /// outbox's order; `local` is the gesture's own id. The message is an id, or `local:<id>` for a
    /// message still going out.
    Change { account: String, room: String, local: String, what: OutKind, text: String },
    /// A new text for a send that has not gone yet.
    Revise { account: String, local: String, text: String },
    /// Who reacted to message `message` of `room`; answered by [`Event::Reactors`] with the same `ask`.
    Reactors { account: String, room: String, message: i64, ask: u64 },
    /// Send again what wasn't sent.
    Retry { account: String, local: String },
    /// Delete from the outbox what wasn't sent.
    Discard { account: String, local: String },
    /// The room is read up to the message `last`.
    MarkRead { account: String, room: String, last: i64 },
    /// Make a room named `name`; answered by [`Event::Created`].
    Create { account: String, ask: u64, name: String },
    /// Accept or decline an invitation; answered by [`Event::Answered`].
    Invitation { account: String, id: i64, accept: bool },
    /// Save the file at `path` on the user's server (shared in `room`, called `name`, `size` bytes
    /// by what the message says) to `to`, or, without it, to the folder of files handed to other
    /// apps under its own name; answered by [`Event::Downloaded`] with where it was saved.
    Download { account: String, ask: u64, room: String, path: String, name: String, to: Option<String>, size: Option<u64> },
    /// The preview of the image `file` (its number on the server) shared in `room`, fetched from
    /// the user's own server; answered by [`Event::Preview`].
    Preview { account: String, room: String, file: String },
    /// Share the local file `file` in `room`, alone and without a word; answered by
    /// [`Event::Attached`].
    Attach {
        account: String,
        room: String,
        ask: u64,
        file: String,
        #[serde(default)]
        place: Place,
    },
    /// Who the server suggests to @mention in `room` for `search`; answered by
    /// [`Event::Mentions`] with the same `ask`.
    Mentions { account: String, room: String, ask: u64, search: String },
    /// Read the user's own status now; answered by [`Event::Own`].
    Own { account: String },
    /// Change the user's own status; answered by [`Event::StatusSet`] with the same `ask`, the
    /// new status told by [`Event::Own`].
    SetStatus { account: String, ask: u64, change: StatusChange },
    /// The messages the server offers ready made; answered by [`Event::Predefined`] with the same `ask`.
    Predefined { account: String, ask: u64 },
    /// The user is away (no key or movement for a while) or back; the worker says so to the server
    /// with its heartbeat, unless the user chose a status.
    Idle { account: String, away: bool },
    /// Search the messages of the user's conversations for `term`, or, with `here`, in the room of
    /// that token only; `cursor`: the page after the one a [`Event::Found`] gave. Answered by
    /// [`Event::Found`] with the same `ask`. Nothing is changed on the server.
    Search { account: String, ask: u64, term: String, here: Option<String>, cursor: Option<String> },
    /// Change a setting of `room`; the worker keeps the last value wanted per room and setting
    /// and sends it when the network is there. Answered by [`Event::SettingDone`].
    Setting { account: String, room: String, setting: ChatSetting },
    /// Take `room` away (leave, delete, clear its history); never kept waiting. Answered by
    /// [`Event::RemovalDone`].
    Remove { account: String, room: String, what: Removal },
    /// Read the messages pinned in `room`; answered by [`Event::Pinned`]. [`Job::Open`] asks it
    /// too, for the room opened.
    Pinned { account: String, room: String },
    /// Send `text` to the user `user` in the conversation of two with them: made (or found) on
    /// the server only now, then the text sent there as `local`. Online only: nothing is made
    /// or kept without the network. Answered by [`Event::PrivateDone`].
    SendPrivately { account: String, user: String, local: String, text: String },
    /// Read poll `poll` of `room`; answered by [`Event::Poll`], or [`Event::PollGone`]. Asked again
    /// by the worker itself when the room says someone voted or it ended.
    Poll { account: String, room: String, poll: i64 },
    /// Make `poll` in `room`, once: a lost answer is never asked again. Online only. Answered by
    /// [`Event::PollDone`] with the same `ask`.
    MakePoll {
        account: String,
        room: String,
        ask: u64,
        poll: NewPoll,
        #[serde(default)]
        place: Place,
    },
    /// The user's vote in poll `poll` is now `options` (numbers of its answers; none: taken back),
    /// in place of the one before. Online only. Answered by [`Event::PollDone`], and by the poll
    /// as it is then.
    Vote { account: String, room: String, ask: u64, poll: i64, options: Vec<u32> },
    /// End poll `poll`: nobody votes any more. Answered as [`Job::Vote`] is.
    ClosePoll { account: String, room: String, ask: u64, poll: i64 },
    /// Put the sound `file` (a WAV of at most [`super::VOICE_MAX`] bytes) on the user's server and
    /// share it in `room` as a voice message. Online only. Answered by [`Event::VoiceSent`].
    Voice {
        account: String,
        room: String,
        ask: u64,
        file: String,
        #[serde(default)]
        place: Place,
    },
    /// The bytes of the sound at `path` on the user's server, shared in `room`, `size` bytes by
    /// what its message says: at most [`super::LISTEN_MAX`], nothing written to the disk. Answered
    /// by [`Event::Heard`].
    Listen { account: String, room: String, ask: u64, path: String, size: Option<u64> },
    /// Look for `query` in the server's directory: who a conversation can be made with, or, with
    /// `room`, who can be added to it (those in it already left out). Answered by
    /// [`Event::FoundPeople`] with the same `ask`.
    Find { account: String, ask: u64, query: String, room: Option<String> },
    /// Make the conversation `room` (or find the one of two there is), then send it `text` as
    /// `local`. Online only, asked once: a lost answer is never asked again. The text goes only
    /// when someone is there to read it. Answered by [`Event::RoomStarted`].
    StartRoom { account: String, ask: u64, room: NewRoom, local: String, text: String },
    /// Read who is in `room`, all of them; answered by [`Event::MembersRead`].
    Members { account: String, room: String, ask: u64 },
    /// Add `people` to `room`, one at a time between the worker's other work; answered by
    /// [`Event::PeopleAdded`] once each was tried, then by [`Event::MembersRead`].
    AddPeople { account: String, room: String, ask: u64, people: Vec<TalkPick> },
    /// Take the participant `attendee` (their number, as [`TalkMember`] says it) out of `room`;
    /// answered by [`Event::MemberChanged`], then by [`Event::MembersRead`].
    RemoveMember { account: String, room: String, ask: u64, attendee: i64 },
    /// Make the participant `attendee` of `room` a moderator (`on`), or no longer one. Answered as
    /// [`Job::RemoveMember`] is.
    SetModerator { account: String, room: String, ask: u64, attendee: i64, on: bool },
    /// Share the files of `parcel` in `room`, one message each, its words with the last of them.
    /// Online only, each asked once. Told by [`Event::ParcelStep`] as they go, answered by
    /// [`Event::ParcelDone`].
    Parcel { account: String, room: String, ask: u64, parcel: NewParcel },
    /// Read the user's messages that wait to be sent later in `room`; answered by
    /// [`Event::LatersRead`].
    Laters { account: String, room: String, ask: u64 },
    /// Have the server send `later` in `room` at its time. Online only, asked once. Answered by
    /// [`Event::LaterDone`], then by [`Event::LatersRead`].
    MakeLater { account: String, room: String, ask: u64, later: NewLater },
    /// The scheduled message `id` of `room` is now `later` (its text, its time, whether anyone is
    /// notified). Answered as [`Job::MakeLater`] is.
    ChangeLater { account: String, room: String, ask: u64, id: String, later: NewLater },
    /// The scheduled message `id` of `room` isn't sent. Answered as [`Job::MakeLater`] is.
    DropLater { account: String, room: String, ask: u64, id: String },
    /// Read what was shared in `room`: the newest of each kind, or, with `kind`, a page of that one,
    /// those before the message `before` when it is given. Answered by [`Event::SharedCame`].
    Shared { account: String, room: String, ask: u64, kind: Option<SharedKind>, before: Option<i64> },
    /// Change a setting of `room`, now or never: nothing waits for the network. Answered by
    /// [`Event::RuleDone`].
    Rule { account: String, room: String, ask: u64, rule: RoomRule },
    /// Look for `term` (empty: all) among the conversations the server opens to the user; answered
    /// by [`Event::ListedFound`].
    Listed { account: String, ask: u64, term: String },
    /// Join the open conversation `token`, for good. Answered by [`Event::Entered`].
    Enter { account: String, ask: u64, token: String, password: Option<Secret> },
    /// The user's conversation with themself, found or made. Answered by [`Event::Entered`].
    Note { account: String, ask: u64 },
    /// The avatar of `room` at its version `version`, fetched from the user's own server; answered by
    /// [`Event::Avatar`].
    Avatar { account: String, room: String, version: String },
    /// Read the threads of `room` again; answered by [`Event::Threads`]. [`Job::Open`] asks it too,
    /// when they weren't read lately.
    Threads { account: String, room: String },
    /// The thread of `room` now open (none: closed), and the message of it to open it at; answered by
    /// [`Event::Thread`].
    OpenThread { account: String, room: String, thread: Option<i64>, at: Option<i64> },
    /// The replies of `thread` before the message `before`; answered by [`Event::Thread`].
    ThreadOlder { account: String, room: String, thread: i64, before: i64 },
    /// The user has seen `thread` up to the message `last`: kept here, the server knows of the
    /// conversation alone. Answered by [`Event::Threads`].
    ThreadSeen { account: String, room: String, thread: i64, last: i64 },
    /// Read the threads the user follows, in all conversations; answered by [`Event::Followed`].
    Followed { account: String },
    /// `thread` is now called `title`, for everyone. Online only. Answered by [`Event::ThreadDone`],
    /// then by [`Event::Threads`].
    RenameThread { account: String, room: String, ask: u64, thread: i64, title: String },
    /// How `thread` tells the user of its replies. Answered as [`Job::RenameThread`] is.
    ThreadLevel { account: String, room: String, ask: u64, thread: i64, level: NotifyLevel },
}

impl Job {
    /// The account a job is for.
    pub fn account(&self) -> &str {
        use Job::*;
        match self {
            Start { account, .. }
            | Stop { account, .. }
            | Open { account, .. }
            | Older { account, .. }
            | OpenAt { account, .. }
            | Retell { account, .. }
            | Send { account, .. }
            | Retry { account, .. }
            | Discard { account, .. }
            | MarkRead { account, .. }
            | Create { account, .. }
            | Invitation { account, .. }
            | Download { account, .. }
            | Attach { account, .. }
            | Preview { account, .. }
            | Change { account, .. }
            | Revise { account, .. }
            | Reactors { account, .. }
            | Mentions { account, .. }
            | Own { account, .. }
            | SetStatus { account, .. }
            | Predefined { account, .. }
            | Idle { account, .. }
            | Search { account, .. }
            | Setting { account, .. }
            | Remove { account, .. }
            | Pinned { account, .. }
            | SendPrivately { account, .. }
            | Poll { account, .. }
            | MakePoll { account, .. }
            | Vote { account, .. }
            | ClosePoll { account, .. }
            | Voice { account, .. }
            | Listen { account, .. }
            | Find { account, .. }
            | StartRoom { account, .. }
            | Members { account, .. }
            | AddPeople { account, .. }
            | RemoveMember { account, .. }
            | SetModerator { account, .. }
            | Parcel { account, .. }
            | Laters { account, .. }
            | MakeLater { account, .. }
            | ChangeLater { account, .. }
            | DropLater { account, .. }
            | Shared { account, .. }
            | Rule { account, .. }
            | Listed { account, .. }
            | Enter { account, .. }
            | Note { account, .. }
            | Avatar { account, .. }
            | Threads { account, .. }
            | OpenThread { account, .. }
            | ThreadOlder { account, .. }
            | ThreadSeen { account, .. }
            | Followed { account }
            | RenameThread { account, .. }
            | ThreadLevel { account, .. } => account,
        }
    }
}

/// Where an account's Client Push (the server's instant notifications) stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PushState {
    /// The channel is open: changes come as they happen.
    Connected,
    /// The server doesn't offer it (or its addresses aren't usable): the worker asks at intervals.
    NotOffered,
    /// The channel was lost, or isn't open yet: tried again, the worker asks at intervals meanwhile.
    Reconnecting,
    /// The server refused it: the token's request (401), or the channel the token. Tried again
    /// later (after an hour for the token's request), the worker asks at intervals meanwhile.
    Refused,
}

/// What the Talk worker reports.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "talk", rename_all = "camelCase")]
pub enum Event {
    Status {
        account: String,
        status: Status,
    },
    /// The user's own id on the server, once read: the `actorId` of their messages and the name of
    /// their files, which behind an identity provider is not the login they signed in with.
    UserId {
        account: String,
        id: String,
    },
    /// The server's clock is `ahead` seconds ahead of this computer's (behind: negative), at most a
    /// day: what the server dates ends by it. 0 until it is said.
    ServerTime {
        account: String,
        ahead: i64,
    },
    /// The account's rooms and invitations; `full`: the whole list (a room not in it is gone).
    Rooms {
        account: String,
        rooms: Vec<TalkRoom>,
        invitations: Vec<TalkInvitation>,
        full: bool,
    },
    /// Messages of a room, oldest first; `older`: asked for by [`Job::Older`]; `more_before`:
    /// there are earlier ones.
    Messages {
        account: String,
        room: String,
        messages: Vec<ChatMessage>,
        older: bool,
        more_before: bool,
    },
    /// The messages of the open room said again, oldest first: they take the place of all its list
    /// showed, unlike those of [`Event::Messages`], which come beside them. For [`Job::Retell`], and once
    /// its copy was read again. Empty with `more_before`: nothing of its last page is for the list, and an
    /// earlier line follows.
    Retold {
        account: String,
        room: String,
        messages: Vec<ChatMessage>,
        more_before: bool,
    },
    /// The messages around the message `at` of [`Job::OpenAt`], oldest first, shown and not kept
    /// by the copy; `found`: the message is among them (else `messages` is empty).
    Around {
        account: String,
        room: String,
        messages: Vec<ChatMessage>,
        at: String,
        found: bool,
    },
    /// New messages of a room.
    News {
        account: String,
        room: String,
        messages: Vec<ChatMessage>,
    },
    /// Messages of a room that changed (a reaction, an edit, a deletion made elsewhere), as they
    /// are now. Each one is a message the copy already had: a change never adds a line.
    Changed {
        account: String,
        room: String,
        messages: Vec<ChatMessage>,
    },
    /// The room is gone (left, deleted).
    Gone {
        account: String,
        room: String,
    },
    /// Where the messages being sent stand.
    Outbox {
        account: String,
        outgoing: Vec<Outgoing>,
    },
    Created {
        account: String,
        ask: u64,
        created: Result<TalkCreated, String>,
    },
    Answered {
        account: String,
        id: i64,
        error: Option<String>,
    },
    Downloaded {
        account: String,
        ask: u64,
        result: Result<String, String>,
    },
    Attached {
        account: String,
        ask: u64,
        error: Option<String>,
    },
    /// What came of [`Job::Preview`] for `file` of `room`.
    Preview {
        account: String,
        room: String,
        file: String,
        answer: PreviewAnswer,
    },
    /// The server's notifications of Talk, the whole list (empty too: that is how a ring ends),
    /// as read; `first`: the first reading since the worker started.
    Notices {
        account: String,
        notices: Vec<TalkNotice>,
        first: bool,
    },
    /// The people suggested for the search of [`Job::Mentions`] `ask`; empty when the server
    /// didn't answer.
    Mentions {
        account: String,
        ask: u64,
        list: Vec<TalkSuggestion>,
    },
    /// The participants of the room open, at most [`super::MAX_PEOPLE`], with the status of those
    /// who have one; said only when the list changes.
    People {
        account: String,
        room: String,
        people: Vec<TalkPerson>,
        /// How many there are, those past the most told of included.
        #[serde(default)]
        count: u32,
    },
    /// The user's own status, as the server has it, told when it changes; `None`: the server has
    /// no user status app.
    Own {
        account: String,
        own: Option<TalkOwn>,
    },
    /// How the change of [`Job::SetStatus`] `ask` went: `error` is why it didn't.
    StatusSet {
        account: String,
        ask: u64,
        error: Option<String>,
    },
    /// The messages the server offers ready made, at most [`super::MAX_PREDEFINED`]; empty when
    /// the server didn't answer.
    Predefined {
        account: String,
        ask: u64,
        list: Vec<Predefined>,
    },
    /// What the search of [`Job::Search`] `ask` found, at most [`super::MAX_HITS`], and the cursor of
    /// the next page when there is one; `error` is why it found nothing (the server has no
    /// search of messages, or didn't answer).
    Found {
        account: String,
        ask: u64,
        hits: Vec<TalkHit>,
        cursor: Option<String>,
        error: Option<String>,
    },
    /// Who reacted to the message of [`Job::Reactors`] `ask`, at most a hundred names; empty when
    /// the server didn't answer.
    Reactors {
        account: String,
        ask: u64,
        room: String,
        message: String,
        list: Vec<TalkReactors>,
    },
    /// Where Client Push stands for the account, told when it changes.
    Push {
        account: String,
        state: PushState,
    },
    /// Files changed on the account's Nextcloud (as the server's push says): a window listing
    /// them reads again.
    FilesChanged {
        account: String,
    },
    /// How the setting of [`Job::Setting`] went.
    SettingDone {
        account: String,
        room: String,
        setting: ChatSetting,
        outcome: Outcome,
    },
    /// How the removal of [`Job::Remove`] went.
    RemovalDone {
        account: String,
        room: String,
        what: Removal,
        outcome: Outcome,
    },
    /// The messages pinned in `room`, the most recently pinned first, at most
    /// [`crate::pim::teams::MAX_PINNED`]; empty: none.
    Pinned {
        account: String,
        room: String,
        messages: Vec<PinnedMessage>,
    },
    /// How [`Job::SendPrivately`] `local` went: done, the conversation of two is `room` and the
    /// text is in its outbox (told by [`Event::Outbox`]); otherwise nothing was made, nor sent.
    PrivateDone {
        account: String,
        local: String,
        room: Option<String>,
        outcome: Outcome,
    },
    /// The reminders on messages: `set_here`, those set from Quatrelle and kept in its copy (at
    /// most 500), that can be taken off; `due`, those whose time has come, as the server's
    /// notifications say them whole at each reading (empty before the first). A reminder set
    /// again from here, later than the one that came, is no longer due.
    Reminders {
        account: String,
        set_here: Vec<SetReminder>,
        due: Vec<SetReminder>,
    },
    /// A poll of `room` as it is now: asked for, voted in from here, or changed by someone.
    Poll {
        account: String,
        room: String,
        poll: TalkPoll,
    },
    /// How [`Job::MakePoll`], [`Job::Vote`] or [`Job::ClosePoll`] `ask` went: `error` is why it
    /// didn't (one of [`super::POLL_SAID`], or what the server's refusal reads as).
    PollDone {
        account: String,
        ask: u64,
        error: Option<String>,
    },
    /// Poll `poll` is no longer on the server (404): its card goes back to its question.
    PollGone {
        account: String,
        room: String,
        poll: i64,
    },
    /// How the voice message of [`Job::Voice`] `ask` went; not sent (`error`), its file is kept.
    VoiceSent {
        account: String,
        ask: u64,
        error: Option<String>,
    },
    /// What [`Job::Listen`] `ask` fetched, or why it couldn't.
    Heard {
        account: String,
        ask: u64,
        result: Result<Vec<u8>, String>,
    },
    /// What the search of [`Job::Find`] `ask` found, at most [`super::FOUND_MAX`]; `failed`: the
    /// directory couldn't be asked.
    FoundPeople {
        account: String,
        ask: u64,
        people: Vec<TalkPick>,
        failed: bool,
    },
    /// How [`Job::StartRoom`] `ask` went.
    RoomStarted {
        account: String,
        ask: u64,
        result: Result<Box<StartedRoom>, NotStarted>,
    },
    /// Who is in `room`, at most [`super::MEMBERS_MAX`], and whether there are more; or why it
    /// can't be read ([`super::MEMBERS_HIDDEN`], or what the server's refusal reads as). `ask`: that
    /// of the job it answers or follows.
    MembersRead {
        account: String,
        room: String,
        ask: u64,
        result: Result<(Vec<TalkMember>, bool), String>,
    },
    /// How [`Job::AddPeople`] `ask` went: those not added, and why. `opened`: the server made the
    /// conversation one that guests can join by its link.
    PeopleAdded {
        account: String,
        room: String,
        ask: u64,
        left: Vec<(TalkPick, Left)>,
        opened: bool,
    },
    /// How [`Job::RemoveMember`] or [`Job::SetModerator`] `ask` went.
    MemberChanged {
        account: String,
        room: String,
        ask: u64,
        error: Option<MemberError>,
    },
    /// `done` of the `of` files of [`Job::Parcel`] `ask` are on their way: put on the server, then
    /// shared.
    ParcelStep {
        account: String,
        ask: u64,
        done: u32,
        of: u32,
    },
    /// How [`Job::Parcel`] `ask` went: the files that weren't shared, in their order, and whether its
    /// words didn't go either (they go with the last file shared).
    ParcelDone {
        account: String,
        ask: u64,
        left: Vec<ParcelLeft>,
        caption_left: bool,
    },
    /// The user's messages that wait to be sent later in `room`, the soonest first, at most
    /// [`super::LATERS_MAX`], or why they can't be read. `ask`: that of the job it answers or
    /// follows; 0: read again by the worker itself.
    LatersRead {
        account: String,
        room: String,
        ask: u64,
        result: Result<Vec<TalkLater>, LaterError>,
    },
    /// How [`Job::MakeLater`], [`Job::ChangeLater`] or [`Job::DropLater`] `ask` went.
    LaterDone {
        account: String,
        room: String,
        ask: u64,
        error: Option<LaterError>,
    },
    /// What [`Job::Shared`] `ask` found, or why it couldn't.
    SharedCame {
        account: String,
        room: String,
        ask: u64,
        kind: Option<SharedKind>,
        result: Result<SharedAnswer, String>,
    },
    /// How [`Job::Rule`] `ask` went: the conversation as it is now, or why it is as it was.
    RuleDone {
        account: String,
        room: String,
        ask: u64,
        result: Result<Box<TalkRoom>, RuleError>,
    },
    /// The open conversations [`Job::Listed`] `ask` found, at most [`super::LISTED_MAX`].
    ListedFound {
        account: String,
        ask: u64,
        result: Result<Vec<ListedRoom>, String>,
    },
    /// The conversation [`Job::Enter`] or [`Job::Note`] `ask` let the user in, or why it didn't.
    Entered {
        account: String,
        ask: u64,
        result: Result<Box<TalkRoom>, NotEntered>,
    },
    /// The avatar of `room` at `version`, `bytes` those of an image (a PNG, JPEG, GIF or WebP of at
    /// most [`super::AVATAR_MAX`]) and empty for anything else. No `look`: it couldn't be asked for,
    /// it may be again.
    Avatar {
        account: String,
        room: String,
        version: String,
        look: Option<AvatarLook>,
        bytes: Vec<u8>,
    },
    /// The threads of `room`, all those known, the most recently active first (at most
    /// [`super::THREADS_KEPT`]): told before its messages when it opens, and each time one changes.
    /// `up_to`: the last message the worker knows of in `room`, whether the list shows it or not.
    Threads {
        account: String,
        room: String,
        threads: Vec<ThreadSummary>,
        up_to: i64,
    },
    /// What the thread `thread` of `room` shows, or why it can't be shown
    /// ([`super::THREAD_GONE`], or what the server's refusal reads as).
    Thread {
        account: String,
        room: String,
        thread: i64,
        page: Result<Box<ThreadPage>, String>,
    },
    /// The threads the user follows, each with the token of its conversation, at most
    /// [`super::FOLLOWED_MAX`]; `more`: there are others. `error`: why they weren't read, those told
    /// before standing.
    Followed {
        account: String,
        threads: Vec<(String, ThreadSummary)>,
        more: bool,
        error: Option<String>,
    },
    /// How [`Job::RenameThread`] or [`Job::ThreadLevel`] `ask` went: `error` is why it didn't (one of
    /// [`super::THREAD_SAID`], or what the server's refusal reads as).
    ThreadDone {
        account: String,
        room: String,
        ask: u64,
        error: Option<String>,
    },
}

/// What a preview asked for came to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "answer", rename_all = "camelCase")]
pub enum PreviewAnswer {
    /// The image's bytes: a PNG, JPEG, GIF or WebP, at most [`super::PREVIEW_MAX`] (an image of Webex's
    /// has its own bound).
    Bytes { bytes: Vec<u8> },
    /// It can't be had (refused, too big, not an image): not asked again in this run.
    Refused,
    /// Nothing was asked (offline, waiting on the server, no sign-in, or the answer was lost):
    /// it may be asked again.
    Later,
}
