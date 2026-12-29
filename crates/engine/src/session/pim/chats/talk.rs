// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Nextcloud Talk conversations, as the engine keeps them, beside Teams' (`teams.rs`): one list
//! of the rooms of every account whose Nextcloud server chats ([`TalkChats::rows`], newest
//! first, each row's id is [`talk::row_id`]), the open room's last messages, the messages going
//! out, the invitations waiting, and what is announced of new messages (the announcer of
//! `announce.rs`, an instance of its own). Only the Talk worker (`net`, one thread for each
//! account) talks to the server and holds the copy; the engine sends it jobs and applies what it
//! reports (`apply.rs`), and its commands ask through `commands.rs`.
//!
//! The worker's events name a room by its token; the engine's rows and the window's commands by
//! `row_id(account, token)`.
//!
//! What is hostile here: everything an event carries came from a server (the worker checked it,
//! the engine still bounds it): the rooms at [`talk::MAX_ROOMS`] an account, the window at
//! [`teams::WINDOW_MAX`], the invitations and the messages of an event by count, and a name,
//! text or reason is put on one line and cut before it's announced or said. An account the
//! engine isn't running Talk for is never obeyed.

use std::collections::{HashMap, HashSet, VecDeque};

use quatrelle_model::pim::talk::{self, MAX_NAME, MAX_ROOMS, MAX_TEXT, Predefined, TalkInvitation, TalkOwn, TalkRoom};
use quatrelle_model::pim::teams::{
    Block, BlockKind, ChatFilter, ChatKind, ChatMessage, ChatRow, ChatText, Outgoing, PinnedMessage, Requote, Run, SetReminder, Status, WINDOW_MAX,
    one_line,
};

use super::super::*;
use super::announce::{Announced, Announcer, TeamsAnnouncement};

mod apply;
mod commands;
mod files;
mod finding;
mod gestures;
mod mail;
mod notices;
mod open_at;
mod own;
mod pins;
mod presence;
mod previews;
mod ringing;
mod settings;
mod sharing;
mod suggest;

pub use apply::TalkUnsent;
pub use commands::{AgentTalk, AgentTalkDoes, AgentTalkField, AgentTalkSaid, TalkLaterLeft, TalkLaters};
pub use files::{Sounds, TalkHeard, TalkParcel, TalkParcelLeft, TalkSaved, TalkSavedHow, TalkShared, TalkSharedList, TalkVoiceSent};
pub use finding::{TalkSearch, TalkSearchGroup};
pub use gestures::{OpenThread, PollMaking, Polls, TalkFollowed, Threads};
pub(crate) use mail::After;
use open_at::message_number;
pub use own::IDLE_AWAY_SECS;
pub use presence::bounded_status;
pub use ringing::{RingChange, TalkRing};
pub use settings::{Settling, TalkMembers};
pub use sharing::PrivateReply;
pub use suggest::{
    Entering, Groups, TALK_KNOWN_MAX, TALK_NEEDS_NETWORK, TALK_ONLY_ONE, TALK_SEARCH_AGAIN, TALK_TOO_LONG, TalkBegun, TalkEntering, TalkFoundPeople,
    TalkListed, TalkNoted, TalkStarted, TalkStarting,
};

/// What the module says when no account's Nextcloud server can chat.
pub const TALK_NO_CHAT: &str = "This Nextcloud server's Talk can't be used for conversations here: it needs a newer version of Talk";
/// What a command says of what the account's server, or a conversation of another, can't do.
const NOT_THERE: &str = "this Nextcloud server's Talk can't do that";
/// The most invitations kept (all accounts together).
pub const TALK_INVITATIONS_MAX: usize = 100;
/// The most messages going out kept of an account.
const OUTBOX_MAX: usize = 200;

/// The most typed texts kept for showing a message going out.
const SHOWN_MAX: usize = 50;

/// One account's Talk, as last reported.
#[derive(Default)]
struct AccountTalk {
    status: Status,
    /// Its rooms, by token.
    rooms: HashMap<String, TalkRoom>,
    /// The first listing is complete (the server answered once): news before aren't announced.
    ready: bool,
    outbox: Vec<Outgoing>,
    /// The user's own status on its server, as the worker last said.
    own: Option<TalkOwn>,
    /// Where Client Push stands, as the worker last said.
    push: Option<talk::PushState>,
    /// How far ahead its server's clock is, in seconds, as the worker last said (`apply/expiring.rs`).
    ahead: i64,
}

