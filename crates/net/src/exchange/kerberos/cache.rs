// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The service tickets of Kerberos sign-ins, kept in memory, so a new Negotiate token for the
//! same account and host doesn't go to the domain controller again (AS-REQ in two steps, then
//! TGS-REQ). After a first complete exchange the server accepted, [`extract`] reads the ticket and
//! its session key from the exchange's raw answers ([`super::replies::Replies`]); [`store`] keeps
//! it; [`with_ticket`] lends it to whatever makes the next token.
//!
//! What is kept is narrow: the ticket of one service, with its session key, for its life at most.
//! The TGT, its key and the key derived from the password only live in [`extract`], in
//! `Zeroizing` values. The session key is sealed ([`SessionKey`]): in clear only while a token
//! is made, in a copy wiped then. Nothing is written to disk or to a log, no `Debug` shows a
//! byte, an entry is neither `Clone` nor `Copy`. The cache is per
//! process: at most [`MAX_ENTRIES`] entries, each keyed by the principal name, the host and a
//! keyed fingerprint of the password (the guard's: a changed password never finds an old ticket).
//! An entry goes at the first of: 5 minutes before the ticket's end (the controller's clock),
//! an hour without being used (swept at each full synchronisation, [`sweep`], and at each call),
//! [`forget`], [`clear`]. A ticket whose exchange began before a [`forget`], [`forget_name`] or
//! [`clear`] is never kept ([`Stamp`]): a connection still signing in when its account was removed
//! cannot bring the ticket back.
//!
//! The answers read in [`extract`] are hostile data: every decode and decryption is behind a
//! `catch_unwind` and bounded, and what doesn't fit (not AES, another service, another realm,
//! an expired ticket) keeps nothing — the full exchange still works.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use quatrelle_shield::Sealed;
use zeroize::{Zeroize, Zeroizing};

use super::guard::password_fingerprint;
use super::kdc::KdcClient;
use super::replies::unix_now;

mod extract;
#[cfg(test)]
mod tests;
mod token;

pub(crate) use extract::extract;
pub use extract::ticket_is_kept;
pub use token::server_answer_is_accepted;
pub(crate) use token::{CachedAp, finish_cached};

/// Entries kept at most; past it the least recently used goes.
pub(crate) const MAX_ENTRIES: usize = 64;
/// A ticket this close to its end (the controller's clock) is not used any more.
pub(crate) const MIN_REMAINING: Duration = Duration::from_secs(5 * 60);
/// An entry not used for this long goes.
pub(crate) const IDLE_FOR: Duration = Duration::from_secs(60 * 60);

/// The cipher of a session key: AES128-CTS-HMAC-SHA1-96 or AES256-CTS-HMAC-SHA1-96.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KeySuite {
    Aes128,
    Aes256,
}

/// The session key of the service ticket, sealed ([`Sealed`]): in clear only while
/// [`SessionKey::open`] lends it, to make a token. Its size is the cipher's, given by a
/// fixed-size array when it's made. `Debug` shows its suite and length, never a byte.
#[derive(Debug, Clone)]
pub(crate) struct SessionKey {
    suite: KeySuite,
    sealed: Sealed,
}

impl SessionKey {
    /// An AES128 key, sealed; `k`, this function's copy of it, is wiped.
    pub(crate) fn aes128(mut k: [u8; 16]) -> SessionKey {
        let sealed = Sealed::new(&k);
        k.zeroize();
        SessionKey { suite: KeySuite::Aes128, sealed }
    }

    /// An AES256 key, sealed; `k`, this function's copy of it, is wiped.
    pub(crate) fn aes256(mut k: [u8; 32]) -> SessionKey {
        let sealed = Sealed::new(&k);
        k.zeroize();
        SessionKey { suite: KeySuite::Aes256, sealed }
    }

    /// The cipher suite of the key: AES128-CTS-HMAC-SHA1-96 or AES256.
    pub(crate) fn suite(&self) -> picky_krb::crypto::CipherSuite {
        match self.suite {
            KeySuite::Aes128 => picky_krb::crypto::CipherSuite::Aes128CtsHmacSha196,
            KeySuite::Aes256 => picky_krb::crypto::CipherSuite::Aes256CtsHmacSha196,
        }
    }

