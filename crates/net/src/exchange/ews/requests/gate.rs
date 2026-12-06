// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! What the requests to one Exchange server go through ([`Gate`]): one NTLM sign-in at a time, no
//! request begun while one is under way, and, once a proxy is seen pooling its connections to the
//! server, none out as one begins.

use std::collections::hash_map::RandomState;
use std::collections::{BTreeMap, VecDeque};
use std::hash::BuildHasher;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// The gates of the servers EWS is reached at, by origin.
static GATES: Mutex<BTreeMap<String, Arc<Gate>>> = Mutex::new(BTreeMap::new());

/// Most servers whose gates are kept: past it, those no session holds ([`crate::ews::Client`]) are
/// let go.
const GATES_MAX: usize = 64;

/// Most sign-ins a gate remembers the server took.
const TOOK_MAX: usize = 16;

/// How long a sign-in holds the server's other requests back at most. From its first message
/// until its answer to the challenge is sent is what needs holding; a sign-in stuck on a server
/// that doesn't answer lets the others go on after it.
pub(super) const HOLD: Duration = Duration::from_secs(10);

/// How long a sign-in's answer to its challenge, once sent, still holds the others back: the
/// proxy has it before a request sent after it, and passes it on first.
pub(super) const GRACE: Duration = Duration::from_millis(50);

/// How long a sign-in waits at most for the requests already out to be answered, behind a proxy
/// that pools its connections (issue #372): one the server takes long over doesn't hold it up for
/// good.
pub(super) const OUT_WAIT: Duration = Duration::from_secs(30);

/// What the requests to one server go through: one sign-in at a time, and no request begun while
/// one is under way. NTLM signs in a connection in two requests, the second on the connection the
/// first was answered on; a proxy that passes each request on over whichever of its own
/// connections to the server is free (Envoy, by default) sent one connection's answer down
/// another's when a request of another connection came between them, and the server refused it
/// (issue #342): taken for a wrong password. With nothing begun between them, the
/// proxy's connection freed last, the one the challenge came on, takes the answer too. A request
/// already out, answered between the challenge and its answer, freed its connection last, and the
/// proxy handed the answer to that one (issue #372; IIS takes an NTLM answer on a connection
/// signed in as a new sign-in's, and refuses it): so once such a proxy is seen ([`Gate::pooling`]),
/// a sign-in first waits for the requests out to be answered ([`OUT_WAIT`] at most), none begun
/// meanwhile; a sign-in's own answer to its challenge is out until the server answers it
/// ([`Answering`]). Straight to the server, nothing waits for the requests out: a message opened
/// while a folder syncs for minutes opens at once. The others go on once a sign-in's answer is
/// sent ([`SigningIn::sent`]): a sign-in carrying a long download (its answer is the request
/// itself) holds no request up.
#[derive(Default)]
pub(crate) struct Gate {
    state: Mutex<State>,
    /// Told when a sign-in ends.
    ended: Condvar,
    /// Told when a sign-in's verdict is known ([`Answering`]), and when a sign-in done again ends
    /// ([`Retry`]).
    verdict: Condvar,
    /// The fingerprints' keys, this run's own.
    keys: RandomState,
}

#[derive(Default)]
struct State {
    /// The sign-in holding the others back: its number, and when it began.
    holding: Option<(u64, Instant)>,
    /// The number the next sign-in takes.
    next: u64,
    /// The sign-ins the server took in this run, the latest last.
    took: VecDeque<Took>,
    /// How many sign-ins the server took in this run.
    taken: u64,
    /// The sign-ins whose answer to their challenge is sent, their verdict not known yet.
    answering: usize,
    /// The requests out, not answered yet, those answers included: a sign-in waits for them.
    out: usize,
    /// The sign-in holding the others back waits for the requests out: [`HOLD`] counts from when
    /// that's over.
    draining: bool,
    /// A proxy in front of the server was seen passing requests on over its connections to the
    /// server as they come free ([`Gate::pooling`]): a sign-in waits for the requests out.
    pooled: bool,
}

