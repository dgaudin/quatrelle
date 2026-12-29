// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The search for an organisation's sign-in page, on a thread of its own, one at a time: an
//! address typed over another leaves the first's; and an account's check left, so that nothing
//! waits for its page any more nor opens it again.

use super::*;

/// What is under way: the number of the last search asked for (0: none), and of the last check left.
#[derive(Default)]
pub(in crate::worker) struct Wanted {
    search: Arc<AtomicU64>,
    checks_left: Arc<AtomicU64>,
}

impl Wanted {
    /// Whether the check `check` is still wanted, asked as it goes.
    pub(super) fn wants_check(&self, check: u64) -> impl Fn() -> bool + Send + 'static {
        let left = self.checks_left.clone();
        move || left.load(Ordering::Relaxed) < check
    }

    /// The checks up to `check` are left.
    pub(super) fn leave_checks(&self, check: u64) {
        self.checks_left.fetch_max(check, Ordering::Relaxed);
    }

    /// The search under way is left.
    pub(super) fn leave_search(&self) {
        self.search.store(0, Ordering::Relaxed);
    }
}

impl Pool {
    /// Looks for `email`'s sign-in page; the search before it asks nothing more.
    pub(super) fn find_sign_in_page(&self, find: u64, email: String) {
        self.wanted.search.store(find, Ordering::Relaxed);
        let (sink, last) = (self.sink.clone(), self.wanted.search.clone());
        let none = Event::SignInPageFound { find, email: email.clone(), issuer: None, password: true };
        // Working offline: nothing is asked of anyone.
        if self.offline {
            return self.sink.emit(none);
        }
        let spawned = self.own_thread("mail-find-page", move || {
            // What answers is a stranger's: a parser that gives up on it finds nothing, and the
            // window doesn't wait for ever.
            let looked = std::panic::AssertUnwindSafe(|| crate::oauth::oidc::finding::find_page(&email, &|| last.load(Ordering::Relaxed) == find));
            let found = std::panic::catch_unwind(looked).unwrap_or_else(|_| {
                log::warn!("sign-in page: looking for it stopped on an answer that couldn't be read");
                None
            });
            let (issuer, password) = found.map_or((None, true), |p| (Some(p.issuer), p.password));
            sink.emit(Event::SignInPageFound { find, email, issuer, password });
        });
        if let Err(e) = spawned {
            log::warn!("sign-in page: {e}");
            self.sink.emit(none);
        }
    }
}

#[cfg(test)]
mod tests;
