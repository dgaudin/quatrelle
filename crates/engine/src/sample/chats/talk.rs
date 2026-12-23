// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The studio's Nextcloud Talk, played here: it answers each job as the Talk worker would, from
//! conversations made up in memory (`talk/story.rs`, each a `talk/room.rs`), and keeps what the user does to them until
//! Quatrelle closes. What would need a server says so ([`SAMPLE_NO_SERVER`]).

use quatrelle_mime::rich::talk::{TalkText, talk_text};
use quatrelle_model::pim::talk::{
    Event, Job, LaterError, MemberError, NewLater, NewPoll, NewRoom, NotEntered, Place, Predefined, PreviewAnswer, RichObject, RoomRule,
    SharedAnswer, SharedKind, StartedRoom, StatusChange, StatusKind, TalkHit, TalkLater, TalkMember, TalkOwn, TalkPerson, TalkPick, TalkPoll,
    TalkReactors, TalkRole, TalkRoom, TalkSource, TalkStatus, TalkSuggestion, ThreadPage, row_id, sort_members,
};
use quatrelle_model::pim::teams::{
    Attachment, ChatKind, ChatMessage, ChatSetting, Fresh, OutKind, OutState, Outcome, Outgoing, PinnedMessage, Preview, QUOTE_CHARS, Quote,
    QuotedImage, Reaction, Removal, Sender, SetReminder, Status, ThreadMark, ThreadSummary, same_reaction, short_line,
};

use super::cast::{self, RILEY, Who};
use super::{SAMPLE_NO_SERVER, art, kept_for_an_app};

mod room;
pub(super) mod story;

use room::{LINE, Room, is_me, name_of, number, read, status_of};

/// The studio's Talk.
pub(super) struct Talk {
    account: String,
    rooms: Vec<Room>,
    own: TalkOwn,
    reminders: Vec<SetReminder>,
    /// The number of the next message, poll or scheduled message.
    next: i64,
}

/// What the sample's shared files hold, by their path on the made-up server.
fn file_at(path: &str) -> Option<Vec<u8>> {
    match path {
        story::ROOFTOP_PATH => Some(art::rooftop_png()),
        story::TUNE_PATH => Some(art::tune_wav()),
        story::SHOTS_PATH => Some(art::SHOTS.as_bytes().to_vec()),
        story::PROOF_PATH => Some(crate::sample::sample_pdf()),
        _ => None,
    }
}

impl Talk {
    pub(super) fn new(account: &str, now: i64, offset: i64) -> Talk {
        let (rooms, next) = story::rooms(now, offset);
        let status = TalkStatus { kind: StatusKind::Online, ..TalkStatus::default() };
        Talk { account: account.into(), rooms, own: TalkOwn { status, user_defined: true }, reminders: Vec::new(), next }
    }

    fn account(&self) -> String {
        self.account.clone()
    }

    fn number(&mut self) -> i64 {
        self.next = self.next.saturating_add(1);
        self.next
    }

    fn at(&mut self, token: &str) -> Option<&mut Room> {
        self.rooms.iter_mut().find(|r| r.info.token == token)
    }

    fn line(&mut self, token: &str) -> Vec<Event> {
        let account = self.account();
        let Some(room) = self.at(token) else { return Vec::new() };
        room.sum_up();
        vec![Event::Rooms { account, rooms: vec![room.info.clone()], invitations: Vec::new(), full: false }]
    }

    fn threads(&mut self, token: &str) -> Vec<Event> {
        let account = self.account();
        let Some(room) = self.at(token) else { return Vec::new() };
        vec![Event::Threads { account, room: token.into(), threads: room.threads(), up_to: room.last_id() }]
    }

    fn members(&mut self, token: &str, ask: u64) -> Vec<Event> {
        let account = self.account();
        let Some(room) = self.at(token) else { return Vec::new() };
        let count = u32::try_from(room.people.len()).unwrap_or(0);
        vec![
            Event::MembersRead { account: account.clone(), room: token.into(), ask, result: Ok((room.people.clone(), false)) },
            Event::People { account, room: token.into(), people: room.people_there(), count },
        ]
    }