/// A sign-in the server took.
#[derive(Clone, Copy)]
struct Took {
    /// A fingerprint of the user name and password (never the password itself).
    fingerprint: u64,
    /// Which of the run's sign-ins it was ([`State::taken`]).
    taken: u64,
    /// A sign-in refused with it is being done again ([`Retry`]): another refused meanwhile waits
    /// for its verdict.
    retrying: bool,
}

/// A sign-in under way at a [`Gate`]: the server's other requests wait until it's dropped (or
/// [`HOLD`] has passed).
pub(crate) struct SigningIn {
    gate: Arc<Gate>,
    number: u64,
}

impl SigningIn {
    /// Its answer to the challenge is sent: the others go on, [`GRACE`] later; its verdict is
    /// awaited until the [`Answering`] is dropped (the server's taking it told first,
    /// [`Gate::took`]).
    pub(crate) fn sent(self) -> Answering {
        std::thread::sleep(GRACE);
        let gate = self.gate.clone();
        {
            let mut st = gate.lock();
            st.answering = st.answering.saturating_add(1);
            st.out = st.out.saturating_add(1);
        }
        drop(self);
        Answering { gate }
    }
}

/// A request out at a [`Gate`] ([`Gate::request`]), answered once dropped: a sign-in waits for it.
pub(crate) struct Out {
    gate: Arc<Gate>,
}

impl Drop for Out {
    fn drop(&mut self) {
        let mut st = self.gate.lock();
        st.out = st.out.saturating_sub(1);
        drop(st);
        self.gate.ended.notify_all();
    }
}

/// A sign-in whose answer to its challenge is sent, its verdict not known yet: a sign-in refused
/// meanwhile waits for it ([`Gate::retry`]), as the refusal may be the proxy's doing (that
/// answer's connection freed on its way).
pub(crate) struct Answering {
    gate: Arc<Gate>,
}

impl Drop for Answering {
    fn drop(&mut self) {
        let mut st = self.gate.lock();
        st.answering = st.answering.saturating_sub(1);
        st.out = st.out.saturating_sub(1);
        drop(st);
        self.gate.verdict.notify_all();
        self.gate.ended.notify_all();
    }
}

impl Drop for SigningIn {
    fn drop(&mut self) {
        let mut st = self.gate.lock();
        if st.holding.is_some_and(|(n, _)| n == self.number) {
            st.holding = None;
        }
        drop(st);
        self.gate.ended.notify_all();
    }
}

/// A refused sign-in being done again, for a password the server took ([`Gate::retry`]). Once
/// it's over, the password is taken only if the server took it again meanwhile ([`Gate::took`]):
/// refused again (changed on the server since) or failed some other way, no sign-in refused
/// with it is done again in this run until the server takes it again.
pub(crate) struct Retry {
    gate: Arc<Gate>,
    fingerprint: u64,
    taken: u64,
    /// Over without a verdict on the password ([`Retry::spare`]): it stays taken.
    spared: bool,
}

impl Retry {
    /// Its answer to the challenge is sent: another sign-in refused with the password is done
    /// again too, without waiting for this one's verdict, which may come minutes later (the
    /// notifications' answer's status, sent by grommunio with the answer's end). Refused, this
    /// one still forgets the password once dropped.
    pub(crate) fn sent(&self) {
        let mut st = self.gate.lock();
        let (f, taken) = (self.fingerprint, self.taken);
        if let Some(t) = st.took.iter_mut().find(|t| t.fingerprint == f && t.taken == taken) {
            t.retrying = false;
        }
        drop(st);
        self.gate.verdict.notify_all();
    }

    /// Over without a verdict on the password: a proxy passed the sign-in's answer to another of
    /// the server's machines than its challenge's (issue #372), which refuses any. The password
    /// stays taken, and a sign-in refused with it is done again as before.
    pub(crate) fn spare(mut self) {
        self.spared = true;
    }
}

