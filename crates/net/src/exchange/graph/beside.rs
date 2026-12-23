// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Graph: a message made among the deleted ones, its files put in it one by one, then moved to its
//! folder ([`super::transfer`]), a step at a time. Mail doesn't wait behind it: a step ends after a
//! while, or as the server asks to wait (150 MB in five minutes is all a mailbox takes), and the
//! next one goes on where it was ([`Going`]). What is lost with the program is only that: the
//! message is made again from its start, and the unfinished one, told by its mark, taken away.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use quatrelle_model::job::transfer::{TRANSFER_GRAPH_BUSY, TRANSFER_GRAPH_LEFT, TRANSFER_GRAPH_PROTECTED, TRANSFER_GRAPH_STALLED};

use super::transfer::{File, Made, id_of, mark_of, refused, said, set};
use super::uploading::Upload;
use super::*;
use mime::smime;

/// The longest wait a server is given, in seconds: the longest its limits are counted over.
const WAIT_MAX: u64 = 600;
/// The first wait when it doesn't say how long, doubled each time up to the second.
const WAIT_UNSAID: u64 = 10;
const WAIT_UNSAID_MAX: u64 = 300;
/// How long after its last step a message begun is given up, as nobody comes back for it.
const STALE: Duration = Duration::from_secs(15 * 60);
/// How many times in a row it may ask to wait with nothing taken in between: two hours of it.
const WAITS: u32 = 24;
/// How many times in a row the connection fails with nothing sent in between.
const STALLS: u32 = 3;
/// How many times a file is sent when it didn't go out whole, and looked for in the message when
/// its answer doesn't come.
const FILE_TRIES: u32 = 3;

/// What an unfinished message carries: which one it is; [`WHOLE`] in its place once it's done.
const FILING: &str = "String {00020329-0000-0000-C000-000000000046} Name QuatrelleFiling";
const WHOLE: &str = "whole";

/// What handing a message over came to.
pub(crate) enum Filing {
    /// It is in its folder, with this id.
    Made(String),
    /// Not whole yet: the next step goes on with it, no sooner than [`Going::held`] says.
    Partly,
    /// The connection failed, and what was made is known: it goes on once it is back.
    Held(NetError),
}

/// Why a message goes no further now.
pub(super) enum Halted {
    /// The step's time is over.
    StepOver,
    /// The server asks to wait, for this long when it says.
    Busy(Option<String>),
    /// The connection failed with nothing in doubt.
    Cut(NetError),
    /// The message can't be gone on with.
    Failed(NetError),
}

impl From<NetError> for Halted {
    fn from(e: NetError) -> Halted {
        match e {
            NetError::Closed(why) if why == "HTTP 429" => Halted::Busy(None),
            e => Halted::Failed(e),
        }
    }
}

impl Halted {
    /// For a request that changes nothing, or that may be made again.
    pub(super) fn cut(e: NetError) -> Halted {
        match Halted::from(e) {
            Halted::Failed(e) if e.is_fatal() => Halted::Cut(e),
            h => h,
        }
    }
}

type Step<T> = std::result::Result<T, Halted>;

/// The message being made.
struct Begun {
    this: String,
    /// Its mailbox, where it is made, and its id.
    owner: Option<String>,
    beside: String,
    id: String,
    /// How many of the files put in one by one it has.
    next: usize,
    /// The next one, on its way; and how many sessions it was given.
    upload: Option<Upload>,
    sessions: u32,
    /// It has everything, and no mark.
    whole: bool,
    /// It was asked to be moved, and may be.
    moving: bool,
}

impl Begun {
    fn item(&self) -> String {
        format!("{}/messages/{}", who(self.owner.as_deref()), seg(&self.id))
    }
}

/// What goes on from one step to the next: an account has one message being made at most.
#[derive(Default)]
pub(crate) struct Going {
    begun: Option<Begun>,
    /// Since something was last taken: the waits asked for, and the failures.
    waits: u32,
    stalls: u32,
    /// The server asked for nothing before then.
    hold: Option<Instant>,
    /// How long a step lasts, and when this one ends: counted from the first message handed over in
    /// it, once it is read.
    within: Duration,
    ends: Option<Instant>,
    /// Something was taken in this step; a message was handed over in it.
    went: bool,
    touched: bool,
    stop: Arc<AtomicBool>,
}

/// A second of a server's waits; a test has no time for them.
const SECOND: Duration = if cfg!(test) { Duration::from_millis(10) } else { Duration::from_secs(1) };

