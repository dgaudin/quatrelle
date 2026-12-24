// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the Talk worker reports, applied: the rooms and invitations, the open room's messages,
//! the news (announced by the rules below, or marked read), the outbox, and the answers to a
//! room made or an invitation.
//!
//! The rules of an announcement: nothing for the open room looked at (it's marked read instead),
//! for one's own messages, system messages, silent ones, none before the account's first listing
//! is complete, each message once; then the room's level decides ([`should_announce`]): nothing
//! with notifications off or for a room whose level is "Nothing" (3), a mention only for one of
//! "Mentions only" (2), everything for one of "All messages" (1), even when only what is said
//! to the user is asked for, and, by default, that account's rule (a conversation of two or a
//! mention is said to the user). A thread's level comes before its room's (`gestures/threads/news.rs`,
//! which says what of a thread is on screen). Client Push only brings the news sooner: the rule is
//! the same.

use quatrelle_model::pim::talk::{TalkCreated, valid_token};
use quatrelle_model::pim::teams::{Announce, EVENT_ITEMS, MessageKind, NEWS_CHARS, OutKind, OutState, Sender, first_line, should_announce};

use super::*;

mod expiring;

/// The most places told of at once where a message wasn't sent.
const UNSENT_TOLD: usize = 16;

/// A message that isn't sent, though it was on its way: where the user finds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TalkUnsent {
    /// The conversation (a row id), and the thread of it when it was written for one.
    pub chat: String,
    pub thread: Option<String>,
}

impl Session {
    /// What the Talk worker reports. An account the worker isn't run for isn't obeyed (what was
    /// on its way when it was stopped).
    pub fn talk_apply(&mut self, e: talk::Event) {
        self.stir();
        use talk::Event as E;
        let account = match &e {
            E::Status { account, .. }
            | E::UserId { account, .. }
            | E::ServerTime { account, .. }
            | E::Rooms { account, .. }
            | E::Messages { account, .. }
            | E::Around { account, .. }
            | E::Retold { account, .. }
            | E::News { account, .. }
            | E::Changed { account, .. }
            | E::Gone { account, .. }
            | E::Outbox { account, .. }
            | E::Created { account, .. }
            | E::Answered { account, .. }
            | E::Downloaded { account, .. }
            | E::Attached { account, .. }
            | E::Preview { account, .. }
            | E::Notices { account, .. }
            | E::Mentions { account, .. }
            | E::People { account, .. }
            | E::Own { account, .. }
            | E::StatusSet { account, .. }
            | E::Predefined { account, .. }
            | E::Found { account, .. }
            | E::Reactors { account, .. }
            | E::Push { account, .. }
            | E::FilesChanged { account }
            | E::SettingDone { account, .. }
            | E::RemovalDone { account, .. }
            | E::Pinned { account, .. }
            | E::PrivateDone { account, .. }
            | E::Reminders { account, .. }
            | E::Poll { account, .. }
            | E::PollDone { account, .. }
            | E::PollGone { account, .. }
            | E::VoiceSent { account, .. }
            | E::Heard { account, .. }
            | E::FoundPeople { account, .. }
            | E::RoomStarted { account, .. }
            | E::MembersRead { account, .. }
            | E::PeopleAdded { account, .. }
            | E::MemberChanged { account, .. }
            | E::ParcelStep { account, .. }
            | E::ParcelDone { account, .. }
            | E::LatersRead { account, .. }
            | E::LaterDone { account, .. }
            | E::SharedCame { account, .. }
            | E::RuleDone { account, .. }
            | E::ListedFound { account, .. }
            | E::Entered { account, .. }
            | E::Avatar { account, .. }
            | E::Threads { account, .. }
            | E::Thread { account, .. }
            | E::Followed { account, .. }
            | E::ThreadDone { account, .. } => account.clone(),
        };
        if !self.talk_chats.running.contains_key(&account) {
            // A voice message or files on their way as the account stopped may arrive all the same.
            match e {
                E::VoiceSent { ask, error, .. } => self.talk_voice_sent(&account, ask, error),
                E::ParcelDone { ask, left, caption_left, .. } => self.talk_parcel_done(&account, ask, left, caption_left),
                _ => {}
            }
            return;
        }
        // What shows the server answering: the previews it couldn't be asked for are asked again.
        let alive = matches!(e, E::Status { status: Status::UpToDate, .. } | E::Rooms { .. } | E::Messages { .. } | E::News { .. });
        self.talk_apply_one(&account, e);
        self.talk_expire();
        if alive {
            self.talk_previews_again(&account);
            self.talk_avatars_again(&account);
        }
    }

