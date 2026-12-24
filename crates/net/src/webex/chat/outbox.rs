// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is written here and goes to Webex: kept until it went, or didn't, in the order it was written in
//! each space. A message is never sent twice without a word, nor lost without one.
//!
//! * What is taken is kept ([`super::store::outbox`]) before anything is asked. What can't be is told as
//!   not sent, and held in memory until its writer sends it again or lets it go.
//! * Each space has its own order: what waits there waits for what was written before it, not for another
//!   space's; what is "Not sent" holds nothing back, and goes again only when its writer says so.
//! * Webex has nothing to tell a message sent twice. So one is written down as going, with what the copy
//!   had of its writer's then, before it is posted; and one whose answer was lost, or that was going when
//!   Quatrelle ended, is looked for before anything else is done of it ([`checking`]).
//! * The copy may come from a backup, or from another computer: what waited in it may have gone since. So
//!   what is read back is looked for too before it goes, and what is a day old doesn't go by itself.
//! * Nothing holds the rest for ever: what has its turn again and again without going any further is told as
//!   not sent ([`stalled`]).
//! * A change or a deletion does no harm twice: it is asked again ([`changes`]).
//! * The first message of a new conversation has no space to be looked for in: [`direct`].
//! * All of it is one person's, and goes with nobody else's sign-in: the copy it is kept in is theirs, each
//!   record says whose it is, and [`super::api::Api`] asks for them alone.

use std::collections::{HashMap, HashSet};
use std::fs::Metadata;
use std::time::Duration;

use quatrelle_mime::rich::webex::webex_write;
use quatrelle_model::pim::teams::{ChatMessage, OUTBOX_CHAT_MAX, OUTBOX_MAX, OutKind, OutPart, OutState, Outgoing, Part, Sender, Unsent};
use quatrelle_model::pim::webex::{DirectTo, Event, Job, NewText, WEBEX_FILE_MAX, webex_id_ok};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::api::ApiError;
use super::api::writing::To;
use super::store::outbox::{LAST_TIME, local_ok, name_of, text_ok};
use super::store::{hashed, short};
use super::worker::{Turn, Worker};
use super::{files, read, sync};
use crate::teams::files::modified_of;

mod changes;
mod checking;
mod direct;
mod stalled;

/// How many times something is sent, or a change asked for, before its writer is told it wasn't.
const TRIES: u32 = 3;
/// The statuses that say a message wasn't taken, besides those [`ApiError`] names (401, 403, 404, 413 and
/// 429). Any other may come once it was: a step on the way, a redirect, a relay that gave up after it had
/// passed it on, a server's trouble.
const NOT_TAKEN: [u16; 2] = [400, 415];
/// The most messages remembered as not being the one looked for: more than a look reads.
pub(super) const KNOWN: usize = 200;
/// How long what waits goes by itself when Quatrelle starts again, in milliseconds: older, it asks first.
const FRESH_MS: i64 = 24 * 3_600 * 1_000;
/// The most of what wasn't taken that is told, the last ones.
const TURNED_AWAY: usize = 100;

/// What `outbox` keeps between turns.
#[derive(Default)]
pub(super) struct Outbox {
    /// What is going out, in order, as the copy has it.
    records: Vec<OutRecord>,
    next: u64,
    loaded: bool,
    /// What wasn't taken: it has no place.
    turned_away: Vec<OutRecord>,
    /// The messages read back from the disk and not sent since: they are looked for first.
    read_back: HashSet<u64>,
    /// What holds one back, by its place.
    holds: HashMap<u64, Hold>,
    /// The one going up with its file.
    uploading: Option<u64>,
    /// The new conversations the window waits for ([`Event::Started`]).
    awaited: HashSet<u64>,
    /// Where a new conversation whose answer was lost is looked for.
    seeking: HashMap<u64, direct::Seek>,
    /// How many turns each had, Webex answering, since something of it last changed.
    turns: HashMap<u64, u32>,
}

/// Why one that could go doesn't yet.
#[derive(Default)]
struct Hold {
    until: Duration,
    /// Everything else has its turn first: one that fails without end holds nothing else.
    after_others: bool,
    /// How many looks for it failed in a row.
    fails: u32,
    /// What its file, cut off on its way, waited last.
    waited: Duration,
}

