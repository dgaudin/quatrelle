// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Someone brought in from a file who is in another account already, under the same identifier:
//! they get one of their own there. A command naming a contact by their identifier alone refuses
//! one that two share ([`Session::no_contact`]), and other programs may still take one for the
//! other. It's made from the file's, so that the file brought in again finds them.

use std::collections::{HashMap, HashSet};

use quatrelle_model::vcard::{Card, bare_uid};

use super::*;

/// What comes between a file's identifier and which of the accounts it is.
const AGAIN: &str = "-quatrelle-";

/// The file's identifier someone's own was made from, if it was.
fn first_uid(uid: &str) -> Option<&str> {
    let (first, n) = uid.rsplit_once(AGAIN)?;
    (!first.is_empty() && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).then_some(first)
}

/// The identifier someone came in from a file with the first time, whichever account they're from:
/// a file written from one account says who is in the other already.
pub(super) fn origin(uid: &str) -> &str {
    // (One suffix over another, from before this was looked at.)
    let mut uid = uid;
    while let Some(first) = first_uid(uid) {
        uid = first;
    }
    uid
}

impl Session {
    /// Gives each of `cards`, about to go in `account`, an identifier of their own when another
    /// account has theirs; the groups among them that name someone so follow.
    pub(super) fn own_uids(&self, account: &str, cards: &mut [Card]) {
        let elsewhere: HashSet<&str> =
            self.pim.iter().filter(|(a, _)| *a != account).flat_map(|(_, p)| p.cards.iter().map(|c| c.card.uid.as_str())).collect();
        // Those here already that a group of the file can name, then those given one now.
        let mut now: HashMap<String, String> = HashMap::new();
        let here = self.pim.get(account).map(|p| p.cards.as_slice()).unwrap_or_default();
        for uid in here.iter().map(|c| c.card.uid.as_str()) {
            if let Some(first) = first_uid(uid) {
                now.insert(bare_uid(first).to_lowercase(), uid.to_string());
            }
        }
        for card in cards.iter_mut() {
            let (uid, written) = (origin(card.uid.trim()), card.uid.trim());
            if uid.is_empty() || !elsewhere.contains(written) {
                continue;
            }
            let own = (2u32..).map(|n| format!("{uid}{AGAIN}{n}")).find(|own| !elsewhere.contains(own.as_str())).unwrap_or_default();
            now.insert(bare_uid(written).to_lowercase(), own.clone());
            card.uid = own;
        }
        if now.is_empty() {
            return;
        }
        for card in cards.iter_mut().filter(|c| c.is_group()) {
            card.members_follow(|uid| now.get(&uid.to_lowercase()).cloned());
        }
    }
}
