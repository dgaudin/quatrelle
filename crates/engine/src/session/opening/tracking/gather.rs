// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The answers to a sent message and the reports of it, found in the folders kept here: where to
//! look by what each folder's messages answer, kept from look to look ([`Answers`]), then each
//! one's row and its source. Nothing counts before its source was read: who it is from is checked
//! there. The sources are strangers': run on any thread, a panic of the parser's is a message that
//! says nothing, what's read is bounded, and a look nobody waits for any more stops.

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use quatrelle_model::thread::{answers, base_subject, norm_id};
use quatrelle_model::{MessageKind, voting};
use quatrelle_store::Answers;

use super::*;

/// The recipients followed, at most.
const PEOPLE_MAX: usize = 2_000;
/// What doesn't count, kept to show, at most.
const OTHERS_MAX: usize = 100;
/// Answers and reports weighed, at most.
const CANDIDATES_MAX: usize = 20_000;
/// Sources read, at most, their bytes together, and one's.
const READS_MAX: usize = if cfg!(test) { 20 } else { 1_000 };
const READ_BYTES_MAX: u64 = 128 << 20;
const SOURCE_MAX: u32 = 32 << 20;
/// How long before its own date an answer to a message can have come (the clocks differ).
const EARLY: i64 = 86_400;
/// The end of the message's subject looked for in others', in characters (what's kept of theirs is
/// longer).
const SUBJECT_MAX: usize = 120;

/// What each folder of an account answers, kept from look to look.
#[derive(Default)]
pub(super) struct Looked {
    folders: HashMap<String, Answers>,
}

/// A sent message to work out.
pub struct TrackWork {
    store: Store,
    number: u64,
    row: Summary,
    raw: Option<Arc<[u8]>>,
    folders: Vec<String>,
    /// The account's copies never say who was in Bcc.
    no_bcc: bool,
    /// Asked for by the user, whatever the message asked of its sending.
    forced: bool,
    /// Whether the folders written since the last look are read again; else what's kept is enough.
    refresh: bool,
    looked: Arc<Mutex<Looked>>,
    stop: Arc<AtomicBool>,
    /// A test's source that breaks the parser.
    #[cfg(test)]
    pub(crate) breaks: Option<MessageKey>,
}

/// What [`TrackWork::run`] found.
#[derive(Default)]
pub struct TracksRead {
    pub(super) number: u64,
    pub(super) found: Tracking,
    /// Answers and reports whose source isn't on this computer, the likeliest first.
    pub(super) missing: Vec<MessageKey>,
    /// Stopped before the end: what's found is worth nothing.
    pub(super) stopped: bool,
    /// The message asked for nothing: not worth looking for.
    pub(super) idle: bool,
}

/// How a message may be about the one sent, the likeliest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum About {
    /// It answers it, by its row.
    Named,
    /// Its subject ends with the message's, it's a vote that doesn't say what it answers, or a mail
    /// system's notice.
    Likely,
    /// A report of some message: worth reading when it's here.
    Unknown,
}

struct Candidate {
    about: About,
    /// From someone the message was sent to.
    known: bool,
    at: i64,
    size: u32,
    key: MessageKey,
    from: String,
    kind: MessageKind,
    /// The choice a vote names; `None`: a report.
    vote: Option<String>,
}

/// What a source says.
#[derive(Default)]
struct Read {
    unconfirmed: bool,
    report: Option<mime::DeliveryReport>,
    /// The id its header says it answers.
    answers: Option<String>,
}

/// What was found, as it's put together.
#[derive(Default)]
struct Found {
    out: Tracking,
    place: HashMap<String, usize>,
    /// By who and whether it's a vote, the last each said.
    others: BTreeMap<(String, bool), Aside>,
}

/// What a look needs of the session.
pub(super) struct Asked {
    pub(super) row: Summary,
    pub(super) raw: Option<Arc<[u8]>>,
    pub(super) folders: Vec<String>,
    pub(super) no_bcc: bool,
    pub(super) forced: bool,
    pub(super) refresh: bool,
}

