// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What became of a message sent from here: the answers to its voting buttons, counted, and for
//! each recipient whether it was delivered and read, as the mail received since says. Nothing of
//! it is kept: it's worked out when the message is shown ([`TrackWork`], on another thread where
//! the window has one), and again as mail changes while it stays open.
//!
//! What is hostile here: anyone who had the message knows its id, and can answer it, or write a
//! report of it, as whoever they like. An answer or a receipt counts only when it is from someone
//! the message was sent to, a delivery report only for those it was sent to; the others are shown
//! apart ([`Aside`]) and count for nothing. So does one the receiving server says isn't from who
//! it says, and nothing counts before its source was read. Junk isn't read, everything read is
//! bounded, and nothing is sent or changed: at most, answers and reports of this message that are in
//! the mailbox and not here yet are downloaded, a few for each time it's shown.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use quatrelle_model::EmailAddress;

use super::*;

mod gather;
use gather::{Asked, Looked};
pub use gather::{TrackWork, TracksRead};

/// Answers and reports downloaded for a message each time it's shown, or asked about, at most; and
/// those that couldn't be had, which give their place to others, at most.
const FETCHES_MAX: usize = 20;
/// Seconds between two looks at the same message while it's shown, at least.
const PACE: i64 = 60;

/// What someone said of a message, and when it came (Unix seconds).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said<T> {
    pub what: T,
    pub at: i64,
}

/// One recipient, and what is known of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tracked {
    pub who: EmailAddress,
    /// Their last answer.
    pub vote: Option<Said<String>>,
    /// Delivered, delayed or not delivered.
    pub delivery: Option<Said<mime::Report>>,
    /// Read, or deleted.
    pub reading: Option<Said<mime::Report>>,
}

/// What an answer or a report that doesn't count says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AsideWhat {
    Vote(String),
    Report(mime::Report),
}

/// An answer or a report that doesn't count: of someone the message wasn't sent to by name, or
/// from someone who may not be who they say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Aside {
    pub who: String,
    pub said: Said<AsideWhat>,
    /// The receiving server couldn't confirm who it is from.
    pub unconfirmed: bool,
}

/// What became of a message sent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tracking {
    /// Its voting buttons.
    pub choices: Vec<String>,
    pub asked_delivery: bool,
    pub asked_reading: bool,
    /// To, Cc and Bcc, each once.
    pub people: Vec<Tracked>,
    /// Recipients past those followed.
    pub more_people: usize,
    /// What doesn't count, the last first.
    pub others: Vec<Aside>,
    pub more_others: usize,
    /// The copy here doesn't say who was in Bcc.
    pub bcc_unsaid: bool,
    /// Answers and reports being downloaded.
    pub to_come: usize,
    /// Those that aren't on this computer, and aren't being downloaded.
    pub unread: usize,
    /// Some of its recipients' replies were listed without saying whether they're votes.
    pub partial: bool,
    /// There was too much to read: some answers or reports may be missing.
    pub cut: bool,
}

impl Tracking {
    /// How many chose each of its choices, in their order.
    pub fn tally(&self) -> Vec<(&str, usize)> {
        let of = |c: &str| self.people.iter().filter(|p| p.vote.as_ref().is_some_and(|v| v.what == c)).count();
        self.choices.iter().map(|c| (c.as_str(), of(c))).collect()
    }

    /// How many recipients haven't voted.
    pub fn unanswered(&self) -> usize {
        self.people.iter().filter(|p| p.vote.is_none()).count().saturating_add(self.more_people)
    }

    /// How many recipients `is` true of.
    pub fn count(&self, is: impl Fn(&Tracked) -> bool) -> usize {
        self.people.iter().filter(|p| is(p)).count()
    }

    /// Whether there's something to follow: asked for, or said all the same.
    fn worth(&self) -> bool {
        !self.choices.is_empty()
            || self.asked_delivery
            || self.asked_reading
            || !self.others.is_empty()
            || self.people.iter().any(|p| p.delivery.is_some() || p.reading.is_some())
    }

