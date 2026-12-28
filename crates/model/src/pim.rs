// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! What an account keeps of its calendars and address books: the server's (CalDAV, CardDAV)
//! with what's needed to sync them, or ones kept on this computer only.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ical::CalEvent;
use crate::vcard::Card;

pub mod books;
pub mod files;
mod groups;
pub mod markdown;
mod notes;
pub mod notices;
pub mod others;
mod reply;
pub mod scheduling;
mod server;
pub mod talk;
pub mod task_lists;
pub mod tasks;
pub mod teams;
mod web_calendars;
pub mod work_hours;

/// Webex's spaces and messages.
pub use crate::job::webex::chat as webex;
pub use books::{
    BOOK_NAME_CHARS, BookChange, BookDeleting, CardBase, CardMoveOut, LOCAL_BOOK, MAX_BOOK_CHANGES, MAX_MOVES_OUT, SentCards, is_local_book,
};
pub use groups::FoundGroup;
pub use notes::{NOTE_COLORS, NOTE_MAX_SIDE, NOTE_MIN_HEIGHT, NOTE_MIN_WIDTH, NOTE_YELLOW, Note, StoredNote, note_side};
pub use notices::{AnswerStamp, EarlyCancel, MAX_ANSWER_STAMPS, MAX_EARLY_CANCELS, MAX_NOTICES, Notice};
pub use others::{
    MAX_OTHERS_TASKS, MAX_SHARED_FOLDERS, RefusedChange, kept_with_own, owned, shared_book_id, shared_book_owner, shared_calendar_id,
    shared_calendar_owner, shared_tasks_id, shared_tasks_owner, withhold_events, withholds_private,
};
pub use reply::{AnswerGiven, AnswerReply, MAX_ANSWER_NOTE, plain_note};
pub use scheduling::GuestsWait;
pub use task_lists::{
    LOCAL_TASK_LIST, MAX_TASK_LIST_CHANGES, MAX_TASK_LISTS, TASK_LIST_NAME_CHARS, TODO_TASK_HREF, TODO_TASK_LIST, TaskListChange, TaskListInfo,
    is_dav_task_list, is_local_task_list, is_todo_task, todo_task_list,
};
pub use tasks::{DueGroup, StoredTask, Task, TaskCut, TaskStatus};
pub use web_calendars::{MAX_CALENDAR_LINK, WebCalendar, calendar_link, is_web_calendar, web_calendar_id};

/// The id of a calendar or address book that lives on this computer only.
pub const LOCAL: &str = "local";

/// The address book the contact groups of an account whose server keeps none are in, on this
/// computer.
pub const GROUPS_BOOK: &str = "local:groups";

/// Where an account's calendars and address books are kept in its cache.
pub const PIM_DOC: &str = "pim.json";

/// Where other people's appointments are set aside while the calendar isn't shown (a list of
/// [`StoredEvent`]s): the engine keeps them there, and a sync goes on from them.
pub const PARKED_DOC: &str = "pim-parked.json";

/// Where what an account's next calendar sync reads is kept ([`PimReading`]).
pub const PIM_READING_DOC: &str = "pim-reading.json";

/// What an account's next calendar sync reads ([`Pim::own_only`], [`Pim::not_read`]), kept in a
/// document of its own: it changes each time the calendar is shown or left, and the whole
/// calendar written again for it (25,000 other people's appointments, compressed) held the window
/// up a second at each change (27/10). It's newer than what the calendar's document says.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PimReading {
    #[serde(default)]
    pub own_only: bool,
    #[serde(default)]
    pub not_read: Vec<String>,
    /// Calendars removed from the list on this computer ([`Pim::removed`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<String>,
}

/// A calendar.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarInfo {
    /// The collection's address on the server, or [`LOCAL`].
    pub id: String,
    pub name: String,
    /// An index into the UI's palette.
    #[serde(default)]
    pub color: u8,
    #[serde(default)]
    pub read_only: bool,
    /// The collection's version at the last sync (`getctag` / sync token).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ctag: String,
    /// The group it's listed in, as the server keeps the user's calendar groups (Outlook's My
    /// Calendars, a team's, People's Calendars); empty: the account's own.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    /// The account's main calendar (Exchange's Calendar folder, Microsoft 365's default one):
    /// never renamed or deleted from here. Kept from before it was recorded: none is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub main: bool,
    /// Someone else's, shared with the account and listed among its own (Microsoft 365 says whose
    /// each is), or one whose owner couldn't be told: never renamed or deleted from here.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub not_own: bool,
    /// Someone else's whose private appointments the server says this account sees (their delegate
    /// let to, a mailbox opened in full). Not said: they're withheld ([`others::withholds_private`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sees_private: bool,
}