/// How many times in a row a server's own wait is taken as it is: one that says « one second »
/// each time doesn't know.
const WAITS_TRUSTED: u32 = 3;

/// How long to wait, in seconds, asked for the `waits`th time in a row.
fn wait_of(hint: Option<&str>, waits: u32) -> u64 {
    let unsaid = |n: u32| WAIT_UNSAID.saturating_mul(1 << n.saturating_sub(1).min(8)).min(WAIT_UNSAID_MAX);
    let least = waits.checked_sub(WAITS_TRUSTED).filter(|n| *n > 0).map_or(1, unsaid);
    hint.and_then(|h| h.trim().parse().ok()).map_or_else(|| unsaid(waits), |said: u64| said.max(least)).min(WAIT_MAX)
}

impl Going {
    /// A step begins: it lasts `within`, or until `stop`.
    pub(crate) fn begin(&mut self, within: Duration, stop: Arc<AtomicBool>) {
        (self.within, self.went, self.touched, self.stop) = (within, false, false, stop);
    }

    /// Until when the server asked for nothing.
    pub(crate) fn held(&self) -> Option<Instant> {
        self.hold.filter(|at| *at > Instant::now())
    }

    /// Whether a message was begun that the step just done had nothing to do with: nobody asks for
    /// it any more.
    pub(crate) fn is_forsaken(&self) -> bool {
        self.begun.is_some() && !self.touched
    }

    /// Whether a message was begun, and no step came for it in a while.
    pub(crate) fn is_stale(&self) -> bool {
        self.begun.is_some() && self.ends.is_none_or(|at| at.elapsed() >= STALE)
    }

    /// Whether the step is over: not before it did something.
    pub(super) fn over(&self) -> bool {
        self.stop.load(Ordering::SeqCst) || (self.went && self.ends.is_none_or(|at| at <= Instant::now()))
    }

    /// Something was taken.
    pub(super) fn went(&mut self) {
        (self.went, self.waits, self.stalls) = (true, 0, 0);
    }

    /// Nothing more until the server's while is over; `false` when it asked too many times.
    fn wait(&mut self, hint: Option<&str>) -> bool {
        self.waits = self.waits.saturating_add(1);
        let secs = wait_of(hint, self.waits);
        log::info!("graph: the server asks to wait {secs} s before more of a transfer");
        self.hold = Instant::now().checked_add(SECOND.saturating_mul(u32::try_from(secs).unwrap_or(u32::MAX)));
        self.waits <= WAITS
    }
}

impl Client {
    /// A message handed over: made in its folder at once when it fits in a request, else beside it,
    /// for as long as the step lasts.
    pub(super) fn hand_over(&self, raw: &[u8], folder: &str, owner: Option<&str>, mut made: Made, going: &mut Going) -> Result<Filing> {
        let this = mark_of(raw, folder);
        if !std::mem::replace(&mut going.touched, true) {
            going.ends = Instant::now().checked_add(going.within);
        }
        if going.begun.as_ref().is_some_and(|b| b.this != this) {
            self.give_up(going);
        }
        let r = if made.files.is_empty() && !made.protected {
            self.make(&who(owner), folder, &mut made)
        } else {
            self.go_on(raw, folder, owner, &mut made, this, going)
        };
        let failed = match r {
            Ok(id) => {
                going.begun = None;
                going.went();
                return Ok(Filing::Made(id));
            }
            Err(Halted::StepOver) => return Ok(Filing::Partly),
            Err(Halted::Busy(hint)) if going.wait(hint.as_deref()) => return Ok(Filing::Partly),
            Err(Halted::Busy(_)) => {
                going.waits = 0;
                refused(TRANSFER_GRAPH_BUSY)
            }
            // Whether it is in its folder can't be told: looked for there first, by the next try.
            Err(Halted::Cut(e)) if going.begun.as_ref().is_some_and(|b| b.moving) => return Err(said(e)),
            Err(Halted::Cut(e)) => {
                going.stalls = going.stalls.saturating_add(1);
                if going.stalls <= STALLS {
                    return Ok(Filing::Held(e));
                }
                log::warn!("graph: a message is given up, the connection failing: {e}");
                going.stalls = 0;
                refused(TRANSFER_GRAPH_STALLED)
            }
            // The token ran out: what is made stays for the next one.
            Err(Halted::Failed(e)) if e.is_refused_sign_in() && going.begun.is_some() => return Ok(Filing::Held(e)),
            Err(Halted::Failed(e)) => said(e),
        };
        match going.begun.take() {
            // It may be in its folder: looked at before anything is deleted.
            Some(b) if b.moving => {
                going.begun = Some(b);
                self.give_up(going);
                let stalled = matches!(&failed, NetError::Refused(why) if why == TRANSFER_GRAPH_STALLED);
                Err(if stalled { refused(TRANSFER_GRAPH_LEFT) } else { failed })
            }
            Some(b) => {
                // Deleted meanwhile, by whoever empties the folder: made again.
                let gone = matches!(&failed, NetError::Gone(_)) || matches!(&failed, NetError::No(why) if why.starts_with("HTTP 404"));
                let failed = if gone { NetError::Closed("the message being made was deleted".into()) } else { failed };
                Err(self.take_away(&b, failed))
            }
            None => Err(failed),
        }
    }