    fn json(&self) -> serde_json::Value {
        use serde_json::{Value, json};
        let report = |s: &Said<mime::Report>| json!({"status": word(s.what), "at": s.at});
        let people: Vec<Value> = self
            .people
            .iter()
            .map(|p| {
                json!({
                    "name": p.who.name, "email": p.who.email,
                    "vote": p.vote.as_ref().map(|v| json!({"choice": v.what, "at": v.at})),
                    "delivery": p.delivery.as_ref().map(report), "reading": p.reading.as_ref().map(report),
                })
            })
            .collect();
        let others: Vec<Value> = self
            .others
            .iter()
            .map(|a| {
                let (what, said) = match &a.said.what {
                    AsideWhat::Vote(c) => ("vote", c.clone()),
                    AsideWhat::Report(r) => ("report", word(*r).to_string()),
                };
                json!({"address": a.who, what: said, "at": a.said.at, "senderUnconfirmed": a.unconfirmed})
            })
            .collect();
        json!({
            "votes": self.tally().into_iter().map(|(choice, n)| json!({"choice": choice, "count": n})).collect::<Vec<_>>(),
            "unanswered": if self.choices.is_empty() { Value::Null } else { json!(self.unanswered()) },
            "askedDelivery": self.asked_delivery, "askedReading": self.asked_reading,
            "people": people, "morePeople": self.more_people,
            "notCounted": others, "moreNotCounted": self.more_others,
            "bccUnknown": self.bcc_unsaid, "beingDownloaded": self.to_come, "notDownloaded": self.unread,
            "votesUnsure": self.partial, "incomplete": self.cut,
        })
    }
}

/// A report's meaning, for a command's answer.
fn word(r: mime::Report) -> &'static str {
    match r {
        mime::Report::Failed => "notDelivered",
        mime::Report::Delayed => "delayed",
        mime::Report::Delivered => "delivered",
        mime::Report::Displayed => "read",
        mime::Report::Deleted => "deleted",
    }
}

/// A sent message followed while it's shown.
struct Track {
    key: MessageKey,
    /// Asked for by the user, whatever it asked of its sending.
    forced: bool,
    /// It asked for nothing: not looked for again.
    idle: bool,
    /// The stamp of its account's lists when it was last worked out; `None`: to be done.
    stamp: Option<u64>,
    /// [`Session::mail_stamp`] when that was last compared.
    mail: Option<u64>,
    /// When it was handed out, and not again before.
    began: i64,
    /// When it can be again; 0: at once, asked for, shown or not.
    next: i64,
    /// What was asked for came: read with what's known of the folders already.
    came: bool,
    /// What the server was asked for, that it hasn't sent yet, and how many it couldn't.
    asked: HashSet<MessageKey>,
    pending: HashSet<MessageKey>,
    failed: usize,
    found: Option<Tracking>,
}

impl Track {
    fn new(key: MessageKey, forced: bool) -> Track {
        Track {
            key,
            forced,
            idle: false,
            stamp: None,
            mail: None,
            began: 0,
            next: 0,
            came: false,
            asked: HashSet::new(),
            pending: HashSet::new(),
            failed: 0,
            found: None,
        }
    }

    /// Take in what a look found, and what of `missing` is to be asked for now: twenty for as
    /// long as it's shown, whatever comes back.
    fn take(&mut self, mut found: Tracking, missing: Vec<MessageKey>) -> Vec<MessageKey> {
        let mut ask = Vec::new();
        for k in missing {
            let room = self.failed < FETCHES_MAX && self.asked.len().saturating_sub(self.failed) < FETCHES_MAX;
            if self.pending.contains(&k) {
                found.to_come = found.to_come.saturating_add(1);
            } else if room && self.asked.insert(k.clone()) {
                self.pending.insert(k.clone());
                ask.push(k);
                found.to_come = found.to_come.saturating_add(1);
            } else {
                found.unread = found.unread.saturating_add(1);
            }
        }
        self.found = Some(found);
        ask
    }
}