    /// What the user wrote put in room `token`, and what is told of it.
    fn wrote(&mut self, token: &str, text: &str, objects: Vec<RichObject>, place: &Place, now: i64) -> Vec<Event> {
        let (account, id) = (self.account(), self.number());
        let Some(room) = self.at(token) else { return Vec::new() };
        let said = room.say(id, RILEY.in_talk(), now.saturating_mul(1000), text, objects, place);
        // Writing in a conversation reads it.
        room.info.last_read = id;
        let mut told = Vec::new();
        if place.title.is_some() {
            told.extend(self.threads(token));
        }
        told.push(Event::News { account, room: token.into(), messages: vec![said] });
        if place.title.is_none() {
            told.extend(self.threads(token));
        }
        told.extend(self.line(token));
        told
    }

    /// The files `paths` shared in room `token` by their names, a message each, the last with `words`.
    fn shares(&mut self, token: &str, paths: &[String], words: &str, place: &Place, now: i64) -> Vec<Event> {
        let mut told = Vec::new();
        for (left, path) in (0..paths.len()).rev().zip(paths) {
            let name = std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let id = self.number().to_string();
            let file = RichObject { key: "file".into(), kind: "file".into(), id, name, ..RichObject::default() };
            told.extend(self.wrote(token, if left == 0 { words } else { "" }, vec![file], place, now));
        }
        told
    }

    /// A change of a message of room `token`: an edit, a deletion, a reaction.
    fn changed(&mut self, token: &str, what: &OutKind, text: &str, now: i64) -> Vec<Event> {
        let account = self.account();
        let Some(room) = self.at(token) else { return Vec::new() };
        let ms = now.saturating_mul(1000);
        let id = match what {
            OutKind::Edit { message, .. } => {
                let TalkText { body, mentions, .. } = read(text, Vec::new());
                if let Some(m) = room.at(message) {
                    (m.body, m.mentions, m.edited, m.modified) = (body, mentions, Some(ms), ms);
                }
                message
            }
            OutKind::Delete { message, .. } => {
                room.reacted.retain(|(m, ..)| m != message);
                room.pinned.retain(|p| p != message);
                if let Some(m) = room.at(message) {
                    *m = ChatMessage {
                        deleted: Some(ms),
                        modified: ms,
                        body: Default::default(),
                        mentions: Vec::new(),
                        reactions: Vec::new(),
                        attachments: Vec::new(),
                        replyable: false,
                        ..m.clone()
                    };
                }
                message
            }
            OutKind::React { message, emoji, on, .. } => {
                room.reacted.retain(|(m, e, who)| !(m == message && same_reaction(e, emoji) && is_me(who)));
                if *on {
                    room.reacted.push((message.clone(), emoji.clone(), RILEY.in_talk()));
                }
                room.count_reactions(message);
                message
            }
            OutKind::Send | OutKind::Undelete { .. } => return Vec::new(),
        };
        let messages: Vec<ChatMessage> = room.messages.iter().filter(|m| m.id == *id).cloned().collect();
        let mut told = vec![Event::Changed { account, room: token.into(), messages }];
        told.extend(self.threads(token));
        told.extend(self.line(token));
        told
    }

    /// The conversation with `people`, the one of two there is already, or a new one.
    fn with(&mut self, people: &[TalkPick], name: &str, two: bool, now: i64) -> String {
        if let (true, [only]) = (two, people)
            && let Some(there) = self.rooms.iter().find(|r| r.info.kind == ChatKind::OneOnOne && r.info.peer.as_deref() == Some(only.id.as_str()))
        {
            return there.info.token.clone();
        }
        let token = format!("sample{}", self.number());
        let mut room = Room::default();
        let peer = people.first().filter(|_| two);
        room.info = TalkRoom {
            token: token.clone(),
            name: name.into(),
            kind: if two { ChatKind::OneOnOne } else { ChatKind::Group },
            last_activity: now,
            participant_type: 1,
            can_leave: true,
            can_delete: !two,
            peer: peer.map(|p| p.id.clone()),
            status: peer.and_then(|p| status_of(&p.id)),
            ..TalkRoom::default()
        };
        room.add_people(&[(&RILEY, TalkRole::Owner)]);
        for p in people {
            if let Some(who) = cast::ALL.iter().find(|w| w.id == p.id) {
                room.add_people(&[(who, TalkRole::User)]);
            }
        }
        self.rooms.push(room);
        token
    }