/// The longest name a calendar made or renamed here takes, in characters.
pub const MAX_CALENDAR_NAME: usize = 255;

/// A name on one line (each run of whitespace one space, none at either end), without control or
/// bidi characters; cut nowhere (see [`teams::one_line`] for a name to show).
pub fn plain_name(text: &str) -> String {
    let mut out = String::new();
    for word in text.split_whitespace() {
        let word: String = word.chars().filter(|c| !c.is_control() && !teams::is_invisible(*c)).collect();
        if word.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&word);
    }
    out
}

/// Whether two UIDs name the same meeting: as an invitation names it, or as Exchange's single
/// appointments are kept here (`UID#start`, a series sent as separate items keeping its UID).
pub fn same_meeting(a: &str, b: &str) -> bool {
    let base = |u: &str| u.split('#').next().unwrap_or("").to_string();
    !a.is_empty() && base(a) == base(b)
}

/// An event with where it lives.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredEvent {
    /// The calendar's id.
    pub calendar: String,
    /// The resource's address on the server (empty until stored there).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub href: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub etag: String,
    pub event: CalEvent,
    /// Changed here and not yet on the server.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dirty: bool,
    /// The server is to tell the guests of this change itself (Exchange sends the meeting
    /// update, as Outlook's "Send update" has it): nothing is mailed from here then. Cleared
    /// once the change is on the server.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub notify: bool,
    /// The user's answer to this invitation (`ACCEPTED`, `TENTATIVE`, `DECLINED`), for the
    /// server to give (Exchange's AcceptItem…): it updates the meeting it placed in the
    /// calendar and tells the organizer itself, as Outlook has it. One not yet in the calendar
    /// here (no address) is answered once the calendar is read and the meeting found there.
    /// Cleared once given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub respond: Option<String>,
    /// The new time the user proposes with the answer waiting in [`StoredEvent::respond`]: the
    /// server keeps its answer quiet then (Exchange), or takes the proposal with it (Graph).
    /// Cleared with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposed: Option<Proposed>,
    /// How that answer is told to the organizer: with the user's words, or not at all. On a
    /// calendar server (CalDAV), an answer kept without telling them. Cleared once it's there.
    #[serde(default, skip_serializing_if = "AnswerReply::is_plain")]
    pub reply: AnswerReply,
    /// Changed here besides the answer waiting in [`StoredEvent::respond`] (its Show As, Private,
    /// a category, its reminder…): the server gives the answer alone, so the change goes after
    /// it, as any change does. Cleared once the answer is given.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub changed_too: bool,
    /// The change waiting takes the Teams meeting out of an appointment whose copy known before it
    /// had one: Exchange is asked to delete the property that held its id then, and only then (an
    /// appointment that never had one is sent no deletion of it). Cleared once the change is on the
    /// server.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub teams_meeting_taken_off: bool,
    /// The change waiting takes the Talk meeting out of an appointment whose copy known before it
    /// had one: Graph is asked to write its link property empty then, and only then (an
    /// appointment that never had one is sent nothing of it). Cleared once the change is on the
    /// server.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub talk_link_taken_off: bool,
    /// The appointment as its server last had it, kept with a change still to go
    /// ([`StoredEvent::changing`]): Exchange and Microsoft 365 are sent only what the change
    /// changed, so what was changed there meanwhile stays. None: a change kept by a version that
    /// didn't keep it. Goes with the change once it's on the server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<Box<CalEvent>>,
    /// The change to its guests still to go, the rest stored: how long it's waited.
    #[serde(default, skip_serializing_if = "GuestsWait::is_none")]
    pub guests_wait: GuestsWait,
}

/// A new time proposed for a meeting (iTIP's COUNTER), Unix seconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Proposed {
    pub start: i64,
    pub end: i64,
}

impl StoredEvent {
    /// `e` takes the place of its event, changed here ([`StoredEvent::changed_here`]): the change
    /// takes a Teams meeting out when the event had one, or a change still waiting took one out,
    /// and `e` has none ([`StoredEvent::teams_meeting_taken_off`]); the same goes for a Talk link
    /// ([`StoredEvent::talk_link_taken_off`]).
    pub fn change_to(&mut self, e: CalEvent, remote: bool) {
        let had = self.teams_meeting_taken_off || self.event.teams_meeting_id.is_some();
        self.teams_meeting_taken_off = remote && had && e.teams_meeting_id.is_none();
        let had_talk = self.talk_link_taken_off || self.event.talk_link.is_some();
        self.talk_link_taken_off = remote && had_talk && e.talk_link.is_none();
        self.changing();
        self.event = e;
        self.changed_here(remote);
    }

