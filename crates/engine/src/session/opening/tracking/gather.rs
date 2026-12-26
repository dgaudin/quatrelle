// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The answers to a sent message and the reports of it, found in the folders kept here: a vote by
//! its row of the list (what it answers, and the choice its property or its subject names), a
//! report by its source. The folders' lists can be long and the sources are strangers': run on any
//! thread, a panic of the parser's is a message that says nothing, and what's read is bounded.

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};

use quatrelle_model::organize::sent_follow_up::answered_ids;
use quatrelle_model::thread::{base_subject, norm_id};
use quatrelle_model::{MessageKind, voting};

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

/// A sent message to work out.
pub struct TrackWork {
    store: Store,
    number: u64,
    row: Summary,
    raw: Option<Arc<[u8]>>,
    folders: Vec<String>,
    /// The account's copies never say who was in Bcc.
    no_bcc: bool,
    /// A test's source that breaks the parser.
    #[cfg(test)]
    pub(crate) breaks: Option<MessageKey>,
}

/// What [`TrackWork::run`] found.
pub struct TracksRead {
    pub(super) number: u64,
    pub(super) found: Tracking,
    /// Reports of the message that aren't on this computer.
    pub(super) missing: Vec<MessageKey>,
}

/// How a message may be about the one sent, the likeliest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum About {
    /// It answers it, by its row.
    Named,
    /// Its subject has the message's in it, or it's a vote that doesn't say what it answers.
    Likely,
    /// A report that says nothing until it's read.
    Unknown,
}

struct Candidate {
    about: About,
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
    /// The ids its header says it answers.
    answers: Vec<String>,
}

/// What was found, as it's put together.
#[derive(Default)]
struct Found {
    out: Tracking,
    place: HashMap<String, usize>,
    /// By who and whether it's a vote, the last each said.
    others: BTreeMap<(String, bool), Aside>,
}

impl TrackWork {
    pub(super) fn new(store: Store, number: u64, row: Summary, raw: Option<Arc<[u8]>>, folders: Vec<String>, no_bcc: bool) -> TrackWork {
        TrackWork {
            store,
            number,
            row,
            raw,
            folders,
            no_bcc,
            #[cfg(test)]
            breaks: None,
        }
    }

