// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the Nextcloud window shows: a folder's files, the recent ones, the favorites, and those
//! found by their name across all the folders; the files chosen in it, wherever they were seen;
//! and how it opens next time.
//!
//! What is typed is asked of the server one search at a time, whoever types how fast: the last one
//! waits for the one on its way, in the place of those typed between. Bounded: [`LISTINGS_MAX`]
//! listings of places, two searches answered or on their way and one that waits, [`PATHS_MAX`]
//! files chosen.

use quatrelle_model::job::cloud::{CloudEntry, Listing, NO_SEARCH, Place, View, search_term};

use super::*;

/// The most places listed kept for the window (the searches apart): past it, the oldest goes.
pub const LISTINGS_MAX: usize = 8;

/// How long a place asked for is waited for, in seconds: longer than the network gives it. Past it,
/// it is asked for again as if it had never been (its answer was lost with what was to bring it).
const WAIT_MAX: i64 = 180;

/// A place listed for the window, by the number of its ask: `listing` and `error` both empty
/// while it's on its way.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listed {
    pub account: String,
    pub of: Place,
    pub listing: Option<Listing>,
    pub error: Option<String>,
}

impl Listed {
    /// Neither listed nor refused yet.
    pub fn is_waiting(&self) -> bool {
        self.listing.is_none() && self.error.is_none()
    }

    fn is_search(&self) -> bool {
        matches!(self.of, Place::Named(_))
    }
}

/// The searches by name asked of the server.
#[derive(Debug, Default)]
pub(crate) struct Searches {
    /// The one on its way.
    going: Option<u64>,
    /// The one that goes once it is answered.
    next: Option<u64>,
    /// The accounts whose server has no search ([`NO_SEARCH`]), until it is looked at again.
    none: std::collections::BTreeSet<String>,
}

/// The view read from disk: one this version doesn't know is the first.
pub(in crate::session) fn lenient_view<'de, D: serde::Deserializer<'de>>(d: D) -> Result<View, D::Error> {
    Ok(serde_json::Value::deserialize(d)?.as_str().and_then(View::from_code).unwrap_or_default())
}

pub(in crate::session) fn is_first_view(v: &View) -> bool {
    *v == View::default()
}

impl Session {
    /// List the folder `path` of `account`'s Nextcloud: its ask, whose [`Listed`] the window
    /// reads.
    pub(crate) fn cloud_list(&mut self, account: &str, path: &str) -> Result<u64, CmdError> {
        if !links::valid_cloud_path(path, true) {
            return Err(CmdError::Params("`path` is a folder's path from the root (`/` or `/Folder`)".into()));
        }
        self.cloud_ask(account, Place::Folder(path.to_string()))
    }

    /// List what is found across all the folders of `account`'s Nextcloud (the recent files, the
    /// favorites, or what is called `text`): its ask, as [`cloud_list`](Self::cloud_list)'s.
    /// `again`: of a server that said it has no search, too.
    pub(crate) fn cloud_find(&mut self, account: &str, what: &str, text: Option<&str>, again: bool) -> Result<u64, CmdError> {
        if again {
            self.cloud.searches.none.remove(account);
        }
        let of = match what {
            "recent" => Place::Recent,
            "favorites" => Place::Favorites,
            "name" => {
                let term = text.and_then(search_term);
                Place::Named(term.ok_or_else(|| CmdError::Params("`text` is 2 to 100 characters of a file's name".into()))?)
            }
            _ => return Err(CmdError::Params("`what` is \"recent\", \"favorites\" or \"name\"".into())),
        };
        self.cloud_ask(account, of)
    }

    /// Whether `account`'s Nextcloud can look for files across the folders, as far as is known.
    pub fn cloud_searches(&self, account: &str) -> bool {
        !self.cloud.searches.none.contains(account)
    }

    /// `account`'s server was looked at again: it may have a search now.
    pub(in crate::session) fn cloud_looked_at(&mut self, account: &str) {
        self.cloud.searches.none.remove(account);
    }

