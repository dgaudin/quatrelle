// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A contact group's members: those its card holds, each contact or group it names looked up in
//! its account's address books, groups inside groups opened once each (they can loop); and what
//! changed here laid over what an Exchange server answers.

use std::collections::{HashMap, HashSet};

use quatrelle_model::vcard::{GroupMember, MAX_GROUP_MEMBERS, bare_uid, member_changes, member_name, plain_address};

use super::*;
use crate::session::scheduling::Fetched;
use crate::{Expansion, MAX_SHOWN_MEMBERS};

/// The most members looked at to open one group, those of the groups inside it included.
const MAX_STEPS: usize = 4 * MAX_GROUP_MEMBERS;

/// A group's members as its card has them, the groups inside it opened.
#[derive(Default)]
pub(super) struct Opened {
    /// Those with an address, each once.
    pub people: Vec<EmailAddress>,
    /// Members nothing here can read, or whose card isn't here, or past what's opened.
    pub unread: usize,
    /// Of those, the members that are in the way whatever is done: a card no longer here, a kind
    /// nothing here can read.
    pub lost: usize,
    /// Contacts without an address.
    pub bare: usize,
}

impl Opened {
    fn lose_one(&mut self) {
        self.unread = self.unread.saturating_add(1);
        self.lost = self.lost.saturating_add(1);
    }
}

/// A member as its group's window lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GroupRow {
    pub name: String,
    /// Their address (empty: a contact without one, a group inside the group, a member that
    /// can't be read).
    pub address: String,
    /// What `group.update` takes to remove them (empty: they can't be here).
    pub key: String,
    /// A contact group itself, inside this one.
    pub group: bool,
}

/// What's known of a group's members.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GroupPeople {
    pub rows: Vec<GroupRow>,
    /// Being asked of the server.
    pub loading: bool,
    /// Why the server's couldn't be had.
    pub failed: Option<String>,
    /// How many members more the group has than `rows` (0 with `more`: some, how many isn't
    /// known). They stay in the group whatever changes here.
    pub hidden: usize,
    pub more: bool,
}

/// The first of a contact's addresses that is one.
fn address_of(c: &Card) -> Option<&str> {
    c.emails.iter().map(|e| e.value.trim()).find(|e| plain_address(e))
}

/// The key a member is removed by.
pub(super) fn member_key(m: &GroupMember) -> String {
    match m {
        GroupMember::Address(a) => a.email.clone(),
        GroupMember::Card(uid) => format!("urn:uuid:{uid}"),
        GroupMember::Unread(v) => v.clone(),
    }
}

impl Session {
    /// `account`'s cards by their uid as a group of `book` names them (the prefix off, any case):
    /// its own book's first, of two that have one uid.
    pub(super) fn cards_by_uid(&self, account: &str, book: &str) -> HashMap<String, &Card> {
        let Some(p) = self.pim.get(account) else { return HashMap::new() };
        let (own, others): (Vec<_>, Vec<_>) = p.cards.iter().partition(|c| c.book == book);
        others.into_iter().chain(own).map(|c| (bare_uid(&c.card.uid).to_lowercase(), &c.card)).collect()
    }

    /// `group` of `book` in `account` opened, in its order: each group inside it where it stands,
    /// once.
    pub(super) fn opened(&self, account: &str, book: &str, group: &Card) -> Opened {
        let mut out = Opened { unread: usize::from(group.members_left_out), ..Default::default() };
        let mut cards: Option<HashMap<String, &Card>> = None;
        let mut visited: HashSet<String> = HashSet::from([bare_uid(&group.uid).to_lowercase()]);
        let mut there: HashSet<String> = HashSet::new();
        let mut steps = 0usize;
        // The groups being read, the innermost last.
        let mut open = vec![group.group_members().into_iter()];
        while let Some(at) = open.last_mut() {
            let Some(m) = at.next() else {
                open.pop();
                continue;
            };
            steps = steps.saturating_add(1);
            if steps > MAX_STEPS {
                out.unread = out.unread.saturating_add(1);
                break;
            }
            match m {
                GroupMember::Address(a) => {
                    if there.insert(a.email.to_lowercase()) {
                        out.people.push(a);
                    }
                }
                GroupMember::Unread(_) => out.lose_one(),
                GroupMember::Card(uid) => {
                    let key = uid.to_lowercase();
                    match cards.get_or_insert_with(|| self.cards_by_uid(account, book)).get(&key).copied() {
                        None => out.lose_one(),
                        Some(c) if c.is_group() => {
                            if visited.insert(key) {
                                out.unread = out.unread.saturating_add(usize::from(c.members_left_out));
                                open.push(c.group_members().into_iter());
                            }
                        }
                        Some(c) => match address_of(c) {
                            Some(e) if there.insert(e.to_lowercase()) => out.people.push(EmailAddress::new(member_name(&c.display(), e), e)),
                            Some(_) => {}
                            None => out.bare = out.bare.saturating_add(1),
                        },
                    }
                }
            }
        }
        out
    }

