// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The guard of one account's Kerberos sign-ins, for the whole run: a password the realm
//! refused once is not sent again (to the KDC, nor to the server as NTLM — each refusal counts
//! toward locking the account), and a controller that didn't answer lately is not tried again
//! for a while (in Négocier the sign-in falls back to NTLM; in Kerberos only it is a `NoKdc`).
//! Only fingerprints are kept — a keyed hash of the name and the password, never either — so a
//! new password lifts the refusal by itself, and the user typing one, even the same, lifts it
//! too ([`lift`]). Keyed by the principal name, so every client of the account (the requests',
//! Autodiscover's, the notifications') shares it.

use std::collections::BTreeMap;
use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// How long a controller that didn't answer is left alone.
pub const UNREACHABLE_FOR: Duration = Duration::from_secs(10 * 60);

/// How long a refusal noted from an NTLM answer holds. That refusal comes from the server (or a
/// proxy), not from the realm: it may have been busy, so it expires — unlike the realm's own
/// refusals (a KRB-ERROR the KDC sent), which hold for the whole run.
pub const NTLM_REFUSAL_FOR: Duration = Duration::from_secs(30 * 60);

/// Most accounts whose guard is kept.
const MAX: usize = 256;

#[derive(Default)]
struct Guard {
    /// The fingerprints' keys, this run's own.
    keys: RandomState,
    /// By principal name: the fingerprint of the password refused, and when the controllers
    /// last went unanswered.
    entries: BTreeMap<String, Entry>,
}

struct Entry {
    /// The fingerprint the realm refused (a KRB-ERROR it sent): holds for the whole run.
    realm_refused: Option<u64>,
    /// The password an NTLM answer refused: expires. Its own box, so it never takes the place of
    /// the realm's refusal.
    ntlm_refused: Option<Refusal>,
    unreachable_since: Option<Instant>,
    /// When this entry was last written: the eviction takes the oldest, never the one just
    /// written.
    at: Instant,
}

impl Default for Entry {
    fn default() -> Self {
        Entry { realm_refused: None, ntlm_refused: None, unreachable_since: None, at: Instant::now() }
    }
}

struct Refusal {
    fp: u64,
    at: Instant,
}

fn guard() -> &'static Mutex<Guard> {
    static GUARD: OnceLock<Mutex<Guard>> = OnceLock::new();
    GUARD.get_or_init(|| Mutex::new(Guard::default()))
}

fn fingerprint(keys: &RandomState, name: &str, password: &str) -> u64 {
    keys.hash_one((name, password))
}

/// The keyed fingerprint of this name with this password, with the guard's keys of this run:
/// what the ticket cache is keyed by, so a changed password never finds an old ticket and no
/// password is kept.
pub(super) fn password_fingerprint(name: &str, password: &str) -> u64 {
    let g = guard().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    fingerprint(&g.keys, name, password)
}

/// Whether this name with this password was refused earlier in the run. A refusal from the
/// realm's KRB-ERROR holds for the whole run; one from an NTLM answer holds
/// [`NTLM_REFUSAL_FOR`] (the server may just have been busy).
pub fn refused(name: &str, password: &str) -> bool {
    refused_now(name, password, Instant::now())
}

fn refused_now(name: &str, password: &str, now: Instant) -> bool {
    let g = guard().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let fp = fingerprint(&g.keys, name, password);
    g.entries.get(name).is_some_and(|e| {
        e.realm_refused == Some(fp) || e.ntlm_refused.as_ref().is_some_and(|r| r.fp == fp && now.duration_since(r.at) < NTLM_REFUSAL_FOR)
    })
}

/// [`refused`], with the clock given (tests).
#[cfg(test)]
pub fn refused_at(name: &str, password: &str, now: Instant) -> bool {
    refused_now(name, password, now)
}

/// The realm refused this name with this password (a KRB-ERROR it sent): not sent again.
pub fn refuse(name: &str, password: &str) {
    note_refusal(name, password, false, Instant::now());
}

/// The server refused an NTLM sign-in with this password: not sent again for
/// [`NTLM_REFUSAL_FOR`] — not to the KDC, not as NTLM.
pub fn refuse_ntlm(name: &str, password: &str) {
    note_refusal(name, password, true, Instant::now());
}