impl TrackWork {
    pub(super) fn new(store: Store, number: u64, asked: Asked, looked: Arc<Mutex<Looked>>) -> TrackWork {
        let Asked { row, raw, folders, no_bcc, forced, refresh } = asked;
        TrackWork {
            store,
            number,
            row,
            raw,
            folders,
            no_bcc,
            forced,
            refresh,
            looked,
            stop: Arc::default(),
            #[cfg(test)]
            breaks: None,
        }
    }

    /// Set once nobody waits for it: it's looked at between two pages of a list and two sources.
    pub fn stop(&self) -> Arc<AtomicBool> {
        self.stop.clone()
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Look through the folders. A panic comes back as a look that is missing something.
    pub fn run(self) -> TracksRead {
        let number = self.number;
        catch_unwind(AssertUnwindSafe(move || self.look())).unwrap_or_else(|_| {
            log::warn!("what became of a message sent couldn't be worked out (a parser failed)");
            TracksRead { number, found: Tracking { cut: true, ..Default::default() }, ..Default::default() }
        })
    }

    fn look(self) -> TracksRead {
        let raw = self.raw.clone().or_else(|| self.store.read_body(&self.row.key).map(Arc::from));
        let says = raw.as_deref().and_then(mime::sent_says);
        let mut f = Found::default();
        f.out.choices = self.row.voting.iter().map(|c| c.trim().to_string()).collect();
        f.out.bcc_unsaid = !says.as_ref().is_some_and(|s| s.names_bcc || !self.no_bcc);
        let says = says.unwrap_or_default();
        (f.out.asked_reading, f.out.asked_delivery) = (says.read_receipt, says.delivery_receipt);
        let idle = !self.forced && f.out.choices.is_empty() && !says.read_receipt && !says.delivery_receipt;
        for who in self.row.to.iter().chain(&self.row.cc).chain(&says.recipients) {
            f.person(who);
        }
        let id = if self.row.message_id.is_empty() { norm_id(&says.message_id) } else { norm_id(&self.row.message_id) };
        let mut missing = Vec::new();
        if !id.is_empty() && !idle {
            let mut candidates = self.candidates(&id, &mut f);
            // Votes first, and those from its recipients (a stranger's flood doesn't take their
            // place), then the likeliest reports, the first that came first.
            candidates.sort_by(|a, b| (a.vote.is_none(), !a.known, a.about, a.at, &a.key).cmp(&(b.vote.is_none(), !b.known, b.about, b.at, &b.key)));
            self.weigh(&id, candidates, &mut f, &mut missing);
        }
        let mut others: Vec<Aside> = f.others.into_values().collect();
        others.sort_by_key(|a| std::cmp::Reverse(a.said.at));
        f.out.others = others;
        TracksRead { number: self.number, found: f.out, missing, stopped: self.stopped(), idle }
    }

    /// The votes and the reports that may be about the message `id`: found by what the folders
    /// answer, then read in their lists.
    fn candidates(&self, id: &str, f: &mut Found) -> Vec<Candidate> {
        let subject = base_subject(&self.row.subject).trim().to_lowercase();
        let from = subject.char_indices().rev().nth(SUBJECT_MAX - 1).map_or(0, |(i, _)| i);
        let subject = subject.get(from..).unwrap_or_default();
        let since = self.row.received_at().min(self.row.date).saturating_sub(EARLY);
        let account = &self.row.key.account;
        let mut found: Vec<(&String, Vec<u32>)> = Vec::new();
        {
            let mut looked = self.looked.lock().unwrap_or_else(PoisonError::into_inner);
            looked.folders.retain(|path, _| self.folders.contains(path));
            for folder in &self.folders {
                let had = looked.folders.entry(folder.clone()).or_default();
                if self.refresh && self.store.answers(account, folder, had, || self.stopped()).is_err() {
                    f.out.cut = true;
                    continue;
                }
                if self.stopped() {
                    return Vec::new();
                }
                let mut uids = had.naming(id);
                let may = had.maybe().filter(|m| m.at >= since && (m.report || m.vote || m.system || about(&m.subject, subject)));
                uids.extend(may.map(|m| m.uid));
                found.push((folder, uids));
            }
        }
        let mut out: Vec<Candidate> = Vec::new();
        for (folder, uids) in found {
            let Ok(rows) = self.store.rows(account, folder, uids, || self.stopped()) else {
                f.out.cut = true;
                continue;
            };
            for m in rows {
                if m.received_at() < since || m.key == self.row.key {
                    continue;
                }
                let Some((about, vote)) = self.may_be(&m, id, subject, f) else { continue };
                if out.len() >= CANDIDATES_MAX {
                    f.out.cut = true;
                    return out;
                }
                let known = f.knows(&m.from.email);
                out.push(Candidate { about, known, at: m.received_at(), size: m.size, from: m.from.email.clone(), kind: m.kind, vote, key: m.key });
            }
        }
        out
    }

    fn may_be(&self, m: &Summary, id: &str, subject: &str, f: &mut Found) -> Option<(About, Option<String>)> {
        use MessageKind as K;
        let answered = answers(&m.in_reply_to, &m.references).map(norm_id);
        let named = answered.as_deref() == Some(id);
        let ours = about(&m.subject.trim().to_lowercase(), subject);
        let known = matches!(m.kind, K::Delivered | K::NotDelivered | K::Delayed | K::ReadReceipt | K::NotRead);
        if known || (m.kind == K::Unknown && m.bulk) {
            // (One whose kind isn't known and has none of these isn't worth a download, nor a read.)
            let about = match (named, ours || !known) {
                (true, _) => About::Named,
                (_, true) => About::Likely,
                _ => About::Unknown,
            };
            return Some((about, None));
        }
        let choices = &self.row.voting;
        if choices.is_empty() || !matches!(m.kind, K::Unknown | K::Plain) {
            return None;
        }
        let choice = if m.vote.is_empty() { voting::choice_in_subject(&m.subject, choices) } else { voting::choice_of(&m.vote, choices) };
        if named {
            return Some((About::Named, Some(choice?.to_string())));
        }
        // Listed without what it answers (Microsoft Graph's listing doesn't give it): its source says.
        if answered.is_some() || (m.vote.is_empty() && !ours) {
            return None;
        }
        if choice.is_none() && m.vote.is_empty() && f.knows(&m.from.email) {
            // A reply of a recipient's that may be a vote: listed before votes were asked for, it
            // doesn't say.
            f.out.partial = true;
        }
        Some((About::Likely, Some(choice?.to_string())))
    }

    /// Read the sources, within the bounds, and take in what each says of the message `id`.
    fn weigh(&self, id: &str, candidates: Vec<Candidate>, f: &mut Found, missing: &mut Vec<MessageKey>) {
        let (mut reads, mut bytes) = (0usize, 0u64);
        for c in candidates {
            if self.stopped() {
                return;
            }
            let receipt = match c.kind {
                MessageKind::ReadReceipt => Some(mime::Report::Displayed),
                MessageKind::NotRead => Some(mime::Report::Deleted),
                _ => None,
            }
            .filter(|_| c.about == About::Named && c.vote.is_none());
            // From someone it wasn't sent to: it doesn't count, whatever its source says.
            if c.about == About::Named
                && !c.known
                && let Some(what) = c.vote.clone().map(AsideWhat::Vote).or(receipt.map(AsideWhat::Report))
            {
                f.aside(&c.from, what, c.at, false);
                continue;
            }
            if reads >= READS_MAX || bytes >= READ_BYTES_MAX || c.size > SOURCE_MAX {
                f.out.cut = true;
                continue;
            }
            // Nothing counts unread: who it is from is checked in its source.
            let Some(raw) = self.store.read_body(&c.key) else {
                if c.about != About::Unknown {
                    missing.push(c.key);
                }
                continue;
            };
            reads = reads.saturating_add(1);
            bytes = bytes.saturating_add(u64::try_from(raw.len()).unwrap_or(u64::MAX));
            let Ok(read) = catch_unwind(AssertUnwindSafe(|| self.read(&c, &raw))) else {
                f.out.cut = true;
                continue;
            };
            if let Some(choice) = c.vote {
                if read.answers.as_deref().map_or(c.about == About::Named, |a| a == id) {
                    f.vote(&c.from, choice, c.at, read.unconfirmed);
                }
                continue;
            }
            match (read.report, receipt) {
                (Some(r), _) if r.ids.iter().any(|i| i == id) => {
                    for x in &r.recipients {
                        f.report(&x.address, x.action, c.at, read.unconfirmed);
                    }
                    // Those past what's read may be the message's own recipients.
                    f.out.cut |= r.more > 0;
                }
                (Some(_), _) => {}
                // A receipt its server knows for one, that names the message by its row alone.
                (None, Some(what)) => f.report(&c.from, what, c.at, read.unconfirmed),
                (None, None) => {}
            }
        }
    }

    fn read(&self, c: &Candidate, raw: &[u8]) -> Read {
        #[cfg(test)]
        if self.breaks.as_ref() == Some(&c.key) {
            std::panic::resume_unwind(Box::new("a message that breaks the parser"));
        }
        let unconfirmed = mime::sender_unconfirmed(raw);
        if c.vote.is_none() {
            return Read { unconfirmed, report: mime::delivery_report(raw).or_else(|| mime::read_receipt(raw)), ..Default::default() };
        }
        let m = mime::summary_from_header(raw, MessageKey::default(), Default::default(), 0, 0);
        Read { unconfirmed, report: None, answers: answers(&m.in_reply_to, &m.references).map(norm_id) }
    }
}

/// Whether a subject is that of an answer to, or a report of, a message whose subject is `of`: it
/// ends with it (both in lower case). One of a letter or two would be in too many.
fn about(subject: &str, of: &str) -> bool {
    of.chars().nth(2).is_some() && subject.ends_with(of)
}

impl Found {
    fn person(&mut self, who: &EmailAddress) {
        let address = who.email.trim().to_lowercase();
        if address.is_empty() || self.place.contains_key(&address) {
            return;
        }
        if self.out.people.len() >= PEOPLE_MAX {
            self.out.more_people = self.out.more_people.saturating_add(1);
            return;
        }
        self.place.insert(address, self.out.people.len());
        self.out.people.push(Tracked { who: who.clone(), vote: None, delivery: None, reading: None });
    }