/// A file that goes with a message, as it was when it was added.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct OutFile {
    pub(super) path: String,
    pub(super) name: String,
    pub(super) size: u64,
    /// When it was last changed, in milliseconds since 1970: changed since, it isn't sent.
    pub(super) modified: i64,
    /// It was pasted as a picture.
    pub(super) picture: bool,
}

/// Something going out.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct OutRecord {
    /// Its place in the outbox.
    pub(super) seq: u64,
    /// Whose it is, by their id: it never goes for anyone else.
    pub(super) by: String,
    /// The space it goes to; empty for the first message of a conversation not made yet.
    pub(super) chat: String,
    /// Who that conversation is with.
    pub(super) to: Option<DirectTo>,
    /// The engine's id for it.
    pub(super) local: String,
    pub(super) text: NewText,
    pub(super) reply_to: Option<String>,
    pub(super) file: Option<OutFile>,
    pub(super) what: OutKind,
    /// When it was written, in milliseconds since 1970.
    pub(super) made: i64,
    /// How many times it was sent and may have gone, or a change failed.
    pub(super) tries: u32,
    pub(super) state: OutState,
    /// When it was first sent, and last, by Webex's time in milliseconds (0: it never was).
    pub(super) since: i64,
    pub(super) posted: i64,
    /// Its writer's other messages the copy had then, and those sent since: none of them is this one.
    pub(super) known: Vec<String>,
    /// Its writer said to send it again: once looked for, it goes.
    pub(super) again: bool,
}

impl OutRecord {
    /// It was sent, and nothing says yet whether it went.
    fn may_be_there(&self) -> bool {
        matches!(self.state, OutState::Sending | OutState::Uploading)
    }

    fn going(&self) -> bool {
        !matches!(self.state, OutState::NotSent { .. })
    }

    /// It wasn't taken this time: as if it hadn't been sent.
    fn unsent_once(&mut self) {
        self.tries = self.tries.saturating_sub(1);
        if self.tries == 0 {
            (self.since, self.posted) = (0, 0);
            self.known.clear();
        }
    }

    fn outgoing(&self) -> Outgoing {
        let part = |f: &OutFile| OutPart { name: f.name.clone(), size: f.size, picture: f.picture, sent: 0 };
        Outgoing {
            seq: self.seq,
            local: self.local.clone(),
            chat: self.chat.clone(),
            body: self.text.body.clone(),
            mentions: self.text.mentions.clone(),
            what: self.what.clone(),
            parts: self.file.iter().map(part).collect(),
            state: self.state.clone(),
            thread: self.reply_to.clone(),
            title: None,
            page: None,
            refused: Vec::new(),
        }
    }
}

// ---- what is asked ----

/// The worker starts, or starts again: what waits is told, and what was going as it ended is looked for.
pub(super) fn begin(w: &mut Worker) {
    let loading = !std::mem::replace(&mut w.outbox.loaded, true);
    if loading {
        (w.outbox.records, w.outbox.next) = w.copy.outbox(&w.me.id);
    }
    w.outbox.holds.clear();
    // Though there is nothing: what the copy has still to send is counted from here. As it was left at
    // first, so that what becomes of it is news.
    told(w);
    if loading {
        read_back(w);
    }
}

/// What the copy had going: what goes by itself still, once looked for, and what its writer is asked about.
fn read_back(w: &mut Worker) {
    let all = w.outbox.records.clone();
    for r in all {
        // It never went, as this copy says: it waits, or its writer had said to send it again.
        let never = r.state == OutState::Waiting || r.tries == 0;
        let (send, old) = (r.what == OutKind::Send, !fresh(w, &r));
        if send {
            w.outbox.read_back.insert(r.seq);
            // One that never went is none of those the copy has.
            let known = if r.since == 0 { theirs(w, &r) } else { r.known.clone() };
            if let Some(r) = w.outbox.records.iter_mut().find(|o| o.seq == r.seq) {
                (r.known, r.again) = (known, r.again && !old && r.file.is_none());
            }
        }
        if !r.going() {
            continue;
        }
        if never && r.file.is_some() {
            // A file is sent because its writer chose it; read back from the disk, a path says nothing of
            // who wrote it there. They say it again.
            not_sent(w, r.seq, Unsent::Interrupted, None);
        } else if old && (!send || r.tries == 0) {
            not_sent(w, r.seq, Unsent::Old { made: r.made }, None);
        }
    }
}