    /// The key's length in bytes (16 or 32).
    pub(crate) fn len(&self) -> usize {
        self.sealed.len()
    }

    /// Lends the key's bytes to `f`, in a copy wiped once it returns (copy nothing out of it
    /// into a plain buffer). A seal that can't be opened lends `&[]`: shorter than [`len`](Self::len).
    pub(crate) fn open<R>(&self, f: impl FnOnce(&[u8]) -> R) -> R {
        self.sealed.open(f)
    }
}

/// One service ticket and what makes tokens with it. No `Clone`, no `Copy`; its `Debug` shows
/// neither the ticket nor the key.
pub(crate) struct CachedTicket {
    /// The `Ticket` of the TGS-REP, DER, as the controller gave it.
    pub(crate) ticket: Zeroizing<Vec<u8>>,
    /// The ticket's session key.
    pub(crate) key: SessionKey,
    /// The ticket's end, seconds since 1970 on the controller's clock.
    pub(crate) end_time: i64,
    /// The controller's clock minus the local one, in seconds: the AS-REP's `authtime` minus the
    /// local time it came in at.
    pub(crate) clock_offset: i64,
    /// The service's realm.
    pub(crate) realm: String,
    /// The client's realm as the TGS-REP names it (`crealm`), which the authenticator repeats.
    pub(crate) client_realm: String,
    /// The client's name as the TGS-REP gives it (`cname`, the DER of a `PrincipalName`), which
    /// the authenticator repeats. Not a secret.
    pub(crate) client_name: Vec<u8>,
    /// The service's name, `HTTP/<host>`.
    pub(crate) service: String,
    /// When this entry last served (set by the cache).
    pub(crate) last_used: Instant,
}

impl std::fmt::Debug for CachedTicket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CachedTicket").field("realm", &self.realm).field("service", &self.service).finish_non_exhaustive()
    }
}

impl CachedTicket {
    /// Whole seconds before the ticket ends, on the controller's clock, `unix` being the local
    /// clock now.
    fn remaining(&self, unix: i64) -> i64 {
        self.end_time.saturating_sub(unix.saturating_add(self.clock_offset))
    }
}

/// The clock of a cache call: a monotonic instant (idle time) and the wall clock in seconds
/// since 1970 (the ticket's end). The tests give both.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Now {
    pub(crate) at: Instant,
    pub(crate) unix: i64,
}

impl Now {
    pub(crate) fn real() -> Now {
        Now { at: Instant::now(), unix: unix_now() }
    }
}

/// What the cache's erasures stood at when a sign-in began: [`stamp`] reads it before the
/// exchange, [`store`] refuses the ticket when a [`forget`] of that name and host, a
/// [`forget_name`] of that name or a [`clear`] came in between.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stamp {
    global: u64,
    name: u64,
    key: u64,
}

/// Names and (name, host) pairs whose erasures are counted at most; past it the counts start
/// over and every stamp taken before is void (the safe side).
const MAX_MARKS: usize = 256;

struct Entry {
    name: String,
    host: String,
    fp: u64,
    ticket: CachedTicket,
}

impl Entry {
    fn stale(&self, now: Now) -> bool {
        now.at.saturating_duration_since(self.ticket.last_used) >= IDLE_FOR
            || self.ticket.remaining(now.unix) <= i64::try_from(MIN_REMAINING.as_secs()).unwrap_or(300)
    }
}

/// The entries are boxed: a growing or shrinking `Vec` moves pointers, never a session key.
struct Cache {
    #[allow(clippy::vec_box)] // on purpose: removing an entry moves a pointer, never a key
    entries: Vec<Box<Entry>>,
    /// Counts of the erasures: all of them ([`clear`]), by name, by name and host.
    global: u64,
    names: HashMap<String, u64>,
    keys: HashMap<(String, String), u64>,
}

impl Cache {
    fn new() -> Cache {
        Cache { entries: Vec::with_capacity(MAX_ENTRIES + 1), global: 0, names: HashMap::new(), keys: HashMap::new() }
    }