#[cfg(test)]
pub fn refuse_ntlm_at(name: &str, password: &str, now: Instant) {
    note_refusal(name, password, true, now);
}

fn note_refusal(name: &str, password: &str, ntlm: bool, now: Instant) {
    let mut g = guard().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let fp = fingerprint(&g.keys, name, password);
    let e = g.entries.entry(name.to_string()).or_default();
    // Two boxes: an NTLM refusal (it expires) never takes the place of the realm's (it holds
    // for the run), whatever the password.
    if ntlm {
        e.ntlm_refused = Some(Refusal { fp, at: now });
    } else {
        e.realm_refused = Some(fp);
    }
    e.at = now;
    evict_if_over(&mut g);
}

/// The user typed the password again: its refusals go, the realm's and the NTLM answer's alike,
/// so the password typed is sent once more, whatever the fingerprint. A refusal that wasn't the
/// password's (a busy server, a proxy, a controller not up to date yet) held the right password
/// back for half an hour, or for the whole run. What isn't typed (a reconnection, the account's
/// other clients) still reads the guard; when the controllers went unanswered is kept.
pub fn lift(name: &str) {
    let mut g = guard().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(e) = g.entries.get_mut(name) {
        e.realm_refused = None;
        e.ntlm_refused = None;
    }
}

/// One identity's sign-in lock: whether an exchange of its own is under way.
#[derive(Default)]
struct Slot {
    busy: Mutex<bool>,
    freed: Condvar,
}

fn slots() -> &'static Mutex<BTreeMap<String, Arc<Slot>>> {
    static SLOTS: OnceLock<Mutex<BTreeMap<String, Arc<Slot>>>> = OnceLock::new();
    SLOTS.get_or_init(|| Mutex::new(BTreeMap::new()))
}

/// The hold on one identity's sign-in, released when dropped.
pub(super) struct SignIn {
    held: Option<(String, Arc<Slot>)>,
    /// The lock was busy when asked for.
    waited: bool,
}

impl SignIn {
    pub(super) fn waited(&self) -> bool {
        self.waited
    }
}

impl Drop for SignIn {
    fn drop(&mut self) {
        let Some((name, slot)) = self.held.take() else { return };
        *slot.busy.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = false;
        slot.freed.notify_one();
        leave(&name, &slot);
    }
}

/// A client done with `slot` (let go of it, or run out of waiting) takes its entry out of the
/// table when nobody else holds or waits on it (the map's reference and this one). The count is
/// read under the table's lock, which is also where every clone is made, so none is missed.
fn leave(name: &str, slot: &Arc<Slot>) {
    let mut map = slots().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if Arc::strong_count(slot) <= 2 {
        map.remove(name);
    }
}

/// Takes the sign-in lock of this name for the whole process: two clients of the same identity
/// (the requests', Autodiscover's, the notifications') never send their AS-REQ at the same time,
/// so the second waits for the first, then reads the guard ([`refused`]) before sending. The
/// wait is at most `wait`; `None` when it ran out (nothing is to be sent then). A lock poisoned
/// by a panic is taken over. Past [`MAX`] identities waiting at once the lock isn't taken (the
/// table stays bounded) and the caller goes on without it.
pub(super) fn sign_in(name: &str, wait: Duration) -> Option<SignIn> {
    let until = Instant::now() + wait;
    let slot = {
        let mut map = slots().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match map.get(name) {
            Some(s) => s.clone(),
            None if map.len() >= MAX => {
                // No name here: the table is full of other identities' locks.
                log::warn!("kerberos: too many sign-ins waiting at once; one goes on without the identity's lock");
                return Some(SignIn { held: None, waited: false });
            }
            None => map.entry(name.to_string()).or_default().clone(),
        }
    };
    let mut busy = slot.busy.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut waited = false;
    while *busy {
        waited = true;
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            // The holder may have let go while this one still counted: nobody is left on the
            // entry, and it must not stay in the table.
            drop(busy);
            leave(name, &slot);
            return None;
        }
        busy = slot.freed.wait_timeout(busy, left).unwrap_or_else(std::sync::PoisonError::into_inner).0;
    }
    *busy = true;
    drop(busy);
    Some(SignIn { held: Some((name.to_string(), slot)), waited })
}

