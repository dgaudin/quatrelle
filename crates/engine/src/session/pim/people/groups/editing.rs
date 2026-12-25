// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A contact group made, changed and copied. Its members stay lines of its card where the card
//! holds them. On an Exchange server they're the server's: the card holds only what changed here
//! since the server last had it, against [`Pim::card_bases`], and the next sync adds and takes
//! out those members alone, whatever else the group has.
//!
//! Microsoft 365 keeps no contact groups an app can reach: one made in such an account stays on
//! this computer, in a book of its own ([`GROUPS_BOOK`]).

use quatrelle_model::pim::{BookInfo, CardBase, GROUPS_BOOK, is_local_book, plain_name};
use quatrelle_model::vcard::{GroupMember, MAX_GROUP_MEMBERS, plain_address};

use super::members::member_key;
use super::*;
use crate::session::scheduling::Fetched;

/// The longest name of a contact group, and its longest note, in characters.
pub const MAX_GROUP_NAME: usize = 255;
pub const MAX_GROUP_NOTE: usize = 10_000;

/// What `group.update` changes; what's `None` or empty stays.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GroupChange {
    pub name: Option<String>,
    pub note: Option<String>,
    pub add: Vec<EmailAddress>,
    /// The members to take out: an address, or a row's key ([`super::GroupRow::key`]).
    pub remove: Vec<String>,
}

const NOT_HERE: &str = "a member of this contact group isn't on this computer or has no address: it would be left out";
const MICROSOFT: &str = "Microsoft 365 gives apps no contact groups: this one stays on this computer";
const TOO_MANY: &str = "this contact group has more members than are read here: changed here, it would lose them";

fn typed_name(name: &str) -> Result<String, CmdError> {
    let out = plain_name(name);
    if out.is_empty() {
        return Err(CmdError::Params("a contact group needs a name".into()));
    }
    if out.chars().count() > MAX_GROUP_NAME {
        return Err(CmdError::Params(format!("a contact group's name is at most {MAX_GROUP_NAME} characters")));
    }
    Ok(out)
}

fn typed_note(note: &str) -> Result<String, CmdError> {
    let note: String = note.replace("\r\n", "\n").chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).collect();
    if note.chars().count() > MAX_GROUP_NOTE {
        return Err(CmdError::Params(format!("a contact group's note is at most {MAX_GROUP_NOTE} characters")));
    }
    Ok(note.trim_end().to_string())
}

/// Every one of `who` can be a member, and there aren't too many.
fn check_members(there: usize, who: &[EmailAddress]) -> Result<(), CmdError> {
    if let Some(bad) = who.iter().find(|a| !plain_address(a.email.trim())) {
        return Err(CmdError::Params(format!("`{}` is not an email address", plain_name(&bad.email))));
    }
    if there.saturating_add(who.len()) > MAX_GROUP_MEMBERS {
        return Err(CmdError::Params(format!("a contact group has at most {MAX_GROUP_MEMBERS} members")));
    }
    Ok(())
}

/// A group's card renamed, its name's parts too when they were its name (vCard 3's writers put
/// it there).
fn rename(c: &mut Card, name: String) {
    let was = c.display();
    for part in [&mut c.family, &mut c.given] {
        if !part.is_empty() && *part == was {
            part.clone_from(&name);
        }
    }
    c.name = name;
}

impl Session {
    /// The address book a card made in `account` goes in: `wanted`, or where new contacts go; a
    /// group of a Microsoft 365 account, one of this computer's.
    pub(in crate::session::pim) fn book_for(&mut self, account: &str, card: &Card, wanted: Option<&str>) -> Result<String, CmdError> {
        let microsoft = self.book_server(account) == Some(BookServer::Microsoft365);
        let p = self.pim_mut(account);
        let book = match wanted {
            Some(b) => p.books.iter().find(|x| x.id == b).ok_or_else(|| CmdError::Params(format!("no address book `{b}`")))?,
            None => p.default_book().ok_or_else(|| CmdError::Disabled("no address book to add to".into()))?,
        };
        if book.read_only {
            return Err(CmdError::Disabled(BookRefusal::Shared.reason().into()));
        }
        let book = book.id.clone();
        if !(microsoft && card.is_group()) || is_local_book(&book) && wanted.is_some() {
            return Ok(book);
        }
        if !p.books.iter().any(|b| b.id == GROUPS_BOOK) {
            p.books.push(BookInfo { id: GROUPS_BOOK.into(), name: "Groups on this computer".into(), ..Default::default() });
        }
        Ok(GROUPS_BOOK.into())
    }