    /// About to be changed here: as it is now is as its server has it ([`StoredEvent::was`]),
    /// unless a change made before still waits to go (an answer to an invitation isn't one: the
    /// server gives it itself).
    pub fn changing(&mut self) {
        // Another change: said again if its guests must wait.
        self.guests_wait.passes = 0;
        let waits = self.dirty && (self.respond.is_none() || self.changed_too);
        if !waits {
            self.was = (!self.href.is_empty()).then(|| Box::new(self.event.clone()));
        }
    }

    /// Changed here: to go to the server when it lives on one (`remote`), and, with an answer
    /// waiting, once the answer is given ([`StoredEvent::changed_too`]).
    pub fn changed_here(&mut self, remote: bool) {
        self.dirty |= remote;
        if self.respond.is_some() {
            self.changed_too = true;
        }
    }
}

/// An address book.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookInfo {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ctag: String,
}

/// A card with where it lives.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredCard {
    pub book: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub href: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub etag: String,
    pub card: Card,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dirty: bool,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// Something deleted here that is still to be deleted on the server.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tombstone {
    pub href: String,
    #[serde(default)]
    pub etag: String,
    /// The calendar it was in, when that decides where it's deleted (someone else's calendar);
    /// for a task, the account's list it was in (where a refused deletion is read back).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub calendar: String,
    /// A meeting the user organizes, on a server that tells its guests it's off as it deletes it
    /// (Exchange's cancellation, under the meeting's own UID): nothing is mailed from here.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub notify: bool,
    /// Taken out of the calendar without telling the organizer (declined so, called off, or in a
    /// colleague's calendar): a calendar server that schedules is asked to tell them nothing as it
    /// deletes the copy (RFC 6638 §8.1).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub quiet: bool,
    /// What the server's card of a contact was, as last read or sent from here
    /// ([`books::card_print`]): one changed there since isn't deleted without a word.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<u64>,
}

impl Tombstone {
    /// The contact of the item `href`, as its server has it (`card`), to delete there.
    pub fn of_card(href: &str, etag: &str, card: &crate::vcard::Card) -> Tombstone {
        Tombstone { href: href.into(), etag: etag.into(), card: Some(books::card_print(card)), ..Default::default() }
    }
}

/// What a deletion held ([`Pim::held`]) was: an appointment (the one the field's name says), a
/// task, a note or a contact.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HeldKind {
    #[default]
    Event,
    Task,
    Note,
    Card,
}

impl HeldKind {
    pub fn is_event(&self) -> bool {
        *self == HeldKind::Event
    }
}

/// An item deleted here before the server said where it made it ([`Pim::held`]): by its UID
/// (the name it has here), and its place in its series for an occurrence changed on its own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldDeletion {
    pub uid: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recurrence_id: Option<i64>,
    #[serde(default, skip_serializing_if = "HeldKind::is_event")]
    pub kind: HeldKind,
    /// Its server is to tell the guests it's off once it deletes it ([`Tombstone::notify`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub notify: bool,
    /// Its server is to tell the organizer nothing as it deletes it ([`Tombstone::quiet`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub quiet: bool,
    /// A contact's address book: another of its uid can be in another.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub book: String,
}

/// The most deletions [`Pim::held`] keeps (the oldest go first).
pub const MAX_HELD: usize = 200;