    /// Whether the listing `ask`, still waited for, was asked too long ago to be answered: it is
    /// to be asked for again.
    pub fn cloud_lost(&self, ask: u64) -> bool {
        self.cloud.listings.get(&ask).is_some_and(Listed::is_waiting) && self.cloud.searches.next != Some(ask) && !self.cloud_awaited(ask)
    }

    /// Keep the listings `keep` keeps: what was asked for the others is waited for no more.
    fn cloud_keep_listings(&mut self, keep: impl Fn(u64, &Listed) -> bool) {
        let c = &mut self.cloud;
        c.listings.retain(|ask, l| keep(*ask, l));
        c.asks.retain(|ask, asked| !matches!(asked, Asked::List { .. }) || c.listings.contains_key(ask));
    }

    /// Ask for `of`, unless it is on its way already.
    fn cloud_ask(&mut self, account: &str, of: Place) -> Result<u64, CmdError> {
        let config = self.cloud_account(account)?;
        if !self.cloud_searches(account) && matches!(of, Place::Recent | Place::Named(_)) {
            return Err(CmdError::Disabled("this Nextcloud server doesn't offer to search for files".into()));
        }
        let search = matches!(of, Place::Named(_));
        if let Some(lost) = self.cloud.searches.going.filter(|ask| !self.cloud_awaited(*ask)) {
            // Its answer is lost: the one that waited for it goes, unless another takes its place.
            self.cloud_keep_listings(|ask, _| ask != lost);
            self.cloud.searches.going = None;
            let next = self.cloud.searches.next.and_then(|ask| self.cloud.listings.get(&ask));
            if !search || next.is_some_and(|l| l.account == account && l.of == of) {
                self.cloud_next_search(None);
            }
        }
        let mut same = self.cloud.listings.iter().filter(|(_, l)| l.is_waiting() && l.account == account && l.of == of);
        let waiting = same.find(|(ask, _)| self.cloud_awaited(**ask)).map(|(ask, _)| *ask);
        if let Some(ask) = waiting {
            // What was typed after it is wanted no more.
            if search && self.cloud.searches.next != Some(ask) {
                self.cloud_drop_next();
            }
            return Ok(ask);
        }
        self.cloud_make_room(search);
        if self.cloud.asks.len() >= ASKS_MAX {
            return Err(CmdError::Disabled("too much is waiting for Nextcloud: wait for it to answer".into()));
        }
        let ask = self.fresh_id();
        self.cloud.listings.insert(ask, Listed { account: account.to_string(), of: of.clone(), listing: None, error: None });
        self.cloud.asks.insert(ask, Asked::List { account: account.to_string(), since: self.clock.now });
        if search {
            if self.cloud.searches.going.is_some() {
                self.cloud.searches.next = Some(ask);
                return Ok(ask);
            }
            self.cloud.searches.going = Some(ask);
        }
        self.push_job(Job::Cloud { job: cloud::Job::List { ask, account: config, of } });
        Ok(ask)
    }

    /// Whether the listing `ask` may still be answered: asked less than [`WAIT_MAX`] ago.
    fn cloud_awaited(&self, ask: u64) -> bool {
        matches!(self.cloud.asks.get(&ask), Some(Asked::List { since, .. }) if self.clock.now.saturating_sub(*since) < WAIT_MAX)
    }

    /// The search that waits is forgotten: another takes its place.
    fn cloud_drop_next(&mut self) {
        if let Some(ask) = self.cloud.searches.next.take() {
            self.cloud.listings.remove(&ask);
            self.cloud.asks.remove(&ask);
        }
    }