/// The work out: its number, its message, and what stops it.
type Out = (u64, MessageKey, Arc<AtomicBool>);

/// The sent messages followed.
#[derive(Default)]
pub(crate) struct Tracks {
    all: Vec<Track>,
    /// One at a time.
    out: Option<Out>,
    number: u64,
    /// What each account's folders answer, kept from look to look.
    looked: HashMap<String, Arc<Mutex<Looked>>>,
}

impl Tracks {
    fn stop(&mut self) {
        if let Some((_, key, stop)) = self.out.take() {
            stop.store(true, Ordering::Relaxed);
            // What it would have found isn't known.
            if let Some(t) = self.all.iter_mut().find(|t| t.key == key) {
                (t.stamp, t.mail) = (None, None);
            }
        }
    }
}

impl Session {
    /// Whether `key` is the user's copy of a message they sent: in a Sent folder, or from one of
    /// their addresses in a folder of their own (not one the receiving server says isn't from them).
    pub fn is_sent_copy(&self, key: &MessageKey) -> bool {
        let Some(f) = self.account(&key.account).and_then(|a| a.folders.iter().find(|f| f.path == key.folder)) else { return false };
        match f.role {
            FolderRole::Sent => true,
            FolderRole::Other => {
                let disowned = |r: &Reading| &r.key == key && r.parsed.as_ref().is_some_and(|p| p.dmarc_failed);
                if self.reading.iter().chain(&self.windows).any(disowned) {
                    return false;
                }
                let me = self.me(&key.account);
                self.summary(key).is_some_and(|m| !m.flags.draft && me.iter().any(|a| a.eq_ignore_ascii_case(&m.from.email)))
            }
            _ => false,
        }
    }

    /// What became of the sent message `key`, once it's worked out and there's something to follow.
    pub fn tracking(&self, key: &MessageKey) -> Option<&Tracking> {
        let t = self.tracks.all.iter().find(|t| &t.key == key)?;
        t.found.as_ref().filter(|f| t.forced || f.worth())
    }

    /// Whether what became of `key` is being worked out for the first time, having been asked for.
    pub fn tracking_waits(&self, key: &MessageKey) -> bool {
        self.tracks.all.iter().any(|t| &t.key == key && t.forced && t.found.is_none())
    }

    pub(super) fn tracking_shown(&self, key: &MessageKey) -> bool {
        self.reading.iter().chain(&self.windows).any(|r| &r.key == key)
    }

    /// The message `key` is shown, from its source `raw`: followed when it was sent from here and
    /// asked for votes or receipts.
    pub(super) fn look_for_tracking(&mut self, key: &MessageKey, raw: &[u8]) {
        self.let_tracks_go(key);
        if self.tracks.all.iter().any(|t| &t.key == key) || !self.is_sent_copy(key) {
            return;
        }
        let row = self.summary(key).map(|m| (!m.voting.is_empty(), !m.smime.is_none()));
        let (votes, protected) = row.unwrap_or_default();
        // (What a protected message asked is in the header around it, not in what's shown: read by
        // whoever takes the work, which stops there when it asked for nothing.)
        if votes || protected || mime::sent_says(raw).is_some_and(|s| s.read_receipt || s.delivery_receipt) {
            self.track(key, false);
        }
    }

    /// Only the messages shown stay followed, and `key`.
    fn let_tracks_go(&mut self, key: &MessageKey) {
        let shown: Vec<MessageKey> = self.reading.iter().chain(&self.windows).map(|r| r.key.clone()).collect();
        self.tracks.all.retain(|t| shown.contains(&t.key) || &t.key == key);
        self.stop_unwanted();
    }

    /// The work out stops once its message isn't shown any more.
    fn stop_unwanted(&mut self) {
        let wanted = |t: &Track, key: &MessageKey| &t.key == key && ((t.forced && t.found.is_none()) || self.tracking_shown(key));
        if self.tracks.out.as_ref().is_some_and(|(_, key, _)| !self.tracks.all.iter().any(|t| wanted(t, key))) {
            self.tracks.stop();
        }
        // Shown again, a message is followed anew. (One asked about is kept to answer with.)
        let shown: Vec<bool> = self.tracks.all.iter().map(|t| t.forced || self.tracking_shown(&t.key)).collect();
        let mut shown = shown.into_iter();
        self.tracks.all.retain(|_| shown.next().unwrap_or(true));
    }

