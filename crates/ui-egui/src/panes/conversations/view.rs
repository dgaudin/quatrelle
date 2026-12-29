// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the chat screen reads of a service: [`ChatView`]. The list, the open chat's messages and
//! the box to write in are drawn from this view and ask for their changes by the service's own
//! commands ([`Service::cmd`]), so that every service uses the same screen. What only one has
//! (Graph's members, photos, presence, teams and channels, meetings, the sign-in, the search, a new
//! conversation from the address book; Talk's rooms, threads and polls) keeps reading that service's
//! state, behind the matching [`Abilities`] flag or a `match` that names every service.

use std::collections::{HashMap, VecDeque};

use quatrelle_engine::mime::Typed;
use quatrelle_engine::model::NextcloudCaps;
use quatrelle_engine::model::pim::teams::{ChatKind, ChatMessage, ChatRow, Member, Outgoing, Presence, Status, ThreadSummary};
use quatrelle_engine::model::pim::webex::{self, MayWrite};
use quatrelle_engine::{ChatMembers, ChatService, Session, chat_change_in};
use serde_json::{Value, json};

use crate::Action;

/// The prefix of the id the box edits a Talk message still going out by (as the worker reads it).
pub(super) const LOCAL: &str = "local:";

/// The service a chat is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Service {
    Teams,
    Talk,
    Webex,
}

/// The commands the screen asks of Talk, by verb: the same, `Action::Run` takes names that live
/// for the whole run.
const TALK_COMMANDS: &[&str] = &[
    "talk.send",
    "talk.older",
    "talk.open",
    "talk.discard",
    "talk.retry",
    "talk.accept",
    "talk.decline",
    "talk.link",
    "talk.joinCall",
    "talk.create",
    "talk.download",
    "talk.preview",
    "talk.attach",
    "talk.mentionsFor",
    "talk.react",
    "talk.edit",
    "talk.delete",
    "talk.reactors",
    "talk.openAt",
    "talk.setRead",
    "talk.setFavorite",
    "talk.setNotify",
    "talk.setCalls",
    "talk.setArchived",
    "talk.rename",
    "talk.describe",
    "talk.clearHistory",
    "talk.leave",
    "talk.deleteConversation",
    "talk.mailLink",
    "talk.filter",
    "talk.sendPrivately",
    "talk.poll",
    "talk.createPoll",
    "talk.vote",
    "talk.closePoll",
    "talk.sendVoice",
    "talk.listen",
    "talk.people",
    "talk.startWith",
    "talk.members",
    "talk.addPeople",
    "talk.removePerson",
    "talk.setModerator",
    "talk.sendFiles",
    "talk.shared",
    "talk.scheduled",
    "talk.schedule",
    "talk.reschedule",
    "talk.unschedule",
    "talk.configure",
    "talk.openRooms",
    "talk.joinRoom",
    "talk.note",
    "talk.avatar",
    "talk.threads",
    "talk.followedThreads",
    "talk.openThread",
    "talk.closeThread",
    "talk.olderInThread",
    "talk.startThread",
    "talk.renameThread",
    "talk.notifyThread",
];

/// The commands the screen asks of Teams, by verb: `Action::Run` takes names that live for the
/// whole run.
const TEAMS_COMMANDS: &[&str] = &[
    "teams.send",
    "teams.edit",
    "teams.delete",
    "teams.react",
    "teams.older",
    "teams.open",
    "teams.picture",
    "teams.openFile",
    "teams.discard",
    "teams.retry",
    "teams.visible",
];

/// The commands the screen asks of Webex, by verb: `Action::Run` takes names that live for the whole
/// run.
const WEBEX_COMMANDS: &[&str] = &[
    "webex.send",
    "webex.edit",
    "webex.delete",
    "webex.retry",
    "webex.discard",
    "webex.open",
    "webex.older",
    "webex.visible",
    "webex.filter",
    "webex.setRead",
    "webex.setFavorite",
    "webex.setNotify",
    "webex.mute",
    "webex.people",
    "webex.startWith",
    "webex.download",
    "webex.preview",
    "webex.openInWebex",
    "webex.call",
];

impl Service {
    /// The id of this service's command for `verb` ("send" is "teams.send" or "talk.send").
    pub(crate) fn cmd(self, verb: &str) -> String {
        format!("{}.{verb}", self.chat_service().code())
    }

    /// The engine's name of the service.
    pub(crate) fn chat_service(self) -> ChatService {
        match self {
            Service::Teams => ChatService::Teams,
            Service::Talk => ChatService::Talk,
            Service::Webex => ChatService::Webex,
        }
    }