    fn poll(&mut self, token: &str, poll: i64) -> Option<&mut TalkPoll> {
        self.at(token)?.polls.iter_mut().find(|p| p.id == poll)
    }

    fn poll_told(&mut self, token: &str, ask: Option<u64>, poll: i64) -> Vec<Event> {
        let (account, room) = (self.account(), token.to_string());
        let said = self.poll(token, poll).cloned();
        let done = ask.map(|ask| Event::PollDone { account: account.clone(), ask, error: None });
        let now = match said {
            Some(poll) => Event::Poll { account, room, poll },
            None => Event::PollGone { account, room, poll },
        };
        done.into_iter().chain([now]).collect()
    }

    fn make_poll(&mut self, token: &str, ask: u64, poll: NewPoll, place: &Place, now: i64) -> Vec<Event> {
        let id = self.number();
        let question = poll.question.clone();
        let made = TalkPoll {
            id,
            votes: Some(vec![0; poll.options.len()]),
            voters: Some(0),
            question: poll.question,
            options: poll.options,
            author: RILEY.in_talk(),
            anonymous: poll.anonymous,
            max_votes: u32::from(!poll.multiple),
            ..TalkPoll::default()
        };
        if let Some(room) = self.at(token) {
            room.polls.push(made);
        }
        let mut told = self.wrote(token, "{object}", vec![poll_object(id, &question)], place, now);
        told.extend(self.poll_told(token, Some(ask), id));
        told
    }

    fn vote(&mut self, token: &str, ask: u64, poll: i64, options: Vec<u32>) -> Vec<Event> {
        if let Some(p) = self.poll(token, poll).filter(|p| p.votable() && p.choice_ok(&options)) {
            let had = !p.mine.is_empty();
            let count = |votes: &mut Option<Vec<u32>>, n: u32, up: bool| {
                if let Some(v) = votes.as_mut().and_then(|v| v.get_mut(usize::try_from(n).unwrap_or(usize::MAX))) {
                    *v = if up { v.saturating_add(1) } else { v.saturating_sub(1) };
                }
            };
            p.mine.iter().for_each(|n| count(&mut p.votes, *n, false));
            options.iter().for_each(|n| count(&mut p.votes, *n, true));
            p.voters = p.voters.map(|v| v.saturating_sub(u32::from(had)).saturating_add(u32::from(!options.is_empty())));
            p.details.retain(|(_, who)| !is_me(who));
            if !p.anonymous {
                p.details.extend(options.iter().map(|n| (*n, RILEY.in_talk())));
            }
            p.mine = options;
            p.mine.sort_unstable();
        }
        self.poll_told(token, Some(ask), poll)
    }

    fn set(&mut self, token: &str, setting: ChatSetting) -> Vec<Event> {
        let account = self.account();
        let Some(room) = self.at(token) else {
            return vec![Event::SettingDone { account, room: token.into(), setting, outcome: Outcome::Gone }];
        };
        room.info.apply(&setting);
        let mut told = Vec::new();
        match &setting {
            ChatSetting::Read => room.info.last_read = room.last_id(),
            // The last message from someone else is unread again.
            ChatSetting::Unread => {
                let last = room.messages.iter().rfind(|m| !is_me(&m.sender)).map_or(0, |m| number(&m.id));
                room.info.last_read = last.saturating_sub(1);
            }
            ChatSetting::Pin { message, on } => {
                room.pinned.retain(|p| p != message);
                if *on {
                    room.pinned.insert(0, message.clone());
                }
                told.push(Event::Pinned { account: account.clone(), room: token.into(), messages: room.pins() });
            }
            ChatSetting::Remind { message, at } => {
                self.reminders.retain(|r| !(r.room == token && r.message == *message));
                if *at > 0 {
                    self.reminders.push(SetReminder { room: token.into(), message: message.clone(), at: *at });
                }
                told.push(self.reminders_told());
            }
            _ => {}
        }
        told.push(Event::SettingDone { account, room: token.into(), setting, outcome: Outcome::Done });
        told.extend(self.line(token));
        told
    }

    fn reminders_told(&self) -> Event {
        Event::Reminders { account: self.account(), set_here: self.reminders.clone(), due: Vec::new() }
    }

