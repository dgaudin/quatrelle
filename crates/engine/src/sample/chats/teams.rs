// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The studio's Microsoft Teams, played here: it answers each job as the Teams worker would, from
//! chats made up in memory (`teams/story.rs`), and keeps what the user does to them until Quatrelle
//! closes. No chat has a link, and nobody can be called ([`Session::teams_callable`]), so nothing offers to open
//! Teams. Someone of another organisation is there to be written to; whoever is known by an address alone isn't
//! ([`SAMPLE_NO_SERVER`](super::SAMPLE_NO_SERVER)).
//!
//! [`Session::teams_callable`]: crate::Session::teams_callable

use std::collections::HashMap;

use quatrelle_model::pim::teams::{
    Attachment, ChatKind, ChatMessage, ChatRow, ChatSetting, Event, FileOutcome, FileWhy, Job, LocalChat, NotCreated, Op, Outcome, Person, Picture,
    PinnedMessage, Presence, Reaction, Removal, Sender, SetReminder, Status, TeamsMeetingError, TeamsSettings, own_domains, row_name, same_reaction,
    short_line, typed_person,
};

use super::cast::{self, ANA, JUN, OPS, RILEY, SAM, TENANT, Who, ZOE};
use super::{art, kept_for_an_app};

pub(super) mod story;

/// The host the sample's shared files are said to be on (a reserved name, never asked).
pub(super) const FILES_HOST: &str = "files.studio.example";
/// The image kept with a message: the poster's square version.
pub(super) const POSTER: &str = "poster";
/// The file shared: the poster's proof, as in the mail.
pub(super) const PROOF: &str = "proof";

const LINE: usize = 160;

/// A chat as the studio's Teams would have it.
#[derive(Clone)]
pub(super) struct Chat {
    pub row: ChatRow,
    pub people: Vec<&'static Who>,
    /// Oldest first.
    pub messages: Vec<ChatMessage>,
    /// The messages pinned, the last pinned first.
    pub pinned: Vec<String>,
    /// When the user last read it (milliseconds since 1970).
    pub read_to: i64,
}

/// The studio's Teams.
pub(super) struct Teams {
    chats: Vec<Chat>,
    local: Vec<LocalChat>,
    /// The messages deleted here, as they were, for Restore.
    deleted: HashMap<String, ChatMessage>,
    /// When the last message was made: no two share a number.
    last: i64,
}

fn presence_of(user: &str) -> Presence {
    match user {
        u if u == RILEY.guid || u == ZOE.guid => Presence::Available,
        u if u == SAM.guid => Presence::Busy,
        u if u == JUN.guid => Presence::Away,
        u if u == ANA.guid => Presence::Available,
        u if u == OPS.guid => Presence::DoNotDisturb,
        _ => Presence::Unknown,
    }
}

fn is_me(sender: &Sender) -> bool {
    matches!(sender, Sender::User { id, .. } if id == RILEY.guid)
}

impl Chat {
    /// Its row brought up to its last message, and what is unread counted again.
    pub(super) fn sum_up(&mut self) {
        let last = self.messages.iter().rfind(|m| m.deleted.is_none());
        self.row.last_line = last.map(|m| short_line(&m.plain_or_files(), LINE)).unwrap_or_default();
        self.row.at = last.map(|m| m.created).or(self.row.at);
        let unread = self.messages.iter().filter(|m| m.created > self.read_to && !is_me(&m.sender)).count();
        self.row.unread = u32::try_from(unread).unwrap_or(0);
    }

    fn at(&mut self, id: &str) -> Option<&mut ChatMessage> {
        self.messages.iter_mut().find(|m| m.id == id)
    }

    fn pins(&self) -> Event {
        let of = |id: &String| self.messages.iter().find(|m| m.id == *id);
        let pin = |m: &ChatMessage| PinnedMessage {
            id: m.id.clone(),
            author: match &m.sender {
                Sender::User { name, .. } => name.clone(),
                _ => String::new(),
            },
            excerpt: short_line(&m.plain_or_files(), LINE),
            at: m.created,
            expires: None,
        };
        Event::Pinned { chat: self.row.id.clone(), messages: self.pinned.iter().filter_map(of).map(pin).collect() }
    }