    /// Whether `a` and `b` are the same person's id: Graph writes one in either case, Talk takes a user's
    /// whatever its capitals, and Webex's are told apart by them.
    pub(crate) fn same_id(self, a: &str, b: &str) -> bool {
        match self {
            Service::Teams | Service::Talk => a.eq_ignore_ascii_case(b),
            Service::Webex => a == b,
        }
    }

    /// The member with the id `id` ([`Service::same_id`]).
    pub(crate) fn member<'m>(self, members: &'m ChatMembers, id: &str) -> Option<&'m Member> {
        let found = members.get(id)?;
        if self.same_id(&found.user_id, id) {
            return Some(found);
        }
        // Another's, found whatever its capitals: theirs may be further on.
        members.iter().find(|m| self.same_id(&m.user_id, id))
    }

    /// Whether people without an account write in its conversations, under a name of their own
    /// choosing: they are then marked as guests wherever they are named.
    pub(crate) fn has_guests(self) -> bool {
        match self {
            // Everyone in a space has an account of Webex's, their name what it says.
            Service::Teams | Service::Webex => false,
            Service::Talk => true,
        }
    }

    /// The action asking this service's command for `verb`, when the screen knows it for the
    /// service (nothing otherwise: an unknown verb is never run).
    pub(crate) fn act(self, verb: &str, params: Value) -> Option<Action> {
        let id = self.cmd(verb);
        let known = match self {
            Service::Teams => TEAMS_COMMANDS,
            Service::Talk => TALK_COMMANDS,
            Service::Webex => WEBEX_COMMANDS,
        };
        let name = known.iter().copied().find(|c| *c == id)?;
        Some(Action::Run(name, params))
    }
}

/// What a service lets the screen offer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Abilities {
    /// A message can be answered with a quote (Talk's `replyTo`).
    pub reply: bool,
    /// A quote's message the window doesn't hold can be gone to (Talk's `chat-get-context`).
    pub context: bool,
    pub react: bool,
    pub edit: bool,
    pub delete: bool,
    pub mention: bool,
    pub attach: bool,
    pub new_chat: bool,
    pub presence: bool,
    pub search: bool,
    pub pictures: bool,
    pub open_in_web: bool,
    pub meetings: bool,
    /// Threads are apart from the conversation: the first message of one leads to it.
    pub threads: bool,
    /// What is written can be in bold and in italic.
    pub rich: bool,
    /// How what is written goes is chosen at the box (the clock's menu: later, notifying no one), and
    /// voice messages are recorded there; files and what goes later have commands of their own.
    pub rooms: bool,
    /// What goes out is named by its local id alone, not by its number in the outbox.
    pub local_ids: bool,
    /// The words of a message still going out can be edited.
    pub edit_waiting: bool,
    /// The images shared have previews, which come without a click.
    pub previews: bool,
    /// A reaction can be any emoji, not only the quick ones.
    pub more_reactions: bool,
    /// The words of a message that wasn't sent can be copied from under it.
    pub copy_unsent: bool,
}

impl Abilities {
    /// What Teams offers: all of it.
    pub(crate) const TEAMS: Abilities = Abilities {
        reply: false,
        context: false,
        react: true,
        edit: true,
        delete: true,
        mention: true,
        attach: true,
        new_chat: true,
        presence: true,
        search: true,
        pictures: true,
        open_in_web: true,
        meetings: true,
        threads: false,
        rich: true,
        rooms: false,
        local_ids: false,
        edit_waiting: false,
        previews: false,
        more_reactions: false,
        copy_unsent: false,
    };

    /// What Talk offers: reading and writing words, the server's suggestions of who to mention, files shared both ways (`talk.attach`,
    /// `talk.download`), and opening its call on the server's page.
    pub(crate) const TALK: Abilities = Abilities {
        reply: true,
        context: false,
        react: false,
        edit: false,
        delete: false,
        mention: true,
        attach: true,
        new_chat: false,
        presence: false,
        search: false,
        pictures: false,
        open_in_web: false,
        meetings: false,
        threads: false,
        rich: false,
        rooms: true,
        local_ids: true,
        edit_waiting: true,
        previews: true,
        more_reactions: true,
        copy_unsent: true,
    };

    /// What Webex offers: words written with their looks, answered, edited and deleted, people mentioned,
    /// a new conversation of two; files once they can be sent, and the images shared. It says nothing here of reactions, of who
    /// is there, nor of who read.
    pub(crate) const WEBEX: Abilities = Abilities {
        reply: true,
        context: false,
        react: false,
        edit: true,
        delete: true,
        mention: true,
        attach: webex::ATTACH,
        new_chat: true,
        presence: false,
        search: false,
        pictures: false,
        open_in_web: false,
        meetings: false,
        threads: false,
        rich: true,
        rooms: false,
        local_ids: true,
        edit_waiting: false,
        previews: true,
        more_reactions: false,
        copy_unsent: true,
    };
}

