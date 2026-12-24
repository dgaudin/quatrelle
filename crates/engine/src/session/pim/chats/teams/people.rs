// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! People in Teams, as the engine keeps them: the directory searched (the people found for the
//! last query asked, each checked again and remembered), a conversation created with its first
//! message (one at a time, online only), the two ways to write to whom Teams wouldn't let the user
//! (Teams itself, a mail), and the call the open chat's members make.
//!
//! Someone of another organisation is a person as the others: known by their id, or by their address
//! when it is all that is known of them ([`person_key`]). A conversation begun with them sends them a
//! request, whatever it holds: only the user's own sending does it.
//!
//! What is hostile here: the directory's answer (a person that isn't one, the user, more than
//! [`PEOPLE_FOUND`]: left out; at most [`TEAMS_PEOPLE_KEPT`] remembered), the params of the
//! commands (checked before anything changes: only a person the directory gave can be added to a
//! conversation, once, at most [`NEW_CHAT_PEOPLE`]), and a member's address, which is never trusted
//! to be one participant: the call link refuses an address that isn't plain
//! ([`teams_call_link`]). Someone who wrote to the user and isn't accepted yet isn't offered for who they
//! say they are: an address is anyone's to claim. Nor does writing to them accept them: a conversation of
//! theirs a creation ends in is shown, nothing sent.

use std::collections::VecDeque;

use quatrelle_mime::{Typed, teams_compose_typed};
use quatrelle_model::addr;
use quatrelle_model::ical::{TEAMS_CALL_PEOPLE, teams_call_link};
use quatrelle_model::mailto::Mailto;
use quatrelle_model::pim::teams::{
    ChatKind, NEW_CHAT_PEOPLE, NotCreated, PEOPLE_FOUND, Part, Person, TEAMS_QUERY_CHARS, is_object_id, once_each, own_domains, person_key,
    person_ok, teams_new_chat_link, typed_person,
};

use serde_json::json;

use super::*;
use crate::sample::SAMPLE_NO_SERVER;

/// The most people remembered from the directory's answers (those that can be added to a
/// conversation), the oldest out.
pub const TEAMS_PEOPLE_KEPT: usize = 500;
/// The refusal of `teams.create` while Teams can't be reached: a conversation is created online.
pub const TEAMS_NEEDS_NETWORK: &str = "Teams can't be reached: a conversation is created online";
/// The refusal of `teams.call` for a conversation that can't be called from here.
pub const TEAMS_NO_CALL: &str = "this conversation can't be called from here";
/// The refusal of a file for someone outside the organisation while File › Options › Teams keeps files in it.
pub const TEAMS_FILES_STAY: &str = "files aren't sent to people outside your organization: see File › Options › Teams";
/// The refusal of a conversation in Teams itself while who the user is there isn't known.
const NOT_KNOWN_YET: &str = "your organization isn't known yet: Teams has to be reached once";
/// Said when a conversation begun turns out to be one the other person began, not accepted yet.
const ACCEPT_FIRST: &str = "This person wrote to you first: accept them before you answer";
/// A conversation is being created.
const BEING_CREATED: &str = "a conversation is already being created";

/// What the directory found for the query last asked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TeamsPeople {
    pub query: String,
    pub people: Vec<Person>,
    /// The directory couldn't be asked.
    pub failed: bool,
    /// The answer is waited for.
    pub waiting: bool,
}

/// Where the creation of a conversation stands (none: no creation going nor failed).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TeamsCreating {
    Waiting { local: String },
    Failed { why: NotCreated, code: Option<String> },
}

/// The most creations over whose end is kept.
const OVER_KEPT: usize = 8;

/// How the creation of a conversation ended, for whoever asked for it ([`Session::teams_creation`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TeamsCreation {
    /// Made, or there already: shown, its first message on its way in it.
    Begun { chat: String },
    /// One someone else began, who isn't accepted yet: shown, at its barrier, and nothing was sent.
    HeldBack { chat: String },
    /// Not made, or its first message not taken: nothing was sent.
    NotMade { why: NotCreated, code: Option<String> },
}