/// An account's calendars and address books.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pim {
    /// The account's Microsoft To Do was read (a Graph sync brought its lists or tasks): its task
    /// lists are on To Do, not on this computer — whatever the number of lists, the default one
    /// alone counts.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub todo_read: bool,
    /// What colleagues marked private was taken out of what's kept on disk ([`withholds_private`]):
    /// false in what a version before that rule wrote.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub private_withheld: bool,
    #[serde(default)]
    pub calendars: Vec<CalendarInfo>,
    /// The calendar groups the server keeps, in its order (empty: none, or a server without
    /// them): the pane lists them between My Calendars and Shared Calendars.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub calendar_groups: Vec<String>,
    /// The groups Quatrelle wrote (their header carries this session's save stamp,
    /// [MS-OXOCFG] 2.2.9.4), until Outlook saves them again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub own_calendar_groups: Vec<String>,
    /// The groups Outlook keeps with shortcut types [MS-OXOCFG] doesn't document (a "My Team"
    /// group): listed, never renamed, moved or deleted here.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub read_only_calendar_groups: Vec<String>,
    /// The server's own name for My Calendars, the group the account's main calendar is in
    /// (empty: the server doesn't say); moving a calendar back there names it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub my_calendar_group: String,
    #[serde(default)]
    pub events: Vec<StoredEvent>,
    #[serde(default)]
    pub books: Vec<BookInfo>,
    #[serde(default)]
    pub cards: Vec<StoredCard>,
    /// Address books made, renamed or deleted here, for the next sync to do on the server.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub book_changes: Vec<BookChange>,
    /// What only this computer has of the address books deleted here, until their server has
    /// deleted them ([`BookDeleting`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub books_deleting: Vec<BookDeleting>,
    /// Contacts changed here that their server has, by their item there (`href`), as it last had
    /// them ([`CardBase`]): the next sync writes only what changed since, where it now goes.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub card_bases: BTreeMap<String, CardBase>,
    /// Contacts moved from here to another account, their original deleted once the copy is made.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moves_out: Vec<CardMoveOut>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deleted: Vec<Tombstone>,
    /// Occurrences of the user's own series taken out here whose guests the server is to tell
    /// (Exchange cancels one occurrence as it deletes it, as Outlook's Send Cancellation does),
    /// by the series' UID and the occurrence's start: deleted so with the series' change, then
    /// let go. The series' other days taken out go telling no one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cancel_occurrences: Vec<(String, i64)>,
    /// Appointments, tasks, notes and contacts deleted here that the server hadn't stored yet as
    /// far as this computer knew: a sync that read one still new may be making it there. Deleted
    /// there once a sync's result says where it was made (it then joins `deleted`), never brought
    /// back by it; one no sync was making never goes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub held: Vec<HeldDeletion>,
    /// Other people's calendars opened from this account (their addresses, lower-case), as
    /// Outlook's Open Calendar › From Address Book: read from Exchange with the rest.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shared: Vec<String>,
    /// Other people's Contacts and Tasks opened from this account by their addresses (Outlook's
    /// Open Shared Contacts, Open Shared Tasks): read-only, read from Exchange with the rest
    /// ([`others`]); their tasks kept apart from the account's own, never changed nor sent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shared_books: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shared_tasks: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub others_tasks: Vec<StoredTask>,
    /// Calendars subscribed to by their links (issue #7), each with its entry in `calendars`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subscribed: Vec<WebCalendar>,
    /// Notes (Outlook's Notes): the server's (Exchange) and those kept here.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<StoredNote>,
    /// Tasks (Outlook's Tasks): the server's (Exchange, Microsoft To Do) and those kept here.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<StoredTask>,
    /// The account's other task lists (its own is always there: [`StoredTask::list`] empty):
    /// Exchange's, Microsoft To Do's, or ones kept on this computer.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub task_lists: Vec<TaskListInfo>,
    /// Task lists made, renamed or deleted here, for the next sync to do on the server.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub task_list_changes: Vec<TaskListChange>,
    /// Tasks moved here to another list of the same Exchange mailbox, by their item there: the
    /// list it's in on the server. The next sync moves the item (`MoveItem`), which keeps all of
    /// it; meanwhile the task shows in the list it went to.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub task_moves: BTreeMap<String, String>,
    /// Where the server keeps the user's calendars and address books (found once); empty when
    /// it has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caldav_home: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carddav_home: Option<String>,
    /// When the server was last asked where they are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dav_checked: Option<i64>,
    /// The site the last look for a missing home stopped at, which the account didn't trust:
    /// once it's allowed, the home is looked for again at once rather than a day later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dav_untrusted: Option<String>,
    /// The homes saved were found or kept by a sync that gives what discovery names the password
    /// only on the account's own hosts (GHSA-fqq8): they are trusted as they are. Without it, a
    /// home on a neighbour of the account's servers, which an earlier version took, is looked for
    /// again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dav_homes_checked: bool,
    /// Read this account's own calendar and contacts only, not other people's or public
    /// folders' (the calendar isn't shown: they're read once it is).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own_only: bool,
    /// The "this calendar isn't synced" notice was hidden for this account (upstream #420).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hide_not_synced: bool,
    /// Calendars left unticked: listed, not read (what this computer has of them stays).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not_read: Vec<String>,
    /// Calendars removed from the list on this computer (never on the server): listed as the
    /// server has them, never read, in the calendar or away from it (what this computer has of
    /// them stays, as it was).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<String>,
    /// Reminders dismissed or snoozed here, for an Exchange server to learn (issue #40): Outlook
    /// shows them again otherwise. Kept, so one answered offline goes at the next sync. A
    /// single appointment's dismissal isn't among them: its reminder is turned off on the item.
    /// A CalDAV server learns a dismissal from the event itself (its alarm's `ACKNOWLEDGED`,
    /// RFC 9074).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reminder_answers: Vec<ReminderAnswer>,
    /// How what's kept here was kept: [`PIM_VERSION`], or 0 for calendars kept by a version that
    /// didn't read Exchange Online's Show As and Private (before 1.1). An appointment changed by
    /// one and not yet sent holds Busy and public whatever the server has: Microsoft Graph's
    /// update then leaves the server's as they are, unless one was chosen. Raised once nothing
    /// changed then waits any more.
    #[serde(default)]
    pub version: u32,
    /// Where the server's Notes and Tasks folders were last read up to (Exchange's sync state),
    /// saved with the notes and tasks read then: the next sync reads only what changed since, as
    /// Outlook's Cached Exchange Mode does. Empty: read whole.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes_state: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tasks_state: String,
    /// What the tasks kept were read as ([`tasks::TASKS_READ_AS`]); behind it (0: an older
    /// version's), the next sync reads them all again.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub tasks_read_as: u32,
    /// What the contacts kept were read as ([`CARDS_READ_AS`]); behind it (0: an older version's),
    /// the next sync lists every address book of a CardDAV server again.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub cards_read_as: u32,
    /// The calendar server sends meeting invitations and answers itself when events are stored
    /// (it says `calendar-auto-schedule`, RFC 6638): Quatrelle tells it to leave them to Quatrelle.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto_schedule: bool,
    /// When the account's server was found to keep no work time Quatrelle can read (grommunio's
    /// refusal, SOGo's, an inbox named elsewhere, one written and read back as none), in Unix
    /// seconds: said to the user that once, and asked again a week later, or once the account's
    /// settings change (0), saying nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_time_unkept: Option<i64>,
    /// Meetings (their uids) whose copy in the user's calendar on such a server Quatrelle put
    /// there as a guest, from the invitation's mail ([`crate::ical::GUEST_COPY`]): answers to them
    /// go by mail, as the server never had them. Known here as well as from the mark, which an
    /// update taken from the organizer's mail doesn't carry.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub guest_copies: Vec<String>,
    /// Meeting messages waiting for such a server ([`Notice`]), kept so a restart doesn't lose
    /// them; at most [`MAX_NOTICES`]. A guest's answer waiting there is one given here: met
    /// with another guest's answer the server wrote in its copy meanwhile, it isn't lost.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notices: Vec<Notice>,
    /// The guests' answers to the user's meetings the calendar has, by when they were written
    /// ([`AnswerStamp`]); at most [`MAX_ANSWER_STAMPS`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub answer_stamps: Vec<AnswerStamp>,
    /// Cancellations come before their invitation was put in the calendar ([`EarlyCancel`]); at
    /// most [`MAX_EARLY_CANCELS`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub early_cancels: Vec<EarlyCancel>,
}