/// Talk's conversations in the engine: bounded windows over the worker's copy.
#[derive(Default)]
pub struct TalkChats {
    /// The worst of the accounts' states, for the module.
    pub status: Status,
    /// The rows of the list, all accounts together, favourites first, then newest activity first;
    /// at most [`talk::MAX_ROOMS`] an account. The list shows those of the `filter`
    /// ([`Session::talk_listed`]).
    pub rows: Vec<ChatRow>,
    /// Which rooms the list shows (`talk.filter`).
    pub filter: ChatFilter,
    /// The open room's row id.
    pub open: Option<String>,
    /// Its messages, in creation order, at most [`WINDOW_MAX`].
    pub window: VecDeque<ChatMessage>,
    /// The message the window is to show first, a quote's (its id), until another room opens or
    /// the window lets go of it.
    pub focus: Option<String>,
    /// What the open room says of what was asked of it, until another room opens or it is said again.
    pub note: Option<String>,
    /// The message [`Session::talk_open_at`] asked the worker for, and not answered.
    pub(super) around_ask: Option<i64>,
    /// The newest end was dropped: messages newer than the window's last aren't taken.
    pub newer_left_out: bool,
    /// There are messages before the window's first.
    pub more_before: bool,
    /// The open room's messages going out, as the worker last said them.
    pub outgoing: Vec<Outgoing>,
    /// How many messages the outboxes hold in all.
    pub unsent: u32,
    /// Where those are that weren't sent after all, for the window to say.
    unsent_late: VecDeque<TalkUnsent>,
    /// What was typed (a mention as its name) of the messages sent from here, by local id, the
    /// last [`SHOWN_MAX`]: the outbox keeps Talk's own form (`@"id"`), which isn't what is shown.
    shown: Vec<(String, String)>,
    /// How far the others have read each room, by row id, as the servers last said: the highest
    /// value seen this session (a room's mark never goes back), for the rooms that exist.
    read_marks: HashMap<String, i64>,
    /// The invitations from other servers waiting for an answer: (account, invitation).
    pub invitations: Vec<(String, TalkInvitation)>,
    /// The open room can't be written in: it is read-only, or the user has no right to write there
    /// ([`TalkChats::can_write`]).
    pub read_only: bool,
    /// The rooms whose settings are on their way to the server, by row id: what a refusal puts
    /// back (`settings.rs`).
    pub settling: HashMap<String, Settling>,
    /// The open room, once the user marked it unread: being on screen doesn't mark it read again
    /// until it is opened again (its row id).
    pub unread_kept: Option<String>,
    /// What the last creation, answer to an invitation or send refusal said went wrong, until
    /// the window takes it ([`Session::take_talk_error`]).
    error: Option<String>,
    /// A room just made, for the window once ([`Session::take_talk_created`]): its row id.
    created: Option<String>,
    /// Each account's Talk.
    accounts: HashMap<String, AccountTalk>,
    /// The accounts the worker runs for: (server, user) it was started with.
    running: HashMap<String, (String, String)>,
    /// The accounts whose user signed out of Nextcloud since their worker started: its copy of the
    /// conversations goes when it stops. Losing the sign-in any other way keeps the copy.
    pub(in crate::session) signed_out: HashSet<String>,
    /// Each running account's own id on its server, once the worker has read it (the login stands
    /// in until then).
    user_ids: HashMap<String, String>,
    /// Some account is signed in and its server can't chat, and none can.
    no_chat: bool,
    /// Creations asked and not answered: the ask's account.
    asks: HashMap<u64, String>,
    /// What a creation goes on with once the room exists (a mail written with its link), by ask.
    after: HashMap<u64, After>,
    /// The page last asked for (its `before`): asked once.
    asked_before: Option<i64>,
    scrolled_back: bool,
    /// The window is in the background, as it last said.
    background: bool,
    /// Whether the open room's last messages are on screen, as it last said.
    pub(super) end: super::common::EndShown,
    /// The room on screen when it was last noted: one coming on screen is marked read once.
    looked: Option<String>,
    /// The message the open room was last marked read up to (row id, message id).
    marked: Option<(String, i64)>,
    announcer: Announcer,
    /// The calls ringing and waiting to ring.
    ringing: ringing::Ringing,
    /// The files going down and up.
    files: files::Files,
    /// The previews of the open room's shared images.
    previews: super::previews::Previews,
    /// The open room's polls.
    pub polls: Polls,
    /// The voice messages sent and the sounds fetched.
    sounds: Sounds,
    /// The sounds agents had sent, on their way: by ask, the account and the copy that goes.
    pub(crate) agent_sounds: std::collections::BTreeMap<u64, (String, crate::agents::HeldSound)>,
    /// Who is looked for, written to, and in the conversations.
    pub groups: Groups,
    /// The last search for people to @mention.
    suggested: suggest::Suggested,
    /// What each running account's server lets be done to a message.
    gestures: HashMap<String, gestures::Can>,
    /// The gestures just handed to the worker and not yet in its outbox, drawn with the open
    /// room's messages going out.
    drawn: Vec<Outgoing>,
    /// Who reacted to a message of the open room, as the server last said, once asked for
    /// (`talk.reactors`): its row id, the message's id, the emojis with their people.
    pub reactors: Option<(String, String, Vec<talk::TalkReactors>)>,
    /// The ask of the `reactors` being waited for.
    reactors_ask: Option<u64>,
    /// The open room's participants with their presence, as the server last said: its row id
    /// and at most [`talk::MAX_PEOPLE`] people (a guest has no status). Gone when another room
    /// opens.
    pub people: Option<(String, Vec<talk::TalkPerson>)>,
    /// How many participants the open room has, those not in `people` included; 0 until its
    /// server has said.
    pub people_count: u32,
    /// The ready-made status messages last asked for (`talk.predefinedStatuses`): the ask, the
    /// account asked and the list, empty until the answer comes; at most
    /// [`talk::MAX_PREDEFINED`].
    pub predefined: Option<(u64, String, Vec<Predefined>)>,
    /// The ask of the `predefined` being waited for.
    predefined_ask: Option<u64>,
    /// The accounts whose server has the user status app.
    status_apps: HashSet<String>,
    /// Status changes asked and not answered: the ask's account.
    status_asks: HashMap<u64, String>,
    /// The window has been quiet for [`IDLE_AWAY_SECS`]: the workers were told.
    away: bool,
    /// What the user searches the conversations for, and what each account's server found; it
    /// stays while the user opens a conversation, until it is closed.
    pub search: Option<TalkSearch>,
    /// The search each account's worker is asked for, and not answered: the ask and when it was
    /// asked (the clock's seconds).
    search_flights: HashMap<String, (u64, i64)>,
    /// The open room's pinned messages once its worker said them: its row id and the list, the
    /// last pinned first, at most `MAX_PINNED`.
    pub pinned: Option<(String, Vec<PinnedMessage>)>,
    /// The reminders set from here and not yet due, of every account, the soonest first; their
    /// `room` is the row id. A change shows at once; the workers' word stands.
    pub reminders_here: Vec<SetReminder>,
    /// The reminders whose time has come, of every account, the oldest first; `room`: the row id.
    pub reminders_due: Vec<SetReminder>,
    /// What each account's worker last said of its reminders (set here, due), rooms as row ids.
    reminders_said: HashMap<String, (Vec<SetReminder>, Vec<SetReminder>)>,
    /// What each account's notifications of the reminders due say of them: who wrote the message.
    reminder_notes: HashMap<String, Vec<notices::ReminderNote>>,
    /// A private reply prepared for someone no conversation of two is listed with, waiting for
    /// the user's Send (`talk.sendPrivately`); it goes when another room opens.
    pub private_reply: Option<PrivateReply>,
    /// The private replies handed to a worker and not answered: local id, account, user, name.
    private_sends: Vec<(String, String, String, String)>,
    /// A room opened with a text for its box (forwarded, a private reply's quote): its row id and
    /// the text, taken once by the screen ([`Session::take_talk_prepared`]).
    prepared: Option<(String, String)>,
    /// The files going together, with their words.
    parcels: files::Parcels,
    /// The messages that wait to be sent later.
    pub(crate) laters: commands::Laters,
    /// What was shared in the open room.
    pub shared: TalkShared,
    /// The rooms' settings being changed.
    rulings: settings::Rulings,
    /// The open conversations found, and one being joined.
    pub entering: Entering,
    /// The rooms' avatars.
    avatars: previews::Avatars,
    /// The conversations' threads, where they are kept apart.
    pub threads: Threads,
    /// The thread open beside the open room's messages.
    pub thread: Option<OpenThread>,
    /// The threads the user follows.
    pub followed: TalkFollowed,
}