/// Past [`MAX`] entries, the oldest-written one goes — never the one just written.
fn evict_if_over(g: &mut Guard) {
    if g.entries.len() > MAX {
        let oldest = g.entries.iter().min_by_key(|(_, e)| e.at).map(|(k, _)| k.clone());
        if let Some(k) = oldest {
            g.entries.remove(&k);
        }
    }
}

/// Whether the controllers of this name went unanswered less than [`UNREACHABLE_FOR`] ago.
pub fn unreachable_lately(name: &str) -> bool {
    unreachable_lately_at(name, Instant::now())
}

/// [`unreachable_lately`], with the clock given (tests).
pub fn unreachable_lately_at(name: &str, now: Instant) -> bool {
    let g = guard().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    g.entries.get(name).and_then(|e| e.unreachable_since).is_some_and(|t| now.duration_since(t) < UNREACHABLE_FOR)
}

/// No controller of this name answered.
pub fn unreachable(name: &str) {
    unreachable_at(name, Instant::now());
}

/// [`unreachable`], with the clock given (tests).
pub fn unreachable_at(name: &str, now: Instant) {
    let mut g = guard().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let e = g.entries.entry(name.to_string()).or_default();
    e.unreachable_since = Some(now);
    e.at = now;
    evict_if_over(&mut g);
}

#[cfg(test)]
mod tests {
    use super::*;

    // Names of its own, so the EWS tests' entries (other names) are never in the way.
    #[test]
    fn a_refusal_is_per_name_and_password_and_a_new_password_lifts_it() {
        refuse("guard-unit-1@EXAMPLE.ORG", "first");
        assert!(refused("guard-unit-1@EXAMPLE.ORG", "first"));
        assert!(!refused("guard-unit-1@EXAMPLE.ORG", "second"), "another password is another fingerprint");
        assert!(!refused("guard-unit-2@EXAMPLE.ORG", "first"), "another name is another entry");
    }

    #[test]
    fn a_password_typed_again_lifts_both_refusals_and_keeps_the_unanswered_controllers() {
        let t0 = Instant::now();
        refuse("guard-unit-10@EXAMPLE.ORG", "pw");
        refuse_ntlm_at("guard-unit-10@EXAMPLE.ORG", "other", t0);
        unreachable_at("guard-unit-10@EXAMPLE.ORG", t0);
        lift("guard-unit-10@EXAMPLE.ORG");
        assert!(!refused_at("guard-unit-10@EXAMPLE.ORG", "pw", t0) && !refused_at("guard-unit-10@EXAMPLE.ORG", "other", t0));
        assert!(unreachable_lately_at("guard-unit-10@EXAMPLE.ORG", t0 + Duration::from_secs(1)));
        lift("guard-unit-11@EXAMPLE.ORG");
        assert!(!refused("guard-unit-11@EXAMPLE.ORG", "pw"), "a name never refused stays so");
    }

    #[test]
    fn an_ntlm_refusal_expires_and_a_realm_refusal_does_not() {
        let t0 = Instant::now();
        refuse_ntlm_at("guard-unit-5@EXAMPLE.ORG", "pw", t0);
        assert!(refused_at("guard-unit-5@EXAMPLE.ORG", "pw", t0 + Duration::from_secs(60)));
        assert!(!refused_at("guard-unit-5@EXAMPLE.ORG", "pw", t0 + NTLM_REFUSAL_FOR + Duration::from_secs(1)), "the NTLM refusal expired");
        refuse("guard-unit-6@EXAMPLE.ORG", "pw");
        assert!(refused_at("guard-unit-6@EXAMPLE.ORG", "pw", t0 + NTLM_REFUSAL_FOR + Duration::from_secs(3600)), "the realm's refusal holds");
    }