/// Whether `r` was written less than a day ago, and not at a time that hasn't come.
fn fresh(w: &Worker, r: &OutRecord) -> bool {
    let age = w.unix().saturating_mul(1_000).saturating_sub(r.made);
    (-checking::MARGIN..FRESH_MS).contains(&age)
}

/// When `r` was first sent, by Webex's time; one that never was, as the copy says: when it was written, as
/// it may have gone from another copy since.
fn first_sent(w: &Worker, r: &OutRecord) -> i64 {
    if r.since > 0 { r.since } else { w.webex_ms(r.made) }
}

/// A send, a change, a deletion, a new conversation; one sent again, or taken out.
pub(super) fn job(w: &mut Worker, job: Job) {
    match job {
        Job::Send { chat, local, text, reply_to, file } => {
            take(w, OutRecord { chat, local, text, reply_to, file: file.map(file_of), ..OutRecord::default() });
        }
        Job::Edit { chat, local, message, created, text } => {
            take(w, OutRecord { chat, local, text, what: OutKind::Edit { message, created }, ..OutRecord::default() });
        }
        Job::Delete { chat, local, message, created } => {
            take(w, OutRecord { chat, local, what: OutKind::Delete { message, created }, ..OutRecord::default() });
        }
        Job::StartDirect { local, to, text } => direct::start(w, local, to, text),
        Job::Retry { local } => retry(w, &local),
        Job::Discard { local } => discard(w, &local),
        _ => {}
    }
}

/// What `job` writes, told as not kept: no worker took it, and nothing of it goes.
pub(super) fn unkept(job: &Job) -> Event {
    let r = match job.clone() {
        Job::Send { chat, local, text, reply_to, file } => OutRecord { chat, local, text, reply_to, file: file.map(file_of), ..OutRecord::default() },
        Job::Edit { chat, local, message, created, text } => {
            OutRecord { chat, local, text, what: OutKind::Edit { message, created }, ..OutRecord::default() }
        }
        Job::Delete { chat, local, message, created } => {
            OutRecord { chat, local, what: OutKind::Delete { message, created }, ..OutRecord::default() }
        }
        _ => OutRecord::default(),
    };
    let state = OutState::NotSent { reason: Unsent::NotKept, code: None };
    Event::Outbox { outgoing: vec![OutRecord { state, ..r }.outgoing()], firsts: Vec::new() }
}

/// The file a message goes with, as it was chosen: nothing of it was looked at yet.
fn file_of(part: Part) -> OutFile {
    match part {
        Part::File { path } => OutFile { name: name_of(&path), path, ..OutFile::default() },
        Part::Picture { path } => OutFile { name: name_of(&path), path, picture: true, ..OutFile::default() },
    }
}

/// `r` kept, to go in its turn; or told as not sent, and why.
fn take(w: &mut Worker, r: OutRecord) {
    if !local_ok(&r.local) {
        return log::warn!("webex: something to send without a usable id is let go");
    }
    if w.outbox.records.iter().any(|o| o.local == r.local) {
        return;
    }
    // Handed over again: the one told as not taken is this one.
    w.outbox.turned_away.retain(|o| o.local != r.local);
    let mut r = OutRecord { by: w.me.id.clone(), made: w.unix().max(0).saturating_mul(1_000), ..r };
    match refused(w, &mut r) {
        Some(why) => turn_away(w, r, why),
        None => {
            let message = r.what.message().map(str::to_string);
            match keep(w, r) {
                Err(r) => turn_away(w, *r, Unsent::NotKept),
                Ok(seq) => {
                    if let Some(message) = message {
                        changes::replaced(w, &message, seq);
                    }
                    told(w);
                }
            }
        }
    }
}