    /// The group `who` names ([`Session::stored_card`]) opened, when it's one expanded here: its
    /// people with an address, and the group's name for each it has none for; `None` for one its
    /// Exchange server says the members of.
    pub(crate) fn opened_here(&self, who: &str) -> Option<(Vec<EmailAddress>, Vec<String>)> {
        let (account, stored) = self.stored_card(who)?;
        if on_its_server(stored) {
            return None;
        }
        let o = self.opened(account, &stored.book, &stored.card);
        let unsaid = o.bare.saturating_add(o.unread);
        Some((o.people, std::iter::repeat_n(stored.card.display(), unsaid).collect()))
    }

    /// The members of `account`'s group `named` ([`local_card`]), for one that's expanded here.
    pub(crate) fn expanded_here(&self, account: &str, named: &str) -> Fetched<Expansion> {
        let Some((_, c)) = self.group_here(Some(account), named) else {
            return Fetched::Failed("this contact group is no longer here".into());
        };
        // Sent to Exchange since it was put in the field: its members are the server's now.
        if on_its_server(c) {
            return Fetched::Failed("this contact group is on its server now: choose it again".into());
        }
        let o = self.opened(account, &c.book, &c.card);
        let total = o.people.len().saturating_add(o.unread);
        // Said for what they are when they're all that's missing.
        let unreadable = if o.lost == o.unread && o.people.len() <= MAX_SHOWN_MEMBERS { o.lost } else { 0 };
        let mut members: Vec<Addressee> = o
            .people
            .into_iter()
            .take(MAX_SHOWN_MEMBERS)
            .map(|a| {
                let kind = self.kind_lower(Some(account), &a.email.to_lowercase());
                Addressee::new(a.name, a.email, kind)
            })
            .collect();
        members.iter_mut().for_each(plain_member);
        Fetched::Ready(Expansion { more: total > members.len(), total, unreadable, members })
    }

    /// Whose address books or directory expand `who`, asked from `account`: a contact group's own
    /// account, else the directory asked ([`Session::directory_account`]).
    pub fn expansion_home(&self, account: Option<&str>, who: &Addressee) -> Option<String> {
        if who.kind != AddresseeKind::ContactGroup {
            return self.directory_account(account);
        }
        // One expanded here. A reference from before a second group had its uid names neither, the
        // account's own no more than the other: it's to be chosen again.
        if let Some(named) = local_card(&who.item_id) {
            return self.group_here(None, &named).map(|(a, _)| a.to_string());
        }
        let has = |p: &quatrelle_model::pim::Pim| p.cards.iter().any(|c| c.href.strip_prefix("contact:") == Some(who.item_id.as_str()));
        if let Some(a) = account.filter(|a| self.pim.get(*a).is_some_and(has)) {
            return Some(a.to_string());
        }
        self.pim_in_order(None).into_iter().find(|(_, p)| has(p)).map(|(a, _)| a.to_string()).or_else(|| self.directory_account(account))
    }