/// How bad a status is, for the module to show the worst.
fn badness(s: &Status) -> u8 {
    match s {
        Status::SignedOut => 0,
        Status::UpToDate => 1,
        Status::SigningIn | Status::Copying { .. } => 2,
        Status::NoKeychain => 3,
        Status::Offline => 4,
        Status::SignInAgain | Status::PermissionMissing { .. } => 5,
        Status::Failed { .. } => 6,
    }
}

/// A row's place in the list: favourites first, then newest activity first, then by id.
fn order(r: &ChatRow) -> (bool, std::cmp::Reverse<i64>, &str) {
    (!r.favorite, std::cmp::Reverse(r.at.unwrap_or(i64::MIN)), r.id.as_str())
}

/// A message's place in the window: by creation, then by id.
fn place(m: &ChatMessage) -> (i64, &str) {
    (m.created, m.id.as_str())
}

impl TalkChats {
    /// The rail's badge: unread messages of the rooms; none at 0, `99+` past 99.
    pub fn unread_badge(&self) -> Option<String> {
        let n = self.rows.iter().fold(0u64, |n, r| n.saturating_add(u64::from(r.unread)));
        match n {
            0 => None,
            1..=99 => Some(n.to_string()),
            _ => Some("99+".into()),
        }
    }

    /// A row, by its id.
    pub fn row(&self, id: &str) -> Option<&ChatRow> {
        self.rows.iter().find(|r| r.id == id)
    }