/// What [`Pim::version`] is now: 1, Exchange Online's Show As and Private read and written.
pub const PIM_VERSION: u32 = 1;

/// What [`Pim::cards_read_as`] is now: 1, a UID that two address books have kept in both (the last
/// one read took the other's place before, and the address book it left was as read).
pub const CARDS_READ_AS: u32 = 1;

/// The most reminder answers kept waiting for the server.
pub const MAX_REMINDER_ANSWERS: usize = 500;

/// A reminder answered here, waiting for the server ([`Pim::reminder_answers`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReminderAnswer {
    pub calendar: String,
    /// The event's item on the server (a series' when it recurs).
    pub href: String,
    pub uid: String,
    /// The occurrence's start (Unix seconds).
    pub occurrence: i64,
    /// One occurrence of a series.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub series: bool,
    /// An all-day occurrence (the server keeps its reminder at its local day, not at `occurrence`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub all_day: bool,
    /// Snoozed until then; `None`: dismissed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snooze_until: Option<i64>,
}

/// What a CalDAV / CardDAV sync found, for the engine to merge into its [`Pim`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DavSync {
    /// The homes found (`None`: the server offers none).
    pub caldav_home: Option<String>,
    pub carddav_home: Option<String>,
    pub checked: i64,
    /// A missing home was looked for this time ([`Pim::dav_untrusted`] then follows
    /// `untrusted`).
    #[serde(default)]
    pub looked: bool,
    /// Looking stopped at a site the account doesn't trust (nothing sent there): the one to ask
    /// about. What has a home synced all the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub untrusted: Option<String>,
    /// The homes were found or kept by the rule of [`Pim::dav_homes_checked`].
    #[serde(default)]
    pub homes_checked: bool,
    /// The server's calendars (`None`: no CalDAV).
    pub calendars: Option<Vec<CalendarInfo>>,
    /// The calendar groups the server keeps, in its order (Exchange's navigation shortcuts,
    /// Microsoft Graph's `calendarGroups`); `None`: not read (a partial sync), so those kept
    /// stay. Empty: the server has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calendar_groups: Option<Vec<String>>,
    /// The groups whose Exchange header carries this session's save stamp; `None`: not read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own_calendar_groups: Option<Vec<String>>,
    /// The groups kept with undocumented shortcut types, never written; `None`: not read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_only_calendar_groups: Option<Vec<String>>,
    /// The server's own name for My Calendars, read with the shortcuts; `None`: not read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub my_calendar_group: Option<String>,
    /// The events of the calendars read in full (`synced_calendars`), except those unchanged
    /// (`kept`, by href).
    pub events: Vec<StoredEvent>,
    pub synced_calendars: Vec<String>,
    /// Calendars that didn't change: what the engine has stays.
    pub unchanged_calendars: Vec<String>,
    pub books: Option<Vec<BookInfo>>,
    pub cards: Vec<StoredCard>,
    pub synced_books: Vec<String>,
    pub unchanged_books: Vec<String>,
    /// The changes to address books done on the server ([`Pim::book_changes`]): no longer
    /// waiting.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub book_changes_done: Vec<BookChange>,
    /// Those it refused for good (said in `errors`): no longer waiting either, and a book deleted
    /// here comes back with what only this computer had of it ([`Pim::books_deleting`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub book_changes_refused: Vec<BookChange>,
    /// Items read again unchanged (their etag matched).
    pub kept: Vec<String>,
    /// Changes stored on the server, with their new addresses and etags.
    pub pushed_events: Vec<StoredEvent>,
    pub pushed_cards: Vec<StoredCard>,
    /// The item each of [`DavSync::pushed_cards`] was sent from, by the item it has now, when it
    /// has another: the one it had before (moved, or made again by the server), or none (empty: a
    /// new contact). The contact here that's meant is the one of that item: another of its uid, in
    /// another address book, never is.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub cards_from: BTreeMap<String, String>,
    /// The server's notes, read in full (`None`: it keeps none, so notes stay on this
    /// computer), and the notes stored there this time.
    #[serde(default)]
    pub notes: Option<Vec<StoredNote>>,
    #[serde(default)]
    pub pushed_notes: Vec<StoredNote>,
    /// Notes stored without the window's size they were sent with (the server refused it), by
    /// uid: their size goes back to the server's (none), as said in [`DavSync::errors`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes_size_refused: Vec<String>,
    /// Contacts sent with more than one instant-messaging address whose server kept only the
    /// first, by uid: their card, as sent ([`DavSync::pushed_cards`]), holds what it kept.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ims_kept_first: Vec<String>,
    /// The server's tasks, read in full (`None`: it keeps none, so tasks stay on this
    /// computer), and the tasks stored there this time.
    #[serde(default)]
    pub tasks: Option<Vec<StoredTask>>,
    /// The task lists `tasks` leaves out: their read failed (refused, or over its bound), so the
    /// tasks kept here in them stay as they were, never taken for deleted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tasks_unread_lists: Vec<String>,
    #[serde(default)]
    pub pushed_tasks: Vec<StoredTask>,
    /// The account's other task lists, as the server lists them (`None`: not read, so those
    /// kept stay), and the changes to them it did, or refused for good: no longer waiting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_lists: Option<Vec<TaskListInfo>>,
    /// Other people's tasks opened here, as read (`None`: not read, those kept stay).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub others_tasks: Option<Vec<StoredTask>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub task_list_changes_done: Vec<TaskListChange>,
    /// The state the server's notes and tasks (`notes`, `tasks`) were read up to, kept with them
    /// ([`Pim::notes_state`]); empty: none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes_state: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tasks_state: String,
    /// Deletions done (by href).
    pub deleted: Vec<String>,
    /// Appointments changed here whose item the server no longer has (deleted there meanwhile),
    /// by that item: the server wins, so they go here too, and the change made here with them
    /// (a series' occurrences changed here go with it).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gone_events: Vec<String>,
    /// Tasks changed here whose item the server no longer has, by that item: gone here too.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gone_tasks: Vec<String>,
    /// Contacts changed here whose item the server no longer has (CardDAV: deleted there
    /// meanwhile), by that item: gone here too.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gone_cards: Vec<String>,
    /// Tasks changed here whose change the server's copy won over (CalDAV: the same field changed
    /// there too, or the change refused), by uid: the version here set aside as an appointment's
    /// is, the server's copy in its place.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tasks_set_aside: Vec<String>,
    /// Addresses opened as someone's calendar that are distribution groups' (issue #320), with
    /// their people: their calendars are opened instead.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<FoundGroup>,
    /// Invitations the server answered ([`StoredEvent::respond`]): their UID and the answer.
    #[serde(default)]
    pub responded: Vec<(String, String)>,
    /// Answers the server took to one occurrence of a series: its UID, the occurrence's start and
    /// the answer.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub responded_at: Vec<(String, i64, String)>,
    /// How each of them was told as it was sent: one the user has answered otherwise meanwhile
    /// still waits.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub answers_given: Vec<AnswerGiven>,
    /// Invitations whose answer the server refused (not a failure to reach it): their UID and
    /// why, in the server's words. The engine sends the answer again at the next sync, and lets
    /// it go when it's refused again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refused_answers: Vec<(String, String)>,
    /// Appointments changed here whose change the server refused for good (a field it won't let
    /// be set on that item, issue #312; a colleague's appointment the user may only read), or took
    /// merged with its own copy (CalDAV: a guest's answer crossing one taken in here), by UID,
    /// occurrence (`RECURRENCE-ID`; none for the series or a single appointment) and calendar, as
    /// a series and its changed occurrences share the UID, and so do the user's copy of a meeting
    /// and a colleague's: no longer sent (a refusal said once), and the server's copy read in the
    /// same sync kept, for that copy alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refused_changes: Vec<RefusedChange>,
    /// Among [`DavSync::pushed_events`] (by their item), those stored without the change to
    /// their guests, the server's copy unreadable then (Exchange names some guests in a way only
    /// that copy has): still to go, the guests told once it has; what the server has of each is in
    /// its [`StoredEvent::was`], when known.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub guests_waiting: Vec<String>,
    /// Among [`DavSync::refused_changes`], those whose server's copy won (CalDAV: changed there in
    /// a way that can't go with the change made here, or refused for that item alone): the
    /// version here is set aside (Sync Issues › Conflicts, as Outlook keeps it), and the meeting
    /// messages waiting for it go unsent, both said.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub set_aside: Vec<RefusedChange>,
    /// Contacts changed here whose change the server's copy won over (CardDAV: changed there
    /// meanwhile, or refused for that card alone), by address book and UID: no longer sent, the
    /// version here set aside as an appointment's is, and the server's copy, read in the same sync,
    /// in its place.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cards_set_aside: Vec<(String, String)>,
    /// Guests' own copies of meetings (never stored, [`Pim::guest_copies`]) found on the server
    /// as the server put them there, by UID, and answered over that copy: the server takes the
    /// answer to the organizer, so it isn't mailed from here.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub servers_copies: Vec<String>,
    /// Reminder answers the server took, or that can't apply there (the event is gone, or the
    /// server is older than Exchange 2013): no longer waiting. Whole, so an answer given again
    /// meanwhile (snoozed, then dismissed) still waits.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub answered: Vec<ReminderAnswer>,
    /// What couldn't be stored or deleted (tried again next time).
    pub errors: Vec<String>,
    /// Those of them said of an appointment, for the interface to say in its language.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<notices::warnings::EventWarning>,
    /// Only some calendars and address books were looked at ([`Pim::own_only`]): those not
    /// listed stay as they are.
    #[serde(default)]
    pub partial: bool,
    /// Whether the calendar server schedules meetings itself (`calendar-auto-schedule`,
    /// [`Pim::auto_schedule`]); `None`: not known this time, what was known stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_schedule: Option<bool>,
}