    /// The message gone on with, made first when it isn't yet: its id, once it is in `folder`. Until
    /// then nothing is there, whatever happens. What another try left is looked for each time one
    /// is made: a try cut off may not have been counted.
    fn go_on(&self, raw: &[u8], folder: &str, owner: Option<&str>, made: &mut Made, this: String, going: &mut Going) -> Step<String> {
        let mut b = match going.begun.take() {
            Some(b) => b,
            None => {
                let me = who(owner);
                let beside = self.beside(&me, folder)?;
                self.take_away_begun(&me, &beside, &this)?;
                set(&mut made.fields, FILING, &this);
                let id = self.make(&me, &beside, made).map_err(|h| match h {
                    // It may be there, and not in its folder: the next try begins by taking it away.
                    Halted::Failed(NetError::Unconfirmed(why)) => Halted::Failed(NetError::Closed(why)),
                    h => h,
                })?;
                going.went();
                let owner = owner.map(str::to_string);
                Begun { this, owner, beside, id, next: 0, upload: None, sessions: 0, whole: false, moving: false }
            }
        };
        let r = self.finish(raw, folder, made, &mut b, going);
        going.begun = Some(b);
        r
    }

    fn finish(&self, raw: &[u8], folder: &str, made: &Made, b: &mut Begun, going: &mut Going) -> Step<String> {
        let item = b.item();
        while let Some(f) = made.files.get(b.next) {
            if going.over() {
                return Err(Halted::StepOver);
            }
            let there = made.with.saturating_add(b.next);
            if f.bytes.len() < super::transfer::SESSION_MIN {
                self.put_file(&item, f, there)?;
            } else {
                self.upload(&item, f, there, (&mut b.upload, &mut b.sessions), going)?;
            }
            (b.next, b.upload, b.sessions) = (b.next.saturating_add(1), None, 0);
            going.went();
        }
        if !b.whole {
            if going.over() {
                return Err(Halted::StepOver);
            }
            self.has_them_all(&item, made)?;
            self.still_protected(raw, b, made)?;
            self.unmark(&item)?;
            b.whole = true;
        }
        self.move_to(folder, b)
    }

    /// The whole message moved to its folder. It keeps its id as it moves: where it is says whether
    /// it did, when no answer does.
    fn move_to(&self, folder: &str, b: &mut Begun) -> Step<String> {
        let there = |b: &Begun| self.is_there(folder, b.owner.as_deref(), &b.id, None, true);
        if b.moving && there(b).map_err(Halted::cut)? {
            return Ok(b.id.clone());
        }
        b.moving = true;
        let to = serde_json::to_vec(&json!({"destinationId": folder})).map_err(|e| NetError::Protocol(e.to_string()))?;
        match self.ask_once("POST", &format!("{}/move", b.item()), to, true) {
            Ok(v) => Ok(id_of(&v).unwrap_or_else(|| b.id.clone())),
            Err(Halted::Failed(NetError::Unconfirmed(why) | NetError::Closed(why))) => match there(b) {
                Ok(true) => Ok(b.id.clone()),
                Ok(false) => Err(Halted::Cut(NetError::Closed(why))),
                Err(e) => Err(Halted::cut(e)),
            },
            Err(Halted::Failed(e)) => Err(Halted::cut(e)),
            // Not now: it hasn't moved.
            Err(h) => {
                b.moving = false;
                Err(h)
            }
        }
    }

    /// The message begun, which nobody asks for any more, deleted: only where it was made. In its
    /// folder it is a copy like any other, which may be all there is.
    pub(crate) fn give_up(&self, going: &mut Going) {
        let Some(b) = going.begun.take() else { return };
        match self.is_there(&b.beside, b.owner.as_deref(), &b.id, None, true) {
            Ok(true) => {
                let why = self.take_away(&b, NetError::Closed("it isn't asked for any more".into()));
                log::info!("graph: an unfinished message is given up: {why}");
            }
            Ok(false) | Err(NetError::Gone(_)) => {}
            Err(e) => log::warn!("graph: an unfinished message may be left: {e}"),
        }
    }

