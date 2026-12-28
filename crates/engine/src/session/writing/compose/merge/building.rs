// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The messages of a mail merge made, one a person, and put in the Outbox: off the window's
//! thread when the window has a lane for it ([`Session::defer_merges`]), hundreds of messages with
//! their files taking seconds. None may go before all of them are there
//! ([`quatrelle_store::Mailing`]); cancelled, or stopped by anything, none is left. The message
//! being written stays open, shown as being sent, until then: whatever goes wrong, it's there
//! again. A file's list is read there too.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use quatrelle_model::vcard::csv::NotAList;
use quatrelle_store::Mailing;

use super::refusals::{CANCELLED, NOT_ALL_THERE, NOT_KEPT, UNEXPECTED};
use super::*;

/// The most bytes of messages, and the most messages, put in the Outbox in one write.
const WRITE_BYTES: usize = 8 << 20;
const WRITE_MESSAGES: usize = 25;
/// What the messages may come to in all as they're made: their size was only reckoned before
/// ([`merge::BYTES_MAX`]), without their HTML.
const MADE_MAX: u64 = merge::BYTES_MAX.saturating_mul(3) / 2;

/// The largest file read on the window's thread.
const READ_HERE: usize = 64 << 10;

const REMOVED: &str = "the sending account is gone";

/// A message to make: its number in the Outbox, its `Message-ID`, and what its mentions' ids are
/// drawn from.
pub(super) struct Message {
    pub(super) id: u64,
    pub(super) mid: String,
    pub(super) mentions: [u64; 2],
}

/// The messages of a mail merge, to be made.
pub(super) struct Make {
    pub(super) compose: u64,
    pub(super) account: String,
    pub(super) store: Store,
    /// How many times the account had been removed ([`Store::while_kept`]).
    pub(super) removals: u64,
    /// The message as it was written, without its files.
    pub(super) c: Compose,
    pub(super) attachments: Vec<OutAttachment>,
    pub(super) around: Around,
    pub(super) from: EmailAddress,
    /// What goes before each one's own headers.
    pub(super) head: Vec<u8>,
    pub(super) list: Arc<List>,
    pub(super) messages: Vec<Message>,
    /// The merge's number in the Outbox.
    pub(super) mailing: u64,
    /// Each one's entry there, but its number and who it goes to.
    pub(super) item: OutboxItem,
}

/// How far the messages are, told to the window as they're made.
#[derive(Default)]
struct Progress {
    made: AtomicUsize,
    cancelled: AtomicBool,
    done: Mutex<Option<Result<(), String>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Make {
    /// All of them made and put in the Outbox, where none is listed yet; none is left there
    /// when that fails.
    fn run(&self, progress: &Progress) -> Result<(), String> {
        let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.all(progress))).unwrap_or_else(|_| Err(UNEXPECTED.into()));
        made.inspect_err(|_| drop_mailing(&self.store, &self.account, self.mailing))
    }

    fn all(&self, progress: &Progress) -> Result<(), String> {
        let instead = self.c.merge.as_ref().map(|m| m.instead.clone()).unwrap_or_default();
        let places = filling::Places::of(&self.c, &self.list);
        let subject: String = self.c.subject.chars().take(200).collect();
        let mailing = Mailing {
            id: self.mailing,
            of: self.messages.len(),
            messages: self.messages.iter().map(|m| m.id).collect(),
            subject,
            at: self.item.not_before,
            ..Default::default()
        };
        self.kept(|| self.store.outbox_mailing_begin(&self.account, &mailing))?;
        let (mut held, mut bytes, mut all) = (Vec::new(), 0usize, 0u64);
        for (n, message) in self.messages.iter().enumerate() {
            if progress.cancelled.load(Ordering::Relaxed) {
                return Err(CANCELLED.into());
            }
            let who = self.list.people.get(n).map(|p| p.who.clone()).ok_or(UNEXPECTED)?;
            let written = Compose { to: String::new(), ..filling::filled(&self.c, &places, &self.list, &instead, n) };
            let mut d = drafted(&written, &self.around, &mut MentionIds::new(message.mentions)).map_err(|e| e.to_string())?;
            d.to = vec![who.clone()];
            d.attachments.clone_from(&self.attachments);
            let raw = mime::build(&d, &self.from, self.item.queued, &message.mid)?;
            let raw = [self.head.as_slice(), &raw].concat();
            bytes = bytes.saturating_add(raw.len());
            all = all.saturating_add(u64::try_from(raw.len()).unwrap_or(u64::MAX));
            if all > MADE_MAX {
                return Err(refusals::TOO_BIG.into());
            }
            let flags = quatrelle_model::Flags { seen: true, ..Default::default() };
            let mut row =
                mime::summary_from_header(&raw, MessageKey::default(), flags, u32::try_from(raw.len()).unwrap_or(u32::MAX), self.item.queued);
            // The Outbox says there how the message fares.
            row.preview.clear();
            let batch = quatrelle_store::Batch { id: self.mailing, row: Some(Box::new(row)) };
            held.push((OutboxItem { id: message.id, recipients: vec![who.email], batch: Some(batch), ..self.item.clone() }, raw));
            if bytes >= WRITE_BYTES || held.len() >= WRITE_MESSAGES {
                self.kept(|| self.store.outbox_mailing_add(&self.account, self.mailing, &held))?;
                held.clear();
                bytes = 0;
            }
            progress.made.store(n.saturating_add(1), Ordering::Relaxed);
        }
        self.kept(|| self.store.outbox_mailing_add(&self.account, self.mailing, &held))
    }

    /// `write`, unless the account was removed since: its files would come back.
    fn kept(&self, write: impl FnOnce() -> quatrelle_store::Result<()>) -> Result<(), String> {
        match self.store.while_kept(&self.account, self.removals, write) {
            Some(written) => written.map_err(|e| refusals::with(NOT_KEPT, e)),
            None => Err(REMOVED.into()),
        }
    }
}