    fn remove(&mut self, token: &str, what: Removal) -> Vec<Event> {
        let account = self.account();
        let done = Event::RemovalDone { account: account.clone(), room: token.into(), what, outcome: Outcome::Done };
        if what == Removal::ClearHistory {
            if let Some(room) = self.at(token) {
                room.messages.clear();
                room.reacted.clear();
                room.threads.clear();
                room.polls.clear();
                room.pinned.clear();
                room.info.last_activity = 0;
            }
            return [done].into_iter().chain(self.threads(token)).chain(self.line(token)).collect();
        }
        self.rooms.retain(|r| r.info.token != token);
        self.reminders.retain(|r| r.room != token);
        vec![done, Event::Gone { account, room: token.into() }]
    }

    fn laters(&mut self, token: &str, ask: u64) -> Vec<Event> {
        let account = self.account();
        let Some(room) = self.at(token) else { return Vec::new() };
        room.laters.sort_by_key(|l| l.at);
        let read = Event::LatersRead { account, room: token.into(), ask, result: Ok(room.laters.clone()) };
        [read].into_iter().chain(self.line(token)).collect()
    }

    /// A message to be sent later made, changed (`id`) or, without `later`, taken away.
    fn later(&mut self, token: &str, ask: u64, id: Option<String>, later: Option<NewLater>) -> Vec<Event> {
        let (account, fresh) = (self.account(), self.number().to_string());
        let mut error = None;
        if let Some(room) = self.at(token) {
            let line = |to: Option<i64>| {
                to.and_then(|to| room.messages.iter().find(|m| number(&m.id) == to)).map(|m| short_line(&m.plain_or_files(), QUOTE_CHARS))
            };
            match (id, later) {
                (None, Some(l)) => {
                    let answers = line(l.place.reply_to);
                    let made =
                        TalkLater { id: fresh, text: l.text, at: l.at, silent: l.place.silent, answers, thread: l.place.thread, failed: false };
                    room.laters.push(made);
                }
                (Some(id), Some(l)) => match room.laters.iter_mut().find(|x| x.id == id) {
                    Some(x) => (x.text, x.at, x.silent) = (l.text, l.at, l.place.silent),
                    None => error = Some(LaterError::Gone),
                },
                (Some(id), None) => room.laters.retain(|x| x.id != id),
                (None, None) => {}
            }
        }
        let done = Event::LaterDone { account, room: token.into(), ask, error };
        [done].into_iter().chain(self.laters(token, ask)).collect()
    }

    /// The scheduled messages whose time has come, said in their conversation as the server would.
    pub(super) fn due(&mut self, now: i64) -> Vec<Event> {
        let mut told = Vec::new();
        for token in self.rooms.iter().filter(|r| r.laters.iter().any(|l| l.at <= now)).map(|r| r.info.token.clone()).collect::<Vec<_>>() {
            let Some(room) = self.at(&token) else { continue };
            let (due, wait): (Vec<TalkLater>, Vec<TalkLater>) = std::mem::take(&mut room.laters).into_iter().partition(|l| l.at <= now);
            room.laters = wait;
            for l in due {
                told.extend(self.wrote(&token, &l.text, Vec::new(), &Place { thread: l.thread, silent: l.silent, ..Place::default() }, now));
            }
            told.extend(self.laters(&token, 0));
        }
        told
    }

    fn found(&self, term: &str, here: Option<&str>) -> Vec<TalkHit> {
        let wanted = term.trim().to_lowercase();
        let rooms = self.rooms.iter().filter(|r| here.is_none_or(|t| t == r.info.token));
        let of = |r: &Room, m: &ChatMessage| TalkHit {
            token: r.info.token.clone(),
            message: number(&m.id),
            title: name_of(&m.sender),
            line: short_line(&m.plain_or_files(), LINE),
            actor: Some(m.sender.clone()),
            at: m.created / 1000,
            expires: None,
        };
        let mut hits: Vec<TalkHit> = rooms
            .flat_map(|r| {
                r.messages.iter().filter(|m| m.deleted.is_none() && m.plain_or_files().to_lowercase().contains(&wanted)).map(move |m| of(r, m))
            })
            .collect();
        hits.sort_by_key(|h| std::cmp::Reverse(h.at));
        hits
    }