    /// What's to send of `account`'s Exchange group `item_id` laid over the members its server
    /// answered: those taken out here gone, those added here in.
    pub(crate) fn overlay_group(&self, account: &str, item_id: &str, members: &mut Vec<Addressee>) {
        let Some(p) = self.pim.get(account) else { return };
        let Some(c) = p.cards.iter().find(|c| c.dirty && c.href.strip_prefix("contact:") == Some(item_id)) else { return };
        let Some(base) = p.card_bases.get(&c.href) else { return };
        let (add, remove) = member_changes(&base.card, &c.card);
        members.retain(|m| !remove.iter().any(|r| r.eq_ignore_ascii_case(&m.address)));
        for a in add {
            if !members.iter().any(|m| m.address.eq_ignore_ascii_case(&a.email)) {
                members.push(Addressee::new(a.name, a.email, AddresseeKind::Unknown));
            }
        }
    }

    /// The versions of `account`'s Exchange groups, by their item's reference.
    pub(crate) fn group_versions(&self, account: &str) -> HashMap<String, (String, bool)> {
        let Some(p) = self.pim.get(account) else { return HashMap::new() };
        p.cards
            .iter()
            .filter(|c| on_its_server(c) && c.card.is_group())
            .map(|c| (c.href.trim_start_matches("contact:").to_string(), (c.etag.clone(), c.dirty)))
            .collect()
    }

    /// The members known of the groups that changed since `were` ([`Session::group_versions`])
    /// are let go: asked again when wanted.
    pub(crate) fn forget_changed_groups(&mut self, account: &str, were: &HashMap<String, (String, bool)>) {
        let now = self.group_versions(account);
        for (id, _) in were.iter().filter(|(id, v)| now.get(*id) != Some(*v)) {
            self.forget_expansion(account, id);
        }
    }

    /// What's known of a group's members, asked of its server when it isn't (once).
    pub fn group_people(&mut self, who: &str) -> Result<GroupPeople, CmdError> {
        let (account, c) = self.stored_card(who).filter(|(_, c)| c.card.is_group()).ok_or_else(|| self.no_group(who))?;
        if !on_its_server(c) {
            return Ok(self.rows_here(account, &c.book, &c.card));
        }
        let (account, group) = (account.to_string(), self.kept_group(who));
        let who = group.map(|g| g.who).ok_or_else(|| CmdError::Disabled("this contact group can't be asked for its members".into()))?;
        self.people_expand(Some(&account), &who)?;
        Ok(match self.expansion_now(&account, &who) {
            Some(Fetched::Ready(x)) => GroupPeople {
                rows: x
                    .members
                    .iter()
                    .map(|m| GroupRow {
                        name: m.name.clone(),
                        address: m.address.clone(),
                        key: m.address.clone(),
                        group: m.kind == AddresseeKind::ContactGroup,
                    })
                    .collect(),
                hidden: x.total.saturating_sub(x.members.len()),
                more: x.more,
                ..Default::default()
            },
            Some(Fetched::Failed(e)) => GroupPeople { failed: Some(e.clone()), ..Default::default() },
            _ => GroupPeople { loading: true, ..Default::default() },
        })
    }

    /// The members of a group whose card has them, one line each: a group inside it is one line.
    fn rows_here(&self, account: &str, book: &str, group: &Card) -> GroupPeople {
        let cards = self.cards_by_uid(account, book);
        let rows = group
            .group_members()
            .iter()
            .map(|m| {
                let key = member_key(m);
                match m {
                    GroupMember::Address(a) => GroupRow { name: a.name.clone(), address: a.email.clone(), key, group: false },
                    GroupMember::Card(uid) => match cards.get(&uid.to_lowercase()) {
                        Some(c) => {
                            let address = if c.is_group() { "" } else { address_of(c).unwrap_or_default() };
                            GroupRow { name: member_name(&c.display(), address), address: address.to_string(), key, group: c.is_group() }
                        }
                        None => GroupRow { key, ..Default::default() },
                    },
                    GroupMember::Unread(_) => GroupRow { key, ..Default::default() },
                }
            })
            .collect();
        GroupPeople { rows, more: group.members_left_out, ..Default::default() }
    }
}

/// A member as it can be shown and written to: a name that doesn't deceive, an address that is
/// one (else none: nothing is sent to it).
pub(crate) fn plain_member(m: &mut Addressee) {
    if !m.address.is_empty() && !plain_address(m.address.trim()) {
        m.address.clear();
    }
    m.name = member_name(&m.name, m.address.trim());
}