    /// The last message of room `id` (a row id) that everyone has read, as far as the servers said
    /// this session; 0 when none is known.
    pub fn read_mark(&self, id: &str) -> i64 {
        self.read_marks.get(id).copied().unwrap_or(0)
    }

    /// A room as the server lists it (its notification level, a mention in what is unread, the
    /// lobby, the last message read), by its row id.
    pub fn room(&self, id: &str) -> Option<&TalkRoom> {
        let (account, token) = talk::split_row_id(id)?;
        self.accounts.get(account)?.rooms.get(token)
    }

    /// Whether the user can write in room `id` (a row id): one listed, not read-only and, where the
    /// server says who may (`chat-permission`), one they may write in. A waiting room is another
    /// matter: it says itself what it lets.
    pub fn can_write(&self, id: &str) -> bool {
        let Some((account, _)) = talk::split_row_id(id) else { return false };
        let by_right = self.gestures.get(account).is_some_and(|c| c.writing_is_a_right);
        self.room(id).is_some_and(|r| r.can_write(by_right))
    }

    /// Whether the open room is one the user can't write in.
    fn shut(&self) -> bool {
        self.open.as_deref().is_some_and(|o| self.room(o).is_some() && !self.can_write(o))
    }

    /// The account a row is of.
    pub fn account_of<'a>(&self, id: &'a str) -> Option<&'a str> {
        talk::split_row_id(id).map(|(a, _)| a)
    }

    /// Whether the worker runs for this account.
    pub fn runs_for(&self, account: &str) -> bool {
        self.running.contains_key(account)
    }

    /// The module's status again: the worst of the accounts', or why none chats.
    fn recompute(&mut self) {
        let worst = self.accounts.iter().filter(|(a, _)| self.running.contains_key(*a)).map(|(_, a)| a.status.clone()).max_by_key(badness);
        self.status = match worst {
            Some(s) => s,
            None if self.no_chat => Status::Failed { why: TALK_NO_CHAT.to_string() },
            None => Status::SignedOut,
        };
    }

    /// The rows made again from the accounts' rooms.
    fn remake_rows(&mut self) {
        let mut rows: Vec<ChatRow> = Vec::new();
        for (account, a) in &self.accounts {
            if !self.running.contains_key(account) {
                continue;
            }
            for room in a.rooms.values() {
                rows.push(row_of(account, room));
            }
        }
        rows.sort_by(|a, b| order(a).cmp(&order(b)));
        self.rows = rows;
        // The open room's flags follow its row.
        self.read_only = self.shut();
    }

    /// The open room's messages going out, from the accounts' outboxes.
    fn remake_outgoing(&mut self) {
        let open = self.open.clone();
        self.outgoing = self.accounts.values().flat_map(|a| a.outbox.iter()).filter(|o| Some(&o.chat) == open.as_ref()).cloned().collect();
        // What was just handed over shows until the worker lists it.
        let held: Vec<Outgoing> =
            self.drawn.iter().filter(|d| Some(&d.chat) == open.as_ref() && !self.outgoing.iter().any(|o| o.local == d.local)).cloned().collect();
        self.outgoing.extend(held);
        for o in &mut self.outgoing {
            if let Some((_, typed)) = self.shown.iter().find(|(l, _)| *l == o.local) {
                o.body = ChatText {
                    blocks: typed
                        .split('\n')
                        .map(|l| Block { kind: BlockKind::Paragraph, runs: vec![Run { text: l.to_string(), ..Run::default() }] })
                        .collect(),
                };
            }
        }
        self.share_outgoing();
        self.unsent = u32::try_from(self.accounts.values().map(|a| a.outbox.len()).sum::<usize>()).unwrap_or(u32::MAX);
    }

    /// Keep what was typed for the message `local`, to show it while it is going out.
    pub(super) fn keep_shown(&mut self, local: &str, typed: &str) {
        self.shown.retain(|(l, _)| l != local);
        self.shown.push((local.to_string(), typed.chars().take(MAX_TEXT).collect()));
        let extra = self.shown.len().saturating_sub(SHOWN_MAX);
        self.shown.drain(..extra);
    }

    /// `room` (a row id, or none) is now on screen: its window begins empty, filled by what the
    /// worker sends.
    fn open_room(&mut self, room: Option<String>) {
        self.open = room;
        self.unread_kept = None;
        self.window.clear();
        self.newer_left_out = false;
        self.focus = None;
        self.note = None;
        self.around_ask = None;
        self.more_before = false;
        self.scrolled_back = false;
        self.asked_before = None;
        self.marked = None;
        self.suggested = Default::default();
        self.reactors = None;
        self.reactors_ask = None;
        self.people = None;
        self.people_count = 0;
        self.pinned = None;
        self.private_reply = None;
        self.polls = Default::default();
        self.shared = Default::default();
        self.drop_thread();
        self.threads.room_opened();
        self.forget_previews();
        self.remake_outgoing();
        self.read_only = self.shut();
    }

    /// The page before the window to ask for, unless it was asked already: its `before`.
    pub(crate) fn older_page(&mut self) -> Option<i64> {
        let before: i64 = self.window.front()?.id.parse().ok()?;
        if self.asked_before == Some(before) {
            return None;
        }
        self.asked_before = Some(before);
        self.scrolled_back = true;
        Some(before)
    }

    /// Messages that changed elsewhere: each replaces the window's message of the same id. A
    /// message the window doesn't have is dropped, never inserted.
    fn take_changes(&mut self, token: &str, messages: Vec<ChatMessage>) {
        // A deletion or an edit reaches the quotes of the message, wherever the message is.
        let requote = Requote::of(messages.iter().filter(|m| m.chat == token));
        self.shared.take_changes(token, &messages, &requote);
        if !requote.is_empty() {
            self.window.iter_mut().for_each(|w| {
                requote.apply(w);
            });
            self.thread_messages_mut().for_each(|w| {
                requote.apply(w);
            });
        }
        for m in messages {
            if m.chat != token || m.id.is_empty() || m.id.len() > quatrelle_model::pim::teams::MAX_ID {
                continue;
            }
            if let Some(w) = self.thread_messages_mut().find(|w| w.id == m.id) {
                *w = m.clone().in_place_of(w);
            }
            if let Some(w) = self.window.iter_mut().find(|w| w.id == m.id) {
                *w = m.in_place_of(w);
            }
        }
    }

    /// Messages into the window ([`put_in`]).
    fn take_messages(&mut self, token: &str, messages: Vec<ChatMessage>, older: bool) {
        put_in(&mut self.window, &mut self.newer_left_out, self.scrolled_back, token, messages, older);
    }
}