    fn status(&mut self, change: StatusChange) {
        let s = &mut self.own.status;
        match change {
            StatusChange::Kind(kind) => s.kind = kind,
            StatusChange::Predefined { id, clear_at } => {
                if let Some(p) = predefined().into_iter().find(|p| p.id == id) {
                    (s.icon, s.message, s.clear_at) = (p.icon, p.message, clear_at);
                }
            }
            StatusChange::Custom { icon, text, clear_at } => (s.icon, s.message, s.clear_at) = (icon, text, clear_at),
            StatusChange::ClearMessage => (s.icon, s.message, s.clear_at) = (String::new(), String::new(), 0),
        }
    }

    /// What the worker would report for `job` at `now` (seconds since 1970).
    pub(super) fn answer(&mut self, job: Job, now: i64) -> Vec<Event> {
        let account = self.account();
        let refused = || Some(SAMPLE_NO_SERVER.to_string());
        match job {
            Job::Start { .. } => {
                self.rooms.iter_mut().for_each(Room::sum_up);
                vec![
                    Event::UserId { account: account.clone(), id: RILEY.id.into() },
                    Event::Rooms {
                        account: account.clone(),
                        rooms: self.rooms.iter().map(|r| r.info.clone()).collect(),
                        invitations: Vec::new(),
                        full: true,
                    },
                    Event::Own { account: account.clone(), own: Some(self.own.clone()) },
                    self.reminders_told(),
                    Event::Status { account, status: Status::UpToDate },
                ]
            }
            // Its idle user is nobody's to know, and nothing waits to be sent again.
            Job::Stop { .. } | Job::Idle { .. } | Job::Revise { .. } | Job::Retry { .. } | Job::Discard { .. } => Vec::new(),
            Job::Open { room: None, .. } => Vec::new(),
            Job::Open { room: Some(room), .. } => {
                let mut told = self.threads(&room);
                let Some(r) = self.at(&room) else { return vec![Event::Gone { account, room }] };
                let count = u32::try_from(r.people.len()).unwrap_or(0);
                told.push(Event::Messages { account: account.clone(), room: room.clone(), messages: r.shown(), older: false, more_before: false });
                told.push(Event::People { account: account.clone(), room: room.clone(), people: r.people_there(), count });
                told.push(Event::Pinned { account, room, messages: r.pins() });
                told
            }
            Job::Older { room, .. } => vec![Event::Messages { account, room, messages: Vec::new(), older: true, more_before: false }],
            Job::OpenAt { room, message, .. } => {
                let messages = self.at(&room).map(|r| r.shown()).unwrap_or_default();
                let at = message.to_string();
                let found = messages.iter().any(|m| m.id == at);
                vec![Event::Around { account, room, messages: if found { messages } else { Vec::new() }, at, found }]
            }
            Job::Retell { room, .. } => {
                let messages = self.at(&room).map(|r| r.shown()).unwrap_or_default();
                vec![Event::Retold { account, room, messages, more_before: false }]
            }
            Job::Send { room, text, place, .. } => {
                let mut told = self.wrote(&room, &text, Vec::new(), &place, now);
                told.push(Event::Outbox { account, outgoing: Vec::new() });
                told
            }
            Job::Change { room, local, what, text, .. } => {
                // In the outbox for a moment, which lets go of what the window drew at once.
                let going = Outgoing { local, chat: row_id(&account, &room), what: what.clone(), state: OutState::Sending, ..Outgoing::default() };
                let mut told = vec![Event::Outbox { account: account.clone(), outgoing: vec![going] }];
                told.extend(self.changed(&room, &what, &text, now));
                told.push(Event::Outbox { account, outgoing: Vec::new() });
                told
            }
            Job::Reactors { room, message, ask, .. } => {
                let mut list: Vec<TalkReactors> = Vec::new();
                let id = message.to_string();
                for (_, emoji, who) in self.at(&room).iter().flat_map(|r| &r.reacted).filter(|(m, ..)| *m == id) {
                    let mine = is_me(who);
                    match list.iter_mut().find(|r| same_reaction(&r.emoji, emoji)) {
                        Some(r) => {
                            r.people.push(who.clone());
                            (r.count, r.mine) = (r.count.saturating_add(1), r.mine || mine);
                        }
                        None => list.push(TalkReactors { emoji: emoji.clone(), people: vec![who.clone()], count: 1, mine }),
                    }
                }
                vec![Event::Reactors { account, ask, room, message: id, list }]
            }
            Job::MarkRead { room, last, .. } => {
                if let Some(r) = self.at(&room) {
                    r.info.last_read = r.info.last_read.max(last);
                }
                self.line(&room)
            }
            Job::Create { ask, .. } => vec![Event::Created { account, ask, created: Err(SAMPLE_NO_SERVER.into()) }],
            Job::Invitation { id, .. } => vec![Event::Answered { account, id, error: refused() }],
            Job::Download { ask, path, name, to, .. } => {
                let result =
                    file_at(&path).ok_or_else(|| SAMPLE_NO_SERVER.to_string()).and_then(|bytes| kept_for_an_app(&name, to.as_deref(), &bytes));
                vec![Event::Downloaded { account, ask, result }]
            }
            Job::Preview { room, file, .. } => {
                let answer = if file == story::ROOFTOP_FILE { PreviewAnswer::Bytes { bytes: art::rooftop_png() } } else { PreviewAnswer::Refused };
                vec![Event::Preview { account, room, file, answer }]
            }
            // A file goes by its name alone: there is nowhere to put it.
            Job::Attach { room, ask, file, place, .. } => {
                let mut told = self.shares(&room, &[file], "", &place, now);
                told.push(Event::Attached { account, ask, error: None });
                told
            }
            Job::Mentions { room, ask, search, .. } => {
                let wanted = search.to_lowercase();
                let there = self.at(&room).map(|r| r.people.clone()).unwrap_or_default();
                let list = there
                    .into_iter()
                    .filter(|p| !p.me && p.source == TalkSource::User && p.name.to_lowercase().contains(&wanted))
                    .map(|p| TalkSuggestion { id: p.id, name: p.name, source: "users".into() })
                    .collect();
                vec![Event::Mentions { account, ask, list }]
            }
            Job::Own { .. } => vec![Event::Own { account, own: Some(self.own.clone()) }],
            Job::SetStatus { ask, change, .. } => {
                self.status(change);
                vec![Event::StatusSet { account: account.clone(), ask, error: None }, Event::Own { account, own: Some(self.own.clone()) }]
            }
            Job::Predefined { ask, .. } => vec![Event::Predefined { account, ask, list: predefined() }],
            Job::Search { ask, term, here, .. } => {
                vec![Event::Found { account, ask, hits: self.found(&term, here.as_deref()), cursor: None, error: None }]
            }
            Job::Setting { room, setting, .. } => self.set(&room, setting),
            Job::Remove { room, what, .. } => self.remove(&room, what),
            Job::Pinned { room, .. } => {
                let messages = self.at(&room).map(|r| r.pins()).unwrap_or_default();
                vec![Event::Pinned { account, room, messages }]
            }
            Job::SendPrivately { user, local, text, .. } => {
                let Some(who) = cast::ALL.iter().find(|w| w.id == user) else {
                    return vec![Event::PrivateDone { account, local, room: None, outcome: Outcome::Refused { code: 404 } }];
                };
                let room = self.with(&[who.pick()], who.name, true, now);
                let mut told = self.wrote(&room, &text, Vec::new(), &Place::default(), now);
                told.push(Event::PrivateDone { account, local, room: Some(room), outcome: Outcome::Done });
                told
            }
            Job::Poll { room, poll, .. } => self.poll_told(&room, None, poll),
            Job::MakePoll { room, ask, poll, place, .. } => self.make_poll(&room, ask, poll, &place, now),
            Job::Vote { room, ask, poll, options, .. } => self.vote(&room, ask, poll, options),
            Job::ClosePoll { room, ask, poll, .. } => {
                if let Some(p) = self.poll(&room, poll) {
                    p.closed = true;
                }
                self.poll_told(&room, Some(ask), poll)
            }
            Job::Voice { ask, .. } => vec![Event::VoiceSent { account, ask, error: refused() }],
            Job::Listen { ask, path, .. } => {
                vec![Event::Heard { account, ask, result: file_at(&path).ok_or_else(|| SAMPLE_NO_SERVER.to_string()) }]
            }
            Job::Find { ask, query, room, .. } => {
                let there: Vec<String> = room.and_then(|r| self.at(&r).map(|r| r.people.iter().map(|p| p.id.clone()).collect())).unwrap_or_default();
                let people = cast::found(&query).filter(|w| !there.iter().any(|id| id == w.id)).map(Who::pick).collect();
                vec![Event::FoundPeople { account, ask, people, failed: false }]
            }
            Job::StartRoom { ask, room, text, .. } => self.start_room(ask, &room, &text, now),
            Job::Members { room, ask, .. } => self.members(&room, ask),
            Job::AddPeople { room, ask, people, .. } => {
                if let Some(r) = self.at(&room) {
                    for who in people.iter().filter_map(|p| cast::ALL.iter().find(|w| w.id == p.id)) {
                        r.add_people(&[(who, TalkRole::User)]);
                    }
                }
                let added = Event::PeopleAdded { account, room: room.clone(), ask, left: Vec::new(), opened: false };
                [added].into_iter().chain(self.members(&room, ask)).collect()
            }
            Job::RemoveMember { room, ask, attendee, .. } => self.member(&room, ask, attendee, None),
            Job::SetModerator { room, ask, attendee, on, .. } => self.member(&room, ask, attendee, Some(on)),
            Job::Parcel { room, ask, parcel, .. } => {
                let mut told = self.shares(&room, &parcel.files, &parcel.caption, &parcel.place, now);
                told.push(Event::ParcelDone { account, ask, left: Vec::new(), caption_left: false });
                told
            }
            Job::Laters { room, ask, .. } => self.laters(&room, ask),
            Job::MakeLater { room, ask, later, .. } => self.later(&room, ask, None, Some(later)),
            Job::ChangeLater { room, ask, id, later, .. } => self.later(&room, ask, Some(id), Some(later)),
            Job::DropLater { room, ask, id, .. } => self.later(&room, ask, Some(id), None),
            Job::Shared { room, ask, kind, before, .. } => {
                let all = kind.map_or_else(|| SharedKind::ALL.to_vec(), |k| vec![k]);
                let of = |r: &Room, k: SharedKind| {
                    let newer = |m: &ChatMessage| before.is_none_or(|b| number(&m.id) < b);
                    (k, r.shared(k).into_iter().filter(newer).collect::<Vec<_>>())
                };
                let kinds = self.at(&room).map(|r| all.into_iter().map(|k| of(r, k)).filter(|(_, m)| !m.is_empty()).collect()).unwrap_or_default();
                vec![Event::SharedCame { account, room, ask, kind, result: Ok(SharedAnswer { kinds, next: None }) }]
            }
            Job::Rule { room, ask, rule, .. } => {
                let Some(r) = self.at(&room) else { return vec![Event::Gone { account, room }] };
                r.rule(rule);
                let now = Box::new(r.info.clone());
                [Event::RuleDone { account, room: room.clone(), ask, result: Ok(now) }].into_iter().chain(self.line(&room)).collect()
            }
            Job::Listed { ask, .. } => vec![Event::ListedFound { account, ask, result: Ok(Vec::new()) }],
            Job::Enter { ask, .. } => vec![Event::Entered { account, ask, result: Err(NotEntered::Gone) }],
            Job::Note { ask, .. } => {
                let note = self.rooms.iter().find(|r| r.info.kind == ChatKind::NoteToSelf).map(|r| Box::new(r.info.clone()));
                vec![Event::Entered { account, ask, result: note.ok_or(NotEntered::Gone) }]
            }
            Job::Avatar { room, version, .. } => vec![Event::Avatar { account, room, version, look: None, bytes: Vec::new() }],
            Job::Threads { room, .. } => self.threads(&room),
            Job::OpenThread { thread: None, .. } => Vec::new(),
            Job::OpenThread { room, thread: Some(thread), at, .. } => self.thread(&room, thread, at),
            Job::ThreadOlder { room, thread, .. } => {
                let page = self.page(&room, thread).map(|p| Box::new(ThreadPage { messages: Vec::new(), older: true, ..p }));
                vec![Event::Thread { account, room, thread, page: page.ok_or_else(gone) }]
            }
            Job::ThreadSeen { room, thread, .. } => {
                self.on_thread(&room, thread, |t| t.fresh = Fresh::No);
                self.threads(&room)
            }
            Job::Followed { .. } => {
                let of = |r: &Room| r.threads().into_iter().filter(|t| t.followed).map(|t| (r.info.token.clone(), t)).collect::<Vec<_>>();
                vec![Event::Followed { account, threads: self.rooms.iter().flat_map(of).collect(), more: false, error: None }]
            }
            Job::RenameThread { room, ask, thread, title, .. } => {
                self.on_thread(&room, thread, |t| t.title = Some(title));
                [Event::ThreadDone { account, room: room.clone(), ask, error: None }].into_iter().chain(self.threads(&room)).collect()
            }
            Job::ThreadLevel { room, ask, thread, level, .. } => {
                self.on_thread(&room, thread, |t| (t.level, t.followed) = (level, true));
                [Event::ThreadDone { account, room: room.clone(), ask, error: None }].into_iter().chain(self.threads(&room)).collect()
            }
        }
    }