    /// An account gone: nothing of what became of its messages stays, nor comes back from a look under way.
    pub(crate) fn forget_tracks(&mut self, account: &str) {
        self.tracks.all.retain(|t| t.key.account != account);
        self.tracks.looked.remove(account);
        if self.tracks.out.as_ref().is_some_and(|(_, k, _)| k.account == account) {
            self.tracks.stop();
        }
    }

    /// Follow the sent message `key`: worked out here, or by whoever takes the work.
    fn track(&mut self, key: &MessageKey, forced: bool) {
        self.let_tracks_go(key);
        match self.tracks.all.iter_mut().find(|t| &t.key == key) {
            Some(t) => {
                t.forced |= forced;
                (t.idle, t.next) = (false, 0);
                // Asked for again: so may more of them be.
                t.asked = t.pending.clone();
                t.failed = 0;
            }
            None => self.tracks.all.push(Track::new(key.clone(), forced)),
        }
        if !self.body.defer {
            self.track_here();
        }
    }

    /// Everything to be worked out, on this thread (the command line, the tests).
    fn track_here(&mut self) {
        for _ in 0..=MAX_WINDOWS {
            let Some(work) = self.take_track_work() else { break };
            self.finish_tracking(work.run());
        }
    }

    /// The folders of `account` looked through (not the public ones, nor the online archive), and
    /// a stamp that changes when one of their lists does.
    fn tracked_folders(&self, account: &str) -> (Vec<String>, u64) {
        let (Some(a), Some(store)) = (self.account(account), &self.store) else { return Default::default() };
        let left_out = |f: &quatrelle_model::Folder| {
            matches!(f.role, FolderRole::Sent | FolderRole::Drafts | FolderRole::Junk) || f.archive || quatrelle_model::is_public_folder(&f.path)
        };
        let paths: Vec<String> = a.folders.iter().filter(|f| f.selectable && !left_out(f)).map(|f| f.path.clone()).collect();
        let stamp = paths.iter().map(|p| store.list_stamp(account, p)).max().unwrap_or(0);
        (paths, stamp)
    }

    /// Whether a list of its account changed since `t` was worked out.
    fn track_stale(&self, t: &Track) -> bool {
        !t.idle && t.mail != Some(self.mail_stamp) && t.stamp != Some(self.tracked_folders(&t.key.account).1)
    }

    /// The next sent message shown to work out, on any thread, for [`Session::finish_tracking`]:
    /// one never done, one asked for again, or done before its account's mail changed (a minute
    /// ago at least). One at a time; one no longer shown is stopped ([`TrackWork::stop`]).
    pub fn take_track_work(&mut self) -> Option<TrackWork> {
        self.stop_unwanted();
        if self.tracks.all.is_empty() || self.tracks.out.is_some() {
            return None;
        }
        let now = self.clock.now;
        let busy = self.compacting_in_place().map(str::to_string);
        let store = self.store.clone()?;
        let mail = self.mail_stamp;
        let stale: Vec<bool> = self.tracks.all.iter().map(|t| self.tracking_shown(&t.key) && self.track_stale(t)).collect();
        for (t, stale) in self.tracks.all.iter_mut().zip(&stale) {
            if !stale {
                // Another account's mail changed: not compared again until more does.
                t.mail = Some(mail);
            }
        }
        let due = |(t, stale): (&Track, &bool)| {
            busy.as_deref() != Some(t.key.account.as_str()) && (t.found.is_none() || t.next == 0 || t.came || (*stale && t.next <= now))
        };
        let at = self.tracks.all.iter().zip(&stale).position(due)?;
        let t = self.tracks.all.get(at)?;
        let (key, forced) = (t.key.clone(), t.forced);
        let refresh = t.found.is_none() || t.next == 0 || (stale.get(at) == Some(&true) && t.next <= now);
        let row = self.summary(&key).cloned().or_else(|| self.folder_state(&key.account, &key.folder).find(key.uid).cloned());
        let row = row.unwrap_or_else(|| Summary { key: key.clone(), ..Default::default() });
        let no_bcc = self.account(&key.account)?.config.jmap.is_some();
        let (folders, stamp) = self.tracked_folders(&key.account);
        let raw = self.held_source(&key).map(HeldSource::shared);
        self.tracks.number = self.tracks.number.wrapping_add(1);
        if let Some(t) = self.tracks.all.get_mut(at) {
            t.came = false;
            t.began = now;
            if refresh {
                (t.stamp, t.mail) = (Some(stamp), Some(mail));
            }
            // Not at once again, should it be stopped.
            t.next = t.next.max(1);
        }
        let looked = self.tracks.looked.entry(key.account.clone()).or_default().clone();
        let work = TrackWork::new(store, self.tracks.number, Asked { row, raw, folders, no_bcc, forced, refresh }, looked);
        self.tracks.out = Some((self.tracks.number, key, work.stop()));
        Some(work)
    }