impl DavSync {
    /// The contact `sent` was stored on the server as `now`.
    pub fn card_stored(&mut self, sent: &StoredCard, now: StoredCard) {
        if sent.href != now.href {
            self.cards_from.insert(now.href.clone(), sent.href.clone());
        }
        self.pushed_cards.push(now);
    }
}

impl Pim {
    /// Whether the next sync leaves a calendar unread, listed as it was: unticked
    /// ([`Pim::not_read`]), or removed from the list ([`Pim::removed`]).
    pub fn leaves_unread(&self, calendar: &str) -> bool {
        self.not_read.iter().chain(&self.removed).any(|c| c == calendar)
    }

    /// What the next sync reads.
    pub fn reading(&self) -> PimReading {
        PimReading { own_only: self.own_only, not_read: self.not_read.clone(), removed: self.removed.clone() }
    }

    /// Reading as `r` says, when there's one ([`PIM_READING_DOC`]): it's newer than what the
    /// calendar's document says.
    pub fn read_as(&mut self, r: Option<PimReading>) {
        if let Some(r) = r {
            self.own_only = r.own_only;
            self.not_read = r.not_read;
            self.removed = r.removed;
        }
    }

    /// Make sure there is somewhere to put events and people.
    pub fn ensure_defaults(&mut self) {
        if self.calendars.is_empty() {
            self.calendars.push(CalendarInfo {
                id: LOCAL.into(),
                name: "Calendar".into(),
                color: 0,
                read_only: false,
                ctag: String::new(),
                group: String::new(),
                main: false,
                not_own: false,
                sees_private: false,
            });
        }
        if self.books.is_empty() {
            self.books.push(BookInfo { id: LOCAL.into(), name: "Contacts".into(), read_only: false, ctag: String::new() });
        }
    }