    /// Look through the folders. A panic comes back as a look that is missing something.
    pub fn run(self) -> TracksRead {
        let number = self.number;
        catch_unwind(AssertUnwindSafe(move || self.look())).unwrap_or_else(|_| {
            log::warn!("what became of a message sent couldn't be worked out (a parser failed)");
            TracksRead { number, found: Tracking { cut: true, ..Default::default() }, missing: Vec::new() }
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
        for who in self.row.to.iter().chain(&self.row.cc).chain(&says.recipients) {
            f.person(who);
        }
        let id = if self.row.message_id.is_empty() { norm_id(&says.message_id) } else { norm_id(&self.row.message_id) };
        let mut missing = Vec::new();
        if !id.is_empty() {
            let mut candidates = self.candidates(&id, &mut f.out.cut);
            // Votes first, then the likeliest reports, the first that came first.
            candidates.sort_by(|a, b| (a.vote.is_none(), a.about, a.at, &a.key).cmp(&(b.vote.is_none(), b.about, b.at, &b.key)));
            self.weigh(&id, candidates, &mut f, &mut missing);
        }
        f.out.to_come = missing.len();
        let mut others: Vec<Aside> = f.others.into_values().collect();
        others.sort_by_key(|a| std::cmp::Reverse(a.said.at));
        f.out.others = others;
        TracksRead { number: self.number, found: f.out, missing }
    }

    /// The votes and the reports that may be about the message `id`, by the folders' lists.
    fn candidates(&self, id: &str, cut: &mut bool) -> Vec<Candidate> {
        let subject = base_subject(&self.row.subject).to_lowercase();
        let since = self.row.received_at().min(self.row.date).saturating_sub(EARLY);
        let mut out = Vec::new();
        for folder in &self.folders {
            let Ok(st) = self.store.load_folder(&self.row.key.account, folder) else {
                *cut = true;
                continue;
            };
            for m in st.messages {
                if m.received_at() < since || m.key == self.row.key {
                    continue;
                }
                let named = answered_ids(&m.in_reply_to, &m.references).any(|a| norm_id(a) == id);
                let Some((about, vote)) = self.may_be(&m, named, &subject) else { continue };
                if out.len() >= CANDIDATES_MAX {
                    *cut = true;
                    return out;
                }
                out.push(Candidate { about, at: m.received_at(), size: m.size, from: m.from.email.clone(), kind: m.kind, vote, key: m.key });
            }
        }
        out
    }

    fn may_be(&self, m: &Summary, named: bool, subject: &str) -> Option<(About, Option<String>)> {
        use MessageKind as K;
        let report = match m.kind {
            K::Delivered | K::NotDelivered | K::Delayed | K::ReadReceipt | K::NotRead => true,
            K::Unknown => m.bulk,
            _ => false,
        };
        if report {
            let likely = subject.chars().count() > 2 && m.subject.to_lowercase().contains(subject);
            return Some((
                if named {
                    About::Named
                } else if likely {
                    About::Likely
                } else {
                    About::Unknown
                },
                None,
            ));
        }
        if self.row.voting.is_empty() || !matches!(m.kind, K::Unknown | K::Plain) {
            return None;
        }
        if named {
            let choice = if m.vote.is_empty() {
                voting::choice_in_subject(&m.subject, &self.row.voting)
            } else {
                voting::choice_of(&m.vote, &self.row.voting)
            };
            return Some((About::Named, Some(choice?.to_string())));
        }
        // Listed without what it answers (Microsoft Graph's listing doesn't give it): its source says.
        let silent = m.in_reply_to.is_empty() && m.references.is_empty();
        let choice = voting::choice_of(&m.vote, &self.row.voting).filter(|_| silent)?;
        Some((About::Likely, Some(choice.to_string())))
    }

    /// Read the sources, within the bounds, and take in what each says of the message `id`.
    fn weigh(&self, id: &str, candidates: Vec<Candidate>, f: &mut Found, missing: &mut Vec<MessageKey>) {
        let (mut reads, mut bytes) = (0usize, 0u64);
        for c in candidates {
            let full = reads >= READS_MAX || bytes >= READ_BYTES_MAX || c.size > SOURCE_MAX;
            let raw = if full { None } else { self.store.read_body(&c.key) };
            let read = raw.as_ref().map(|raw| {
                reads = reads.saturating_add(1);
                bytes = bytes.saturating_add(u64::try_from(raw.len()).unwrap_or(u64::MAX));
                catch_unwind(AssertUnwindSafe(|| self.read(&c, raw))).unwrap_or_default()
            });
            let unread = read.is_none();
            let read = read.unwrap_or_default();
            if let Some(choice) = c.vote {
                if c.about == About::Named || read.answers.iter().any(|a| a == id) {
                    f.vote(&c.from, choice, c.at, read.unconfirmed);
                } else if unread {
                    if full { f.out.cut = true } else { missing.push(c.key) }
                }
                continue;
            }
            match read.report {
                Some(r) if r.ids.iter().any(|i| i == id) => {
                    for x in &r.recipients {
                        f.report(&x.address, x.action, c.at, read.unconfirmed);
                    }
                    f.out.more_others = f.out.more_others.saturating_add(r.more);
                }
                Some(_) => {}
                // A receipt its server knows for one, that names the message, and whose source
                // doesn't say it (or isn't here).
                None if c.about == About::Named && matches!(c.kind, MessageKind::ReadReceipt | MessageKind::NotRead) => {
                    let what = if c.kind == MessageKind::ReadReceipt { mime::Report::Displayed } else { mime::Report::Deleted };
                    f.report(&c.from, what, c.at, read.unconfirmed);
                }
                None if unread && full => f.out.cut = true,
                None if unread && c.about != About::Unknown => missing.push(c.key),
                None => {}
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
        if c.about == About::Named {
            return Read { unconfirmed, ..Default::default() };
        }
        let m = mime::summary_from_header(raw, MessageKey::default(), Default::default(), 0, 0);
        Read { unconfirmed, report: None, answers: answered_ids(&m.in_reply_to, &m.references).map(norm_id).collect() }
    }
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