impl TeamsCreation {
    /// What an agent that asked for it is answered.
    fn answer(&self) -> Result<Value, String> {
        let why = match self {
            TeamsCreation::Begun { chat } => return Ok(json!({"chat": chat})),
            TeamsCreation::HeldBack { .. } => {
                return Err("nothing was sent: this person began that conversation, and the user hasn't accepted them yet; \
                            it is shown to the user, who accepts them or not"
                    .into());
            }
            TeamsCreation::NotMade { why, .. } => match why {
                NotCreated::Offline | NotCreated::Unconfirmed => "Teams can't be reached, or didn't answer",
                NotCreated::TooMany => BEING_CREATED,
                NotCreated::Outside => "no one uses Teams at this address, or one of the two organizations doesn't allow it",
                NotCreated::Refused => "Teams refused the conversation, or its message",
            },
        };
        let code = if let TeamsCreation::NotMade { code: Some(code), .. } = self { format!(" ({code})") } else { String::new() };
        Err(format!("nothing was sent: {why}{code}"))
    }
}

/// The people the directory gave, for a conversation to be made with: by [`person_key`] (whatever its
/// capitals), the newest last.
#[derive(Default)]
pub(super) struct Known {
    list: VecDeque<Person>,
}

impl Known {
    fn remember(&mut self, p: &Person) {
        let key = person_key(p);
        self.list.retain(|k| person_key(k) != key);
        if self.list.len() >= TEAMS_PEOPLE_KEPT {
            self.list.pop_front();
        }
        self.list.push_back(p.clone());
    }

    pub(super) fn get(&self, key: &str) -> Option<&Person> {
        self.list.iter().find(|k| person_key(k).eq_ignore_ascii_case(key))
    }
}

/// The first message of a conversation being created, kept until it exists.
pub(super) struct FirstMessage {
    local: String,
    typed: Typed,
    parts: Vec<Part>,
}

/// What `teams.create` gave back.
pub(crate) enum Created {
    /// A chat there already, shown, the message sent to it.
    Chat { chat: String, local: String },
    /// A creation asked for.
    Creating { local: String },
}

impl TeamsState {
    /// The addresses of the open chat's other members (`me`: the user's id), when it can be
    /// called: a one-to-one chat or a group, listed and not left, with 1 to
    /// [`TEAMS_CALL_PEOPLE`] others, each with an address. Whether the addresses make a link is
    /// [`teams_call_link`]'s to say.
    pub(crate) fn callable(&self, me: &str) -> Option<Vec<&str>> {
        let row = self.open.as_deref().and_then(|c| self.row(c))?;
        if row.left || !matches!(row.kind, ChatKind::OneOnOne | ChatKind::Group) {
            return None;
        }
        let others: Vec<&str> = self.members.iter().filter(|m| !m.user_id.eq_ignore_ascii_case(me)).map(|m| m.address.trim()).collect();
        (!others.is_empty() && others.len() <= TEAMS_CALL_PEOPLE && others.iter().all(|a| !a.is_empty())).then_some(others)
    }

    /// The directory's answer for `query`, when it's the query last asked; `own` is the organisation's
    /// domains.
    fn take_people(&mut self, query: &str, found: Vec<Person>, failed: bool, me: &str, own: &[String]) {
        if !self.people.as_ref().is_some_and(|t| t.waiting && t.query == query) {
            return;
        }
        let mut people: Vec<Person> = Vec::new();
        for p in found.into_iter().filter(|p| person_ok(p) && (p.id.is_empty() || !p.id.eq_ignore_ascii_case(me))) {
            // For the address typed alone, when it is theirs: Graph says whose it is.
            let p = if self.not_accepted(&p) { typed_person(query, own).filter(|t| t.address.eq_ignore_ascii_case(&p.address)) } else { Some(p) };
            let Some(p) = p.filter(|p| !people.iter().any(|q| person_key(q) == person_key(p))) else { continue };
            people.push(p);
            if people.len() >= PEOPLE_FOUND {
                break;
            }
        }
        for p in &people {
            self.known.remember(p);
        }
        self.people = Some(TeamsPeople { query: query.to_string(), people, failed, waiting: false });
    }

    /// Whether someone outside is known by a conversation of theirs that isn't accepted yet
    /// ([`ChatRow::stranger`]).
    fn not_accepted(&self, p: &Person) -> bool {
        p.outside()
            && !p.id.is_empty()
            && self.rows.iter().any(|r| r.stranger && r.person.as_deref().is_some_and(|id| id.eq_ignore_ascii_case(&p.id)))
    }

    /// `p` remembered as one a conversation may be made with (a private reply's author).
    pub(super) fn remember(&mut self, p: &Person) {
        self.known.remember(p);
    }