impl Abilities {
    /// What Talk offers on an account's server: the base ([`Abilities::TALK`]) and what its
    /// capabilities add (reactions, edits, deletions, a message's context); none of them while the
    /// server's capabilities aren't known.
    pub(crate) fn talk(caps: Option<&NextcloudCaps>) -> Abilities {
        let Some(c) = caps else { return Abilities::TALK };
        Abilities { react: c.reactions, edit: c.edit_messages, delete: c.delete_messages, context: c.chat_context, ..Abilities::TALK }
    }
}

/// A service's chats as the screen reads them.
pub(crate) struct ChatView<'a> {
    pub service: Service,
    pub status: &'a Status,
    /// The rows of the list, already filtered and in the order they are shown.
    pub rows: Vec<&'a ChatRow>,
    pub open: Option<&'a str>,
    pub window: &'a VecDeque<ChatMessage>,
    pub newer_left_out: bool,
    pub outgoing: &'a [Outgoing],
    /// How many messages wait to go out, all chats together.
    pub unsent: u32,
    pub read_only: bool,
    pub can: Abilities,
    /// The people's presence, by user id, where the list shows it.
    pub presence: Option<&'a HashMap<String, Presence>>,
    /// How far the others have read the open room, when its server says it (Talk's
    /// `chat-read-status`): the user's own messages carry a tick, two once read. None: no ticks.
    pub read_mark: Option<i64>,
    /// Who that mark speaks of, when it can be said (`read_marks.rs`).
    pub read_by: Option<ReadBy<'a>>,
    /// How far they are known to have read, which may be under that mark: past it, it may be the user's
    /// own reading.
    pub read_by_to: i64,
    /// The threads known of the open conversation, the most recently active first; none where they
    /// aren't apart from it ([`Abilities::threads`]).
    pub threads: &'a [ThreadSummary],
    /// The thread it shows in the conversation's stead: `window`, `newer_left_out` and `outgoing` are
    /// then the thread's.
    pub thread: Option<ThreadView<'a>>,
}

/// The thread a [`ChatView`] is of.
#[derive(Clone)]
pub(crate) struct ThreadView<'a> {
    /// The id of its first message, which names it.
    pub root: String,
    pub summary: &'a ThreadSummary,
    /// Its first message, over the replies; none while it isn't known, or once it is gone.
    pub head: Option<&'a ChatMessage>,
    pub loading: bool,
    /// The reply it was opened at (its id).
    pub focus: Option<&'a str>,
    /// Why it isn't all here, in the interface's words.
    pub note: Option<String>,
}

/// Who has read as far as a room's mark says.
pub(crate) enum ReadBy<'a> {
    /// The other person of a conversation of two: its row.
    Person(&'a ChatRow),
    /// Everyone in a group.
    Everyone,
}