/// Messages into `window`, each in its place by creation (an edit replaces its message). Past
/// [`WINDOW_MAX`] the far end goes: the newest when the user went back through the history
/// (`scrolled_back`; it is then `newer_left_out`), else the oldest.
pub(super) fn put_in(
    window: &mut VecDeque<ChatMessage>,
    newer_left_out: &mut bool,
    scrolled_back: bool,
    token: &str,
    messages: Vec<ChatMessage>,
    older: bool,
) {
    for m in messages {
        if m.chat != token || m.id.is_empty() || m.id.len() > quatrelle_model::pim::teams::MAX_ID {
            continue;
        }
        if let Some(i) = window.iter().position(|w| w.id == m.id) {
            match window.get_mut(i) {
                Some(w) if w.created == m.created => {
                    *w = m;
                    continue;
                }
                _ => {
                    window.remove(i);
                }
            }
        } else if *newer_left_out && !older && window.back().is_some_and(|last| place(&m) > place(last)) {
            continue;
        }
        let at = window.partition_point(|w| place(w) < place(&m));
        window.insert(at, m);
    }
    while window.len() > WINDOW_MAX {
        if scrolled_back {
            window.pop_back();
            *newer_left_out = true;
        } else {
            window.pop_front();
        }
    }
}

/// A room's row.
fn row_of(account: &str, r: &TalkRoom) -> ChatRow {
    ChatRow {
        id: talk::row_id(account, &r.token),
        name: one_line(&r.name),
        kind: r.kind.clone(),
        last_line: r.preview.as_ref().map(|p| one_line(&p.text)).unwrap_or_default(),
        last_external: false,
        at: Some(r.last_activity.saturating_mul(1000)),
        unread: r.unread,
        hidden: false,
        left: false,
        unreadable: false,
        external: r.federated,
        members: 0,
        // The other person of a conversation of two: where a private reply to them goes.
        person: r.peer.clone().filter(|_| r.kind == ChatKind::OneOnOne),
        call: r.call,
        unchecked: false,
        federated: r.federated,
        source: Some(account.to_string()),
        favorite: r.favorite,
        archived: r.archived,
        muted: r.notification_level == 3,
        link: None,
        foreign: false,
        join_url: None,
        stranger: false,
        members_said: false,
        people: Vec::new(),
    }
}