fn drop_mailing(store: &Store, account: &str, id: u64) {
    if let Err(e) = store.outbox_mailing_drop(account, id) {
        // Not listed, so never sent: cleared as Quatrelle starts again.
        log::warn!("{account}: a mail merge given up left messages in the Outbox's files: {e}");
    }
}

/// A file being read for its list.
struct Reading {
    compose: u64,
    done: Arc<Mutex<Option<Result<Rows, NotAList>>>>,
}

/// A mail merge being made.
struct Making {
    compose: u64,
    account: String,
    mailing: u64,
    count: usize,
    /// Their `Message-ID`s, when a reply to each is looked for.
    watched: Vec<String>,
    /// When they go, when it's later.
    not_before: i64,
    progress: Arc<Progress>,
}

/// The session's side of the work done for the mail merges.
#[derive(Default)]
pub(super) struct AtWork {
    /// The window has a lane for it.
    defer: bool,
    waiting: Vec<Task>,
    making: Vec<Making>,
    reading: Vec<Reading>,
}

enum Task {
    Make(Box<Make>, Arc<Progress>),
    /// One made and not wanted any more.
    Drop(Store, String, u64),
    Read(String, Vec<u8>, Arc<Mutex<Option<Result<Rows, NotAList>>>>),
}

/// Work for the window's lane ([`Session::take_merge_work`]).
pub struct MergeWork(Vec<Task>);

impl MergeWork {
    pub fn run(self) {
        for task in self.0 {
            match task {
                Task::Make(make, progress) => {
                    let made = make.run(&progress);
                    *lock(&progress.done) = Some(made);
                }
                Task::Drop(store, account, id) => drop_mailing(&store, &account, id),
                Task::Read(name, bytes, done) => {
                    let read = || quatrelle_model::vcard::csv::rows(&name, &bytes);
                    let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(read)).unwrap_or(Err(NotAList::Empty));
                    *lock(&done) = Some(read);
                }
            }
        }
    }
}

impl Session {
    /// From now on (`on`: the window has a lane, which runs [`Session::take_merge_work`]), a mail
    /// merge's messages are made there; else here, at once.
    pub fn defer_merges(&mut self, on: bool) {
        self.merges.at_work.defer = on;
    }

    /// The work waiting for the window's lane: asked once a frame.
    pub fn take_merge_work(&mut self) -> Option<MergeWork> {
        let waiting = &mut self.merges.at_work.waiting;
        (!waiting.is_empty()).then(|| MergeWork(std::mem::take(waiting)))
    }

    /// How far the messages of the mail merge being written `id` are: how many are made, of how
    /// many; `None` when none are being made.
    pub fn merge_progress(&self, id: u64) -> Option<(usize, usize)> {
        let m = self.merges.at_work.making.iter().find(|m| m.compose == id)?;
        Some((m.progress.made.load(Ordering::Relaxed), m.count))
    }

    /// Whether a list is being read for the message being written `id`.
    pub fn merge_reading(&self, id: u64) -> bool {
        self.merges.at_work.reading.iter().any(|r| r.compose == id)
    }

    /// The mail merge `id`, whose messages are being made, isn't sent after all: none of them went,
    /// and the message is there to be written again.
    pub(crate) fn cancel_merge(&mut self, id: u64) -> bool {
        let making = self.merges.at_work.making.iter().find(|m| m.compose == id);
        making.inspect(|m| m.progress.cancelled.store(true, Ordering::Relaxed)).is_some()
    }