    /// The listed one-to-one chat with `person`, the user still in it and Teams letting it be read.
    pub(super) fn chat_with(&self, person: &str) -> Option<&str> {
        let row = self.rows.iter().find(|r| {
            r.kind == ChatKind::OneOnOne && !r.left && !r.unreadable && r.person.as_deref().is_some_and(|p| p.eq_ignore_ascii_case(person))
        });
        row.map(|r| r.id.as_str())
    }
}

/// A topic as a group's name: on one line, at most [`NAME_CHARS`] characters, none when empty.
fn topic_of(topic: Option<&str>) -> Option<String> {
    topic.map(one_line).filter(|t| !t.is_empty())
}

impl Session {
    /// The directory asked for `query` (trimmed, at most [`TEAMS_QUERY_CHARS`] characters): an
    /// empty one forgets the people. Whether it was asked: not again while the same query waits.
    pub fn teams_people(&mut self, query: &str) -> Result<bool, CmdError> {
        let query = query.trim();
        if query.chars().count() > TEAMS_QUERY_CHARS {
            return Err(CmdError::Params(format!("a search is at most {TEAMS_QUERY_CHARS} characters")));
        }
        if query.is_empty() {
            self.teams.people = None;
        } else if self.teams.people.as_ref().is_some_and(|t| t.waiting && t.query == query) {
            return Ok(false);
        } else {
            self.teams.people = Some(TeamsPeople { query: query.to_string(), waiting: true, ..TeamsPeople::default() });
        }
        self.push_job(Job::Teams { job: teams::Job::Directory { query: query.to_string() } });
        Ok(true)
    }

    /// What the first message of a conversation to be made would be: what it takes to be sent
    /// ([`Session::teams_send`]'s checks, but no mention: the members aren't known yet).
    fn first_message_ok(&self, typed: &Typed, parts: &[Part]) -> Result<(), CmdError> {
        self.teams.mentions_ok("", typed, &self.prefs.teams.tenant_id, &[])?;
        files::parts_ok(parts)?;
        let (body, mentions) = teams_compose_typed(typed);
        if body.blocks.is_empty() && parts.is_empty() {
            return Err(CmdError::Params("there's nothing to send".into()));
        }
        if !files::fits(&body, &mentions, parts) {
            return Err(CmdError::Params(TEAMS_TOO_LONG.into()));
        }
        Ok(())
    }

    /// A conversation with `people` (whom the directory gave, 1 to [`NEW_CHAT_PEOPLE`], once each, by
    /// their ids, or their addresses for those without one, not the user), named `topic` from two people on, begun with the message `typed` and `parts`.
    /// A one-to-one chat there already is shown and the message sent to it. Else one creation at
    /// a time, and only while Teams can be reached: the message is kept, and sent once the chat
    /// exists ([`teams::Event::Created`]). A creation is never asked twice on its own.
    pub(crate) fn teams_create(&mut self, people: &[String], topic: Option<&str>, typed: &Typed, parts: Vec<Part>) -> Result<Created, CmdError> {
        if people.is_empty() || people.len() > NEW_CHAT_PEOPLE {
            return Err(CmdError::Params(format!("a conversation is with 1 to {NEW_CHAT_PEOPLE} people")));
        }
        let me = self.prefs.teams.object_id.clone();
        let mut chosen: Vec<Person> = Vec::with_capacity(people.len());
        for key in people {
            let again = chosen.iter().any(|p| person_key(p).eq_ignore_ascii_case(key));
            if again || (!me.is_empty() && key.eq_ignore_ascii_case(&me)) {
                return Err(CmdError::Params("each person once, and not yourself".into()));
            }
            let known = self.teams.known.get(key).ok_or_else(|| CmdError::Params("a person the directory didn't give".into()))?;
            chosen.push(known.clone());
        }
        // Someone met, and the same by the address typed; or the user, by theirs.
        let mine = chosen.iter().any(|p| p.outside() && p.address.eq_ignore_ascii_case(&self.prefs.teams.address));
        if mine || !once_each(&chosen) {
            return Err(CmdError::Params("each person once, and not yourself".into()));
        }
        self.first_message_ok(typed, &parts)?;
        // Before anyone is asked: a request would have gone for a message that can't follow.
        let files = parts.iter().any(|p| matches!(p, Part::File { .. }));
        if files && !self.prefs.teams.files_outside && chosen.iter().any(|p| p.guest || p.outside()) {
            return Err(CmdError::Disabled(TEAMS_FILES_STAY.into()));
        }
        if matches!(self.teams.creating, Some(TeamsCreating::Waiting { .. })) {
            return Err(CmdError::Disabled(BEING_CREATED.into()));
        }
        if let [only] = &chosen[..]
            && !only.id.is_empty()
            && let Some(chat) = self.teams.chat_with(&only.id).map(str::to_string)
        {
            // Queued first: refused, nothing changes and the pane keeps what was typed.
            let local = self.teams_send(&chat, typed, parts)?;
            self.teams_show(Some(chat.clone()));
            self.teams_creation_told(&local, TeamsCreation::Begun { chat: chat.clone() });
            return Ok(Created::Chat { chat, local });
        }
        if self.teams.status == Status::Offline {
            return Err(CmdError::Disabled(TEAMS_NEEDS_NETWORK.into()));
        }
        // Whoever is known by an address alone is for a server to find, and the sample has none.
        if self.sample_teams() && chosen.iter().any(|p| p.id.is_empty()) {
            return Err(CmdError::Disabled(SAMPLE_NO_SERVER.into()));
        }
        let topic = topic_of(topic).filter(|_| chosen.len() >= 2);
        let n = self.fresh_id();
        let local = format!("{}-{n}", self.clock.now);
        self.teams.creating = Some(TeamsCreating::Waiting { local: local.clone() });
        self.teams.first = Some(FirstMessage { local: local.clone(), typed: typed.clone(), parts });
        self.push_job(Job::Teams { job: teams::Job::Create { local: local.clone(), people: chosen, topic } });
        Ok(Created::Creating { local })
    }