    fn talk_apply_one(&mut self, account: &str, e: talk::Event) {
        use talk::Event as E;
        let account = account.to_string();
        match e {
            E::Status { status, .. } => self.talk_status(&account, status),
            E::UserId { id, .. } => {
                let usable = !id.is_empty() && id.chars().count() <= 255 && !id.chars().any(|c| c.is_control());
                if usable {
                    self.talk_chats.user_ids.insert(account, id);
                }
            }
            E::ServerTime { ahead, .. } => self.talk_server_time(account, ahead),
            E::Rooms { rooms, invitations, full, .. } => self.talk_rooms(&account, rooms, invitations, full),
            E::Messages { room, messages, older, more_before, .. } => self.talk_messages(&account, &room, messages, older, more_before),
            E::Around { room, messages, at, found, .. } => self.talk_around(&account, &room, messages, &at, found),
            E::Retold { room, messages, more_before, .. } => self.talk_retold(&account, &room, messages, more_before),
            E::News { room, messages, .. } => self.talk_news(&account, &room, messages),
            E::Changed { room, messages, .. } => self.talk_changed(&account, &room, messages),
            E::Gone { room, .. } => self.talk_room_gone(&account, &room),
            E::Outbox { outgoing, .. } => self.talk_outbox(account, outgoing),
            E::Created { ask, created, .. } => self.talk_made(&account, ask, created),
            E::Answered { id, error, .. } => self.talk_answered(&account, id, error),
            E::Downloaded { ask, result, .. } => self.talk_downloaded(&account, ask, result),
            E::Attached { ask, error, .. } => self.talk_attached(&account, ask, error),
            E::Preview { room, file, answer, .. } => self.talk_previewed(&account, &room, file, answer),
            E::Notices { notices, first, .. } => self.talk_notices(&account, notices, first),
            E::Mentions { ask, list, .. } => self.talk_suggested(&account, ask, list),
            E::People { room, people, count, .. } => self.talk_people(&account, &room, people, count),
            E::Own { own, .. } => self.talk_own(&account, own),
            E::StatusSet { ask, error, .. } => self.talk_status_set(&account, ask, error),
            E::Predefined { ask, list, .. } => self.talk_chats.take_predefined(&account, ask, list),
            E::Found { ask, hits, cursor, error, .. } => self.talk_found(&account, ask, hits, cursor, error),
            E::Reactors { ask, room, message, list, .. } => self.talk_chats.take_reactors(&account, ask, &room, message, list),
            E::Push { state, .. } => self.talk_chats.accounts.entry(account).or_default().push = Some(state),
            E::SettingDone { room, setting, outcome, .. } => self.talk_setting_done(&account, &room, &setting, outcome),
            E::RemovalDone { room, what, outcome, .. } => self.talk_removal_done(&account, &room, what, outcome),
            E::Pinned { room, messages, .. } => self.talk_pinned(&account, &room, messages),
            E::PrivateDone { local, room, outcome, .. } => self.talk_private_done(&account, &local, room, outcome),
            E::Reminders { set_here, due, .. } => self.talk_reminders(&account, set_here, due),
            E::Poll { room, poll, .. } => self.talk_poll_said(&account, &room, poll),
            E::PollDone { ask, error, .. } => self.talk_poll_done(&account, ask, error),
            E::PollGone { room, poll, .. } => self.talk_poll_gone(&account, &room, poll),
            E::VoiceSent { ask, error, .. } => {
                self.held_sound_ended(&account, ask, error.is_none());
                self.talk_voice_sent(&account, ask, error);
            }
            E::Heard { ask, result, .. } => self.talk_sound_came(&account, ask, result),
            E::FoundPeople { ask, people, failed, .. } => self.talk_directory_said(&account, ask, people, failed),
            E::RoomStarted { ask, result, .. } => self.talk_room_started(&account, ask, result.map(|started| *started)),
            E::MembersRead { room, ask, result, .. } => self.talk_members_read(&account, &room, ask, result),
            E::PeopleAdded { room, ask, left, opened, .. } => self.talk_people_added(&account, &room, ask, left, opened),
            E::MemberChanged { room, ask, error, .. } => self.talk_member_changed(&account, &room, ask, error),
            E::ParcelStep { ask, done, of, .. } => self.talk_parcel_step(&account, ask, done, of),
            E::ParcelDone { ask, left, caption_left, .. } => self.talk_parcel_done(&account, ask, left, caption_left),
            E::LatersRead { room, ask, result, .. } => self.talk_laters_read(&account, &room, ask, result),
            E::LaterDone { room, ask, error, .. } => self.talk_later_done(&account, &room, ask, error),
            E::SharedCame { room, ask, kind, result, .. } => self.talk_shared_came(&account, &room, ask, kind, result),
            E::RuleDone { room, ask, result, .. } => self.talk_rule_done(&account, &room, ask, result),
            E::ListedFound { ask, result, .. } => self.talk_listed_found(&account, ask, result),
            E::Entered { ask, result, .. } => self.talk_entered(&account, ask, result),
            E::Avatar { room, version, look, bytes, .. } => self.talk_avatar_came(&account, &room, &version, look, bytes),
            E::Threads { room, threads, up_to, .. } => self.talk_threads_said(&account, &room, threads, up_to),
            E::Thread { room, thread, page, .. } => self.talk_thread_came(&account, &room, thread, page.map(|page| *page)),
            E::Followed { threads, more, error, .. } => self.talk_followed_said(&account, threads, more, error),
            E::ThreadDone { room, ask, error, .. } => self.talk_thread_done(&account, &room, ask, error),
            E::FilesChanged { .. } => {
                let n = self.cloud.changes.entry(account).or_insert(0);
                *n = n.saturating_add(1);
            }
        }
    }