    pub(super) fn make_merge(&mut self, make: Make) {
        let progress: Arc<Progress> = Arc::default();
        let watched = if make.c.follow_up.is_some() { make.messages.iter().map(|m| m.mid.clone()).collect() } else { Vec::new() };
        self.merges.at_work.making.push(Making {
            compose: make.compose,
            account: make.account.clone(),
            mailing: make.mailing,
            count: make.messages.len(),
            watched,
            not_before: make.item.not_before,
            progress: progress.clone(),
        });
        self.do_merge_task(Task::Make(Box::new(make), progress));
    }

    pub(super) fn read_list(&mut self, compose: u64, name: String, bytes: Vec<u8>) {
        let done: Arc<Mutex<_>> = Arc::default();
        // Another file taken since: the one asked for last counts.
        self.merges.at_work.reading.retain(|r| r.compose != compose);
        self.merges.at_work.reading.push(Reading { compose, done: done.clone() });
        // A small one is read at once: no more than a frame's work.
        if bytes.len() <= READ_HERE {
            MergeWork(vec![Task::Read(name, bytes, done)]).run();
            return self.merges_done();
        }
        self.do_merge_task(Task::Read(name, bytes, done));
    }

    fn do_merge_task(&mut self, task: Task) {
        if self.merges.at_work.defer {
            self.merges.at_work.waiting.push(task);
        } else {
            MergeWork(vec![task]).run();
            self.merges_done();
        }
    }

    /// What the lane finished, taken in: a merge's messages, all in the Outbox, may go from now on;
    /// a list read is the message's. Each frame ([`Session::tick`]).
    pub(crate) fn merges_done(&mut self) {
        let mut read = Vec::new();
        self.merges.at_work.reading.retain(|r| match lock(&r.done).take() {
            Some(rows) => {
                read.push((r.compose, rows));
                false
            }
            None => true,
        });
        for (compose, rows) in read {
            self.list_read(compose, rows);
        }
        let mut made = Vec::new();
        let making = std::mem::take(&mut self.merges.at_work.making);
        for m in making {
            let done = lock(&m.progress.done).take();
            match done {
                Some(done) => made.push((m, done)),
                None => self.merges.at_work.making.push(m),
            }
        }
        for (m, done) in made {
            self.merge_made(m, done);
        }
    }

    fn merge_made(&mut self, m: Making, done: Result<(), String>) {
        let cancelled = m.progress.cancelled.load(Ordering::Relaxed);
        let left = |s: &mut Session, why: String| {
            log::info!("{}: a mail merge wasn't sent: {why}", m.account);
            s.back_from_sent_away(m.compose);
            if let Some(c) = s.compose_mut(m.compose) {
                c.sending = false;
                c.error = (!cancelled).then(|| why.clone());
            }
            if cancelled {
                s.notice("The mail merge was cancelled: nothing of it was sent", false);
            } else {
                s.notice_with("Not sent: {error}", &[("error", &why)], true);
            }
        };
        if let Err(why) = done {
            return left(self, why);
        }
        let Some(store) = self.store.clone() else { return left(self, "there is nowhere to keep it".into()) };
        let c = self.compose_by_id(m.compose);
        let released = match (&c, self.can_send(&m.account)) {
            _ if cancelled => Err(CANCELLED.to_string()),
            (None, _) => Err(CANCELLED.into()),
            (_, Err(e)) => Err(e.to_string()),
            // From here on they go, whatever stops.
            (Some(_), Ok(())) => match store.outbox_mailing_release(&m.account, m.mailing) {
                Ok(true) => Ok(()),
                Ok(false) => Err(NOT_ALL_THERE.into()),
                Err(e) => Err(refusals::with(NOT_KEPT, e)),
            },
        };
        let (c, why) = match (c, released) {
            (Some(c), Ok(())) => (c, None),
            (_, r) => (Compose::default(), Some(r.err().unwrap_or_default())),
        };
        if let Some(why) = why {
            let task = Task::Drop(store, m.account.clone(), m.mailing);
            left(self, why);
            return self.do_merge_task(task);
        }
        log::info!("{}: a mail merge of {} messages is in the Outbox", m.account, m.count);
        self.watch_for_replies(&c, &m.watched, m.not_before.max(self.clock.now));
        // Not said to be sent: they aren't yet, and how they fare is said as they go.
        self.leaves_writing(&c, false);
        self.after_outbox_change();
        self.mailing_begins(&m.account, m.count, m.not_before);
    }
}
