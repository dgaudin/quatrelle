// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The people of a conversation (`talk.members`), and what a moderator changes of them: people
//! added (`talk.addPeople`), someone taken out (`talk.removePerson`), a moderator made or unmade
//! (`talk.setModerator`). The list shown is always the server's: read again after each change.
//!
//! The list is read when it is asked for, after a change, and, while the window shows it, when the
//! presence of the open conversation says others are there, at most every [`AGAIN_SECS`]: nothing
//! here asks the server on its own. The window says whose people it shows
//! ([`Session::talk_people_window`]): what a change of another conversation, or one made with no
//! window, came to is said as a notice, a conversation guests can now join too.
//!
//! An agent's list has a place of its own (`Groups::agents`), and takes nothing from the window's.
//!
//! What is hostile here: the list (bounded by the worker, checked again), a right the server
//! announces (a hint for showing an entry, never a permission: its refusal decides), and the
//! commands' params: only someone of the list last read is acted on, only someone the directory
//! gave is added.

use quatrelle_model::pim::talk::{Left, MEMBERS_HIDDEN, MEMBERS_MAX, MemberError, TalkMember, TalkPerson, TalkPick, TalkSource, sort_members};
use quatrelle_model::pim::teams::{NAME_SHOWN, short_line};

use super::super::suggest::left_of;
use super::super::*;

/// The list isn't asked for again on the presence's word before this many seconds.
const AGAIN_SECS: i64 = 3;
/// The most lists asked for and not answered.
const ASKED_MAX: usize = 64;
/// The longest list of names in a notice, in characters.
const NAMES_SAID: usize = 255;
/// Nothing is done to the people of a conversation while the server can't be reached.
const OFFLINE: &str = "Offline: nothing was done";
/// The refusals of a change here, before anything is asked.
const NOT_MODERATOR: &str = "Only moderators add or remove people";
const OWNER: &str = "An owner can't be removed";

/// What is asked of the people of conversations and not answered, whatever the window shows.
#[derive(Default)]
pub(in super::super) struct Changing {
    /// The lists asked for, or that follow a change: their asks.
    lists: VecDeque<u64>,
    /// The ask of the list the window waits for.
    shown: u64,
    /// When a list was last asked for, and whether another is to be once [`AGAIN_SECS`] are past.
    at: i64,
    again: bool,
    /// The additions under way, one an account: the ask, the conversation (a row id), whom.
    adding: HashMap<String, (u64, String, Vec<TalkPick>)>,
    /// The other changes under way, by ask: the conversation and the participant.
    ones: HashMap<u64, (String, i64)>,
}

impl Changing {
    /// `account`'s worker stopped: it answers no more.
    pub(in super::super) fn forget(&mut self, account: &str) {
        self.adding.remove(account);
        self.ones.retain(|_, (chat, _)| talk::split_row_id(chat).is_none_or(|(a, _)| a != account));
    }

    /// A list will answer `ask`.
    fn expect(&mut self, ask: u64) {
        self.lists.push_back(ask);
        if self.lists.len() > ASKED_MAX {
            self.lists.pop_front();
        }
    }
}

/// The people of a conversation, as the window shows them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TalkMembers {
    /// The conversation (its row id).
    pub chat: String,
    /// As the server last said them, in the order they are shown.
    pub people: Vec<TalkMember>,
    /// There are more than are kept.
    pub cut: bool,
    /// The list is waited for (what is shown is the one before).
    pub waiting: bool,
    /// Why it can't be read.
    pub error: Option<String>,
    /// People are being added.
    pub adding: bool,
    /// Those not added the last time, and why.
    pub not_added: Vec<(TalkPick, Left)>,
    /// The last addition made it a conversation guests can join by its link.
    pub opened: bool,
    /// Those a change is under way for, by number.
    pub changing: HashSet<i64>,
    /// Why the last change wasn't made, and of whom.
    pub refused: Option<(i64, MemberError)>,
}

/// The people of a list as they are kept: each once, with a number to act on them by, a name and
/// an id on one line and cut, in the order they are shown; and whether some were left out.
fn bounded_members(given: Vec<TalkMember>, me: &str) -> (Vec<TalkMember>, bool) {
    let mut seen: HashSet<i64> = HashSet::new();
    let mut kept: Vec<TalkMember> = Vec::new();
    let mut cut = false;
    for m in given {
        if m.attendee < 1 || !seen.insert(m.attendee) {
            continue;
        }
        if kept.len() >= MEMBERS_MAX {
            cut = true;
            break;
        }
        let user = m.source == TalkSource::User && !me.is_empty() && m.id.eq_ignore_ascii_case(me);
        kept.push(TalkMember { name: bounded_name(&m.name), id: short_line(&m.id, MAX_NAME), me: m.me || user, ..m });
    }
    sort_members(&mut kept);
    (kept, cut)
}