    fn stamp(&self, name: &str, host: &str) -> Stamp {
        let key = (name.to_string(), host_key(host));
        Stamp { global: self.global, name: self.names.get(name).copied().unwrap_or(0), key: self.keys.get(&key).copied().unwrap_or(0) }
    }

    /// Count an erasure; with too many counts to keep, void every stamp instead.
    fn mark(&mut self, name: &str, host: Option<&str>) {
        if self.names.len() + self.keys.len() >= MAX_MARKS {
            self.global = self.global.wrapping_add(1);
            self.names.clear();
            self.keys.clear();
        }
        match host {
            Some(h) => {
                let n = self.keys.entry((name.to_string(), host_key(h))).or_insert(0);
                *n = n.wrapping_add(1);
            }
            None => {
                let n = self.names.entry(name.to_string()).or_insert(0);
                *n = n.wrapping_add(1);
            }
        }
    }

    /// Keep `t` if no erasure came in since `stamp`; else it is dropped (and wiped). Whether kept.
    fn deposit(&mut self, stamp: Stamp, now: Now, name: &str, host: &str, fp: u64, t: CachedTicket) -> bool {
        if stamp != self.stamp(name, host) {
            return false;
        }
        self.store(now, name, host, fp, t);
        true
    }

    /// Wipe what is stale (end near, or idle for too long).
    fn sweep(&mut self, now: Now) {
        self.entries.retain(|e| !e.stale(now));
    }

    fn store(&mut self, now: Now, name: &str, host: &str, fp: u64, mut t: CachedTicket) {
        let host = host_key(host);
        self.entries.retain(|e| !(e.name == name && e.host == host));
        t.last_used = now.at;
        let entry = Box::new(Entry { name: name.to_string(), host, fp, ticket: t });
        if entry.stale(now) {
            return;
        }
        self.entries.push(entry);
        while self.entries.len() > MAX_ENTRIES {
            let oldest = self.entries.iter().enumerate().min_by_key(|(_, e)| e.ticket.last_used).map(|(i, _)| i);
            match oldest {
                Some(i) => {
                    self.entries.remove(i);
                }
                None => break,
            }
        }
    }

    fn with_ticket<R>(&mut self, now: Now, name: &str, host: &str, fp: u64, f: impl FnOnce(&CachedTicket) -> R) -> Option<R> {
        let host = host_key(host);
        self.entries.retain(|e| !e.stale(now) && !(e.name == name && e.host == host && e.fp != fp));
        let e = self.entries.iter_mut().find(|e| e.name == name && e.host == host)?;
        e.ticket.last_used = now.at;
        log::debug!("Kerberos: ticket from the cache, expires in {} min", e.ticket.remaining(now.unix) / 60);
        Some(f(&e.ticket))
    }

    fn forget(&mut self, name: &str, host: &str) {
        self.mark(name, Some(host));
        let host = host_key(host);
        self.entries.retain(|e| !(e.name == name && e.host == host));
    }

    fn forget_name(&mut self, name: &str) {
        self.mark(name, None);
        self.entries.retain(|e| e.name != name);
    }
}

#[cfg(not(test))]
fn cache() -> &'static Mutex<Cache> {
    static CACHE: std::sync::OnceLock<Mutex<Cache>> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(Cache::new()))
}

/// In the tests, each thread has a cache of its own (leaked, which a test can afford): the tests
/// run in parallel with the same account names and hosts against different fake controllers, and
/// a ticket of one must never be found by another.
#[cfg(test)]
fn cache() -> &'static Mutex<Cache> {
    thread_local! {
        static CACHE: &'static Mutex<Cache> = Box::leak(Box::new(Mutex::new(Cache::new())));
    }
    CACHE.with(|c| *c)
}

/// The lock, taken back if a panic poisoned it.
fn locked() -> std::sync::MutexGuard<'static, Cache> {
    cache().lock().unwrap_or_else(PoisonError::into_inner)
}

/// The host as the cache keys it: lower case, no brackets.
fn host_key(host: &str) -> String {
    host.trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase()
}