    fn shown(&self) -> Event {
        Event::Messages { chat: self.row.id.clone(), messages: self.messages.clone(), fresh: true, older: false }
    }

    fn members(&self) -> Event {
        let members = self.people.iter().map(|w| w.member()).collect();
        Event::Members { chat: self.row.id.clone(), members, web_url: None, first: true }
    }

    /// `emoji` of the user's on message `id`, set or taken back.
    fn react(&mut self, id: &str, emoji: &str, on: bool) {
        let me = RILEY.guid.to_string();
        let Some(m) = self.at(id) else { return };
        for r in m.reactions.iter_mut().filter(|r| same_reaction(&r.emoji, emoji)) {
            r.users.retain(|u| *u != me);
            if on {
                r.users.push(me.clone());
            }
        }
        if on && !m.reactions.iter().any(|r| same_reaction(&r.emoji, emoji)) {
            m.reactions.push(Reaction { emoji: emoji.into(), users: vec![me], ..Reaction::default() });
        }
        m.reactions.retain(|r| !r.users.is_empty());
    }
}

impl Teams {
    pub(super) fn new(now: i64) -> Teams {
        let (chats, local) = story::chats(now);
        Teams { chats, local, deleted: HashMap::new(), last: 0 }
    }

    /// The settings of the sample's own sign-in, the rest as `before`.
    pub(super) fn settings(before: &TeamsSettings) -> TeamsSettings {
        TeamsSettings {
            on: true,
            signed_in: true,
            name: RILEY.name.into(),
            address: RILEY.email.into(),
            object_id: RILEY.guid.into(),
            tenant_id: TENANT.into(),
            drive_host: Some(FILES_HOST.into()),
            // Asked for at a sign-in, which the sample has none of.
            meetings: true,
            leave: true,
            ..before.clone()
        }
    }

    pub(super) fn is_ours(settings: &TeamsSettings) -> bool {
        settings.object_id == RILEY.guid
    }

    fn at(&mut self, chat: &str) -> Option<&mut Chat> {
        self.chats.iter_mut().find(|c| c.row.id == chat)
    }

    fn row(&mut self, chat: &str) -> Vec<Event> {
        let Some(c) = self.at(chat) else { return Vec::new() };
        c.sum_up();
        vec![Event::Chats { rows: vec![c.row.clone()] }]
    }

    /// What is told of `chat` once `local` was done to it.
    fn done(&mut self, chat: &str, local: String) -> Vec<Event> {
        let shown = self.at(chat).map(|c| c.shown());
        let mut told: Vec<Event> = shown.into_iter().collect();
        told.push(Event::Outbox { chat: chat.into(), items: Vec::new(), took: Some(local) });
        told.extend(self.row(chat));
        told
    }

    fn op(&mut self, op: Op, now: i64) -> Vec<Event> {
        let ms = now.saturating_mul(1000);
        match op {
            Op::Send { chat, local, body, mentions, parts } => {
                self.last = ms.max(self.last.saturating_add(1));
                let at = self.last;
                if let Some(c) = self.at(&chat) {
                    // A file goes by its name alone: there is nowhere to put it.
                    let attachments =
                        parts.iter().map(|p| Attachment::File { id: name_of(p), name: name_of(p), url: String::new(), size: None }).collect();
                    c.messages.push(ChatMessage {
                        id: at.to_string(),
                        chat: chat.clone(),
                        sender: RILEY.in_teams(),
                        created: at,
                        modified: at,
                        body,
                        mentions,
                        attachments,
                        ..ChatMessage::default()
                    });
                    c.read_to = at;
                }
                self.done(&chat, local)
            }
            Op::Edit { chat, local, message, body, mentions, .. } => {
                if let Some(m) = self.at(&chat).and_then(|c| c.at(&message)) {
                    (m.body, m.mentions, m.edited, m.modified) = (body, mentions, Some(ms), ms);
                }
                self.done(&chat, local)
            }
            Op::Delete { chat, local, message, .. } => {
                let mut was = None;
                if let Some(m) = self.at(&chat).and_then(|c| c.at(&message)) {
                    let empty = ChatMessage {
                        id: m.id.clone(),
                        chat: m.chat.clone(),
                        sender: m.sender.clone(),
                        created: m.created,
                        modified: ms,
                        deleted: Some(ms),
                        ..ChatMessage::default()
                    };
                    was = Some(std::mem::replace(m, empty));
                }
                self.deleted.extend(was.map(|m| (message, m)));
                self.done(&chat, local)
            }
            Op::Undelete { chat, local, message, .. } => {
                if let Some(was) = self.deleted.remove(&message)
                    && let Some(m) = self.at(&chat).and_then(|c| c.at(&message))
                {
                    *m = ChatMessage { modified: ms, ..was };
                }
                self.done(&chat, local)
            }
            Op::React { chat, local, message, emoji, on, .. } => {
                if let Some(c) = self.at(&chat) {
                    c.react(&message, &emoji, on);
                }
                self.done(&chat, local)
            }
            Op::MarkRead { chat } => {
                if let Some(c) = self.at(&chat) {
                    c.read_to = c.messages.last().map_or(0, |m| m.created);
                }
                self.row(&chat)
            }
        }
    }