/// Whether two lists of the presence are of the same people, whatever their status.
pub(in super::super) fn same_people(a: &[TalkPerson], b: &[TalkPerson]) -> bool {
    a.len() == b.len() && a.iter().all(|p| b.iter().any(|q| q.who == p.who))
}

impl Session {
    /// Whether `chat` (a row id) has people to manage: a group's or a public conversation of this
    /// server. The entry of its menu is offered only then.
    pub fn talk_has_people(&self, chat: &str) -> bool {
        self.talk_groups_unavailable().is_none()
            && self.talk_aimed(chat).is_ok_and(|(_, _, r)| matches!(r.kind, ChatKind::Group | ChatKind::Public) && !r.federated)
    }

    /// Whether the user can add and take out people of `chat`: they moderate it.
    pub fn talk_manages_people(&self, chat: &str) -> bool {
        self.talk_has_people(chat) && self.talk_chats.room(chat).is_some_and(TalkRoom::moderates)
    }

    /// `chat`, whose people the user can change now: (account, token).
    fn talk_managed(&self, chat: &str) -> Result<(String, String), CmdError> {
        let (account, token, room) = self.talk_aimed(chat)?;
        let refused = if room.federated {
            Some("the people of a conversation of another server are changed there")
        } else if !matches!(room.kind, ChatKind::Group | ChatKind::Public) {
            Some("no one is added to this conversation nor taken out: begin another with them")
        } else if !room.moderates() {
            Some(NOT_MODERATOR)
        } else {
            None
        };
        match refused {
            Some(why) => Err(CmdError::Disabled(why.into())),
            None if self.talk_offline(&account) => Err(CmdError::Failed(OFFLINE.into())),
            None => Ok((account, token)),
        }
    }

    /// The conversation whose people the window shows now, on the screen; none when it shows none
    /// (closed, or minimized). Called at each wake. What was said there of the last changes goes with
    /// it: from then on it is said as a notice.
    pub fn talk_people_window(&mut self, chat: Option<&str>) {
        let g = &mut self.talk_chats.groups;
        if g.window.as_deref() == chat {
            return;
        }
        g.window = chat.map(str::to_string);
        if chat.is_none()
            && let Some(m) = g.members.as_mut()
        {
            m.not_added.clear();
            (m.opened, m.refused) = (false, None);
        }
    }

    /// Whether the window shows the people of `chat`, their list there.
    fn talk_people_shown(&self, chat: &str) -> bool {
        let g = &self.talk_chats.groups;
        g.window.as_deref() == Some(chat) && g.members.as_ref().is_some_and(|m| m.chat == chat)
    }

    /// The people of `chat` asked for; the ask. What was said of the last changes goes; those
    /// under way are still waited for.
    pub(crate) fn talk_ask_members(&mut self, chat: &str) -> Result<u64, CmdError> {
        let (account, token, _) = self.talk_aimed(chat)?;
        let g = &mut self.talk_chats.groups;
        if g.by_agent {
            let list = g.agents.members.take().filter(|m| m.chat == chat);
            g.agents.members = Some(list.unwrap_or_else(|| TalkMembers { chat: chat.to_string(), ..TalkMembers::default() }));
            let ask = self.fresh_id();
            self.talk_chats.groups.changing.expect(ask);
            self.push_job(Job::Talk { job: talk::Job::Members { account, room: token, ask } });
            return Ok(ask);
        }
        let before = g.members.take().filter(|m| m.chat == chat).map(|m| (m.people, m.cut)).unwrap_or_default();
        g.members = Some(TalkMembers {
            chat: chat.to_string(),
            people: before.0,
            cut: before.1,
            adding: g.changing.adding.values().any(|(_, c, _)| c == chat),
            changing: g.changing.ones.values().filter(|(c, _)| c == chat).map(|(_, n)| *n).collect(),
            ..TalkMembers::default()
        });
        Ok(self.talk_read_members(account, token))
    }

    /// The list of the conversation in `members` asked of the worker; the ask.
    fn talk_read_members(&mut self, account: String, token: String) -> u64 {
        let ask = self.fresh_id();
        let now = self.clock.now;
        let g = &mut self.talk_chats.groups;
        g.changing.expect(ask);
        (g.changing.shown, g.changing.at, g.changing.again) = (ask, now, false);
        if let Some(m) = g.members.as_mut() {
            m.waiting = true;
        }
        self.push_job(Job::Talk { job: talk::Job::Members { account, room: token, ask } });
        ask
    }

    /// The presence says others are in the open conversation `chat`: its list, if the window shows
    /// it, is to be read again.
    pub(in super::super) fn talk_people_moved(&mut self, chat: &str) {
        if self.talk_people_shown(chat) {
            self.talk_chats.groups.changing.again = true;
            self.talk_members_due();
        }
    }