impl Drop for Retry {
    fn drop(&mut self) {
        let mut st = self.gate.lock();
        let (f, taken) = (self.fingerprint, self.taken);
        if self.spared {
            if let Some(t) = st.took.iter_mut().find(|t| t.fingerprint == f && t.taken == taken) {
                t.retrying = false;
            }
        } else {
            st.took.retain(|t| t.fingerprint != f || t.taken != taken);
        }
        drop(st);
        self.gate.verdict.notify_all();
    }
}

impl Gate {
    /// The gate of the server at `url` (by its origin).
    pub(crate) fn of(url: &str) -> Arc<Gate> {
        let origin = crate::http::Url::parse(url).map(|u| u.origin()).unwrap_or_else(|_| url.to_ascii_lowercase());
        let mut gates = GATES.lock().unwrap_or_else(PoisonError::into_inner);
        if gates.len() >= GATES_MAX && !gates.contains_key(&origin) {
            gates.retain(|_, g| Arc::strong_count(g) > 1);
        }
        gates.entry(origin).or_default().clone()
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Once no sign-in holds the others back: its state, locked.
    fn quiet(&self) -> MutexGuard<'_, State> {
        let mut st = self.lock();
        while let Some((_, since)) = st.holding {
            let held = since.elapsed();
            // While it waits for the requests out, its own wait is the bound ([`OUT_WAIT`]).
            if held >= HOLD && !st.draining {
                log::info!("ews: a sign-in held the server's other requests back for {} s; they go on", HOLD.as_secs());
                st.holding = None;
                break;
            }
            let wait = if st.draining { HOLD } else { HOLD.saturating_sub(held) };
            st = match self.ended.wait_timeout(st, wait) {
                Ok((st, _)) => st,
                Err(e) => e.into_inner().0,
            };
        }
        st
    }

    /// A request begins, once no sign-in holds the others back; it's out until the [`Out`] is
    /// dropped.
    pub(crate) fn request(self: &Arc<Gate>) -> Out {
        let mut st = self.quiet();
        st.out = st.out.saturating_add(1);
        Out { gate: self.clone() }
    }

    /// A sign-in begins, once no other holds the server's requests back and, behind a proxy that
    /// pools its connections, the requests out are answered ([`OUT_WAIT`] at most); none begins
    /// meanwhile.
    pub(crate) fn sign_in(self: &Arc<Gate>) -> SigningIn {
        let mut st = self.quiet();
        let number = st.next;
        st.next = st.next.wrapping_add(1);
        st.holding = Some((number, Instant::now()));
        st.draining = st.pooled;
        let until = Instant::now().checked_add(OUT_WAIT);
        while st.pooled && st.out > 0 {
            let left = until.map_or(Duration::ZERO, |u| u.saturating_duration_since(Instant::now()));
            if left.is_zero() {
                log::info!("ews: a sign-in waited {} s for requests out to be answered; it goes on", OUT_WAIT.as_secs());
                break;
            }
            st = match self.ended.wait_timeout(st, left) {
                Ok((st, _)) => st,
                Err(e) => e.into_inner().0,
            };
        }
        st.draining = false;
        st.holding = Some((number, Instant::now()));
        SigningIn { gate: self.clone(), number }
    }

    /// A proxy in front of the server passes requests on over its connections to the server as
    /// they come free: a connection signed in was told to sign in (the request reached another of
    /// the server's), or a sign-in was refused with a password the server took. From now on, a
    /// sign-in waits for the requests out (issue #372).
    pub(crate) fn pooling(&self) {
        let mut st = self.lock();
        if !st.pooled {
            st.pooled = true;
            log::info!("ews: a proxy shares its connections to the server; a sign-in now waits for the requests out");
        }
    }

    /// Whether a proxy in front of the server was seen pooling its connections ([`Gate::pooling`]).
    pub(crate) fn pooled(&self) -> bool {
        self.lock().pooled
    }