    /// Seconds until a sent message shown is worth looking at again, its account's mail having changed.
    pub fn tracking_due_in(&self) -> Option<u64> {
        let due = self.tracks.all.iter().filter(|t| self.tracking_shown(&t.key) && self.track_stale(t)).map(|t| t.next).min()?;
        Some(u64::try_from(due.saturating_sub(self.clock.now)).unwrap_or(0))
    }

    /// What was worked out on another thread; what isn't here of its answers and reports is asked for.
    pub fn finish_tracking(&mut self, read: TracksRead) {
        if !self.tracks.out.as_ref().is_some_and(|(n, _, _)| *n == read.number) {
            return;
        }
        let Some((_, key, _)) = self.tracks.out.take() else { return };
        let now = self.clock.now;
        let Some(t) = self.tracks.all.iter_mut().find(|t| t.key == key) else { return };
        if read.stopped {
            return;
        }
        // A big mailbox takes longer to look through: looked at less often.
        t.next = now.saturating_add(now.saturating_sub(t.began).clamp(0, 60).saturating_mul(10).max(PACE));
        t.idle = read.idle;
        let ask = t.take(read.found, read.missing);
        self.jobs.extend(ask.into_iter().map(|key| Job::FetchBody { key }));
    }

    /// The source of an answer or a report asked for came, or couldn't be had (`here`): once all of
    /// them have, they're read.
    pub(crate) fn tracked_body(&mut self, key: &MessageKey, here: bool) {
        for t in &mut self.tracks.all {
            if !t.pending.remove(key) {
                continue;
            }
            t.failed = t.failed.saturating_add(usize::from(!here));
            t.came |= t.pending.is_empty();
            if let Some(f) = &mut t.found {
                f.to_come = t.pending.len();
            }
        }
        if !self.body.defer && self.tracks.all.iter().any(|t| t.came) {
            self.track_here();
        }
    }

    /// `mail.tracking`: what became of the sent message `key`.
    pub(crate) fn tracking_asked(&mut self, key: &MessageKey) -> CmdResult {
        // Not shown, its source says whether it's from the user, unless it's where their mail goes.
        let sent = self.account(&key.account).is_some_and(|a| a.folders.iter().any(|f| f.path == key.folder && f.role == FolderRole::Sent));
        let theirs = sent || self.tracking_shown(key) || self.cached_source(key).is_some_and(|raw| !mime::sender_unconfirmed(&raw));
        if !theirs || !self.is_sent_copy(key) {
            return Err(CmdError::Disabled("only a message you sent can be tracked".into()));
        }
        self.track(key, true);
        Ok(match self.tracking(key) {
            Some(t) => t.json(),
            None => serde_json::json!({ "waiting": true }),
        })
    }
}
