// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The store: which messages of a folder answer which one, and which may be reports, to follow a
//! message sent without reading every list each time.
//!
//! Kept as [`ThreadIds`] is: a page of the list at a time, each under the page's hash, so that mail
//! that came into a big folder has its last page read again and no other. It's only where to look:
//! whoever looks reads the messages found ([`Store::rows`]) and compares the ids themselves.

use quatrelle_model::MessageKind;
use quatrelle_model::thread::{answers, norm_id};

use super::ids::id_number;
use super::*;

/// The end of a subject kept, in characters: a report's ends with that of the message it's about.
const SUBJECT_MAX: usize = 160;

/// A folder's list by what its messages answer ([`Store::answers`]).
#[derive(Debug, Default)]
pub struct Answers {
    /// The list's stamp when it was read ([`Store::list_stamp`]); 0: not all of it was.
    stamp: u64,
    parts: Vec<Part>,
}

/// A page's.
#[derive(Debug, Default)]
struct Part {
    hash: u64,
    /// The number of the id each message answers, in order, and the message's.
    named: Box<[(u32, u32)]>,
    maybe: Box<[Maybe]>,
}

/// A message that may be about one sent, though its row doesn't name it.
#[derive(Debug)]
pub struct Maybe {
    pub uid: u32,
    /// When it came ([`Summary::received_at`]).
    pub at: i64,
    /// Its server says it's a report.
    pub report: bool,
    /// It carries a vote ([`Summary::vote`]).
    pub vote: bool,
    /// It looks like a report, and a mail system wrote it, by its address.
    pub system: bool,
    /// The end of its subject, in lower case.
    pub subject: Box<str>,
}

/// What's read of each message: nothing else of the list is made.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Row {
    key: RowKey,
    in_reply_to: String,
    references: Vec<String>,
    subject: String,
    from: RowFrom,
    date: i64,
    received: i64,
    bulk: bool,
    vote: String,
    #[serde(deserialize_with = "quatrelle_model::thread::kind::lenient")]
    kind: MessageKind,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RowKey {
    uid: u32,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RowFrom {
    email: String,
}

/// A list's head.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Head {
    messages: Vec<Row>,
    pages: Vec<u64>,
}

/// Whether mail from `email` is a mail system's own (RFC 2142's `postmaster`, and what it writes as).
fn system_address(email: &str) -> bool {
    let name = email.split('@').next().unwrap_or_default();
    name.eq_ignore_ascii_case("mailer-daemon") || name.eq_ignore_ascii_case("postmaster")
}

impl Part {
    fn of(hash: u64, rows: &[Row]) -> Part {
        let mut named = Vec::new();
        let mut maybe = Vec::new();
        for r in rows {
            let answered = answers(&r.in_reply_to, &r.references);
            if let Some(id) = answered {
                named.push((id_number(&norm_id(id)), r.key.uid));
            }
            use MessageKind as K;
            let system = r.kind == K::Unknown && r.bulk && system_address(&r.from.email);
            let report = matches!(r.kind, K::Delivered | K::NotDelivered | K::Delayed | K::ReadReceipt | K::NotRead);
            // Reports by what they are, or by what they look like; and what doesn't say what it
            // answers (Microsoft 365's listing doesn't), by its subject.
            let keep = match r.kind {
                _ if report => true,
                K::Unknown if r.bulk => system || r.subject.contains([':', '-']),
                K::Unknown | K::Plain => answered.is_none() && (!r.vote.is_empty() || r.subject.contains(':')),
                _ => false,
            };
            if keep {
                let subject = r.subject.trim();
                let from = subject.char_indices().rev().nth(SUBJECT_MAX - 1).map_or(0, |(i, _)| i);
                let at = if r.received != 0 { r.received } else { r.date };
                let vote = !r.vote.is_empty();
                maybe.push(Maybe {
                    uid: r.key.uid,
                    at,
                    report,
                    vote,
                    system,
                    subject: subject.get(from..).unwrap_or_default().to_lowercase().into(),
                });
            }
        }
        named.sort_unstable();
        Part { hash, named: named.into(), maybe: maybe.into() }
    }
}