/// The erasures counted now, for a sign-in that is about to begin: give it to [`store`].
pub(crate) fn stamp(name: &str, host: &str) -> Stamp {
    locked().stamp(name, host)
}

/// Keep `t` for this name and host (the password only gives the fingerprint), unless a
/// [`forget`], [`forget_name`] or [`clear`] came in since `stamp` was read (the ticket is then
/// dropped, wiped, and `false` is given). An entry of the same name and host, whatever its
/// password, is replaced; past [`MAX_ENTRIES`] the least recently used goes. A ticket already
/// too near its end is not kept.
pub(crate) fn store(name: &str, host: &str, password: &str, stamp: Stamp, t: CachedTicket) -> bool {
    store_at(Now::real(), name, host, password, stamp, t)
}

pub(crate) fn store_at(now: Now, name: &str, host: &str, password: &str, stamp: Stamp, t: CachedTicket) -> bool {
    let fp = password_fingerprint(name, password);
    locked().deposit(stamp, now, name, host, fp, t)
}

/// Wipe the entries that are stale: ticket near its end, or not used for an hour. The network
/// worker calls it at each full synchronisation, so a ticket doesn't outlast its time because
/// nothing asked for one.
pub(crate) fn sweep() {
    sweep_at(Now::real());
}

pub(crate) fn sweep_at(now: Now) {
    locked().sweep(now);
}

/// Lend the ticket kept for this name, host and password to `f` (under the lock: keep `f`
/// short, and copy nothing into a plain buffer). `None` when there is none, or it is stale. The
/// stale entries are wiped on every call, and so is an entry of the same name and host whose
/// password fingerprint differs.
pub(crate) fn with_ticket<R>(name: &str, host: &str, password: &str, f: impl FnOnce(&CachedTicket) -> R) -> Option<R> {
    with_ticket_at(Now::real(), name, host, password, f)
}

pub(crate) fn with_ticket_at<R>(now: Now, name: &str, host: &str, password: &str, f: impl FnOnce(&CachedTicket) -> R) -> Option<R> {
    let fp = password_fingerprint(name, password);
    locked().with_ticket(now, name, host, fp, f)
}

/// A server refused a token made from this entry, or its answer's AP-REP was false: the entry
/// goes.
pub(crate) fn forget(name: &str, host: &str) {
    locked().forget(name, host);
}

/// The account was removed, or its password or Kerberos settings changed: every entry of this
/// name goes, whatever the host.
pub(crate) fn forget_name(name: &str) {
    locked().forget_name(name);
}

/// A Negotiate token for this name, host and password from the kept ticket, made under the lock
/// (short: some AES and some random bytes), with what checks the server's AP-REP. `None` when
/// nothing usable is kept; an `Err` means the kept ticket could not make a token (the caller
/// drops it and goes to the controller).
pub(crate) fn kept_token(
    name: &str,
    realm: &str,
    host: &str,
    password: &str,
    bindings: Option<&[u8]>,
) -> Option<Result<(Vec<u8>, CachedAp), crate::NetError>> {
    with_ticket(name, host, password, |t| token::cached_token(t, realm, bindings))
}

/// Every entry goes (the network worker's clean shutdown).
pub(crate) fn clear() {
    let mut c = locked();
    c.entries.clear();
    c.global = c.global.wrapping_add(1);
}

/// After a full exchange the server accepted (a 2xx): keep the service ticket of what `kdc`
/// noted, when it fits ([`extract`]), and leave nothing noted. Two connections of the same
/// account doing this at once leave one entry, the later one's ([`Cache::store`] replaces).
/// `stamp` was read before the exchange began: an erasure since then keeps nothing.
pub(crate) fn keep(kdc: &KdcClient, name: &str, realm: &str, host: &str, password: &str, stamp: Stamp) {
    let replies = kdc.take_replies();
    if replies.is_empty() {
        return;
    }
    if let Some(t) = extract(&replies, name, realm, host, password) {
        store(name, host, password, stamp, t);
    }
}

/// The exchange did not end in a signed-in connection: what `kdc` noted is wiped, kept for
/// nothing.
pub(crate) fn wipe(kdc: &KdcClient) {
    drop(kdc.take_replies());
}