impl Session {
    /// Where the account's Client Push stands, once its worker said; none when Talk isn't run
    /// for it.
    pub fn talk_push(&self, account: &str) -> Option<talk::PushState> {
        self.talk_chats.accounts.get(account)?.push
    }

    /// The account's user on its Nextcloud: their own id when the server said it, the login they
    /// signed in with until then. Their messages are the ones whose author it is.
    pub fn talk_user(&self, account: &str) -> Option<&str> {
        self.talk_chats.user_ids.get(account).map(String::as_str).or_else(|| self.nextcloud_user(account))
    }

    /// Whether some account has a Nextcloud server it is signed in to: the Talk module is shown
    /// (it says why when that server can't chat).
    pub fn talk_available(&self) -> bool {
        self.accounts.iter().any(|a| a.config.nextcloud.is_some() && self.nextcloud_signed_in(&a.config.id)) || self.sample_talk().is_some()
    }

    /// At start, and once the settings are read: a worker for each account signed in to a
    /// Nextcloud server that chats (it goes on with what it kept).
    pub fn talk_start(&mut self) {
        self.talk_chats.running.clear();
        self.talk_chats.user_ids.clear();
        self.talk_reconcile();
    }

    /// The workers made to match the accounts: one started for an account signed in to a server
    /// that chats and not running (or running for another server or user), one stopped, its copy
    /// forgotten when signed out, for an account that isn't.
    pub(crate) fn talk_reconcile(&mut self) {
        let mut wanted: Vec<(String, String, String)> = Vec::new();
        let (mut connected, mut without) = (0usize, 0usize);
        self.talk_chats.gestures = self
            .accounts
            .iter()
            .filter_map(|a| {
                let c = self.nextcloud.accounts.get(&a.config.id)?.caps.as_ref()?;
                let can = gestures::Can {
                    reactions: c.reactions,
                    edit: c.edit_messages,
                    delete: c.delete_messages,
                    delete_old: c.delete_messages_unlimited,
                    writing_is_a_right: c.chat_permission,
                    threads: c.threads,
                };
                Some((a.config.id.clone(), can))
            })
            .collect();
        self.talk_chats.status_apps = self
            .accounts
            .iter()
            .filter(|a| self.nextcloud.accounts.get(&a.config.id).and_then(|n| n.caps.as_ref()).is_some_and(|c| c.user_status))
            .map(|a| a.config.id.clone())
            .collect();
        for a in &self.accounts {
            let (Some(base), Some(user)) = (a.config.nextcloud.clone(), self.nextcloud_user(&a.config.id).map(str::to_string)) else { continue };
            connected += 1;
            match self.nextcloud.accounts.get(&a.config.id).and_then(|n| n.caps.as_ref()) {
                Some(c) if c.chat => wanted.push((a.config.id.clone(), base, user)),
                Some(_) => without += 1,
                None => {}
            }
        }
        wanted.extend(self.sample_talk());
        // Its copy is forgotten for a server left (another one, none, the account gone) or a
        // sign-out the user asked for; a sign-in lost (a token turned down, an app password
        // revoked) keeps it, as an expired connection does.
        let gone: Vec<(String, bool)> = self
            .talk_chats
            .running
            .iter()
            .filter(|(id, _)| !wanted.iter().any(|(w, _, _)| w == *id))
            .map(|(id, (base, _))| {
                let same_server = self.accounts.iter().any(|a| a.config.id == *id && a.config.nextcloud.as_deref() == Some(base.as_str()));
                (id.clone(), !same_server || self.talk_chats.signed_out.contains(id))
            })
            .collect();
        for (account, forget) in gone {
            self.talk_chats.signed_out.remove(&account);
            self.talk_chats.running.remove(&account);
            self.talk_chats.user_ids.remove(&account);
            self.talk_chats.accounts.remove(&account);
            self.talk_chats.invitations.retain(|(a, _)| *a != account);
            self.talk_chats.status_asks.retain(|_, a| *a != account);
            self.talk_chats.settling.retain(|row, _| talk::split_row_id(row).is_none_or(|(a, _)| a != account));
            self.talk_search_forget(&account);
            self.talk_chats.forget_shared(&account);
            self.talk_chats.sounds.forget(&account);
            self.talk_parcels_stopped(&account);
            self.talk_chats.laters.forget_account(&account);
            self.talk_chats.rulings.forget_account(&account);
            self.talk_chats.entering.forget_account(&account);
            self.talk_chats.avatars.forget_account(&account);
            self.talk_chats.threads.forget_account(&account);
            self.talk_chats.followed.forget_account(&account);
            if forget {
                self.talk_chats.groups.left(&account);
            } else {
                self.talk_chats.groups.forget(&account);
            }
            if self.talk_chats.predefined.as_ref().is_some_and(|(_, a, _)| *a == account) {
                self.talk_chats.predefined = None;
                self.talk_chats.predefined_ask = None;
            }
            if self.talk_chats.open.as_deref().and_then(talk::split_row_id).is_some_and(|(a, _)| a == account) {
                self.talk_chats.open_room(None);
            }
            self.push_job(Job::Talk { job: talk::Job::Stop { account, forget } });
        }
        for (account, base, user) in wanted {
            let threads = self.talk_chats.threads_on(&account);
            let changed = self.talk_chats.threads.changes(&account, threads);
            if self.talk_chats.running.get(&account) == Some(&(base.clone(), user.clone())) {
                // Its server has threads now, or no longer: the worker goes on, and is told.
                if changed {
                    if !threads {
                        self.talk_threads_lost(&account);
                    }
                    let open = self.talk_chats.open.as_deref().and_then(talk::split_row_id).is_some_and(|(a, _)| a == account);
                    self.push_job(Job::Talk { job: talk::Job::Start { account, base, user, threads } });
                    // Its messages are said as they are now: whole, or without its threads' replies.
                    if open {
                        self.talk_say_again();
                    }
                }
                continue;
            }
            self.talk_chats.signed_out.remove(&account);
            self.talk_chats.running.insert(account.clone(), (base.clone(), user.clone()));
            self.talk_chats.user_ids.remove(&account);
            self.talk_chats.groups.begins(&account, &base, &user);
            // A worker starts knowing nothing of its push: it says when it does.
            self.talk_chats.accounts.entry(account.clone()).or_default().push = None;
            self.push_job(Job::Talk { job: talk::Job::Start { account: account.clone(), base, user, threads } });
            // A worker starts knowing nothing of the window: told again if it is quiet.
            if self.talk_chats.away {
                self.push_job(Job::Talk { job: talk::Job::Idle { account, away: true } });
            }
        }
        self.talk_chats.no_chat = without > 0 && self.talk_chats.running.is_empty() && connected == without;
        self.talk_chats.remake_rows();
        self.talk_chats.remake_outgoing();
        self.talk_chats.recompute();
        self.talk_fallback();
    }

