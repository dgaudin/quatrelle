// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The sign-in page an address's organisation has (OpenID Connect), looked for by the network
//! layer as an account is set up: one search at a time, the last address's. What it finds is
//! only shown: an account signs in there once the user says so, and one that is set already
//! never changes for it.

use super::*;
use std::collections::VecDeque;

/// The most addresses whose answer is kept: past it, the oldest goes.
const PAGES_MAX: usize = 32;

/// The searches of this run: the one under way, and what the last ones found.
#[derive(Clone, Debug, Default)]
pub(crate) struct Pages {
    asked: u64,
    /// The search under way, by its number, and its address (lower case).
    sought: Option<(u64, String)>,
    /// What was found for the last addresses; oldest first.
    found: VecDeque<Answer>,
}

/// What a search found.
#[derive(Clone, Debug)]
struct Answer {
    /// The address (lower case).
    email: String,
    /// The page's issuer, or none.
    issuer: Option<String>,
    /// Its server takes a password too.
    password: bool,
}

impl Session {
    /// Looks for the page `email`'s organisation signs its accounts in on, whatever was found
    /// before; a search under way for another address is left. The number of the search.
    pub fn find_sign_in_page(&mut self, email: &str) -> u64 {
        let email = email.trim().to_ascii_lowercase();
        self.pages.asked = self.pages.asked.saturating_add(1);
        let find = self.pages.asked;
        self.pages.found.retain(|a| a.email != email);
        self.pages.sought = Some((find, email.clone()));
        self.jobs.push(Job::FindSignInPage { find, email });
        find
    }

    /// Leaves the search under way, if any: its address changed.
    pub fn stop_finding_sign_in_page(&mut self) {
        if self.pages.sought.take().is_some() {
            self.jobs.push(Job::StopFindingSignInPage);
        }
    }

    /// The address whose page is being looked for.
    pub fn sign_in_page_sought(&self) -> Option<&str> {
        self.pages.sought.as_ref().map(|(_, e)| e.as_str())
    }

    /// The issuer found for `email`: `None` while it isn't known, `Some(None)` when its server
    /// announces none that can be proposed.
    pub fn sign_in_page(&self, email: &str) -> Option<Option<&str>> {
        self.page_answer(email).map(|a| a.issuer.as_deref())
    }

    /// Whether the page found for `email` is the only way in: its server takes no password.
    pub fn sign_in_page_alone(&self, email: &str) -> bool {
        self.page_answer(email).is_some_and(|a| a.issuer.is_some() && !a.password)
    }

    fn page_answer(&self, email: &str) -> Option<&Answer> {
        let email = email.trim().to_ascii_lowercase();
        self.pages.found.iter().find(|a| a.email == email)
    }

    /// The network layer's answer to search `find`: kept only when that one is still under way,
    /// for that address.
    pub(crate) fn sign_in_page_found(&mut self, find: u64, email: String, issuer: Option<String>, password: bool) {
        if self.pages.sought.as_ref() != Some(&(find, email.clone())) {
            return;
        }
        self.pages.sought = None;
        while self.pages.found.len() >= PAGES_MAX {
            self.pages.found.pop_front();
        }
        self.pages.found.push_back(Answer { email, issuer, password });
    }

    /// Leaves the account's check: nothing it says is heard any more, a page it waits for in the
    /// browser isn't, and a sign-in it made there goes.
    pub fn stop_account_check(&mut self) {
        if let Some(c) = self.account_check.take() {
            self.jobs.push(Job::StopCheck { check: c.check });
        }
    }
}