    /// The messages of `account` going out, as its worker says them. One that isn't sent after all is told
    /// to the window ([`Session::take_talk_unsent`]): the user takes it for gone, wherever they are by
    /// now. One that already wasn't when the worker started was told then.
    fn talk_outbox(&mut self, account: String, outgoing: Vec<Outgoing>) {
        let t = &mut self.talk_chats;
        let outgoing: Vec<Outgoing> =
            outgoing.into_iter().filter(|o| talk::split_row_id(&o.chat).is_some_and(|(a, _)| a == account)).take(OUTBOX_MAX).collect();
        t.drawn.retain(|d| !outgoing.iter().any(|o| o.local == d.local));
        let known = t.accounts.entry(account).or_default();
        let not_sent = |o: &Outgoing| matches!(o.state, OutState::NotSent { .. });
        // One that was never on its way is numbered 0: refused as it came.
        let late = |o: &&Outgoing| known.outbox.iter().find(|k| k.local == o.local).map_or(o.seq == 0, |k| !not_sent(k));
        for o in outgoing.iter().filter(|o| o.what == OutKind::Send && not_sent(o)).filter(late) {
            let unsent = TalkUnsent { chat: o.chat.clone(), thread: o.thread.clone() };
            if !t.unsent_late.contains(&unsent) {
                t.unsent_late.push_back(unsent);
            }
        }
        while t.unsent_late.len() > UNSENT_TOLD {
            t.unsent_late.pop_front();
        }
        known.outbox = outgoing;
        t.remake_outgoing();
    }

    /// Where a message is that wasn't sent after all, once each.
    pub fn take_talk_unsent(&mut self) -> Option<TalkUnsent> {
        self.talk_chats.unsent_late.pop_front()
    }

    fn talk_status(&mut self, account: &str, status: Status) {
        let t = &mut self.talk_chats;
        let a = t.accounts.entry(account.to_string()).or_default();
        if status == Status::UpToDate {
            a.ready = true;
        }
        a.status = status;
        t.recompute();
    }