    /// The Talk module left for Mail while no account is signed in to a Nextcloud server.
    pub(crate) fn talk_fallback(&mut self) {
        if self.module == Module::Talk && !self.talk_available() {
            self.module = Module::Mail;
        }
    }

    /// The open room's link on its server, to join its call or copy ([`Session::talk_link_of`]).
    pub fn talk_link(&self) -> Option<String> {
        self.talk_link_of(self.talk_chats.open.as_deref()?)
    }

    /// Whether `room` (a row id) is on screen, looked at: open in the Talk module, in a window
    /// with the focus.
    fn talk_on_screen(&self, room: &str) -> bool {
        self.module == Module::Talk && !self.talk_chats.background && self.talk_chats.open.as_deref() == Some(room)
    }

    /// Whether the window has the focus, as it says each frame. The open room come on screen
    /// since the last frame, whichever way, is marked read up to the last message of its window,
    /// and its news waiting aren't announced; the worker is told when the focus changes.
    pub fn talk_focus(&mut self, focused: bool) {
        let changed = self.talk_chats.background == focused;
        self.talk_chats.background = !focused;
        if changed
            && let Some((account, token)) = self.talk_chats.open.as_deref().and_then(talk::split_row_id).map(|(a, t)| (a.to_string(), t.to_string()))
        {
            self.push_job(Job::Talk { job: talk::Job::Open { account, room: Some(token), focused } });
        }
        self.talk_came_on_screen();
        self.talk_mark_thread_seen();
    }

    /// The room on screen noted: one come on screen since it was last noted has its news waiting
    /// forgotten and is marked read, once for its coming.
    pub(crate) fn talk_came_on_screen(&mut self) {
        let on = self.talk_chats.open.clone().filter(|o| self.talk_seen(o));
        if on == self.talk_chats.looked {
            return;
        }
        self.talk_chats.looked.clone_from(&on);
        if let Some(room) = on {
            self.talk_chats.announcer.forget(&room);
            self.talk_forget_seen();
            self.talk_mark_window_read();
        }
    }