    fn fingerprint(&self, user: &str, password: &str) -> u64 {
        self.keys.hash_one((user, password))
    }

    /// The server took `user`'s sign-in with `password`.
    pub(crate) fn took(&self, user: &str, password: &str) {
        let fingerprint = self.fingerprint(user, password);
        let mut st = self.lock();
        st.taken = st.taken.wrapping_add(1);
        let taken = st.taken;
        st.took.retain(|t| t.fingerprint != fingerprint);
        while st.took.len() >= TOOK_MAX {
            st.took.pop_front();
        }
        st.took.push_back(Took { fingerprint, taken, retrying: false });
        drop(st);
        self.verdict.notify_all();
    }

    /// Whether a sign-in of `user`'s refused with `password` is done once more: the server took
    /// that password before, in this run (a proxy lost the challenge, or freed another of its
    /// connections between it and its answer). First the verdicts awaited are known ([`HOLD`] at
    /// most): another sign-in's whose answer is out (the server may be taking that password just
    /// now), and one done again's (one at a time). A sign-in done again and refused forgets the
    /// password: a wrong one is never done again, and one changed on the server costs this one
    /// more refusal in the whole run, never one at each request or connection.
    pub(crate) fn retry(self: &Arc<Gate>, user: &str, password: &str) -> Option<Retry> {
        let fingerprint = self.fingerprint(user, password);
        let until = Instant::now() + HOLD;
        let mut st = self.lock();
        loop {
            let awaited = st.answering > 0 || st.took.iter().any(|t| t.fingerprint == fingerprint && t.retrying);
            let left = until.saturating_duration_since(Instant::now());
            if !awaited || left.is_zero() {
                break;
            }
            st = match self.verdict.wait_timeout(st, left) {
                Ok((st, _)) => st,
                Err(e) => e.into_inner().0,
            };
        }
        let t = st.took.iter_mut().find(|t| t.fingerprint == fingerprint && !t.retrying)?;
        t.retrying = true;
        let taken = t.taken;
        Some(Retry { gate: self.clone(), fingerprint, taken, spared: false })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gate() -> Arc<Gate> {
        Arc::new(Gate::default())
    }

    /// A session's gate stays while the session lives, whatever other servers are reached
    /// meanwhile: let go with the idle ones (each session took its gate only for a request), the
    /// password the server took was forgotten, and the notifications' sign-in wasn't done again
    /// (seen when the whole suite's fake servers went past `GATES_MAX`).
    #[test]
    fn a_sessions_gate_outlives_other_servers() {
        let c = crate::ews::Client::new("https://gate-kept.example/EWS/Exchange.asmx", "CONTOSO\\riley", "pw", "riley@contoso.example").unwrap();
        c.took_sign_in();
        for i in 0..GATES_MAX + 2 {
            drop(Gate::of(&format!("https://gate-other-{i}.example/EWS/Exchange.asmx")));
        }
        assert!(c.retry_sign_in().is_some(), "the password the server took is still known");
    }

    /// A sign-in done again is given for a password the server took, never for one it didn't,
    /// nor another user's; taken, the password stays taken; refused (or failed), it's forgotten
    /// until the server takes it again.
    #[test]
    fn a_retry_is_given_for_a_password_taken_and_forgotten_when_refused() {
        let gate = gate();
        assert!(gate.retry("CONTOSO\\riley", "pw").is_none(), "never taken");
        gate.took("CONTOSO\\riley", "pw");
        assert!(gate.retry("CONTOSO\\zoe", "pw").is_none(), "another user's");
        assert!(gate.retry("CONTOSO\\riley", "other").is_none(), "another password");
        let taken = gate.retry("CONTOSO\\riley", "pw").unwrap();
        gate.took("CONTOSO\\riley", "pw");
        drop(taken);
        drop(gate.retry("CONTOSO\\riley", "pw").unwrap());
        assert!(gate.retry("CONTOSO\\riley", "pw").is_none(), "refused again: forgotten");
        gate.took("CONTOSO\\riley", "pw");
        assert!(gate.retry("CONTOSO\\riley", "pw").is_some(), "taken again");
    }

    /// A sign-in refused while another is being done again waits for its verdict: done again
    /// too when it was taken, not when it was refused.
    #[test]
    fn a_refusal_meanwhile_waits_for_the_verdict() {
        for taken in [true, false] {
            let gate = gate();
            gate.took("CONTOSO\\riley", "pw");
            let first = gate.retry("CONTOSO\\riley", "pw").unwrap();
            let waiting = {
                let gate = gate.clone();
                std::thread::spawn(move || gate.retry("CONTOSO\\riley", "pw").map(drop).is_some())
            };
            std::thread::sleep(Duration::from_millis(100));
            if taken {
                gate.took("CONTOSO\\riley", "pw");
            }
            drop(first);
            assert_eq!(waiting.join().unwrap(), taken);
        }
    }

    /// A sign-in refused while another's answer is out waits for its verdict: done again when
    /// the server took that one, not when it refused it too.
    #[test]
    fn a_refusal_waits_for_the_answers_out() {
        for taken in [true, false] {
            let gate = gate();
            let answering = gate.sign_in().sent();
            let waiting = {
                let gate = gate.clone();
                std::thread::spawn(move || gate.retry("CONTOSO\\riley", "pw").map(drop).is_some())
            };
            std::thread::sleep(Duration::from_millis(100));
            if taken {
                gate.took("CONTOSO\\riley", "pw");
            }
            drop(answering);
            assert_eq!(waiting.join().unwrap(), taken);
        }
    }

    /// A sign-in done again and refused doesn't forget a password another connection's sign-in
    /// was taken with meanwhile.
    #[test]
    fn a_refusal_doesnt_forget_a_password_taken_meanwhile() {
        let gate = gate();
        gate.took("CONTOSO\\riley", "pw");
        let first = gate.retry("CONTOSO\\riley", "pw").unwrap();
        gate.took("CONTOSO\\riley", "pw");
        drop(first);
        assert!(gate.retry("CONTOSO\\riley", "pw").is_some());
    }

    /// Found in review: a sign-in done again whose verdict comes late (the notifications'
    /// answer's, whose status grommunio sends with its end, minutes later) kept every other
    /// sign-in refused meanwhile waiting [`HOLD`], then took it for a wrong password. Once its
    /// answer is sent, another refused with that password is done again too; refused, the first
    /// still forgets the password, and taken, keeps it.
    #[test]
    fn a_retry_whose_answer_is_sent_lets_another_be_done_again() {
        let gate = gate();
        gate.took("CONTOSO\\riley", "pw");
        let first = gate.retry("CONTOSO\\riley", "pw").unwrap();
        first.sent();
        let began = Instant::now();
        let second = gate.retry("CONTOSO\\riley", "pw");
        assert!(second.is_some(), "done again too");
        assert!(began.elapsed() < Duration::from_secs(1), "waited {:?}", began.elapsed());
        drop(second);
        drop(first);
        assert!(gate.retry("CONTOSO\\riley", "pw").is_none(), "both refused: forgotten");
        // Taken: kept.
        gate.took("CONTOSO\\riley", "pw");
        let first = gate.retry("CONTOSO\\riley", "pw").unwrap();
        first.sent();
        gate.took("CONTOSO\\riley", "pw");
        drop(first);
        assert!(gate.retry("CONTOSO\\riley", "pw").is_some());
    }

    /// A sign-in done again that a proxy split (issue #372) says nothing of the password: it stays
    /// taken, and the next refused is done again too.
    #[test]
    fn a_retry_spared_keeps_the_password() {
        let gate = gate();
        gate.took("CONTOSO\\riley", "pw");
        gate.retry("CONTOSO\\riley", "pw").unwrap().spare();
        let began = Instant::now();
        assert!(gate.retry("CONTOSO\\riley", "pw").is_some(), "kept");
        assert!(began.elapsed() < Duration::from_secs(1), "waited {:?}", began.elapsed());
    }

    /// The gate keeps a bounded number of sign-ins.
    #[test]
    fn a_gate_remembers_a_bounded_number_of_sign_ins() {
        let gate = gate();
        for i in 0..(TOOK_MAX * 3) {
            gate.took("CONTOSO\\riley", &format!("pw{i}"));
        }
        assert_eq!(gate.lock().took.len(), TOOK_MAX);
        assert!(gate.retry("CONTOSO\\riley", &format!("pw{}", TOOK_MAX * 3 - 1)).is_some(), "the latest kept");
        assert!(gate.retry("CONTOSO\\riley", "pw0").is_none(), "the oldest let go");
    }

    /// Issue #372: a sign-in waits for the requests out, and for another's answer to its
    /// challenge still out, to be answered; a request begun meanwhile waits for the sign-in.
    #[test]
    fn a_sign_in_waits_for_the_requests_out() {
        let gate = gate();
        gate.pooling();
        let answer = gate.sign_in().sent();
        let out = gate.request();
        let signing = {
            let gate = gate.clone();
            std::thread::spawn(move || {
                let signing = gate.sign_in();
                let began = Instant::now();
                let later = gate.clone();
                let request = std::thread::spawn(move || {
                    let began = Instant::now();
                    drop(later.request());
                    began.elapsed()
                });
                std::thread::sleep(Duration::from_millis(150));
                drop(signing);
                (began, request.join().unwrap())
            })
        };
        std::thread::sleep(Duration::from_millis(150));
        let dropped = Instant::now();
        drop(out);
        std::thread::sleep(Duration::from_millis(150));
        let answered = Instant::now();
        drop(answer);
        let (began, waited) = signing.join().unwrap();
        assert!(began >= answered && began >= dropped, "began once both were answered");
        assert!(waited >= Duration::from_millis(100), "the request waited for the sign-in: {waited:?}");
    }

    /// Straight to the server (no proxy seen pooling its connections), a sign-in doesn't wait for
    /// the requests out: a message opened during a long sync opens at once.
    #[test]
    fn straight_to_the_server_a_sign_in_doesnt_wait_for_the_requests_out() {
        let gate = gate();
        let out = gate.request();
        let began = Instant::now();
        drop(gate.sign_in());
        assert!(began.elapsed() < Duration::from_secs(1), "waited {:?}", began.elapsed());
        drop(out);
    }

    /// A request waits for a sign-in under way, and goes on once it ends; one stuck past
    /// [`HOLD`] holds nothing up any more.
    #[test]
    fn a_request_waits_for_a_sign_in_but_never_for_long() {
        let gate = gate();
        let signing = gate.sign_in();
        let waiting = {
            let gate = gate.clone();
            std::thread::spawn(move || {
                let began = Instant::now();
                gate.request();
                began.elapsed()
            })
        };
        std::thread::sleep(Duration::from_millis(200));
        drop(signing);
        let waited = waiting.join().unwrap();
        assert!(waited >= Duration::from_millis(150) && waited < HOLD, "{waited:?}");
        // A sign-in that began longer ago than the hold: the next request doesn't wait for it.
        let stuck = gate.sign_in();
        gate.lock().holding = Some((stuck.number, Instant::now().checked_sub(HOLD).unwrap()));
        let began = Instant::now();
        gate.request();
        assert!(began.elapsed() < Duration::from_secs(1), "{:?}", began.elapsed());
        // Another sign-in begins meanwhile: the stuck one ending doesn't end its hold.
        let next = gate.sign_in();
        drop(stuck);
        assert!(gate.lock().holding.is_some_and(|(n, _)| n == next.number));
        drop(next);
        assert!(gate.lock().holding.is_none());
    }
}