    /// A new contact group, in `book` of `account` (where new contacts go when none).
    pub fn create_group(&mut self, account: Option<&str>, book: Option<&str>, name: &str, note: &str, members: &[EmailAddress]) -> CmdResult {
        let (name, note) = (typed_name(name)?, typed_note(note)?);
        check_members(0, members)?;
        let mut card = Card { name, note, ..Default::default() };
        card.mark_group();
        let added = card.add_members(members);
        let mut made = self.create_card_in(account, book, card)?;
        made["members"] = serde_json::json!(added);
        Ok(made)
    }

    /// Why a contact group can't be changed here (`None`: it can).
    pub fn group_change_refused(&self, uid: &str) -> Option<&'static str> {
        let (account, c) = self.stored_card(uid)?;
        if self.person_read_only(uid) {
            return Some(BookRefusal::Shared.reason());
        }
        if c.card.members_left_out {
            return Some(TOO_MANY);
        }
        // Changed by a version that didn't keep how the server had it.
        let unsent = c.dirty && on_its_server(c) && !self.pim.get(account).is_some_and(|p| p.card_bases.contains_key(&c.href));
        unsent.then_some("a change to this contact is still being sent: try again after the next sync")
    }

    /// Change a contact group: its name, its note, members added and taken out.
    pub fn update_group(&mut self, uid: &str, change: GroupChange) -> CmdResult {
        let (account, stored) =
            self.stored_card(uid).filter(|(_, c)| c.card.is_group()).ok_or_else(|| CmdError::Params(format!("no contact group `{uid}`")))?;
        if let Some(why) = self.group_change_refused(uid) {
            return Err(CmdError::Disabled(why.into()));
        }
        let name = change.name.as_deref().map(typed_name).transpose()?;
        let note = change.note.as_deref().map(typed_note).transpose()?;
        check_members(stored.card.group_members().len(), &change.add)?;
        let theirs = on_its_server(stored);
        let account = account.to_string();
        // The members taken out, an address as typed also being that of a card the group names.
        let gone: Vec<GroupMember> = if theirs {
            if let Some(bad) = change.remove.iter().find(|r| !plain_address(r.trim())) {
                return Err(CmdError::Params(format!("`{}` is not a member's address", plain_name(bad))));
            }
            Vec::new()
        } else {
            let rows = self.group_people(uid)?.rows;
            let members = stored_members(self, uid);
            members
                .into_iter()
                .zip(rows)
                .filter(|(m, row)| {
                    let mut named = change.remove.iter().map(|r| r.trim()).filter(|r| !r.is_empty());
                    named.any(|r| r.eq_ignore_ascii_case(&member_key(m)) || r.eq_ignore_ascii_case(&row.address))
                })
                .map(|(m, _)| m)
                .collect()
        };
        let p = self.pim_mut(&account);
        let Some(c) = p.cards.iter_mut().find(|c| c.card.uid == uid) else { return Err(CmdError::Params(format!("no contact group `{uid}`"))) };
        let remote = !is_local_book(&c.book);
        let before = c.card.clone();
        // As the server has it, kept from the first change not yet sent.
        if remote && !c.dirty && !c.href.is_empty() {
            p.card_bases.insert(c.href.clone(), CardBase { book: c.book.clone(), card: c.card.clone() });
        }
        if let Some(name) = name {
            rename(&mut c.card, name);
        }
        if let Some(note) = note {
            c.card.note = note;
        }
        if theirs {
            // One taken out here that the card doesn't know is the server's: kept in the base,
            // it's a member it had.
            let was = |r: &str| r.trim().to_lowercase();
            c.card.remove_members(|m| matches!(m, GroupMember::Address(a) if change.remove.iter().any(|r| was(r) == a.email.to_lowercase())));
            if let Some(base) = p.card_bases.get_mut(&c.href) {
                for r in &change.remove {
                    base.card.add_member(&EmailAddress::new("", r.trim()));
                }
                // One put back that was taken out here is a member it still has.
                c.card.add_members(&change.add);
            }
        } else {
            c.card.remove_members(|m| gone.contains(m));
            c.card.add_members(&change.add);
        }
        let changed = c.card != before || theirs && !change.remove.is_empty();
        c.dirty |= remote && changed;
        let item = c.href.strip_prefix("contact:").map(str::to_string);
        if let Some(id) = item {
            self.change_expansion(&account, &id, &change);
        }
        if changed {
            self.after_pim_change(&account, remote);
        }
        Ok(serde_json::json!({"uid": uid}))
    }

    /// A contact group copied to `book` of `account` (its own account when none), as a group of
    /// its own there. Its members go by their addresses, except within one account, whose cards
    /// a member can name. Refused rather than made without a member.
    pub fn copy_group(&mut self, uid: &str, account: Option<&str>, book: &str) -> CmdResult {
        let (from, card) = self
            .stored_card(uid)
            .filter(|(_, c)| c.card.is_group())
            .map(|(a, c)| (a.to_string(), c.card.clone()))
            .ok_or_else(|| CmdError::Params(format!("no contact group `{uid}`")))?;
        let to = self.pim_account(Some(account.unwrap_or(&from)))?;
        if self.book_server(&to) == Some(BookServer::Microsoft365) && !is_local_book(book) {
            return Err(CmdError::Disabled(MICROSOFT.into()));
        }
        let mut copy = Card { name: card.display(), note: card.note.clone(), ..Default::default() };
        if from == to && self.book_server(&to) != Some(BookServer::Exchange) {
            if card.members_left_out {
                return Err(CmdError::Disabled(TOO_MANY.into()));
            }
            copy = Card { uid: String::new(), ..card };
        } else {
            let people = self.whole_group(&from, uid)?;
            copy.mark_group();
            if copy.add_members(&people) < people.len() {
                return Err(CmdError::Disabled(NOT_HERE.into()));
            }
        }
        self.create_card_in(Some(&to), Some(book), copy)
    }

    /// Whether a group's server is being asked for its members.
    pub(in crate::session::pim) fn group_awaited(&mut self, uid: &str) -> bool {
        self.group_people(uid).is_ok_and(|known| known.loading)
    }

    /// Every member of a group by its address, or why some would be missing.
    pub(in crate::session::pim) fn whole_group(&mut self, account: &str, uid: &str) -> Result<Vec<EmailAddress>, CmdError> {
        let here = self.stored_card(uid).filter(|(_, c)| !on_its_server(c)).map(|(_, c)| self.opened(account, &c.card));
        if let Some(o) = here {
            return if o.unread == 0 && o.bare == 0 { Ok(o.people) } else { Err(CmdError::Disabled(NOT_HERE.into())) };
        }
        let known = self.group_people(uid)?;
        if known.loading {
            return Err(CmdError::Disabled("this contact group's members are being asked of its server: try again in a moment".into()));
        }
        if let Some(e) = known.failed {
            return Err(CmdError::Disabled(e));
        }
        if known.more || known.hidden > 0 || known.rows.iter().any(|r| !plain_address(&r.address)) {
            return Err(CmdError::Disabled(NOT_HERE.into()));
        }
        Ok(known.rows.into_iter().map(|r| EmailAddress::new(r.name, r.address)).collect())
    }

    /// Why a group can't go to `book` of `account` (`None`: it can): for [`Session::move_contact`].
    pub(in crate::session::pim) fn group_move_refused(&self, uid: &str, account: &str, book: &str) -> Option<&'static str> {
        let (from, c) = self.stored_card(uid).filter(|(_, c)| c.card.is_group())?;
        if c.card.members_left_out {
            return Some(TOO_MANY);
        }
        let server = self.book_server(account).filter(|_| !is_local_book(book));
        if server == Some(BookServer::Microsoft365) {
            return Some(MICROSOFT);
        }
        // Its card goes as it is within its account, but for Exchange, which is given the
        // addresses alone ([`Session::group_for_elsewhere`]).
        let made_there = server == Some(BookServer::Exchange) && is_local_book(&c.book);
        if (from == account && !made_there) || on_its_server(c) {
            return None;
        }
        let o = self.opened(from, &c.card);
        (o.unread > 0 || o.bare > 0).then_some(NOT_HERE)
    }

    /// A group's card as another account takes it: its members by their addresses.
    pub(in crate::session::pim) fn group_for_elsewhere(&self, account: &str, card: Card) -> Card {
        if !card.is_group() {
            return card;
        }
        let people = self.opened(account, &card).people;
        let mut out = Card { name: card.display(), note: card.note.clone(), uid: card.uid, categories: card.categories, ..Default::default() };
        out.mark_group();
        out.add_members(&people);
        out
    }

    /// The change just made to the Exchange group `item_id` laid over the members known of it.
    fn change_expansion(&mut self, account: &str, item_id: &str, change: &GroupChange) {
        let Some(Fetched::Ready(x)) = self.expansion_mut(account, item_id) else { return };
        let before = x.members.len();
        x.members.retain(|m| !change.remove.iter().any(|r| r.trim().eq_ignore_ascii_case(&m.address)));
        x.total = x.total.saturating_sub(before.saturating_sub(x.members.len()));
        for a in &change.add {
            let who = a.email.trim();
            if !x.members.iter().any(|m| m.address.eq_ignore_ascii_case(who)) {
                x.members.push(Addressee::new(quatrelle_model::vcard::member_name(&a.name, who), who, AddresseeKind::Unknown));
                x.total = x.total.saturating_add(1);
            }
        }
    }
}

fn stored_members(s: &Session, uid: &str) -> Vec<GroupMember> {
    s.stored_card(uid).map(|(_, c)| c.card.group_members()).unwrap_or_default()
}