/// Why `r` can't be taken; its file is looked at on the way.
fn refused(w: &Worker, r: &mut OutRecord) -> Option<Unsent> {
    let blank = r.text.body.plain().trim().is_empty();
    let message = r.what.message();
    if (r.to.is_none() && !webex_id_ok(&r.chat)) || message.is_some_and(|id| !webex_id_ok(id)) || !r.reply_to.as_deref().is_none_or(webex_id_ok) {
        return Some(Unsent::Refused);
    }
    if blank && r.file.is_none() && !matches!(r.what, OutKind::Delete { .. }) {
        return Some(Unsent::Refused);
    }
    if !text_ok(&r.text) {
        return Some(Unsent::TooLong);
    }
    let all = &w.outbox.records;
    if all.len() >= OUTBOX_MAX || all.iter().filter(|o| o.chat == r.chat).count() >= OUTBOX_CHAT_MAX {
        return Some(Unsent::TooMany);
    }
    if let Some(file) = &mut r.file {
        match seen(file) {
            Ok(now) => *file = now,
            Err(why) => return Some(why),
        }
    }
    None
}

/// The file as it is now.
fn seen(file: &OutFile) -> Result<OutFile, Unsent> {
    let about = std::fs::metadata(&file.path).ok().filter(|m| m.is_file()).ok_or(Unsent::FileGone)?;
    if about.len() > WEBEX_FILE_MAX {
        return Err(Unsent::FileTooBig);
    }
    Ok(OutFile { size: about.len(), modified: changed_at(&about), ..file.clone() })
}

/// When a file was last changed, as its record keeps it: asked the same way where it is added and where
/// it is read to be sent.
pub(super) fn changed_at(about: &Metadata) -> i64 {
    modified_of(about).clamp(0, LAST_TIME)
}

/// `r` given a place, and kept; given back when it can't be.
fn keep(w: &mut Worker, mut r: OutRecord) -> Result<u64, Box<OutRecord>> {
    r.seq = w.outbox.next.max(1);
    while w.outbox.records.iter().any(|o| o.seq == r.seq) {
        r.seq = r.seq.saturating_add(1);
    }
    if let Err(e) = w.copy.put_out(&r) {
        log::error!("webex: something to send couldn't be kept: {}", short(&e));
        r.seq = 0;
        return Err(Box::new(r));
    }
    let seq = r.seq;
    w.wrote(true);
    w.outbox.next = seq.saturating_add(1);
    w.outbox.records.push(r);
    Ok(seq)
}

fn turn_away(w: &mut Worker, mut r: OutRecord, reason: Unsent) {
    log::warn!("webex: something to send to {} wasn't taken: {reason:?}", hashed(&r.chat));
    (r.seq, r.state) = (0, OutState::NotSent { reason, code: None });
    let away = &mut w.outbox.turned_away;
    away.retain(|o| o.local != r.local);
    away.push(r);
    let over = away.len().saturating_sub(TURNED_AWAY);
    away.drain(..over);
    told(w);
}

/// Sent again, as its writer says: what may be there already is looked for first.
fn retry(w: &mut Worker, local: &str) {
    if let Some(i) = w.outbox.turned_away.iter().position(|r| r.local == local) {
        let r = w.outbox.turned_away.remove(i);
        return take(w, OutRecord { state: OutState::Waiting, ..r });
    }
    let Some(r) = w.outbox.records.iter().find(|r| r.local == local && !r.going()).cloned() else { return };
    let seq = r.seq;
    if let Some(Err(why)) = r.file.as_ref().map(seen) {
        return not_sent(w, seq, why, None);
    }
    w.outbox.holds.remove(&seq);
    w.outbox.seeking.remove(&seq);
    let read_back = w.outbox.read_back.contains(&seq);
    change(w, seq, |r| {
        if let Some(Ok(now)) = r.file.as_ref().map(seen) {
            r.file = Some(now);
        }
        let look = r.what == OutKind::Send && (r.tries > 0 || read_back);
        (r.state, r.again) = if look { (OutState::Sending, true) } else { (OutState::Waiting, false) };
        if !look {
            r.tries = 0;
        }
    });
    told(w);
}

/// Let go by its writer: what wasn't sent, or waits still. What may have gone stays until that is known.
fn discard(w: &mut Worker, local: &str) {
    w.outbox.turned_away.retain(|r| r.local != local);
    let seq = w.outbox.records.iter().find(|r| r.local == local && !r.may_be_there()).map(|r| r.seq);
    if let Some(seq) = seq {
        remove(w, seq);
    }
    told(w);
}

// ---- what is kept of it ----

