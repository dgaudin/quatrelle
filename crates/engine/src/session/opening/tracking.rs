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
//! it says. Junk isn't read, everything read is bounded, and nothing is sent or changed: at most,
//! reports of this message that are in the mailbox and not here yet are downloaded.

use quatrelle_model::EmailAddress;

use super::*;

mod gather;
pub use gather::{TrackWork, TracksRead};

/// Reports of one message asked of the server at a time, at most.
const FETCHES_MAX: usize = 20;
/// Reports asked for in a session, at most.
const ASKED_MAX: usize = 2_000;
/// Seconds between two looks at the same message, at least.
const PACE: i64 = 5;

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
    /// Reports of it that aren't on this computer yet.
    pub to_come: usize,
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
            "bccUnknown": self.bcc_unsaid, "reportsToCome": self.to_come, "incomplete": self.cut,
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
    /// The mail's stamp when it was last worked out ([`Session::mail_stamp`]); `None`: to be done.
    stamp: Option<u64>,
    /// When it was handed out, and not again before.
    began: i64,
    /// When it can be again; 0: at once, asked for, shown or not.
    next: i64,
    found: Option<Tracking>,
}

/// The sent messages followed.
#[derive(Default)]
pub(crate) struct Tracks {
    all: Vec<Track>,
    /// The work out, by number: one at a time.
    out: Option<(u64, MessageKey)>,
    number: u64,
    /// Reports asked of the server, each once.
    asked: HashSet<MessageKey>,
}

impl Session {
    /// Whether `key` is the user's copy of a message they sent: in a Sent folder, or from one of
    /// their addresses in a folder of their own.
    pub fn is_sent_copy(&self, key: &MessageKey) -> bool {
        let Some(f) = self.account(&key.account).and_then(|a| a.folders.iter().find(|f| f.path == key.folder)) else { return false };
        match f.role {
            FolderRole::Sent => true,
            FolderRole::Other => {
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
        // (What a protected message asked is in the header around it, not in what's shown.)
        if votes || protected || mime::sent_says(raw).is_some_and(|s| s.read_receipt || s.delivery_receipt) {
            self.track(key, false);
        }
    }

    /// Only the messages shown stay followed, and `key`.
    fn let_tracks_go(&mut self, key: &MessageKey) {
        let shown: Vec<MessageKey> = self.reading.iter().chain(&self.windows).map(|r| r.key.clone()).collect();
        self.tracks.all.retain(|t| shown.contains(&t.key) || &t.key == key);
    }

    /// An account gone: nothing of what became of its messages stays, nor comes back from a look under way.
    pub(crate) fn forget_tracks(&mut self, account: &str) {
        self.tracks.all.retain(|t| t.key.account != account);
        self.tracks.asked.retain(|k| k.account != account);
        if self.tracks.out.as_ref().is_some_and(|(_, k)| k.account == account) {
            self.tracks.out = None;
        }
    }

    /// Follow the sent message `key`: worked out here, or by whoever takes the work.
    fn track(&mut self, key: &MessageKey, forced: bool) {
        self.let_tracks_go(key);
        match self.tracks.all.iter_mut().find(|t| &t.key == key) {
            Some(t) => {
                t.forced |= forced;
                t.next = 0;
                if !self.body.defer {
                    t.stamp = None;
                }
            }
            None => self.tracks.all.push(Track { key: key.clone(), forced, stamp: None, began: 0, next: 0, found: None }),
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

    /// The next sent message shown to work out, on any thread, for [`Session::finish_tracking`]:
    /// one never done, or done before the mail changed. One at a time.
    pub fn take_track_work(&mut self) -> Option<TrackWork> {
        if self.tracks.all.is_empty() || self.tracks.out.is_some() {
            return None;
        }
        let (stamp, now) = (self.mail_stamp, self.clock.now);
        let busy = self.compacting_in_place().map(str::to_string);
        let store = self.store.clone()?;
        let at = self.tracks.all.iter().position(|t| {
            (t.stamp != Some(stamp) && t.next <= now)
                && busy.as_deref() != Some(t.key.account.as_str())
                && (t.found.is_none() || t.next == 0 || self.tracking_shown(&t.key))
        })?;
        let key = self.tracks.all.get(at)?.key.clone();
        let row = self.summary(&key).cloned().or_else(|| self.folder_state(&key.account, &key.folder).find(key.uid).cloned());
        let row = row.unwrap_or_else(|| Summary { key: key.clone(), ..Default::default() });
        let account = self.account(&key.account)?;
        let folders = account
            .folders
            .iter()
            .filter(|f| f.selectable && !matches!(f.role, FolderRole::Sent | FolderRole::Drafts | FolderRole::Junk))
            .map(|f| f.path.clone())
            .collect();
        let no_bcc = account.config.jmap.is_some();
        let raw = self.held_source(&key).map(HeldSource::shared);
        self.tracks.number = self.tracks.number.wrapping_add(1);
        let number = self.tracks.number;
        self.tracks.out = Some((number, key));
        if let Some(t) = self.tracks.all.get_mut(at) {
            (t.stamp, t.began) = (Some(stamp), now);
        }
        Some(TrackWork::new(store, number, row, raw, folders, no_bcc))
    }

    /// Seconds until a sent message shown is worth looking at again, the mail having changed.
    pub fn tracking_due_in(&self) -> Option<u64> {
        let due = self.tracks.all.iter().filter(|t| t.stamp != Some(self.mail_stamp) && self.tracking_shown(&t.key)).map(|t| t.next).min()?;
        Some(u64::try_from(due.saturating_sub(self.clock.now)).unwrap_or(0))
    }

    /// What was worked out on another thread; reports of the message that aren't here are asked for.
    pub fn finish_tracking(&mut self, read: TracksRead) {
        if !self.tracks.out.as_ref().is_some_and(|(n, _)| *n == read.number) {
            return;
        }
        let Some((_, key)) = self.tracks.out.take() else { return };
        let now = self.clock.now;
        let Some(t) = self.tracks.all.iter_mut().find(|t| t.key == key) else { return };
        // A big mailbox takes longer to look through: looked at less often.
        t.next = now.saturating_add(now.saturating_sub(t.began).clamp(0, 60).saturating_mul(10).max(PACE));
        t.found = Some(read.found);
        for k in read.missing.into_iter().take(FETCHES_MAX) {
            if self.tracks.asked.len() < ASKED_MAX && self.tracks.asked.insert(k.clone()) {
                self.jobs.push(Job::FetchBody { key: k });
            }
        }
    }

    /// A message's source came: one of the reports asked for is read with the others.
    pub(crate) fn tracked_body(&mut self, key: &MessageKey) {
        if !self.tracks.asked.contains(key) {
            return;
        }
        for t in self.tracks.all.iter_mut().filter(|t| t.key.account == key.account) {
            t.stamp = None;
        }
        if !self.body.defer {
            for t in &mut self.tracks.all {
                t.next = 0;
            }
            self.track_here();
        }
    }

    /// `mail.tracking`: what became of the sent message `key`.
    pub(crate) fn tracking_asked(&mut self, key: &MessageKey) -> CmdResult {
        if !self.is_sent_copy(key) {
            return Err(CmdError::Disabled("only a message you sent can be tracked".into()));
        }
        self.track(key, true);
        Ok(match self.tracking(key) {
            Some(t) => t.json(),
            None => serde_json::json!({ "waiting": true }),
        })
    }
}