    fn talk_rooms(&mut self, account: &str, rooms: Vec<TalkRoom>, invitations: Vec<TalkInvitation>, full: bool) {
        let t = &mut self.talk_chats;
        let a = t.accounts.entry(account.to_string()).or_default();
        // Only the other person of a one-to-one room has a status (a group's isn't kept).
        let given = rooms.into_iter().filter(|r| valid_token(&r.token)).map(|r| {
            let status = r.status.filter(|_| r.kind == ChatKind::OneOnOne).map(bounded_status);
            TalkRoom { name: bounded_name(&r.name), status, ..r }
        });
        if full {
            let kept: HashMap<String, TalkRoom> = given.take(MAX_ROOMS).map(|r| (r.token.clone(), r)).collect();
            // A list cut or empty doesn't say the others are gone (the worker's Gone does).
            if !kept.is_empty() {
                a.rooms = kept;
            }
        } else {
            for r in given {
                if a.rooms.len() >= MAX_ROOMS && !a.rooms.contains_key(&r.token) {
                    // Full: the least recently active goes.
                    let oldest = a.rooms.values().min_by_key(|x| x.last_activity).map(|x| x.token.clone());
                    match oldest {
                        Some(o) if a.rooms.get(&o).is_some_and(|x| x.last_activity <= r.last_activity) => {
                            a.rooms.remove(&o);
                        }
                        _ => continue,
                    }
                }
                a.rooms.insert(r.token.clone(), r);
            }
        }
        t.invitations = bounded_invitations(account, invitations, &t.invitations);
        // How far the others read only moves forward, and is kept for the rooms there are.
        let seen: Vec<(String, i64)> = t
            .accounts
            .get(account)
            .into_iter()
            .flat_map(|a| a.rooms.values())
            .map(|r| (talk::row_id(account, &r.token), r.last_common_read.max(0)))
            .collect();
        let mut marks = std::mem::take(&mut t.read_marks);
        marks.retain(|k, _| t.room(k).is_some());
        for (row, at) in seen {
            let mark = marks.entry(row).or_insert(0);
            *mark = (*mark).max(at);
        }
        t.read_marks = marks;
        t.remake_rows();
        self.talk_ring_rooms(account);
        self.talk_mark_window_read();
    }

    fn talk_messages(&mut self, account: &str, token: &str, messages: Vec<ChatMessage>, older: bool, more_before: bool) {
        if self.talk_chats.open.as_deref() != Some(talk::row_id(account, token).as_str()) {
            return;
        }
        let t = &mut self.talk_chats;
        t.threads.retelling &= older;
        t.take_messages(token, messages, older);
        t.more_before = more_before || (!older && t.more_before);
        self.talk_came_on_screen();
        self.talk_mark_window_read();
    }

    /// Messages that changed elsewhere: those the window has are replaced, none is added.
    fn talk_changed(&mut self, account: &str, token: &str, messages: Vec<ChatMessage>) {
        if self.talk_chats.open.as_deref() != Some(talk::row_id(account, token).as_str()) {
            return;
        }
        self.talk_chats.take_changes(token, messages);
    }

