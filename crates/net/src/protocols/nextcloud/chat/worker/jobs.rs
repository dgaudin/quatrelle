// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The jobs of the engine, each handed to what does it ([`Worker::job`]), and the room opened. A
//! job's `account` is the worker's own (the pool looked it up): it isn't read again here.

use super::super::files::Wanted;
use super::*;

impl Worker {
    /// A job of the engine; `false`: the worker is to end.
    pub(crate) fn job(&mut self, job: Job) -> bool {
        match job {
            Job::Start { threads, .. } => {
                // Gone on with: ask now.
                let now = self.now();
                self.threads_apart(threads);
                (self.list_due, self.blocked_until, self.delay) = (now, Duration::ZERO, Duration::ZERO);
                self.push_started(now);
            }
            Job::Stop { forget, .. } => {
                self.push_stop();
                let who = self.copy.account();
                self.d.tries.worker_ends(who, self.d.clock.unix());
                if forget {
                    // The words waiting to be said beside files go with the outbox: they aren't said.
                    self.outbox.iter().for_each(|r| self.d.tries.words_lost(who, &r.token, &r.text));
                    let _ = Copy::delete_in(&self.d.store, self.copy.account());
                }
                return false;
            }
            // Whether the window has the focus no longer matters to the server: the heartbeat says
            // the user is there.
            Job::Open { room, .. } => self.open_job(room.as_deref().and_then(token_of)),
            Job::Older { room, before, .. } => {
                if let Some(token) = token_of(&room) {
                    self.older.retain(|(t, _)| *t != token);
                    self.older.push((token, before));
                }
            }
            Job::OpenAt { room, message, .. } => self.open_at_job(&room, message),
            Job::Send { room, local, text, place, .. } => self.send_job(&room, local, text, place),
            Job::Change { room, local, what, text, .. } => self.change_job(&room, local, what, text),
            Job::Revise { local, text, .. } => self.revise_job(&local, text),
            Job::Reactors { room, message, ask, .. } => self.reactors_job(&room, message, ask),
            Job::Retry { local, .. } => self.retry_job(&local),
            Job::Discard { local, .. } => self.discard_job(&local),
            Job::MarkRead { room, last, .. } => {
                if let Some(token) = token_of(&room) {
                    let at = self.pending_read.entry(token).or_insert(0);
                    *at = (*at).max(last);
                }
            }
            Job::Create { ask, name, .. } => self.create_job(ask, &name),
            Job::Invitation { id, accept, .. } => self.invitation_job(id, accept),
            Job::Download { ask, room, path, name, to, size, .. } => self.download_job(Wanted { ask, room, path, name, to, size }),
            Job::Attach { room, ask, file, place, .. } => self.attach_job(&room, ask, file, place),
            Job::Preview { room, file, .. } => self.preview_job(&room, &file),
            Job::Mentions { room, ask, search, .. } => self.mentions_job(&room, ask, &search),
            Job::Own { .. } => self.own_job(),
            Job::SetStatus { ask, change, .. } => self.set_status_job(ask, change),
            Job::Predefined { ask, .. } => self.predefined_job(ask),
            Job::Idle { away, .. } => self.idle_job(away),
            Job::Search { ask, term, here, cursor, .. } => self.search_job(ask, &term, here.as_deref(), cursor.as_deref()),
            Job::Setting { room, setting, .. } => self.setting_job(&room, setting),
            Job::Remove { room, what, .. } => self.remove_job(&room, what),
            Job::Pinned { room, .. } => self.pinned_job(&room),
            Job::SendPrivately { user, local, text, .. } => self.send_privately_job(&user, local, text),
            Job::Poll { room, poll, .. } => self.poll_job(&room, poll),
            Job::MakePoll { room, ask, poll, place, .. } => self.make_poll_job(&room, ask, &poll, &place),
            Job::Vote { room, ask, poll, options, .. } => self.vote_job(&room, ask, poll, &options),
            Job::ClosePoll { room, ask, poll, .. } => self.close_poll_job(&room, ask, poll),
            Job::Voice { room, ask, file, place, .. } => self.voice_job(&room, ask, file, place),
            Job::Listen { room, ask, path, size, .. } => self.listen_job(&room, ask, path, size),
            Job::Find { ask, query, room, .. } => self.find_job(ask, &query, room.as_deref()),
            Job::StartRoom { ask, room, local, text, .. } => self.start_room_job(ask, room, local, text),
            Job::Members { room, ask, .. } => self.members_job(&room, ask),
            Job::AddPeople { room, ask, people, .. } => self.add_people_job(&room, ask, people),
            Job::RemoveMember { room, ask, attendee, .. } => self.remove_member_job(&room, ask, attendee),
            Job::SetModerator { room, ask, attendee, on, .. } => self.set_moderator_job(&room, ask, attendee, on),
            Job::Parcel { room, ask, parcel, .. } => self.parcel_job(&room, ask, parcel),
            Job::Laters { room, ask, .. } => self.laters_job(&room, ask),
            Job::MakeLater { room, ask, later, .. } => self.make_later_job(&room, ask, &later),
            Job::ChangeLater { room, ask, id, later, .. } => self.change_later_job(&room, ask, &id, &later),
            Job::DropLater { room, ask, id, .. } => self.drop_later_job(&room, ask, &id),
            Job::Shared { room, ask, kind, before, .. } => self.shared_job(&room, ask, kind, before),
            Job::Rule { room, ask, rule, .. } => self.rule_job(&room, ask, &rule),
            Job::Listed { ask, term, .. } => self.listed_job(ask, &term),
            Job::Enter { ask, token, password, .. } => self.enter_job(ask, &token, password),
            Job::Note { ask, .. } => self.note_job(ask),
            Job::Avatar { room, version, .. } => self.avatar_job(&room, version),
            Job::Threads { room, .. } => self.threads_job(&room),
            Job::OpenThread { room, thread, at, .. } => self.open_thread_job(&room, thread, at),
            Job::ThreadOlder { room, thread, before, .. } => self.thread_older_job(&room, thread, before),
            Job::ThreadSeen { room, thread, last, .. } => self.thread_seen_job(&room, thread, last),
            Job::Followed { .. } => self.followed_job(),
            Job::RenameThread { room, ask, thread, title, .. } => self.rename_thread_job(&room, ask, thread, &title),
            Job::ThreadLevel { room, ask, thread, level, .. } => self.thread_level_job(&room, ask, thread, level),
        }
        true
    }

    /// Room `token` on screen (none: no room): its last page as the copy has it is told at once.
    pub(in super::super) fn open_job(&mut self, token: Option<String>) {
        let Some(token) = token else {
            self.open = None;
            self.poll = None;
            return;
        };
        if self.open.as_ref().is_some_and(|o| o.token == token) {
            return;
        }
        self.open = Some(OpenRoom { token: token.clone(), loaded: false, lobby: false, repaired: false });
        self.pinned_job(&token);
        self.poll = None;
        self.poll_next = self.now();
        // Another room's participants are read at once, and told again.
        (self.watch.people_due, self.watch.last, self.watch.crowd) = (self.now(), None, false);
        // What the disk has, at once: its threads first, so that its messages find their place.
        self.threads_opened(&token);
        if let Some(rec) = self.rooms.get(&token) {
            let messages = self.listed_of_room(&token, self.copy.newest_page(rec));
            if !messages.is_empty() {
                self.emit(Event::Messages { account: self.account.clone(), room: token, messages, older: false, more_before: rec.more_before });
            }
        }
    }
}