    /// The open room marked read up to its window's last message, or the last one known when that is a
    /// thread's reply (the server counts those too), when it's on screen and that message is past the
    /// room's mark (once for each last message). A window that stops short of
    /// the newest (opened at a quote or a search's result, or gone far back) marks nothing: its end
    /// can be under the mark, which Talk would take and so make the newer messages unread again.
    /// Nor does the room the user marked unread, until it is opened again, nor one that its thread
    /// hides, nor one being said again, some of whose messages may not be shown yet.
    pub(crate) fn talk_mark_window_read(&mut self) {
        let Some(room) = self.talk_chats.open.clone().filter(|o| self.talk_seen(o)) else { return };
        let partly = self.talk_chats.newer_left_out || self.talk_chats.threads.retelling;
        if partly || self.talk_chats.unread_kept.as_deref() == Some(room.as_str()) {
            return;
        }
        let Some(last) = self.talk_chats.window.back().and_then(|m| m.id.parse::<i64>().ok()) else { return };
        let last = last.max(self.talk_chats.threads.up_to(&room));
        let unread = self.talk_chats.room(&room).is_some_and(|r| r.last_read < last);
        if unread && self.talk_chats.marked != Some((room.clone(), last)) {
            self.talk_chats.marked = Some((room.clone(), last));
            self.talk_send_mark_read(&room, last);
        }
    }

    pub(crate) fn talk_send_mark_read(&mut self, room: &str, last: i64) {
        if let Some((account, token)) = talk::split_row_id(room).map(|(a, t)| (a.to_string(), t.to_string())) {
            self.push_job(Job::Talk { job: talk::Job::MarkRead { account, room: token, last } });
        }
    }

    /// What went wrong with the last creation or answer, once.
    pub fn take_talk_error(&mut self) -> Option<String> {
        self.talk_chats.error.take()
    }

    /// The row of a room just made, once, for the window to show.
    pub fn take_talk_created(&mut self) -> Option<String> {
        self.talk_chats.created.take()
    }

    /// The announcements due, for the window to show (it takes them each frame). None while
    /// notifications are off or Do not disturb holds: what was held is then forgotten.
    pub fn take_talk_announcements(&mut self) -> Vec<TeamsAnnouncement> {
        if !self.prefs.chat_notify(ChatService::Talk).show {
            self.talk_chats.announcer = Announcer::default();
            return Vec::new();
        }
        if self.silence().is_some() {
            self.talk_chats.announcer.hush();
            return Vec::new();
        }
        self.talk_forget_seen();
        let looked_at = self.talk_chats.open.clone().filter(|o| self.talk_seen(o));
        self.talk_chats.announcer.release(self.clock.now, looked_at.as_deref());
        self.talk_chats.announcer.queue.drain(..).collect()
    }

    /// When the next announcement held is due, in Unix seconds (the window looks again then).
    pub fn talk_next_announcement(&self) -> Option<i64> {
        if !self.prefs.chat_notify(ChatService::Talk).show {
            return None;
        }
        self.talk_chats.announcer.next_due(self.clock.now)
    }
}

/// A name or text of a room as it's kept: on one line and bounded.
fn bounded_name(s: &str) -> String {
    one_line(s).chars().take(MAX_NAME).collect()
}

/// The name a notification's actor is shown by: bounded, and for an account of another server
/// followed by that server in brackets (a stranger's name can read like a colleague's). Empty when
/// the actor has no name to show.
fn actor_name(a: &quatrelle_model::pim::talk::NoteActor) -> String {
    let name = bounded_name(&a.name);
    match a.federated.as_deref().map(bounded_name).filter(|s| !s.is_empty()) {
        Some(server) if !name.is_empty() => format!("{name} ({server})"),
        _ => name,
    }
}

/// The invitations an event gives, bounded.
fn bounded_invitations(account: &str, given: Vec<TalkInvitation>, others: &[(String, TalkInvitation)]) -> Vec<(String, TalkInvitation)> {
    let mut out: Vec<(String, TalkInvitation)> = others.iter().filter(|(a, _)| a != account).cloned().collect();
    for i in given {
        if out.len() >= TALK_INVITATIONS_MAX {
            break;
        }
        let i =
            TalkInvitation { room: bounded_name(&i.room), inviter: bounded_name(&i.inviter), server: i.server.chars().take(MAX_NAME).collect(), ..i };
        out.push((account.to_string(), i));
    }
    out
}