    /// The message has the files it was given, not one less nor one more.
    fn has_them_all(&self, item: &str, made: &Made) -> Step<()> {
        let (there, given) = (self.files_in(item).map_err(Halted::cut)?, made.with.saturating_add(made.files.len()));
        if there == given {
            return Ok(());
        }
        Err(Halted::Failed(NetError::Closed(format!("the message made has {there} files, for {given} given"))))
    }

    /// Whether the file whose answer was lost is in the message, which had `there` before: looked
    /// for a few times, as it may come in late. `false` when it isn't seen: it still may come, so it
    /// is never put in that message again, where it could be twice and stand for another one lost.
    fn came_in(&self, item: &str, there: usize) -> Result<bool> {
        for round in 1..=FILE_TRIES {
            super::transfer::pause(None, round);
            match self.files_in(item)? {
                n if n == there => {}
                n if n == there.saturating_add(1) => return Ok(true),
                n => return Err(NetError::Closed(format!("the message being made has {n} files, for {there} given"))),
            }
        }
        Ok(false)
    }

    /// [`Client::came_in`]; when it isn't seen, the message goes no further, for `why`.
    pub(super) fn must_be_in(&self, item: &str, there: usize, why: String) -> Step<()> {
        match self.came_in(item, there) {
            Ok(true) => Ok(()),
            Ok(false) => Err(Halted::Failed(NetError::Closed(why))),
            Err(e) => Err(Halted::Failed(e)),
        }
    }

    /// A file put in the message in one request; `there`: how many it has already, which tells
    /// whether one whose answer is lost is in.
    pub(super) fn put_file(&self, item: &str, f: &File, there: usize) -> Step<()> {
        let body = serde_json::to_vec(&f.json()).map_err(|e| NetError::Protocol(e.to_string()))?;
        let mut round = 0;
        loop {
            round += 1;
            let e = match self.ask_once("POST", &format!("{item}/attachments"), body.clone(), true) {
                Ok(_) => return Ok(()),
                Err(Halted::Failed(NetError::Unconfirmed(why))) => return self.must_be_in(item, there, why),
                // A server's error doesn't say whether it took it.
                Err(Halted::Failed(NetError::Closed(why))) if why.starts_with("HTTP 5") => return self.must_be_in(item, there, why),
                // It didn't go out whole.
                Err(Halted::Failed(e @ (NetError::Closed(_) | NetError::Io(_)))) => e,
                Err(h) => return Err(h),
            };
            if round >= FILE_TRIES {
                return Err(Halted::Cut(e));
            }
            super::transfer::pause(None, round);
        }
    }

    /// How many files the message has.
    pub(super) fn files_in(&self, item: &str) -> Result<usize> {
        Ok(self.all(&format!("{item}/attachments?$select=id&$top=100"), super::transfer::FILES_MAX.saturating_add(1))?.len())
    }

    /// One signed or encrypted is read back: as it was sent, to the byte, or refused.
    fn still_protected(&self, raw: &[u8], b: &Begun, made: &Made) -> Step<()> {
        if !made.protected {
            return Ok(());
        }
        let copy = self.download(&b.id, b.owner.as_deref()).map_err(Halted::cut)?;
        let same = crate::worker::fenced(|| smime::same_protection(raw, &copy)) == Some(true);
        if same { Ok(()) } else { Err(Halted::Failed(refused(TRANSFER_GRAPH_PROTECTED))) }
    }

    /// The message is whole: from here on it is as any other, and never looked for to be deleted.
    /// Before it is in its folder, where the user may do as they like with it.
    fn unmark(&self, item: &str) -> Step<()> {
        let done = json!({"singleValueExtendedProperties": [{"id": FILING, "value": WHOLE}]});
        let done = serde_json::to_vec(&done).map_err(|e| NetError::Protocol(e.to_string()))?;
        match self.ask_once("PATCH", item, done, true) {
            // Whether it is or not, it can be asked again.
            Err(Halted::Failed(NetError::Unconfirmed(why))) => Err(Halted::Cut(NetError::Closed(why))),
            Err(Halted::Failed(e)) => Err(Halted::cut(e)),
            r => r.map(drop),
        }
    }