fn at(w: &Worker, seq: u64) -> Option<&OutRecord> {
    w.outbox.records.iter().find(|r| r.seq == seq)
}

/// The one at `seq` changed, and kept so; `false`: it couldn't be kept (it is changed in memory).
fn change(w: &mut Worker, seq: u64, how: impl FnOnce(&mut OutRecord)) -> bool {
    let Some(r) = w.outbox.records.iter_mut().find(|r| r.seq == seq) else { return false };
    how(r);
    match w.copy.put_out(r) {
        Ok(()) => {
            w.wrote(true);
            true
        }
        Err(e) => {
            log::error!("webex: what is going out couldn't be written: {}", short(&e));
            false
        }
    }
}

fn remove(w: &mut Worker, seq: u64) {
    let o = &mut w.outbox;
    o.records.retain(|r| r.seq != seq);
    o.holds.remove(&seq);
    o.seeking.remove(&seq);
    o.awaited.remove(&seq);
    o.read_back.remove(&seq);
    o.turns.remove(&seq);
    match w.copy.remove_out(seq) {
        Ok(()) => w.wrote(true),
        Err(e) => log::error!("webex: what went couldn't be taken out of the copy: {}", short(&e)),
    }
}

/// Everything going out, told.
fn told(w: &Worker) {
    let all = || w.outbox.records.iter().chain(&w.outbox.turned_away);
    let firsts = all().filter_map(|r| Some(direct::first(w, &r.local, r.to.as_ref()?))).collect();
    w.emit(Event::Outbox { outgoing: all().map(OutRecord::outgoing).collect(), firsts });
}

fn hold(w: &mut Worker, seq: u64, wait: Duration) {
    let until = w.now().saturating_add(wait);
    w.outbox.holds.entry(seq).or_default().until = until;
}

/// The one at `seq`, whose file would go whole again, waits twice as long as the last time: what else
/// Webex answers meanwhile says nothing of so long a request.
fn longer(w: &mut Worker, seq: u64) {
    let t = w.d.timing;
    let last = w.outbox.holds.get(&seq).map_or(Duration::ZERO, |h| h.waited);
    let wait = if last.is_zero() { t.back_off } else { last.saturating_mul(2).min(t.back_off_max) };
    hold(w, seq, wait);
    w.outbox.holds.entry(seq).or_default().waited = wait;
}

/// Everything else has its turn before the one at `seq` is tried again.
fn after_others(w: &mut Worker, seq: u64) {
    w.outbox.holds.entry(seq).or_default().after_others = true;
}

/// It won't go unless its writer says so: why, and Webex's status when it gave one.
pub(super) fn not_sent(w: &mut Worker, seq: u64, reason: Unsent, status: Option<u16>) {
    let Some(r) = at(w, seq) else { return };
    log::warn!("webex: something to send to {} wasn't: {reason:?}", hashed(&r.chat));
    w.outbox.holds.remove(&seq);
    w.outbox.seeking.remove(&seq);
    w.outbox.uploading.take_if(|up| *up == seq);
    change(w, seq, |r| {
        r.again = false;
        r.state = OutState::NotSent { reason, code: status.map(|s| format!("HTTP {s}")) };
    });
    told(w);
}

// ---- what goes ----

/// The first of what waits, in a space where nothing goes.
pub(super) fn turn(w: &mut Worker) -> Turn {
    let now = w.now();
    let mut lanes: HashSet<&str> = HashSet::new();
    let going = w.outbox.records.iter().filter(|r| r.going());
    let heads: Vec<u64> = going.filter_map(|r| (r.chat.is_empty() || lanes.insert(&r.chat)).then_some(r.seq)).collect();
    let mut wait: Option<Duration> = None;
    let mut soonest = |due: Duration| wait = Some(wait.map_or(due, |w| w.min(due)));
    for seq in heads {
        if w.outbox.uploading == Some(seq) {
            continue;
        }
        if let Some(h) = w.outbox.holds.get_mut(&seq) {
            if h.until > now {
                soonest(h.until.saturating_sub(now));
                continue;
            }
            if std::mem::take(&mut h.after_others) {
                soonest(Duration::ZERO);
                continue;
            }
        }
        match stalled::step(w, seq) {
            Turn::Worked => return Turn::Worked,
            Turn::Idle(Some(due)) => soonest(due),
            Turn::Idle(None) => {}
        }
    }
    Turn::Idle(wait)
}