impl<'a> ReadBy<'a> {
    fn of(row: &'a ChatRow) -> Option<ReadBy<'a>> {
        match row.kind {
            ChatKind::OneOnOne => Some(ReadBy::Person(row)),
            ChatKind::Group | ChatKind::Public | ChatKind::Meeting => Some(ReadBy::Everyone),
            ChatKind::NoteToSelf | ChatKind::Other { .. } => None,
        }
    }
}

impl<'a> ChatView<'a> {
    /// Teams' chats, as the screen has always read them.
    pub(crate) fn of_teams(s: &'a Session) -> ChatView<'a> {
        ChatView {
            service: Service::Teams,
            status: &s.teams.status,
            rows: s.teams_listed(s.prefs.teams.show_unreadable),
            open: s.teams.open.as_deref(),
            window: &s.teams.window,
            newer_left_out: s.teams.newer_left_out,
            outgoing: &s.teams.outgoing,
            unsent: s.teams.unsent,
            read_only: false,
            can: Abilities::TEAMS,
            presence: Some(&s.teams.presence),
            read_mark: None,
            read_by: None,
            read_by_to: 0,
            threads: &[],
            thread: None,
        }
    }

    /// Talk's rooms, as the screen reads them: every room of every account, the open one's
    /// messages and those going out.
    pub(crate) fn of_talk(s: &'a Session) -> ChatView<'a> {
        let t = &s.talk_chats;
        let caps = t.open.as_deref().and_then(|o| t.account_of(o)).and_then(|a| s.nextcloud.accounts.get(a)).and_then(|n| n.caps.as_ref());
        let (counted, read_by_to) = t.open.as_deref().and_then(|o| t.room(o)).map_or((None, 0), |r| (r.others_counted, r.read_by_others));
        // Nobody besides the user is counted: the mark would be the user's own reading.
        let read_mark = caps.filter(|c| c.chat_read_status && counted != Some(false)).and(t.open.as_deref()).map(|o| t.read_mark(o));
        ChatView {
            service: Service::Talk,
            status: &t.status,
            rows: s.talk_listed(),
            open: t.open.as_deref(),
            window: &t.window,
            newer_left_out: t.newer_left_out,
            outgoing: &t.outgoing,
            unsent: t.unsent,
            read_only: t.read_only,
            can: Abilities { threads: t.open.as_deref().is_some_and(|o| s.talk_can_threads(o)), ..Abilities::talk(caps) },
            presence: None,
            read_mark,
            read_by: read_mark.filter(|_| read_by_to > 0).and(t.open.as_deref()).and_then(|o| t.row(o)).and_then(ReadBy::of),
            read_by_to,
            threads: t.open.as_deref().map(|o| t.threads_of(o)).unwrap_or_default(),
            thread: None,
        }
    }

    /// Webex's spaces, as the screen reads them: the open one's messages and those going out.
    pub(crate) fn of_webex(s: &'a Session) -> ChatView<'a> {
        let w = &s.webex_chats;
        ChatView {
            service: Service::Webex,
            status: &w.status,
            rows: s.webex_listed(),
            open: w.open.as_deref(),
            window: &w.window,
            newer_left_out: w.newer_left_out,
            outgoing: &w.outgoing,
            unsent: w.unsent,
            read_only: w.may_write != MayWrite::Yes,
            can: Abilities::WEBEX,
            presence: None,
            read_mark: None,
            read_by: None,
            read_by_to: 0,
            threads: &[],
            thread: None,
        }
    }

    /// The thread open beside the open room, as its messages and its box are drawn; none without one.
    pub(crate) fn of_thread(s: &'a Session) -> Option<ChatView<'a>> {
        let t = s.talk_chats.thread.as_ref()?;
        let of = ThreadView {
            root: t.root.to_string(),
            summary: &t.summary,
            head: t.head.as_ref(),
            loading: t.loading,
            focus: t.focus.as_deref(),
            note: t.note.as_deref().map(crate::panes::talk::why_text),
        };
        let (window, newer_left_out, outgoing) = (&t.window, t.newer_left_out, t.outgoing.as_slice());
        Some(ChatView { window, newer_left_out, outgoing, thread: Some(of), ..ChatView::of_talk(s) })
    }

    /// The message `id`, one of those shown: of its window, or the first of the thread it is of.
    pub(crate) fn message(&self, id: &str) -> Option<&'a ChatMessage> {
        self.thread.as_ref().and_then(|t| t.head).into_iter().chain(self.window).find(|m| m.id == id)
    }

    /// The messages before those shown, asked for.
    pub(crate) fn ask_older(&self, chat: &str) -> Option<Action> {
        match &self.thread {
            Some(t) => self.service.act("olderInThread", json!({"chat": chat, "thread": t.root})),
            None => self.service.act("older", json!({"chat": chat})),
        }
    }

    /// The newest messages, asked for: what is shown is opened again.
    pub(crate) fn ask_newest(&self, chat: &str) -> Option<Action> {
        match &self.thread {
            Some(t) => self.service.act("openThread", json!({"chat": chat, "thread": t.root})),
            None => self.service.act("open", json!({"chat": chat})),
        }
    }

    /// The row of chat `id` as its service has it (a Teams chat the list leaves out too).
    pub(crate) fn row_of(&self, s: &'a Session, id: &str) -> Option<&'a ChatRow> {
        s.chat_row(self.service.chat_service(), id)
    }

    /// The last edit, else the deletion, of message `id` going out; the deletion first.
    pub(crate) fn change_of(&self, id: &str) -> Option<&'a Outgoing> {
        chat_change_in(self.outgoing, id)
    }

    /// What the box loads to edit message `id` of those shown: none when it can't be edited now.
    pub(crate) fn typed(&self, s: &Session, id: &str) -> Option<Typed> {
        match (self.service, &self.thread) {
            (Service::Talk, Some(_)) => s.talk_thread_typed(id),
            (Service::Talk, None) | (Service::Teams | Service::Webex, _) => s.chat_typed(self.service.chat_service(), id),
        }
    }

    /// The same view with other rows (the search's hits).
    pub(crate) fn with_rows(mut self, rows: Vec<&'a ChatRow>) -> ChatView<'a> {
        self.rows = rows;
        self
    }
}

#[cfg(test)]
mod tests {
    use quatrelle_engine::model::pim::teams::ChatKind;

    use super::*;

    #[test]
    fn a_service_names_its_commands() {
        assert_eq!(Service::Teams.cmd("send"), "teams.send");
        assert_eq!(Service::Talk.cmd("markRead"), "talk.markRead");
    }

    /// What was Talk's alone, and Teams' alone, is still.
    #[test]
    fn each_service_can_what_it_could() {
        let own = |a: Abilities| [a.rooms, a.local_ids, a.edit_waiting, a.previews, a.more_reactions, a.copy_unsent];
        assert_eq!((own(Abilities::TEAMS), own(Abilities::TALK)), ([false; 6], [true; 6]));
        assert_eq!((Abilities::TEAMS.rich, Abilities::TALK.rich), (true, false));
        // Whatever the server can, nothing of these changes.
        assert_eq!(own(Abilities::talk(Some(&NextcloudCaps::default()))), [true; 6]);
        assert_eq!((Service::Teams.has_guests(), Service::Talk.has_guests()), (false, true));
    }

    /// Webex offers what its API has, and files only once they can be sent.
    #[test]
    fn webex_offers_what_it_has() {
        let w = Abilities::WEBEX;
        assert_eq!([w.reply, w.edit, w.delete, w.mention, w.new_chat, w.rich, w.local_ids, w.copy_unsent, w.previews], [true; 9]);
        let without = Abilities {
            reply: false,
            edit: false,
            delete: false,
            mention: false,
            new_chat: false,
            rich: false,
            local_ids: false,
            copy_unsent: false,
            previews: false,
            attach: false,
            ..w
        };
        assert_eq!((without, w.attach), (Abilities::default(), webex::ATTACH));
        assert_eq!((Service::Webex.has_guests(), Service::Webex.chat_service()), (false, ChatService::Webex));
        assert!(matches!(Service::Webex.act("startWith", Value::Null), Some(Action::Run("webex.startWith", _))));
        assert!(Service::Webex.act("react", Value::Null).is_none() && Service::Webex.act("signOut", Value::Null).is_none());
    }

    /// Every command the screen asks by its verb is one there is.
    #[test]
    fn the_screens_commands_are_the_engines() {
        let s = Session::open(None, quatrelle_engine::model::dates::Clock::new(1_791_979_200, 0));
        for id in [TEAMS_COMMANDS, TALK_COMMANDS, WEBEX_COMMANDS].into_iter().flatten() {
            assert!(s.registry().get(id).is_some(), "{id}");
        }
    }

    #[test]
    fn the_teams_view_is_what_teams_had() {
        let mut s = Session::open(None, quatrelle_engine::model::dates::Clock::new(1_791_979_200, 0));
        s.prefs.teams.on = true;
        s.prefs.teams.signed_in = true;
        s.teams.status = Status::UpToDate;
        let (kind, at) = (ChatKind::Group, Some(1_791_979_200));
        let row = ChatRow {
            id: "19:a".into(),
            name: "Chat".into(),
            kind,
            last_line: String::new(),
            last_external: false,
            at,
            unread: 1,
            hidden: false,
            left: false,
            unreadable: false,
            external: false,
            unchecked: false,
            members: 3,
            person: None,
            call: false,
            federated: false,
            source: None,
            favorite: false,
            archived: false,
            muted: false,
            link: None,
            foreign: false,
            join_url: None,
            stranger: false,
            members_said: false,
            people: Vec::new(),
        };
        s.teams.rows.push(row);
        let v = ChatView::of_teams(&s);
        assert_eq!(v.service, Service::Teams);
        assert!(v.can.react && v.can.edit && v.can.delete && v.can.mention && v.can.new_chat);
        assert_eq!(v.rows.len(), s.teams.listed(s.prefs.teams.show_unreadable).count());
        assert!(!v.read_only);
    }

    #[test]
    fn the_screen_runs_teams_commands_by_their_names() {
        assert!(matches!(Service::Teams.act("react", Value::Null), Some(Action::Run("teams.react", _))));
        assert!(Service::Teams.act("nothing", Value::Null).is_none());
        assert!(matches!(Service::Talk.act("send", Value::Null), Some(Action::Run("talk.send", _))));
        assert!(matches!(Service::Talk.act("react", Value::Null), Some(Action::Run("talk.react", _))));
        assert!(Service::Talk.act("picture", Value::Null).is_none());
    }
}