    /// Whether the message was sent to `address`.
    fn knows(&self, address: &str) -> bool {
        self.place.contains_key(&address.trim().to_lowercase())
    }

    /// The recipient at `address`, unless what's said may not be from who it says.
    fn counted(&mut self, address: &str, unconfirmed: bool) -> Option<&mut Tracked> {
        let at = self.place.get(&address.trim().to_lowercase()).filter(|_| !unconfirmed)?;
        self.out.people.get_mut(*at)
    }

    fn vote(&mut self, from: &str, choice: String, at: i64, unconfirmed: bool) {
        match self.counted(from, unconfirmed) {
            Some(p) => {
                if p.vote.as_ref().is_none_or(|v| v.at <= at) {
                    p.vote = Some(Said { what: choice, at });
                }
            }
            None => self.aside(from, AsideWhat::Vote(choice), at, unconfirmed),
        }
    }

    fn report(&mut self, address: &str, what: mime::Report, at: i64, unconfirmed: bool) {
        use mime::Report as R;
        let Some(p) = self.counted(address, unconfirmed) else {
            self.aside(address, AsideWhat::Report(what), at, unconfirmed);
            return;
        };
        let (slot, settled) = match what {
            // Read once, it was read, whatever became of it then.
            R::Displayed | R::Deleted => (&mut p.reading, R::Displayed),
            // A delay is over once its end is known, in whatever order they came.
            _ => (&mut p.delivery, R::Delayed),
        };
        let newer = slot.as_ref().is_none_or(|s| {
            let (was, is) = (s.what == settled, what == settled);
            if was == is {
                s.at <= at
            } else if settled == R::Displayed {
                is
            } else {
                was
            }
        });
        if newer {
            *slot = Some(Said { what, at });
        }
    }

    fn aside(&mut self, who: &str, what: AsideWhat, at: i64, unconfirmed: bool) {
        let key = (who.trim().to_lowercase(), matches!(what, AsideWhat::Vote(_)));
        let full = self.others.len() >= OTHERS_MAX;
        match self.others.get_mut(&key) {
            Some(a) if a.said.at > at => {}
            Some(a) => *a = Aside { who: who.trim().to_string(), said: Said { what, at }, unconfirmed },
            None if full => self.out.more_others = self.out.more_others.saturating_add(1),
            None => {
                self.others.insert(key, Aside { who: who.trim().to_string(), said: Said { what, at }, unconfirmed });
            }
        }
    }
}