    /// Room for one more place listed, or one more search: the searches never push out the folder
    /// they were typed over.
    fn cloud_make_room(&mut self, search: bool) {
        if search {
            self.cloud_drop_next();
            // The last one answered stays shown until the next is.
            let going = self.cloud.searches.going;
            let shown = self.cloud.listings.iter().rev().find(|(_, l)| l.is_search() && !l.is_waiting()).map(|(ask, _)| *ask);
            self.cloud_keep_listings(|ask, l| !l.is_search() || Some(ask) == going || Some(ask) == shown);
            return;
        }
        while self.cloud.listings.values().filter(|l| !l.is_search()).count() >= LISTINGS_MAX {
            let Some(old) = self.cloud.listings.iter().find(|(_, l)| !l.is_search()).map(|(ask, _)| *ask) else { break };
            self.cloud.listings.remove(&old);
            self.cloud.asks.remove(&old);
        }
    }

    /// The worker's word on what was asked: taken only for an ask of that account. A search
    /// answered lets the one that waits go.
    pub(super) fn cloud_listed(&mut self, ask: u64, account: &str, result: Result<Listing, NextcloudError>) {
        if self.cloud.searches.going == Some(ask) {
            self.cloud.searches.going = None;
            self.cloud_next_search(result.as_ref().err());
        }
        if !self.cloud_answer(ask, account) {
            return;
        }
        let Some(l) = self.cloud.listings.get_mut(&ask).filter(|l| l.account == account) else { return };
        match result {
            Ok(listing) => {
                l.listing = Some(listing);
                // The same place as it was before is of no more use.
                let of = l.of.clone();
                self.cloud_keep_listings(|a, l| a >= ask || l.account != account || l.of != of);
            }
            Err(e) => {
                let no_search = matches!(&e, NextcloudError::Failed(why) if why == NO_SEARCH);
                l.error = Some(said(&e));
                if no_search {
                    self.cloud.searches.none.insert(account.to_string());
                }
            }
        }
    }

    /// The search that waited goes, unless it can't any more (`why`: the one before failed).
    fn cloud_next_search(&mut self, why: Option<&NextcloudError>) {
        let Some(ask) = self.cloud.searches.next.take() else { return };
        let Some((account, of)) = self.cloud.listings.get(&ask).filter(|l| l.is_waiting()).map(|l| (l.account.clone(), l.of.clone())) else { return };
        let no_search = why.filter(|e| matches!(e, NextcloudError::Failed(why) if why == NO_SEARCH));
        match (no_search, self.cloud_account(&account)) {
            (None, Ok(config)) => {
                self.cloud.searches.going = Some(ask);
                // Waited for from now on.
                self.cloud.asks.insert(ask, Asked::List { account, since: self.clock.now });
                self.push_job(Job::Cloud { job: cloud::Job::List { ask, account: config, of } });
            }
            (no_search, _) => {
                self.cloud.asks.remove(&ask);
                let why = no_search.map_or_else(|| NextcloudError::SignIn.to_string(), said);
                if let Some(l) = self.cloud.listings.get_mut(&ask) {
                    l.error = Some(why);
                }
            }
        }
    }

    /// Keep what is known of the files `paths` of `account`, chosen in the window: their size and
    /// rights are still known when they're attached, whatever was listed since. A path nothing
    /// told of is left out.
    pub(crate) fn cloud_pick(&mut self, account: &str, paths: &[String]) -> CmdResult {
        if paths.len() > PATHS_MAX {
            return Err(CmdError::Params(format!("`paths` holds at most {PATHS_MAX} files")));
        }
        let known: Vec<CloudEntry> = paths.iter().filter_map(|p| self.cloud_entry(account, p)).cloned().collect();
        let count = known.len();
        self.cloud.picked = known.into_iter().map(|e| (account.to_string(), e)).collect();
        Ok(json!({ "picked": count }))
    }

    /// Keep `view` as the one the window opens on next time.
    pub(crate) fn cloud_keep_view(&mut self, view: &str) -> CmdResult {
        let view = View::from_code(view).ok_or_else(|| CmdError::Params("`view` is \"recent\", \"favorites\" or \"files\"".into()))?;
        self.prefs.cloud_view = view;
        Ok(json!({ "view": view.code() }))
    }
}