    fn on_thread(&mut self, token: &str, thread: i64, change: impl FnOnce(&mut ThreadSummary)) {
        if let Some(t) = self.at(token).and_then(|r| r.threads.iter_mut().find(|t| number(&t.root) == thread)) {
            change(t);
        }
    }

    fn page(&mut self, token: &str, thread: i64) -> Option<ThreadPage> {
        let room = self.at(token)?;
        let summary = room.threads().into_iter().find(|t| number(&t.root) == thread)?;
        let head = room.messages.iter().find(|m| m.id == summary.root).cloned();
        let messages = room.replies(&summary.root);
        Some(ThreadPage { summary, head, messages, ..ThreadPage::default() })
    }

    fn thread(&mut self, token: &str, thread: i64, at: Option<i64>) -> Vec<Event> {
        let account = self.account();
        let page = self.page(token, thread).map(|p| Box::new(ThreadPage { at: at.map(|n| n.to_string()), ..p }));
        vec![Event::Thread { account, room: token.into(), thread, page: page.ok_or_else(gone) }]
    }

    fn start_room(&mut self, ask: u64, room: &NewRoom, text: &str, now: i64) -> Vec<Event> {
        let account = self.account();
        let two = room.one_to_one().is_some();
        let token = self.with(&room.people, &room.shown_name(), two, now);
        let mut told = self.wrote(&token, text, Vec::new(), &Place::default(), now);
        if let Some(r) = self.at(&token) {
            let started = StartedRoom { room: r.info.clone(), left: Vec::new(), sent: true };
            told.push(Event::RoomStarted { account, ask, result: Ok(Box::new(started)) });
        }
        told
    }

