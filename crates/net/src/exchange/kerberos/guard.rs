// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The guard of one account's Kerberos sign-ins, for the whole run: a password the realm
//! refused once is not sent again (to the KDC, nor to the server as NTLM — each refusal counts
//! toward locking the account), and a controller that didn't answer lately is not tried again
//! for a while (in Négocier the sign-in falls back to NTLM; in Kerberos only it is a `NoKdc`).
//! Only fingerprints are kept — a keyed hash of the name and the password, never either — so a
//! new password lifts the refusal by itself. Keyed by the principal name, so every client of the
//! account (the requests', Autodiscover's, the notifications') shares it.

use std::collections::BTreeMap;
use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// How long a controller that didn't answer is left alone.
pub const UNREACHABLE_FOR: Duration = Duration::from_secs(10 * 60);

/// Most accounts whose guard is kept.
const MAX: usize = 256;

#[derive(Default)]
struct Guard {
    /// The fingerprints' keys, this run's own.
    keys: RandomState,
    /// By principal name: the fingerprint of the password the realm refused, and when the
    /// controllers last went unanswered.
    entries: BTreeMap<String, Entry>,
}

#[derive(Default)]
struct Entry {
    refused: Option<u64>,
    unreachable_since: Option<Instant>,
}

fn guard() -> &'static Mutex<Guard> {
    static GUARD: OnceLock<Mutex<Guard>> = OnceLock::new();
    GUARD.get_or_init(|| Mutex::new(Guard::default()))
}

fn fingerprint(keys: &RandomState, name: &str, password: &str) -> u64 {
    keys.hash_one((name, password))
}

/// Whether the realm refused this name with this password earlier in the run.
pub fn refused(name: &str, password: &str) -> bool {
    let g = guard().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    g.entries.get(name).and_then(|e| e.refused).is_some_and(|r| r == fingerprint(&g.keys, name, password))
}

/// The realm refused this name with this password: not sent again.
pub fn refuse(name: &str, password: &str) {
    let mut g = guard().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let fp = fingerprint(&g.keys, name, password);
    let e = g.entries.entry(name.to_string()).or_default();
    e.refused = Some(fp);
    if g.entries.len() > MAX {
        let oldest = g.entries.keys().next().cloned();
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
    g.entries.entry(name.to_string()).or_default().unreachable_since = Some(now);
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
    fn unreachable_lately_for_ten_minutes_only() {
        let t0 = Instant::now();
        unreachable_at("guard-unit-3@EXAMPLE.ORG", t0);
        assert!(unreachable_lately_at("guard-unit-3@EXAMPLE.ORG", t0 + Duration::from_secs(60)));
        assert!(!unreachable_lately_at("guard-unit-3@EXAMPLE.ORG", t0 + UNREACHABLE_FOR + Duration::from_secs(1)));
        assert!(!unreachable_lately_at("guard-unit-4@EXAMPLE.ORG", t0));
    }
}