    fn set(&mut self, chat: &str, setting: ChatSetting) -> Vec<Event> {
        let Some(c) = self.at(chat) else { return vec![Event::SettingDone { chat: chat.into(), setting, outcome: Outcome::Gone }] };
        let mut told = Vec::new();
        match &setting {
            ChatSetting::Read => c.read_to = c.messages.last().map_or(0, |m| m.created),
            ChatSetting::Unread => c.read_to = c.messages.iter().rfind(|m| !is_me(&m.sender)).map_or(0, |m| m.created.saturating_sub(1)),
            ChatSetting::ReadUpTo { at, .. } => c.read_to = *at,
            ChatSetting::ReadTo { message } => {
                let at = c.messages.iter().find(|m| m.id == *message).map_or(0, |m| m.created);
                c.read_to = c.read_to.max(at);
            }
            ChatSetting::Name(name) => c.row.name.clone_from(name),
            ChatSetting::Hidden(on) => c.row.hidden = *on,
            ChatSetting::Pin { message, on } => {
                c.pinned.retain(|p| p != message);
                if *on {
                    c.pinned.insert(0, message.clone());
                }
                told.push(c.pins());
            }
            _ => {}
        }
        told.push(Event::SettingDone { chat: chat.into(), setting, outcome: Outcome::Done });
        told.extend(self.row(chat));
        told
    }

    /// A setting Teams doesn't keep, kept here as the worker keeps it beside its copy.
    fn keep(&mut self, chat: &str, setting: &ChatSetting) {
        if !self.local.iter().any(|l| l.chat == chat) {
            self.local.push(LocalChat { chat: chat.into(), ..LocalChat::default() });
        }
        let Some(l) = self.local.iter_mut().find(|l| l.chat == chat) else { return };
        match setting {
            ChatSetting::Favorite(on) => l.favorite = *on,
            ChatSetting::Archived(on) => l.archived = *on,
            ChatSetting::Notify(level) => l.level = *level,
            ChatSetting::MuteUntil(at) => l.muted_until = (*at).max(0),
            ChatSetting::Remind { message, at } => {
                l.reminders.retain(|r| r.message != *message);
                if *at > 0 {
                    l.reminders.push(SetReminder { room: chat.into(), message: message.clone(), at: *at });
                }
            }
            _ => {}
        }
        self.local.retain(|l| !l.is_plain());
    }

    fn found(&self, query: &str) -> Event {
        let wanted = query.trim().to_lowercase();
        let named = self.chats.iter().filter(|c| c.row.name.to_lowercase().contains(&wanted)).map(|c| (c.row.id.clone(), String::new()));
        let said = |c: &Chat| -> Vec<(String, String)> {
            let holds = |m: &&ChatMessage| m.deleted.is_none() && m.plain_or_files().to_lowercase().contains(&wanted);
            c.messages.iter().rev().filter(holds).map(|m| (c.row.id.clone(), m.id.clone())).collect()
        };
        let hits = named.chain(self.chats.iter().flat_map(said)).collect();
        Event::Found { query: query.into(), hits, indexing: false, partial: false }
    }

