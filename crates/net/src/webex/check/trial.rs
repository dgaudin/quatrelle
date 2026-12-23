// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The check's own messages, in the one space the person gave: one posted, changed and answered,
//! then the reply and the message deleted. After each, whether reading shows it and whether the
//! space's `lastActivity` moved, and how soon.
//!
//! Whatever happens in between, what was posted is taken back; what may be left is said. No
//! mention, no file, no other space.

use std::collections::HashSet;

use serde_json::{Value, json};

use super::super::client::{Answer, Pages};
use super::*;

/// The messages posted.
const FIRST: &str = "Quatrelle check, please ignore (1/2)";
const CHANGED: &str = "Quatrelle check, please ignore (1/2, edited)";
const SECOND: &str = "Quatrelle check, please ignore (2/2)";
/// How long reading waits for a change, one time after another, in seconds.
const WAITS: [u64; 3] = [1, 2, 5];
/// The requests kept for the changes still to make and for taking back what was posted.
const KEPT: u32 = 10;
/// The messages read to see a change.
const PAGE: usize = 50;
/// The tries to take a message back.
const TRIES: usize = 2;
/// The wait before taking back after a 429 that says none.
const UNSAID_WAIT: u64 = 30;

/// What was done in the space so far.
struct Trial<'a> {
    space: &'a str,
    /// The messages there before.
    before: HashSet<String>,
    at: Option<i64>,
    /// The messages posted that are still there.
    posted: Vec<String>,
    /// A message may have been posted that nothing was heard of.
    unheard: bool,
    /// Someone else's messages came meanwhile: `lastActivity` may have moved for them.
    others: bool,
}