    /// The folder a message for `folder` is made in: the deleted messages', which nobody looks for
    /// new mail in.
    fn beside(&self, me: &str, folder: &str) -> Result<String> {
        let deleted = self.get(&format!("{me}/mailFolders/deleteditems?$select=id"))?;
        Ok(id_of(&deleted).filter(|id| id != folder).unwrap_or_else(|| "drafts".into()))
    }

    /// Whether nothing unfinished is left of the message `raw` for `folder`, once what was begun is
    /// deleted: it's given up, and nothing else will look for it.
    pub(crate) fn tidied(&self, raw: &[u8], folder: &str, owner: Option<&str>) -> bool {
        let me = who(owner);
        let looked = self.beside(&me, folder).and_then(|beside| self.take_away_begun(&me, &beside, &mark_of(raw, folder)));
        looked.unwrap_or_else(|e| {
            log::info!("graph: an unfinished message may be left: {e}");
            false
        })
    }

    /// The unfinished message deleted, for `why`: what the transfer is told. One that can't be
    /// now is as an answer that didn't come, so that it's tried again, which begins by that; one
    /// the server won't delete is said, and nothing more is made: there would be one at each try.
    fn take_away(&self, b: &Begun, why: NetError) -> NetError {
        if let Some(u) = &b.upload {
            u.cancel();
        }
        match self.delete_item(&b.item()) {
            Ok(_) | Err(NetError::Gone(_)) => why,
            Err(_) if why.is_fatal() || why.is_refused_sign_in() => why,
            Err(e) if e.is_fatal() => NetError::Closed(format!("an unfinished message couldn't be deleted ({e})")),
            Err(e) => {
                log::warn!("graph: an unfinished message can't be deleted ({e}), after: {why}");
                refused(TRANSFER_GRAPH_LEFT)
            }
        }
    }

    /// The unfinished messages an earlier try left in `beside`, marked `this`, deleted; whether they
    /// could be looked for.
    fn take_away_begun(&self, me: &str, beside: &str, this: &str) -> Result<bool> {
        let filter = http::pct(&format!("singleValueExtendedProperties/Any(ep: ep/id eq '{FILING}' and ep/value eq '{this}')"));
        let expand = http::pct(&format!("id eq '{FILING}'"));
        let path = format!(
            "{me}/mailFolders/{}/messages?$filter={filter}&$expand=singleValueExtendedProperties($filter={expand})&$select=id&$top=10",
            seg(beside)
        );
        let found = match self.get(&path) {
            Ok(v) => v,
            // Not asked so: one left there is only among the deleted messages.
            Err(NetError::No(why)) => {
                log::info!("graph: unfinished messages can't be looked for: {why}");
                return Ok(false);
            }
            Err(e) => return Err(e),
        };
        for m in found.get("value").and_then(Value::as_array).into_iter().flatten().take(10) {
            // Told by what it carries, not by the server having found it.
            let props = m.get("singleValueExtendedProperties").and_then(Value::as_array);
            let ours = props.into_iter().flatten().any(|p| {
                let has = |k: &str, v: &str| p.get(k).and_then(Value::as_str).is_some_and(|s| s.eq_ignore_ascii_case(v));
                has("id", FILING) && has("value", this)
            });
            if let Some(id) = id_of(m).filter(|_| ours) {
                match self.delete_item(&format!("{me}/messages/{}", seg(&id))) {
                    Ok(_) | Err(NetError::Gone(_)) => {}
                    Err(e) if e.is_fatal() || e.is_refused_sign_in() => return Err(e),
                    Err(e) => {
                        log::warn!("graph: an unfinished message can't be deleted: {e}");
                        return Err(refused(TRANSFER_GRAPH_LEFT));
                    }
                }
            }
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_servers_wait_is_the_one_it_asks_for_within_reason() {
        assert_eq!([Some("120"), Some(" 300 "), Some("0"), Some("86400")].map(|h| wait_of(h, 1)), [120, 300, 1, 600]);
        assert_eq!([1, 2, 5, 6, 24, u32::MAX].map(|n| wait_of(None, n)), [10, 20, 160, 300, 300, 300]);
        assert_eq!([1, 3, 4, 5, 9].map(|n| wait_of(Some("1"), n)), [1, 1, 10, 20, 300]);
        assert_eq!([4, 24].map(|n| wait_of(Some("400"), n)), [400, 400]);
        assert_eq!(wait_of(Some("Wed, 14 Oct 2026 09:30:00 GMT"), 1), 10);
    }
}