    /// The participant `attendee` made a moderator or no longer one (`on`), or taken out.
    fn member(&mut self, token: &str, ask: u64, attendee: i64, on: Option<bool>) -> Vec<Event> {
        let account = self.account();
        let mut error = None;
        if let Some(room) = self.at(token) {
            match (room.people.iter_mut().find(|p| p.attendee == attendee), on) {
                (None, _) => error = Some(MemberError::NotHere),
                (Some(p), _) if !p.removable() => error = Some(MemberError::Owner),
                (Some(p), Some(on)) => p.role = Some(if on { TalkRole::Moderator } else { TalkRole::User }),
                (Some(_), None) => room.people.retain(|p| p.attendee != attendee),
            }
            sort_members(&mut room.people);
        }
        let changed = Event::MemberChanged { account, room: token.into(), ask, error };
        [changed].into_iter().chain(self.members(token, ask)).collect()
    }
}

fn gone() -> String {
    quatrelle_model::pim::talk::THREAD_GONE.to_string()
}

/// What a message that is poll `id` shows.
pub(super) fn poll_object(id: i64, question: &str) -> RichObject {
    RichObject {
        key: "object".into(),
        kind: quatrelle_mime::rich::talk::POLL.into(),
        id: id.to_string(),
        name: question.into(),
        ..RichObject::default()
    }
}

/// The messages offered ready made for one's status.
fn predefined() -> Vec<Predefined> {
    use quatrelle_model::pim::talk::ClearAfter;
    let of = |id: &str, icon: &str, message: &str, clear| Predefined { id: id.into(), icon: icon.into(), message: message.into(), clear };
    vec![
        of("screening", "📽️", "In a screening", ClearAfter::Minutes(120)),
        of("drawing", "✏️", "Drawing, back at the next break", ClearAfter::Minutes(60)),
        of("lunch", "🍜", "Out for lunch", ClearAfter::Minutes(60)),
        of("home", "🏡", "Working from home", ClearAfter::Today),
        of("away", "🏖️", "On holiday", ClearAfter::Never),
    ]
}
