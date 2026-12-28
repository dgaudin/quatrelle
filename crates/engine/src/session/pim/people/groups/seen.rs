// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Who each contact group held when its people were last shown: a message or a meeting to it goes
//! straight away while they're the same, and stops when someone came in, or changed address,
//! since. Whoever has left stops nothing.
//!
//! What's hostile: a server's group, which can gain a member the person never chose, or one whose
//! address only looks like the one before; and the file, read within bounds. Only fingerprints of
//! the addresses are kept, in the account's folder ([`SEEN_DOC`]). Lost or unreadable, the people
//! are shown again.

use std::collections::HashSet;

use quatrelle_model::addr::group_ref;
use sha2::{Digest as _, Sha256};

use super::*;

/// An account's file of the groups shown.
pub(crate) const SEEN_DOC: &str = "groups-seen.json";
/// The largest one read.
const SEEN_BYTES: u64 = 2 << 20;
/// Most groups remembered in an account, and most people among them all: past either, those shown
/// longest ago go.
const MAX_SEEN: usize = 200;
const MAX_PEOPLE: usize = 20_000;
/// A fingerprint's length, in hexadecimal digits.
const PRINT: usize = 32;

/// The groups of an account shown, the latest last.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct SeenGroups {
    #[serde(default)]
    groups: Vec<SeenGroup>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct SeenGroup {
    /// The group's item id, as a field's entry has it.
    #[serde(default)]
    id: String,
    /// A fingerprint of each member's address.
    #[serde(default)]
    people: Vec<String>,
}

/// What a contact group opened for a sending has that the person hasn't seen in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GroupNews {
    /// Its people were never shown, as far as is known.
    First,
    /// These have come in since they were, or have another address.
    Added(Vec<Addressee>),
}

/// A member's fingerprint: of the address a message goes to, else (a group inside the group) of
/// its reference. Half a SHA-256: a server mustn't be able to find another address that passes for
/// one shown. Case aside in ASCII alone: `K` (the Kelvin sign) isn't `k`.
fn print(m: &Addressee) -> Option<String> {
    let address = m.address.trim().to_ascii_lowercase();
    let what = if !address.is_empty() {
        address
    } else if m.item_id.is_empty() {
        return None;
    } else {
        group_ref(&m.item_id)
    };
    Some(Sha256::digest(what.as_bytes()).iter().take(PRINT / 2).map(|b| format!("{b:02x}")).collect())
}

fn is_print(p: &str) -> bool {
    p.len() == PRINT && p.bytes().all(|b| b.is_ascii_hexdigit())
}

impl SeenGroups {
    /// As read from its file: what isn't one of its entries left out, and the caps kept.
    fn checked(mut self) -> SeenGroups {
        self.groups.retain(|g| valid_item_id(&g.id));
        for g in &mut self.groups {
            g.people.retain(|p| is_print(p));
        }
        self.within_caps();
        self
    }

    fn within_caps(&mut self) {
        let over = self.groups.len().saturating_sub(MAX_SEEN);
        self.groups.drain(..over);
        let mut people = 0usize;
        let kept = self.groups.iter().rev().take_while(|g| {
            people = people.saturating_add(g.people.len());
            people <= MAX_PEOPLE
        });
        let over = self.groups.len().saturating_sub(kept.count());
        self.groups.drain(..over);
    }

    /// The people of group `id` when it was last shown.
    fn of(&self, id: &str) -> Option<&SeenGroup> {
        self.groups.iter().rev().find(|g| g.id == id)
    }
}

impl Session {
    /// An account's groups shown, read from its file the first time (one that can't be read is
    /// none: they are shown again).
    fn seen_groups(&mut self, account: &str) -> &mut SeenGroups {
        if !self.people.seen_groups.contains_key(account) {
            let read = self.store.as_ref().map(|s| s.load_account_doc_within::<SeenGroups>(account, SEEN_DOC, SEEN_BYTES));
            let doc = match read {
                Some(Ok(doc)) => doc.checked(),
                Some(Err(e)) => {
                    log::warn!("{account}: the contact groups shown couldn't be read, shown again: {e}");
                    SeenGroups::default()
                }
                None => SeenGroups::default(),
            };
            self.people.seen_groups.insert(account.to_string(), doc);
        }
        self.people.seen_groups.entry(account.to_string()).or_default()
    }