    fn create(&mut self, local: String, people: &[Person], topic: Option<String>, now: i64) -> Vec<Event> {
        let them: Vec<&'static Who> = people.iter().filter_map(|p| cast::ALL.iter().find(|w| w.guid == p.id)).collect();
        let Some(first) = them.first().copied() else {
            return vec![Event::NotCreated { local, why: NotCreated::Refused, code: None }];
        };
        self.last = now.saturating_mul(1000).max(self.last.saturating_add(1));
        let two = them.len() == 1;
        let kind = if two { ChatKind::OneOnOne } else { ChatKind::Group };
        let mut made = chat_of(&format!("19:sample-{}", self.last), topic.as_deref(), kind, &[&[&RILEY], &them[..]].concat());
        made.row.person = two.then(|| first.guid.into());
        made.row.at = Some(self.last);
        let (id, row) = (made.row.id.clone(), made.row.clone());
        self.chats.push(made);
        vec![Event::Chats { rows: vec![row] }, Event::Created { local, chat: id }]
    }

    /// What the worker would report for `job` at `now` (seconds since 1970).
    pub(super) fn answer(&mut self, job: Job, now: i64) -> Vec<Event> {
        match job {
            Job::Start { .. } => {
                self.chats.iter_mut().for_each(Chat::sum_up);
                vec![
                    Event::Account {
                        name: RILEY.name.into(),
                        address: RILEY.email.into(),
                        object_id: RILEY.guid.into(),
                        tenant_id: TENANT.into(),
                        drive_host: Some(FILES_HOST.into()),
                    },
                    Event::LocalSettings { chats: self.local.clone(), answered: false },
                    Event::Chats { rows: self.chats.iter().map(|c| c.row.clone()).collect() },
                    Event::Unsent { count: 0 },
                    Event::Status { status: Status::UpToDate },
                ]
            }
            // Signed in already: there is no other sign-in to go through.
            Job::SignIn { .. } => vec![Event::Status { status: Status::UpToDate }],
            Job::SignOut { .. } => vec![Event::Status { status: Status::SignedOut }],
            Job::Stop | Job::Retry { .. } | Job::Discard { .. } | Job::DiscardUnnumbered { .. } | Job::DeleteSetAside { .. } => Vec::new(),
            Job::Open { chat: None } => Vec::new(),
            Job::Open { chat: Some(chat) } => {
                let Some(c) = self.at(&chat) else { return vec![Event::Removed { chat }] };
                vec![c.members(), c.shown(), Event::Outbox { chat, items: Vec::new(), took: None }]
            }
            Job::Page { chat, .. } => vec![Event::Messages { chat, messages: Vec::new(), fresh: false, older: false }],
            Job::Visible { users } => {
                let presences = users
                    .into_iter()
                    .map(|u| {
                        let p = presence_of(&u);
                        (u, p)
                    })
                    .collect();
                vec![Event::Presence { presences }]
            }
            Job::Search { query } => vec![self.found(&query)],
            Job::Picture { picture, .. } => vec![match &picture {
                Picture::Hosted { hosted, .. } if hosted == POSTER => Event::Picture { picture, bytes: art::poster_png() },
                Picture::Photo { user } => {
                    let who = cast::ALL.iter().find(|w| w.guid == *user);
                    match who.and_then(|w| crate::sample::photos::photo_of(w.email)) {
                        Some(bytes) => Event::Picture { picture, bytes },
                        None => Event::NoPicture { picture },
                    }
                }
                _ => Event::NoPicture { picture },
            }],
            Job::Op { op } => self.op(op, now),
            Job::Find { chat, message } => {
                let Some(c) = self.at(&chat) else { return vec![Event::Removed { chat }] };
                vec![c.members(), c.shown(), Event::Placed { chat, message, newest: true }]
            }
            Job::File { chat, message, attachment, .. } => {
                let saved = (attachment == PROOF).then(|| kept_for_an_app(story::PROOF_NAME, None, &crate::sample::sample_pdf()));
                let outcome = match saved {
                    Some(Ok(path)) => FileOutcome::Saved { path },
                    _ => FileOutcome::Failed { why: FileWhy::Gone, code: None },
                };
                vec![Event::File { chat, message, attachment, outcome }]
            }
            Job::Directory { query } if query.trim().is_empty() => Vec::new(),
            Job::Directory { query } => {
                let mut people: Vec<Person> = cast::found(&query).map(Who::person).collect();
                if people.is_empty() {
                    let own = own_domains(&Teams::settings(&TeamsSettings::default()));
                    people.extend(typed_person(&query, &own));
                }
                vec![Event::People { query, people, failed: false }]
            }
            Job::Create { local, people, topic } => self.create(local, &people, topic, now),
            Job::MeetingCreate { ask, .. } => vec![Event::MeetingCreated { ask, meeting: None, error: Some(TeamsMeetingError::NotAllowed) }],
            Job::MeetingUpdate { id, .. } => vec![Event::MeetingUpdated { id, meeting: None, error: Some(TeamsMeetingError::NotAllowed) }],
            Job::MeetingDelete { id } => vec![Event::MeetingDeleted { id, error: Some(TeamsMeetingError::NotAllowed) }],
            Job::MeetingAccess { ask, .. } => vec![Event::MeetingAccess { ask, access: None, error: Some(TeamsMeetingError::NotAllowed) }],
            Job::Vet { chat } => {
                if let Some(c) = self.at(&chat) {
                    c.row.stranger = false;
                }
                self.row(&chat)
            }
            Job::Setting { chat, setting } => self.set(&chat, setting),
            Job::Remove { chat, what: what @ Removal::Leave } => {
                self.chats.retain(|c| c.row.id != chat);
                vec![Event::RemovalDone { chat: chat.clone(), what, outcome: Outcome::Done }, Event::Removed { chat }]
            }
            Job::Remove { chat, what } => vec![Event::RemovalDone { chat, what, outcome: Outcome::Refused { code: 403 } }],
            Job::Pinned { chat } => self.at(&chat).map(|c| c.pins()).into_iter().collect(),
            Job::Local { chat, setting } => {
                self.keep(&chat, &setting);
                vec![Event::LocalSettings { chats: self.local.clone(), answered: true }]
            }
        }
    }
}