    /// The first calendar events can be added to.
    pub fn default_calendar(&self) -> Option<&CalendarInfo> {
        self.calendars.iter().find(|c| !c.read_only)
    }

    pub fn default_book(&self) -> Option<&BookInfo> {
        let mut own = self.books.iter().filter(|b| !b.read_only);
        // The one made for contact groups alone comes last, whatever its place.
        own.clone().find(|b| b.id != GROUPS_BOOK).or_else(|| own.next())
    }

    /// Every event and instance with this uid.
    pub fn event_indices(&self, uid: &str) -> Vec<usize> {
        self.events.iter().enumerate().filter(|(_, e)| e.event.uid == uid).map(|(i, _)| i).collect()
    }
}

/// Make UIDs unique within each calendar. A calendar can hold several plain (non-recurring)
/// appointments under one UID, e.g. invitations a scheduling tool sends per date under its
/// series' UID. The engine stores events by UID, so only one survived. Such appointments get
/// `<uid>/<start>` here. Recurring masters and exceptions are untouched, and the new UID never
/// goes back to the server.
pub fn separate_shared_uids(events: &mut [StoredEvent]) {
    let mut seen: std::collections::HashMap<(String, String), usize> = std::collections::HashMap::new();
    for e in events.iter().filter(|e| e.event.recurrence_id.is_none()) {
        *seen.entry((e.calendar.clone(), e.event.uid.clone())).or_default() += 1;
    }
    let mut taken: std::collections::HashSet<(String, String)> = std::collections::HashSet::new();
    for e in events.iter_mut() {
        let shared = seen.get(&(e.calendar.clone(), e.event.uid.clone())).is_some_and(|n| *n > 1);
        if !shared || e.event.recurrence_id.is_some() || e.event.rrule.is_some() {
            continue;
        }
        let mut uid = format!("{}/{}", e.event.uid, e.event.start);
        let mut n = 1;
        while !taken.insert((e.calendar.clone(), uid.clone())) && n < 1000 {
            n += 1;
            uid = format!("{}/{}-{n}", e.event.uid, e.event.start);
        }
        e.event.uid = uid;
    }
}

#[cfg(test)]
mod shared_uid_tests {
    use super::*;

    /// Duplicates get their start appended (a counter when the start repeats too); a lone event
    /// and a recurring one in another calendar keep their UID.
    #[test]
    fn repeated_uids_get_their_start_appended() {
        let ev = |cal: &str, start: i64, rrule: Option<&str>| StoredEvent {
            calendar: cal.into(),
            event: CalEvent { uid: "series-1".into(), start, rrule: rrule.map(str::to_string), ..Default::default() },
            ..Default::default()
        };
        let mut list = vec![ev("cal", 100, None), ev("cal", 200, None), ev("cal", 100, None), ev("other", 100, Some("FREQ=WEEKLY"))];
        separate_shared_uids(&mut list);
        let uids: Vec<&str> = list.iter().map(|e| e.event.uid.as_str()).collect();
        assert_eq!(uids, ["series-1/100", "series-1/200", "series-1/100-2", "series-1"]);
        // Nothing to tell apart: unchanged.
        let mut one = vec![ev("cal", 100, None)];
        separate_shared_uids(&mut one);
        assert_eq!(one[0].event.uid, "series-1");
    }
}