    fn talk_news(&mut self, account: &str, token: &str, messages: Vec<ChatMessage>) {
        let row = talk::row_id(account, token);
        let now = self.clock.now;
        let server_now = self.talk_chats.server_now(account, now);
        let (own, silent) = (self.prefs.chat_notify(ChatService::Talk), self.silence().is_some());
        let user = self.talk_user(account).map(str::to_string).unwrap_or_default();
        let (ready, room) = match self.talk_chats.accounts.get(account) {
            Some(a) => (a.ready, a.rooms.get(token).cloned()),
            None => return,
        };
        let messages: Vec<ChatMessage> = messages.into_iter().filter(|m| !m.expired(server_now)).take(EVENT_ITEMS).collect();
        let was_open = self.talk_chats.open.as_deref() == Some(row.as_str());
        let announcable: Vec<ChatMessage> = if own.show && ready { messages.clone() } else { Vec::new() };
        // Where each is read, before the window takes them.
        let within: Vec<_> = announcable.iter().map(|m| self.talk_chats.told_in(&row, m)).collect();
        if room.is_some()
            && self.talk_chats.threads_on(account)
            && let Some(last) = messages.iter().filter(|m| m.chat == token).filter_map(|m| m.id.parse::<i64>().ok()).max()
        {
            self.talk_chats.threads.reaches(&row, last);
        }
        if was_open {
            let messages = self.talk_chats.sort_news(token, messages);
            self.talk_chats.take_messages(token, messages, false);
        }
        self.talk_came_on_screen();
        self.talk_chats.announcer.release(now, self.talk_chats.looked.as_deref());
        if let Some(room) = room {
            let direct = matches!(room.kind, ChatKind::OneOnOne | ChatKind::NoteToSelf);
            let (level, muted) = (room.level(), room.muted_until > now);
            for (m, within) in announcable.into_iter().zip(within) {
                if m.kind == MessageKind::System || m.silent || m.chat != token || m.id.is_empty() || m.id.len() > quatrelle_model::pim::teams::MAX_ID
                {
                    continue;
                }
                let (name, guest, external) = match &m.sender {
                    Sender::User { id, name, .. } if *id == user => continue,
                    Sender::User { name, .. } | Sender::App { name, .. } => (name.clone(), false, false),
                    Sender::Guest { name, .. } => (name.clone(), true, false),
                    Sender::Federated { name, .. } => (name.clone(), false, true),
                    Sender::Deleted | Sender::Nobody => continue,
                };
                let mentioned = m.mentions.iter().any(|x| !user.is_empty() && x.user_id.as_deref() == Some(user.as_str()));
                if self.talk_shown_already(&row, within.as_ref(), mentioned) {
                    continue;
                }
                let level = within.as_ref().map_or(level, |t| t.level_in(level));
                if !should_announce(&Announce { notify: own.show, level, muted, of: own.of, direct: direct || mentioned, mentioned }) {
                    continue;
                }
                if !self.talk_chats.announcer.seen.insert(&row, &m.id, m.created) || silent {
                    continue;
                }
                let a = TeamsAnnouncement {
                    chat: row.clone(),
                    sender: bounded_name(&name),
                    chat_name: (!matches!(room.kind, ChatKind::OneOnOne)).then(|| bounded_name(&room.name)).filter(|n| !n.is_empty()),
                    external,
                    app: matches!(m.sender, Sender::App { .. }),
                    guest,
                    mentioned,
                    text: first_line(&m.plain_or_files(), NEWS_CHARS),
                    count: 1,
                    chats: 1,
                    kind: Announced::Message,
                    message: m.id.clone(),
                    thread: within.map(|t| t.named()),
                };
                self.talk_chats.announcer.add(a, now);
            }
        }
        self.talk_mark_window_read();
    }

    /// Room `token` is gone (left, deleted, or no longer the user's): its row, what waited for it
    /// and, open, its thread.
    pub(super) fn talk_room_gone(&mut self, account: &str, token: &str) {
        let t = &mut self.talk_chats;
        if let Some(a) = t.accounts.get_mut(account) {
            a.rooms.remove(token);
        }
        let row = talk::row_id(account, token);
        t.drawn.retain(|d| d.chat != row);
        t.settling.remove(&row);
        t.laters.forget_room(&row);
        t.rulings.forget_room(&row);
        t.avatars.forget_room(&row);
        t.threads.forget_room(&row);
        t.followed.forget_room(&row);
        if t.open.as_deref() == Some(talk::row_id(account, token).as_str()) {
            t.open_room(None);
        }
        t.remake_rows();
    }

    fn talk_made(&mut self, account: &str, ask: u64, created: Result<TalkCreated, String>) {
        if self.talk_chats.asks.remove(&ask).as_deref() != Some(account) {
            return;
        }
        let after = self.talk_chats.after.remove(&ask);
        match created {
            Ok(c) if valid_token(&c.token) => {
                let room = TalkRoom {
                    token: c.token.clone(),
                    name: bounded_name(&c.name),
                    kind: ChatKind::Group,
                    last_activity: self.clock.now,
                    ..TalkRoom::default()
                };
                if let Some(a) = self.talk_chats.accounts.get_mut(account) {
                    a.rooms.insert(c.token.clone(), room);
                }
                self.talk_chats.remake_rows();
                // Made to be written in a mail: the mail opens, the module is left as it was.
                if let Some(after) = after {
                    self.talk_mail_after(account, &c.token, &c.name, after);
                    return;
                }
                let row = talk::row_id(account, &c.token);
                self.talk_chats.created = Some(row.clone());
                self.talk_show(Some(row));
            }
            Ok(_) => self.talk_chats.error = Some("Talk answered with a conversation that can't be used".into()),
            Err(why) => self.talk_chats.error = Some(bounded_name(&why)),
        }
    }

    fn talk_answered(&mut self, account: &str, id: i64, error: Option<String>) {
        match error {
            None => self.talk_chats.invitations.retain(|(a, i)| !(a == account && i.id == id)),
            Some(why) => self.talk_chats.error = Some(bounded_name(&why)),
        }
    }
}