    /// How the creation `local` ended, when it is one of the last to ([`OVER_KEPT`]): `local` is what `teams.create` gave whoever
    /// asked for it (`creating`, or the message's own id for a chat there already). The window's pane, a script or
    /// an agent: each looks for its own, and what one began does nothing to what another is writing.
    pub fn teams_creation(&self, local: &str) -> Option<&TeamsCreation> {
        self.teams.over.iter().rfind(|(l, _)| l == local).map(|(_, end)| end)
    }

    /// What an agent that asked for the creation `local` is answered: none while it is waited for.
    pub fn teams_creation_answer(&self, local: &str) -> Option<Result<Value, String>> {
        if matches!(&self.teams.creating, Some(TeamsCreating::Waiting { local: l }) if l == local) {
            return None;
        }
        // Switched off, or signed out, meanwhile: nothing of it is known any more.
        let gone = || Err("nothing was sent: Teams was signed out before the conversation was created".into());
        Some(self.teams_creation(local).map_or_else(gone, TeamsCreation::answer))
    }

    /// The creation waited for ended so.
    fn teams_creation_over(&mut self, local: &str, end: TeamsCreation) {
        self.teams.creating = match &end {
            TeamsCreation::NotMade { why, code } => Some(TeamsCreating::Failed { why: *why, code: code.clone() }),
            TeamsCreation::Begun { .. } | TeamsCreation::HeldBack { .. } => None,
        };
        self.teams_creation_told(local, end);
    }

    /// How the creation `local` ended, kept for whoever asked for it: they look at the next frame, and others may
    /// end by then.
    fn teams_creation_told(&mut self, local: &str, end: TeamsCreation) {
        let over = &mut self.teams.over;
        over.push_back((local.to_string(), end));
        while over.len() > OVER_KEPT {
            over.pop_front();
        }
    }