/// One thing done of the one at `seq`: a request at most, but for a look, which reads two pages.
fn step(w: &mut Worker, seq: u64) -> Turn {
    let Some(r) = at(w, seq).cloned() else { return Turn::Idle(None) };
    let looked_for = r.may_be_there() || w.outbox.read_back.contains(&seq);
    match &r.what {
        OutKind::Send if looked_for && r.to.is_some() => direct::look(w, &r),
        OutKind::Send if looked_for => checking::look(w, &r),
        OutKind::Send => post(w, r),
        _ => changes::make(w, &r),
    }
}

/// `r` sent.
fn post(w: &mut Worker, r: OutRecord) -> Turn {
    let seq = r.seq;
    if let Some(file) = &r.file {
        if w.outbox.uploading.is_some() {
            return Turn::Idle(None);
        }
        let now = seen(file);
        if now.as_ref() != Ok(file) {
            not_sent(w, seq, now.err().unwrap_or(Unsent::FileGone), None);
            return Turn::Worked;
        }
    }
    let Ok(out) = webex_write(&r.text.body, &r.text.mentions) else {
        not_sent(w, seq, Unsent::TooLong, None);
        return Turn::Worked;
    };
    if !goes(w, seq) {
        // Not written down as going, it could go twice: it waits, and that is said if it lasts.
        w.wrote(false);
        let wait = w.d.timing.back_off;
        hold(w, seq, wait);
        return Turn::Idle(Some(wait));
    }
    let Some(going) = at(w, seq).cloned().filter(|_| r.file.is_some()) else {
        let to = match (&r.to, r.chat.as_str()) {
            (Some(DirectTo::Person(id)), _) => To::Person(id),
            (Some(DirectTo::Address(address)), _) => To::Address(address),
            (None, chat) => To::Space(chat),
        };
        let result = w.tell(|api| api.post(to, &out, r.reply_to.as_deref()));
        answered(w, seq, result);
        return Turn::Worked;
    };
    if files::upload(w, &going) {
        w.outbox.uploading = Some(seq);
        told(w);
        return Turn::Worked;
    }
    // Nothing went.
    change(w, seq, |now| *now = r);
    let wait = w.d.timing.back_off;
    hold(w, seq, wait);
    Turn::Idle(Some(wait))
}

/// The one at `seq` is written down as going, before it does: when, and what its writer's messages were
/// then. `false`: it couldn't be, and is as it was.
fn goes(w: &mut Worker, seq: u64) -> bool {
    let Some(before) = at(w, seq).cloned() else { return false };
    let now = w.server_ms().max(1);
    let known = if before.since == 0 { theirs(w, &before) } else { before.known.clone() };
    let state = if before.file.is_some() { OutState::Uploading } else { OutState::Sending };
    let kept = change(w, seq, |r| {
        (r.tries, r.posted, r.known, r.state) = (r.tries.saturating_add(1), now, known, state);
        if r.since == 0 {
            r.since = now;
        }
    });
    if !kept {
        if let Some(r) = w.outbox.records.iter_mut().find(|r| r.seq == seq) {
            *r = before;
        }
        return false;
    }
    told(w);
    true
}

/// The last messages of the user's the copy has where `r` goes.
fn theirs(w: &Worker, r: &OutRecord) -> Vec<String> {
    let with = r.to.as_ref().and_then(|to| direct::known_with(w, to));
    let Some(space) = w.sync.spaces.get(with.as_deref().unwrap_or(&r.chat)) else { return Vec::new() };
    let mine = |m: &ChatMessage| matches!(&m.sender, Sender::User { id, .. } if *id == w.me.id);
    w.copy.last_pages(space, KNOWN / 2).into_iter().filter(mine).map(|m| m.id).collect()
}