/// The name of the file or picture attached.
fn name_of(part: &quatrelle_model::pim::teams::Part) -> String {
    let (quatrelle_model::pim::teams::Part::File { path } | quatrelle_model::pim::teams::Part::Picture { path }) = part;
    std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// A chat of `people` (the user among them) with nothing said in it.
pub(super) fn chat_of(id: &str, topic: Option<&str>, kind: ChatKind, people: &[&'static Who]) -> Chat {
    let named = quatrelle_model::pim::teams::Chat {
        id: id.into(),
        kind: kind.clone(),
        topic: topic.map(Into::into),
        members: people.iter().map(|w| w.member()).collect(),
        last_read: None,
        hidden: false,
        left: false,
        unreadable: None,
        preview: None,
        last_activity: None,
        updated: None,
        web_url: None,
        tenant_id: None,
        join_url: None,
    };
    let other = people.iter().find(|w| w.guid != RILEY.guid).filter(|_| kind == ChatKind::OneOnOne);
    let row = ChatRow {
        id: id.into(),
        name: row_name(&named, RILEY.guid),
        kind,
        last_line: String::new(),
        last_external: false,
        at: None,
        unread: 0,
        hidden: false,
        left: false,
        unreadable: false,
        external: people.iter().any(|w| w.outside()),
        members: u32::try_from(people.len()).unwrap_or(0),
        person: other.map(|w| w.guid.into()),
        call: false,
        unchecked: false,
        federated: false,
        source: None,
        favorite: false,
        archived: false,
        muted: false,
        link: None,
        foreign: false,
        join_url: None,
        stranger: false,
        members_said: true,
        people: people.iter().filter(|w| w.guid != RILEY.guid).map(|w| w.in_row()).collect(),
    };
    Chat { row, people: people.to_vec(), messages: Vec::new(), pinned: Vec::new(), read_to: 0 }
}