impl Answers {
    /// What it takes in memory, about.
    pub fn bytes(&self) -> usize {
        let one = |p: &Part| {
            let subjects: usize = p.maybe.iter().map(|m| m.subject.len()).sum();
            size_of::<Part>().saturating_add(size_of_val(&*p.named)).saturating_add(size_of_val(&*p.maybe)).saturating_add(subjects)
        };
        self.parts.iter().map(one).sum()
    }

    /// The messages (by number) that may answer the message whose id is `id`.
    pub fn naming(&self, id: &str) -> Vec<u32> {
        let n = id_number(&norm_id(id));
        let mut out = Vec::new();
        for p in &self.parts {
            let from = p.named.partition_point(|(x, _)| *x < n);
            out.extend(p.named.iter().skip(from).take_while(|(x, _)| *x == n).map(|(_, uid)| *uid));
        }
        out
    }

    /// Those whose row doesn't say, and may be about any message.
    pub fn maybe(&self) -> impl Iterator<Item = &Maybe> {
        self.parts.iter().flat_map(|p| p.maybe.iter())
    }
}

impl Store {
    /// Bring `had`, what a folder's messages answer, up to date: nothing is read when its list
    /// wasn't written since, else only the pages that changed. `stop` is looked at between two of
    /// them; what was read stays. Whether it's whole.
    pub fn answers(&self, account: &str, folder: &str, had: &mut Answers, stop: impl Fn() -> bool) -> Result<bool> {
        // Taken before reading: a list written meanwhile is looked at again.
        let stamp = self.list_stamp(account, folder);
        if had.stamp == stamp {
            return Ok(true);
        }
        if stop() {
            return Ok(false);
        }
        let dir = self.folder_dir(account, folder);
        let head: Head = self.read_json(&dir.join("state.json"))?;
        if head.pages.is_empty() {
            *had = Answers { stamp, parts: vec![Part::of(0, &head.messages)] };
            return Ok(true);
        }
        let mut before: HashMap<u64, Part> = std::mem::take(&mut had.parts).into_iter().map(|p| (p.hash, p)).collect();
        had.stamp = 0;
        for (i, &hash) in head.pages.iter().enumerate() {
            if let Some(p) = before.remove(&hash) {
                had.parts.push(p);
            } else if stop() {
                // The pages read before that are still the list's stay for the next time.
                had.parts.extend(before.into_values().filter(|p| head.pages.contains(&p.hash)));
                return Ok(false);
            } else {
                let rows: Vec<Row> = self.read_json(&dir.join(format!("state-{i}.json")))?;
                had.parts.push(Part::of(hash, &rows));
            }
        }
        had.stamp = stamp;
        Ok(true)
    }

    /// The messages of a folder's list numbered in `uids`, only their pages read, one at a time
    /// (`stop` looked at between them): keys rebuilt as [`Store::load_folder`] makes them, marks
    /// left as their page has them. Not in any order.
    pub fn rows(&self, account: &str, folder: &str, mut uids: Vec<u32>, stop: impl Fn() -> bool) -> Result<Vec<Summary>> {
        uids.sort_unstable();
        uids.dedup();
        if uids.is_empty() {
            return Ok(Vec::new());
        }
        let wanted = |m: &Summary| uids.binary_search(&m.key.uid).is_ok();
        let dir = self.folder_dir(account, folder);
        let file: StateFile = self.read_json(&dir.join("state.json"))?;
        let mut out: Vec<Summary> = file.messages.into_iter().filter(wanted).collect();
        for i in 0..file.pages.len() {
            // A page holds the numbers from its first to the next one's (a head from before says none).
            let (from, to) = (file.firsts.get(i).copied(), file.firsts.get(i.saturating_add(1)).copied());
            let here = |uid: &u32| (i == 0 || from.is_none_or(|f| f <= *uid)) && to.is_none_or(|t| *uid < t);
            if !uids.iter().any(here) {
                continue;
            }
            if stop() {
                break;
            }
            let page: Vec<Summary> = self.read_json(&dir.join(format!("state-{i}.json")))?;
            out.extend(page.into_iter().filter(wanted));
        }
        for m in &mut out {
            m.key.account = account.to_string();
            m.key.folder = folder.to_string();
            m.key.validity = file.validity;
        }
        Ok(out)
    }
}