/// What Webex answered to the one at `seq`, or why it didn't.
fn answered(w: &mut Worker, seq: u64, result: Result<Value, ApiError>) {
    let Some(r) = at(w, seq).filter(|r| r.may_be_there()).cloned() else { return };
    let e = match result {
        Ok(v) => match message_in(w, &r, &v) {
            Some(m) if r.to.is_some() => return direct::went(w, &r, m),
            Some(m) => return sent(w, &r, m),
            // It says it did it, and not what.
            None => return lost(w, seq),
        },
        Err(e) => e,
    };
    let (reason, status) = match &e {
        ApiError::Unconfirmed | ApiError::Damaged => return lost(w, seq),
        ApiError::Refused(status) if !NOT_TAKEN.contains(status) => return lost(w, seq),
        // Not taken.
        ApiError::Busy { .. } | ApiError::Network | ApiError::SignIn => {
            change(w, seq, |r| {
                r.unsent_once();
                r.state = OutState::Waiting;
            });
            after_others(w, seq);
            if r.file.is_some() && e == ApiError::Network {
                longer(w, seq);
            }
            told(w);
            return direct::put_off(w, seq, &e);
        }
        ApiError::TooLong => (Unsent::TooLong, Some(413)),
        ApiError::FileGone => (Unsent::FileGone, None),
        ApiError::Gone if r.to.is_none() => (Unsent::Left, Some(404)),
        ApiError::Gone => (Unsent::Refused, Some(404)),
        ApiError::Forbidden => (Unsent::Refused, Some(403)),
        ApiError::Refused(status) => (Unsent::Refused, Some(*status)),
    };
    if let Some(r) = w.outbox.records.iter_mut().find(|r| r.seq == seq) {
        r.unsent_once();
    }
    not_sent(w, seq, reason, status);
    direct::failed(w, seq, quatrelle_model::pim::teams::NotCreated::Refused);
}

/// The one at `seq` may have gone: it is looked for in a moment.
fn lost(w: &mut Worker, seq: u64) {
    if at(w, seq).is_some_and(|r| r.state != OutState::Sending) {
        change(w, seq, |r| r.state = OutState::Sending);
        told(w);
    }
    let wait = w.d.timing.check;
    hold(w, seq, wait);
}

/// The message `v` says `r` is now; none when it doesn't say which, or says one of another space.
fn message_in(w: &Worker, r: &OutRecord, v: &Value) -> Option<ChatMessage> {
    let chat = if r.to.is_some() { read::message_of(v)?.chat } else { r.chat.clone() };
    let (mut page, _) = read::page_of(std::slice::from_ref(v), &chat, w.server_ms());
    let mut m = page.pop().filter(|_| webex_id_ok(&chat))?;
    if m.sender == Sender::Nobody {
        m.sender = Sender::User { id: w.me.id.clone(), name: w.me.address.clone(), identity_type: None, tenant_id: None };
    }
    Some(m)
}

/// `out` is Webex's message `m` now: out of the outbox, into the copy and on screen.
pub(super) fn sent(w: &mut Worker, out: &OutRecord, m: ChatMessage) {
    log::info!("webex: a message to {} went", hashed(&m.chat));
    let (chat, id) = (m.chat.clone(), m.id.clone());
    // In the copy first: ended between the two, it is looked for, and found.
    sync::mine(w, &chat, m);
    // None of the others that may have gone there is this one.
    let o = &w.outbox;
    let sought = |r: &&OutRecord| r.seq != out.seq && r.chat == chat && (r.since > 0 || o.read_back.contains(&r.seq));
    let others: Vec<u64> = o.records.iter().filter(sought).map(|r| r.seq).collect();
    for seq in others {
        change(w, seq, |r| {
            r.known.push(id.clone());
            let over = r.known.len().saturating_sub(KNOWN);
            r.known.drain(..over);
        });
    }
    remove(w, out.seq);
    told(w);
}

/// The one at `seq` as it is while its file goes up, without a thread.
#[cfg(test)]
pub(super) fn going_up(w: &mut Worker, seq: u64) {
    assert!(goes(w, seq));
    w.outbox.uploading = Some(seq);
}

/// The message numbered `seq`, which went up with its file ([`super::files::upload`]), came to this:
/// Webex's answer, or why there is none. What that says of the connection ([`Worker::trouble`]) is for the
/// caller to draw; a file that can't be sent as it was added is told by [`not_sent`].
pub(super) fn uploaded(w: &mut Worker, seq: u64, result: Result<Value, ApiError>) {
    w.outbox.uploading.take_if(|up| *up == seq);
    answered(w, seq, result);
}