    /// The list read again when it is to be, [`AGAIN_SECS`] after the last time. Called at each
    /// tick: cheap when nothing is.
    pub(in super::super) fn talk_members_due(&mut self) {
        let g = &mut self.talk_chats.groups;
        // A clock set back doesn't hold it.
        let since = self.clock.now.saturating_sub(g.changing.at);
        if !g.changing.again || (0..AGAIN_SECS).contains(&since) {
            return;
        }
        g.changing.again = false;
        let chat = g.members.as_ref().map(|m| m.chat.clone());
        let Some(chat) = chat.filter(|c| self.talk_chats.open.as_ref() == Some(c) && self.talk_people_shown(c)) else { return };
        if let Ok((account, token, _)) = self.talk_aimed(&chat) {
            self.talk_read_members(account, token);
        }
    }

    /// When the list is to be read again, in milliseconds since 1970.
    pub(in super::super) fn talk_members_again(&self) -> Option<i64> {
        let c = &self.talk_chats.groups.changing;
        c.again.then(|| c.at.saturating_add(AGAIN_SECS).saturating_mul(1000))
    }

    /// `people` (as the directory gave them) added to `chat`; the ask. One addition at a time an
    /// account.
    pub(crate) fn talk_add_people(&mut self, chat: &str, people: &[(TalkSource, String)]) -> Result<u64, CmdError> {
        let (account, token) = self.talk_managed(chat)?;
        let people = self.talk_picked(&account, people)?;
        if self.talk_chats.groups.changing.adding.contains_key(&account) {
            return Err(CmdError::Disabled("people are already being added".into()));
        }
        let ask = self.fresh_id();
        let g = &mut self.talk_chats.groups;
        g.changing.expect(ask);
        g.changing.adding.insert(account.clone(), (ask, chat.to_string(), people.clone()));
        if let Some(m) = g.members.as_mut().filter(|m| m.chat == chat) {
            (m.adding, m.opened) = (true, false);
            m.not_added.clear();
        }
        self.push_job(Job::Talk { job: talk::Job::AddPeople { account, room: token, ask, people } });
        Ok(ask)
    }