    #[test]
    fn an_ntlm_refusal_does_not_overwrite_the_realms_for_the_same_password() {
        let t0 = Instant::now();
        refuse("guard-unit-7@EXAMPLE.ORG", "pw");
        refuse_ntlm_at("guard-unit-7@EXAMPLE.ORG", "pw", t0);
        assert!(refused_at("guard-unit-7@EXAMPLE.ORG", "pw", t0 + NTLM_REFUSAL_FOR + Duration::from_secs(3600)), "the realm's refusal still holds");
        // Another password's NTLM refusal replaces it, as before.
        refuse_ntlm_at("guard-unit-7@EXAMPLE.ORG", "other", t0);
        assert!(refused_at("guard-unit-7@EXAMPLE.ORG", "other", t0));
    }

    #[test]
    fn an_ntlm_refusal_never_erases_the_realms_whatever_the_password() {
        let t0 = Instant::now();
        refuse("guard-unit-8@EXAMPLE.ORG", "pw");
        refuse_ntlm_at("guard-unit-8@EXAMPLE.ORG", "other", t0);
        let late = t0 + NTLM_REFUSAL_FOR + Duration::from_secs(3600);
        assert!(refused_at("guard-unit-8@EXAMPLE.ORG", "other", t0), "the NTLM refusal holds for now");
        assert!(!refused_at("guard-unit-8@EXAMPLE.ORG", "other", late), "then it expires");
        assert!(refused_at("guard-unit-8@EXAMPLE.ORG", "pw", late), "the realm's refusal is still there");
        // And the realm's refusal of another password leaves the NTLM one of this one alone.
        refuse_ntlm_at("guard-unit-9@EXAMPLE.ORG", "a", t0);
        refuse("guard-unit-9@EXAMPLE.ORG", "b");
        assert!(refused_at("guard-unit-9@EXAMPLE.ORG", "a", t0 + Duration::from_secs(60)));
        assert!(refused_at("guard-unit-9@EXAMPLE.ORG", "b", late));
    }

    #[test]
    fn the_sign_in_lock_waits_its_turn_times_out_and_leaves_nothing_behind() {
        let name = "guard-lock-1@EXAMPLE.ORG";
        let first = sign_in(name, Duration::from_millis(50)).expect("the first takes it");
        assert!(sign_in(name, Duration::from_millis(50)).is_none(), "the second runs out of time without it");
        assert!(sign_in("guard-lock-2@EXAMPLE.ORG", Duration::from_millis(50)).is_some(), "another name is free");
        drop(first);
        assert!(sign_in(name, Duration::from_millis(50)).is_some(), "free again once let go");
        assert!(!slots().lock().unwrap().contains_key(name), "an idle lock is not kept");
    }

    /// B2: an entry whose holder let go while a waiter still counted is taken out when the
    /// waiter leaves, whatever way it leaves.
    #[test]
    fn a_waiter_that_leaves_takes_an_idle_entry_out() {
        let name = "guard-lock-3@EXAMPLE.ORG";
        let held = sign_in(name, Duration::from_millis(50)).expect("the first takes it");
        let waiter = slots().lock().unwrap().get(name).cloned().expect("the entry");
        drop(held);
        assert!(slots().lock().unwrap().contains_key(name), "the waiter still counted: the entry stays for now");
        leave(name, &waiter);
        assert!(!slots().lock().unwrap().contains_key(name), "idle once the waiter leaves");
    }

    #[test]
    fn the_eviction_takes_the_oldest_never_the_one_just_written() {
        let t0 = Instant::now();
        for i in 0..300 {
            refuse(&format!("guard-evict-{i:03}@EXAMPLE.ORG"), "pw");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(!refused("guard-evict-000@EXAMPLE.ORG", "pw"), "the oldest was evicted");
        assert!(refused("guard-evict-299@EXAMPLE.ORG", "pw"), "the one just written stays");
        let _ = t0;
    }

    #[test]
    fn unreachable_lately_for_ten_minutes_only() {
        let t0 = Instant::now();
        unreachable_at("guard-unit-3@EXAMPLE.ORG", t0);
        assert!(unreachable_lately_at("guard-unit-3@EXAMPLE.ORG", t0 + Duration::from_secs(60)));
        assert!(!unreachable_lately_at("guard-unit-3@EXAMPLE.ORG", t0 + UNREACHABLE_FOR + Duration::from_secs(1)));
        assert!(!unreachable_lately_at("guard-unit-4@EXAMPLE.ORG", t0));
    }
}