    /// What `members`, those of `account`'s contact group `who` now, have that the person hasn't
    /// been shown (`None`: nothing, a message can go to them).
    pub fn group_news(&mut self, account: &str, who: &Addressee, members: &[Addressee]) -> Option<GroupNews> {
        let Some(seen) = self.seen_groups(account).of(&who.item_id) else { return Some(GroupNews::First) };
        let seen: HashSet<&str> = seen.people.iter().map(String::as_str).collect();
        // One with no address and no reference is sent nothing: nothing to say of them.
        let added: Vec<Addressee> = members.iter().filter(|m| print(m).is_some_and(|p| !seen.contains(p.as_str()))).cloned().collect();
        (!added.is_empty()).then_some(GroupNews::Added(added))
    }

    /// `account`'s contact group `who` is on screen with `members`, every one of them: what's
    /// shown next is told against these alone. Nothing but the window says so, never a command.
    pub fn group_shown(&mut self, account: &str, who: &Addressee, members: &[Addressee]) {
        if self.account(account).is_none() || !valid_item_id(&who.item_id) {
            return;
        }
        let mut there = HashSet::new();
        let people: Vec<String> = members.iter().filter_map(print).filter(|p| there.insert(p.clone())).take(MAX_PEOPLE).collect();
        let doc = self.seen_groups(account);
        // The same, and the latest already: the file says it.
        if doc.groups.last().is_some_and(|g| g.id == who.item_id && g.people == people) {
            return;
        }
        doc.groups.retain(|g| g.id != who.item_id);
        doc.groups.push(SeenGroup { id: who.item_id.clone(), people });
        doc.within_caps();
        self.save_seen_groups(account);
    }

    /// The group whose card `who` names is on screen with exactly these addresses
    /// ([`Session::group_shown`]).
    pub fn group_shown_with(&mut self, who: &str, addresses: &[String]) {
        let Some(g) = self.kept_group(who) else { return };
        let members: Vec<Addressee> = addresses.iter().map(|a| Addressee::new("", a.as_str(), AddresseeKind::Unknown)).collect();
        self.group_shown(&g.account, &g.who, &members);
    }

    /// The groups made here that a sync has just put on their server go by their item's id now:
    /// what was shown of them stays known.
    pub(crate) fn seen_groups_follow(&mut self, account: &str) {
        let renamed: Vec<(String, String)> = self
            .pim
            .get(account)
            .map(|p| {
                let theirs = p.cards.iter().filter(|c| on_its_server(c) && c.card.is_group());
                let were = |c: &StoredCard| [local_ref(&c.card.uid), placed_ref(account, &c.book, &c.card.uid)];
                theirs
                    .flat_map(|c| were(c).into_iter().flatten().filter_map(|was| Some((was, c.href.strip_prefix("contact:")?.to_string()))))
                    .collect()
            })
            .unwrap_or_default();
        if renamed.is_empty() {
            return;
        }
        let doc = self.seen_groups(account);
        let mut changed = false;
        for (was, now) in renamed.into_iter().filter(|(_, now)| valid_item_id(now)) {
            if doc.of(&now).is_none()
                && let Some(g) = doc.groups.iter_mut().find(|g| g.id == was)
            {
                g.id = now;
                changed = true;
            }
        }
        if changed {
            self.save_seen_groups(account);
        }
    }

    fn save_seen_groups(&self, account: &str) {
        let (Some(store), Some(doc)) = (&self.store, self.people.seen_groups.get(account)) else { return };
        if let Err(e) = store.save_account_doc(account, SEEN_DOC, doc) {
            log::warn!("{account}: the contact groups shown couldn't be kept: {e}");
        }
    }
}