    /// The lists of the people of `chat` read last: the window's, then an agent's.
    fn talk_lists<'a>(&'a self, chat: &str) -> impl Iterator<Item = &'a TalkMembers> {
        let g = &self.talk_chats.groups;
        [&g.members, &g.agents.members].into_iter().flatten().filter(move |m| m.chat == chat)
    }

    /// Participant `person` (their number) of `chat`, as a list last read says them.
    pub(in super::super) fn talk_someone(&self, chat: &str, person: i64) -> Option<&TalkMember> {
        self.talk_lists(chat).find_map(|l| l.people.iter().find(|m| m.attendee == person))
    }

    /// Participant `person` of `chat`, with nothing under way for them.
    fn talk_member(&self, chat: &str, person: i64) -> Result<&TalkMember, CmdError> {
        if self.talk_lists(chat).next().is_none() {
            return Err(CmdError::Params("read who is in this conversation first (talk.members)".into()));
        }
        if self.talk_chats.groups.changing.ones.values().any(|(c, n)| c == chat && *n == person) {
            return Err(CmdError::Disabled("a change is already under way for them".into()));
        }
        self.talk_someone(chat, person).ok_or_else(|| CmdError::Params("no such person in this conversation".into()))
    }

    /// Participant `person` (their number) taken out of `chat`; the ask.
    pub(crate) fn talk_remove_person(&mut self, chat: &str, person: i64) -> Result<u64, CmdError> {
        let (account, room) = self.talk_managed(chat)?;
        let m = self.talk_member(chat, person)?;
        if !m.removable() {
            let why = match m.role {
                _ if m.me => "leave the conversation instead of taking yourself out",
                Some(_) => OWNER,
                None => "what they are in this conversation isn't known",
            };
            return Err(CmdError::Disabled(why.into()));
        }
        let ask = self.talk_changing(chat, person);
        self.push_job(Job::Talk { job: talk::Job::RemoveMember { account, room, ask, attendee: person } });
        Ok(ask)
    }

    /// Participant `person` of `chat` made a moderator, or no longer one; the ask.
    pub(crate) fn talk_set_moderator(&mut self, chat: &str, person: i64, on: bool) -> Result<u64, CmdError> {
        let (account, room) = self.talk_managed(chat)?;
        match self.talk_member(chat, person)?.moderator_next() {
            None => return Err(CmdError::Disabled("only a user or a guest, not yourself nor an owner, is made a moderator or no longer one".into())),
            Some(next) if next != on => return Err(CmdError::Disabled("they already are what is asked".into())),
            Some(_) => {}
        }
        let ask = self.talk_changing(chat, person);
        self.push_job(Job::Talk { job: talk::Job::SetModerator { account, room, ask, attendee: person, on } });
        Ok(ask)
    }

    /// A change of participant `person` of `chat` noted as under way; its ask.
    fn talk_changing(&mut self, chat: &str, person: i64) -> u64 {
        let ask = self.fresh_id();
        let g = &mut self.talk_chats.groups;
        g.changing.expect(ask);
        g.changing.ones.insert(ask, (chat.to_string(), person));
        if let Some(m) = g.members.as_mut().filter(|m| m.chat == chat) {
            m.changing.insert(person);
            m.refused = None;
        }
        ask
    }

    /// [`talk::Event::MembersRead`]: of a conversation whose list is kept, as an answer to what was
    /// asked.
    pub(in super::super) fn talk_members_read(&mut self, account: &str, room: &str, ask: u64, result: Result<(Vec<TalkMember>, bool), String>) {
        let me = self.talk_user(account).unwrap_or_default().to_string();
        let chat = talk::row_id(account, room);
        let g = &mut self.talk_chats.groups;
        let Some(i) = g.changing.lists.iter().position(|a| *a == ask) else { return };
        // Of a conversation no list is kept of, or not the one it was asked for.
        if ![&g.members, &g.agents.members].into_iter().flatten().any(|m| m.chat == chat) {
            return;
        }
        g.changing.lists.remove(i);
        let result = result.map(|(people, more)| {
            let (people, cut) = bounded_members(people, &me);
            (people, cut || more)
        });
        if let Some(m) = g.members.as_mut().filter(|m| m.chat == chat && g.changing.shown == ask) {
            m.waiting = false;
        }
        for m in [&mut g.members, &mut g.agents.members].into_iter().flatten().filter(|m| m.chat == chat) {
            match &result {
                Ok((people, cut)) => (m.people, m.cut, m.error) = (people.clone(), *cut, None),
                Err(why) => {
                    // No longer theirs to see.
                    if why == MEMBERS_HIDDEN {
                        m.people.clear();
                        m.cut = false;
                    }
                    m.error = Some(bounded_name(why));
                }
            }
        }
    }

    /// The name of the conversation `chat`, for a notice.
    fn talk_said(&self, chat: &str) -> String {
        self.talk_chats.room(chat).map(|r| short_line(&r.name, NAME_SHOWN)).unwrap_or_default()
    }

    /// [`talk::Event::PeopleAdded`]: of the addition under way only.
    pub(in super::super) fn talk_people_added(&mut self, account: &str, room: &str, ask: u64, left: Vec<(TalkPick, Left)>, opened: bool) {
        let chat = talk::row_id(account, room);
        let g = &mut self.talk_chats.groups;
        if g.changing.adding.get(account).is_none_or(|(k, c, _)| *k != ask || *c != chat) {
            return;
        }
        let Some((_, _, asked)) = g.changing.adding.remove(account) else { return };
        let left = left_of(&asked, left);
        if let Some(m) = g.members.as_mut().filter(|m| m.chat == chat) {
            (m.adding, m.not_added, m.opened) = (false, left.clone(), opened);
        }
        if self.talk_people_shown(&chat) {
            return;
        }
        let name = self.talk_said(&chat);
        if opened {
            self.notice_with("Guests can now join “{name}” with its link", &[("name", &name)], false);
        }
        if !left.is_empty() {
            let names: Vec<&str> = left.iter().map(|(p, _)| p.name.as_str()).collect();
            let names = short_line(&names.join(", "), NAMES_SAID);
            self.notice_with("Not added to “{name}”: {names}", &[("name", &name), ("names", &names)], true);
        }
    }

    /// [`talk::Event::MemberChanged`]: of a change under way only. The conversation gone, it goes
    /// from the list.
    pub(in super::super) fn talk_member_changed(&mut self, account: &str, room: &str, ask: u64, error: Option<MemberError>) {
        let chat = talk::row_id(account, room);
        let g = &mut self.talk_chats.groups;
        if g.changing.ones.get(&ask).is_none_or(|(c, _)| *c != chat) {
            return;
        }
        let Some((_, person)) = g.changing.ones.remove(&ask) else { return };
        if let Some(m) = g.members.as_mut().filter(|m| m.chat == chat) {
            m.changing.remove(&person);
            if let Some(why) = error {
                m.refused = Some((person, why));
            }
        }
        let seen = self.talk_people_shown(&chat);
        match error {
            Some(MemberError::Gone) if self.talk_chats.room(&chat).is_some() => self.talk_gone_said(account, room),
            Some(MemberError::Offline) if !seen => self.notice(OFFLINE, true),
            Some(_) if !seen => self.talk_refused(&chat),
            _ => {}
        }
    }
}