impl<S: SignIn> Check<'_, S> {
    /// Post, change, answer and delete, in `space` alone.
    pub(super) fn trial(&mut self, space: &str) {
        let before = self.page_of(space).and_then(|page| self.activity(space).map(|at| (page, at)));
        let (page, at) = match before {
            Ok(before) => before,
            Err(e) => return self.say(format!("writing: not tried ({})", why(&e))),
        };
        let mut t =
            Trial { space, before: page.iter().filter_map(|m| id_at(m, "id")).collect(), at, posted: Vec::new(), unheard: false, others: false };
        self.gestures(&mut t);
        self.take_back(&mut t);
        if self.stopped() {
            self.say("stopped by you: what isn't said above was not tried");
        }
        self.say(format!("someone else wrote in the space meanwhile (lastActivity may have moved for it): {}", yes(t.others)));
        self.say(match (t.posted.len(), t.unheard) {
            (0, false) => "left in the space: nothing".to_string(),
            (0, true) => format!("left in the space: perhaps a message, \"{FIRST}\" or \"{SECOND}\" (delete it in Webex)"),
            (n, _) => format!("left in the space: {n} of the check's messages, \"Quatrelle check, please ignore\" (delete them in Webex)"),
        });
    }

    fn gestures(&mut self, t: &mut Trial) {
        let Some(first) = self.post(t, "message sent", json!({"roomId": t.space, "text": FIRST})) else { return };
        if self.goes_on() {
            let body = json!({"roomId": t.space, "text": CHANGED});
            let r = self.ask(|c| c.put(&format!("messages/{first}"), &body));
            self.outcome(t, "message changed", &r, |page| message(page, &first).is_some_and(|m| text_at(m, "text") == Some(CHANGED)));
        }
        if self.goes_on() {
            let reply = self.post(t, "reply sent", json!({"roomId": t.space, "parentId": first, "text": SECOND}));
            if let Some(reply) = reply.filter(|_| self.goes_on()) {
                self.delete(t, "reply deleted", &reply);
            }
        }
        if self.goes_on() {
            self.delete(t, "message deleted", &first);
        }
    }

    fn goes_on(&self) -> bool {
        !self.stopped() && self.over.is_none()
    }

    /// A message posted: its id, once its answer or the page gives it.
    fn post(&mut self, t: &mut Trial, what: &str, body: Value) -> Option<String> {
        let r = self.ask(|c| c.post("messages", &body));
        let id = r.as_ref().ok().and_then(|a| id_at(&a.body, "id"));
        t.unheard |= id.is_none() && matches!(r, Ok(_) | Err(CallError::Unconfirmed));
        t.posted.extend(id.clone());
        self.outcome(t, what, &r, |page| id.as_ref().is_some_and(|id| message(page, id).is_some()));
        id
    }

    fn delete(&mut self, t: &mut Trial, what: &str, id: &str) {
        let r = self.ask(|c| c.delete(&format!("messages/{id}")));
        if r.is_ok() {
            t.posted.retain(|p| p != id);
        }
        self.outcome(t, what, &r, |page| message(page, id).is_none());
    }

    /// Say how a change went, and how soon reading shows it.
    fn outcome(&mut self, t: &mut Trial, what: &str, r: &Result<Answer, CallError>, shown: impl Fn(&[Value]) -> bool) {
        let line = match r {
            Err(e) => format!("no ({})", why(e)),
            Ok(a) => format!("yes in {}; {}", ms(a.took), self.watch(t, shown)),
        };
        self.say(format!("{what}: {line}"));
    }

    /// Read the space until it shows the change and its `lastActivity` moved, a few times.
    fn watch(&mut self, t: &mut Trial, shown: impl Fn(&[Value]) -> bool) -> String {
        let start = Instant::now();
        let (mut read, mut moved): (Option<Duration>, Option<Duration>) = (None, None);
        let (mut no_read, mut no_activity) = (None, None);
        for wait in WAITS {
            if (read.is_some() && moved.is_some()) || !self.goes_on() {
                break;
            }
            (self.asked.sleep)(Duration::from_secs(wait));
            if read.is_none() {
                match self.spare(|ck| ck.page_of(t.space)) {
                    Ok(page) => {
                        t.others |=
                            page.iter().filter_map(|m| id_at(m, "id")).any(|id| !t.before.contains(&id) && !t.posted.contains(&id) && !t.unheard);
                        read = shown(&page).then(|| start.elapsed());
                        no_read = None;
                    }
                    Err(e) => no_read = Some(e),
                }
            }
            if moved.is_none() {
                match self.spare(|ck| ck.activity(t.space)) {
                    Ok(at) => {
                        moved = (at != t.at).then(|| start.elapsed());
                        t.at = at;
                        no_activity = None;
                    }
                    Err(e) => no_activity = Some(e),
                }
            }
        }
        let said = |seen: Option<Duration>, failed: Option<CallError>, yes: &str, no: &str| match (seen, failed) {
            (Some(d), _) => format!("{yes} {}", ms(d)),
            (None, Some(e)) => format!("not known ({})", why(&e)),
            (None, None) => format!("{no} {} s", WAITS.iter().sum::<u64>()),
        };
        format!(
            "read back: {}; lastActivity: {}",
            said(read, no_read, "after", "not within"),
            said(moved, no_activity, "moved, seen after", "not moved within")
        )
    }

    /// Ask only while enough requests are left for the rest.
    fn spare<T>(&mut self, ask: impl FnOnce(&mut Self) -> Result<T, CallError>) -> Result<T, CallError> {
        if self.client.left() <= KEPT { Err(CallError::Spent) } else { ask(self) }
    }

    fn page_of(&mut self, space: &str) -> Result<Vec<Value>, CallError> {
        let mut pages = Pages::new(&format!("messages?roomId={space}&max={PAGE}"), 1);
        self.ask(|c| c.page(&mut pages).unwrap_or(Err(CallError::Unreadable))).map(|p| p.items)
    }

    /// Take back what was posted and is still there. A 429 is waited for once, when it isn't long:
    /// it's the only thing asked after one.
    fn take_back(&mut self, t: &mut Trial) {
        if t.posted.is_empty() && !t.unheard {
            return;
        }
        if let Some(CallError::Limited(wait)) = self.over {
            let wait = wait.unwrap_or(UNSAID_WAIT);
            if wait > LONGEST_WAIT {
                return;
            }
            (self.asked.sleep)(Duration::from_secs(wait));
        }
        if t.unheard {
            // Found by its text among what came since, written by the person signed in.
            let mut pages = Pages::new(&format!("messages?roomId={}&max={PAGE}", t.space), 1);
            let page = self.client.page(&mut pages).and_then(Result::ok).map(|p| p.items).unwrap_or_default();
            let ours = |m: &&Value| {
                self.me.as_deref().is_some_and(|me| text_at(m, "personId") == Some(me))
                    && text_at(m, "text").is_some_and(|x| [FIRST, CHANGED, SECOND].contains(&x))
            };
            let found: Vec<String> =
                page.iter().filter(ours).filter_map(|m| id_at(m, "id")).filter(|id| !t.before.contains(id) && !t.posted.contains(id)).collect();
            t.unheard = found.is_empty();
            t.posted.extend(found);
        }
        // The replies first: a message with one may stay as a mark that it was deleted.
        for id in t.posted.clone().into_iter().rev() {
            for _ in 0..TRIES {
                if matches!(self.client.delete(&format!("messages/{id}")), Ok(_) | Err(CallError::Status(404))) {
                    t.posted.retain(|p| *p != id);
                    break;
                }
            }
        }
    }
}

fn message<'a>(page: &'a [Value], id: &str) -> Option<&'a Value> {
    page.iter().find(|m| text_at(m, "id") == Some(id))
}