    /// [`teams::Event::Created`]: for the creation waited for only, the chat listed is shown and
    /// the first message sent to it; a chat never listed (its row is said before) is a refusal.
    pub(super) fn teams_created(&mut self, local: &str, chat: String) {
        if !matches!(&self.teams.creating, Some(TeamsCreating::Waiting { local: l }) if l == local) {
            return;
        }
        let first = self.teams.first.take().filter(|f| f.local == local);
        let refused = TeamsCreation::NotMade { why: NotCreated::Refused, code: None };
        if !self.teams.has_chat(&chat) {
            return self.teams_creation_over(local, refused);
        }
        // The one there already is a stranger's: nothing was refused, and nothing goes to them before they
        // are accepted. It is shown, at its barrier; whoever asked for it still has what was typed.
        if self.teams.past_the_barrier(&chat).is_err() {
            self.notice_with(ACCEPT_FIRST, &[], true);
            self.teams_show(Some(chat.clone()));
            return self.teams_creation_over(local, TeamsCreation::HeldBack { chat });
        }
        // The first message is queued before the chat is shown: refused (the outbox full, too long),
        // the creation ends as failed, the pane stays with what was typed, and the chat, there in
        // Teams, shows in the list; sending again opens it (a one-to-one chat) instead of making
        // another.
        if let Some(FirstMessage { typed, parts, .. }) = first
            && self.teams_send(&chat, &typed, parts).is_err()
        {
            self.notice_with("Your message to the new conversation wasn't sent", &[], true);
            return self.teams_creation_over(local, refused);
        }
        self.teams_show(Some(chat.clone()));
        self.teams_creation_over(local, TeamsCreation::Begun { chat });
    }

    /// [`teams::Event::NotCreated`]: for the creation waited for only; what was typed stays in the
    /// window.
    pub(super) fn teams_not_created(&mut self, local: &str, why: NotCreated, code: Option<String>) {
        if !matches!(&self.teams.creating, Some(TeamsCreating::Waiting { local: l }) if l == local) {
            return;
        }
        self.teams.first = None;
        let code = code.filter(|c| c.len() <= MAX_ID).map(|c| one_line(&c));
        self.teams_creation_over(local, TeamsCreation::NotMade { why, code });
    }

    /// [`teams::Event::People`]. The user's id is left out of what is found.
    pub(super) fn teams_found_people(&mut self, query: &str, people: Vec<Person>, failed: bool) {
        let (me, own) = (self.prefs.teams.object_id.clone(), own_domains(&self.prefs.teams));
        self.teams.take_people(query, people, failed, &me, &own);
    }

    /// A conversation begun with `addresses` in Teams itself ([`teams_new_chat_link`]), which can reach whom
    /// Graph can't: its link, handed to the window as a page. Nothing is sent before the user does it there.
    pub(crate) fn teams_new_in_teams(&mut self, addresses: &[String]) -> Result<String, CmdError> {
        let people: Vec<&str> = addresses.iter().map(String::as_str).collect();
        if self.sample_teams() {
            return Err(CmdError::Disabled(SAMPLE_NO_SERVER.into()));
        }
        if !is_object_id(&self.prefs.teams.tenant_id) {
            return Err(CmdError::Disabled(NOT_KNOWN_YET.into()));
        }
        let link = teams_new_chat_link(&people, &self.prefs.teams.tenant_id);
        let link = link.ok_or_else(|| CmdError::Params("these people don't make one of Teams' own links".into()))?;
        self.teams.open_page(TeamsPage::Chat(link.clone()));
        Ok(link)
    }

    /// A new mail to `addresses` with `text`, above the signature, for the user to look over: nothing is
    /// sent. What `mail.new` gives. Each address is one a mail goes to, or the mail isn't begun.
    pub(crate) fn teams_mail_people(&mut self, addresses: &[String], text: &str) -> Result<Value, CmdError> {
        let to: Result<Vec<_>, String> = addresses.iter().map(|a| addr::parse_list(a)).collect();
        let to = to.map_err(|bad| CmdError::Params(format!("not an address a mail goes to: {bad}")))?;
        self.mailto_compose(&Mailto { to: addr::format_field(&to.concat()), body: text.to_string(), ..Mailto::default() })
    }

    /// The addresses of the open chat's other members, when it can be called ([`TeamsState::callable`]);
    /// nobody is from the sample's, which has no server.
    pub fn teams_callable(&self) -> Option<Vec<&str>> {
        self.teams.callable(&self.prefs.teams.object_id).filter(|_| !self.sample_teams())
    }

    /// The open chat called: Teams' call link, with video or not, handed to the window as a page.
    /// Refused when the chat can't be called from here, or its members' addresses don't make a
    /// link.
    pub fn teams_call(&mut self, video: bool) -> Result<String, CmdError> {
        if let Some(chat) = &self.teams.open {
            self.teams.past_the_barrier(chat)?;
        }
        let link = self.teams_callable().and_then(|a| teams_call_link(&a, video)).ok_or_else(|| CmdError::Disabled(TEAMS_NO_CALL.into()))?;
        self.teams.open_page(TeamsPage::Call(link.clone()));
        Ok(link)
    }
}
