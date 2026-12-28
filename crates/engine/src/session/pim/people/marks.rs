// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A contact's marks: its categories, private, and its follow-up flag. Kept on the card where
//! its server keeps them, so they go there with it: categories everywhere, private on CardDAV
//! (`CLASS`), Exchange (`Sensitivity`) and this computer (Microsoft 365 keeps none for a
//! contact), the flag on Exchange's item. The other servers keep nowhere for a flag: theirs is
//! kept on this computer ([`Prefs::contact_flags`]), never in the card sent.

use quatrelle_model::dates::{FollowUp, civil_from_days, days_from_civil};
use quatrelle_model::vcard::{ContactFlag, MAX_CATEGORY_CHARS, card_categories};

use super::*;

/// The most contacts flagged on this computer (the flags Exchange keeps aren't counted).
pub const MAX_CONTACT_FLAGS: usize = 2000;

/// The key a flag kept on this computer goes by: the account and the contact's uid. Two contacts
/// of the account having that uid, one in each of its books, each goes by its reference
/// ([`card_ref`]) instead.
pub(crate) fn flag_key(account: &str, uid: &str) -> String {
    format!("{account}\u{1f}{uid}")
}

/// What a flag set by [`Session::flag_contact`] becomes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FlagChange {
    /// Flagged, due on that day (`YYYY-MM-DD`), or with no day (empty).
    Due(String),
    Complete,
    Clear,
}

impl FlagChange {
    /// From a command's `due` (`today`, `tomorrow`, `thisWeek`, `nextWeek`, `none` or a day),
    /// `complete` and `on`.
    pub fn from_params(s: &Session, due: Option<&str>, complete: bool, on: Option<bool>) -> Result<FlagChange, CmdError> {
        if on == Some(false) {
            return Ok(FlagChange::Clear);
        }
        if complete {
            return Ok(FlagChange::Complete);
        }
        let day = |d: i64| {
            let (y, m, dd) = civil_from_days(d);
            format!("{y:04}-{m:02}-{dd:02}")
        };
        match due.map(str::trim) {
            None | Some("none" | "") => Ok(FlagChange::Due(String::new())),
            Some(code) => match FollowUp::from_code(code) {
                Some(f) => Ok(FlagChange::Due(day(f.due(&s.clock)))),
                None if quatrelle_model::job::is_day(code) => {
                    let n = |a: usize, z: usize| code.get(a..z).and_then(|x| x.parse::<u32>().ok()).unwrap_or(1);
                    Ok(FlagChange::Due(day(days_from_civil(i64::from(n(0, 4)), n(5, 7), n(8, 10)))))
                }
                None => Err(CmdError::Params(format!("`due` is today, tomorrow, thisWeek, nextWeek, none or YYYY-MM-DD, not `{code}`"))),
            },
        }
    }
}

impl Session {
    /// Whether the account's server keeps a contact's flag on its item (on-premises Exchange).
    fn flag_on_card(&self, account: &str, book: &str) -> bool {
        self.book_server(account) == Some(BookServer::Exchange) && !quatrelle_model::pim::is_local_book(book)
    }

    /// Why a contact can't be marked private here (`None`: it can): one that can't be changed
    /// here at all, or one in a Microsoft 365 address book, which keeps no such mark for a contact.
    pub fn contact_private_refused(&self, who: &str) -> Option<&'static str> {
        let p = self.person_ref(who)?;
        if let Some(why) = self.card_change_refused(who) {
            return Some(why);
        }
        (self.book_server(p.account) == Some(BookServer::Microsoft365) && !quatrelle_model::pim::is_local_book(p.book))
            .then_some("Microsoft 365 keeps no private mark for a contact")
    }

    /// A contact's flag: on its card where Exchange keeps it, else on this computer.
    pub fn contact_flag(&self, who: &str) -> Option<ContactFlag> {
        let p = self.person_ref(who)?;
        if self.flag_on_card(p.account, p.book) {
            return p.card.flag.clone();
        }
        let flags = &self.prefs.contact_flags;
        flags.get(&p.who()).or_else(|| flags.get(&flag_key(p.account, &p.card.uid))).cloned()
    }

    /// Whether another book of `account` than `book` has a contact of this uid.
    fn uid_in_another_book(&self, account: &str, book: &str, uid: &str) -> bool {
        self.pim.get(account).is_some_and(|p| p.cards.iter().any(|c| c.card.uid == uid && c.book != book))
    }

    /// The key the flag of the contact `uid` of `book` in `account` is kept under here. A flag kept
    /// for that uid while it was one contact's is each one's now that several have it.
    fn flag_key_in(&mut self, account: &str, book: &str, uid: &str) -> String {
        let of_all = flag_key(account, uid);
        if !self.uid_in_another_book(account, book, uid) {
            return of_all;
        }
        if let Some(f) = self.prefs.contact_flags.remove(&of_all) {
            let books: Vec<String> =
                self.pim.get(account).map(|p| p.cards.iter().filter(|c| c.card.uid == uid).map(|c| c.book.clone()).collect()).unwrap_or_default();
            for b in books {
                self.prefs.contact_flags.entry(card_ref(account, &b, uid)).or_insert_with(|| f.clone());
            }
        }
        card_ref(account, book, uid)
    }

    /// A contact's flag kept here taken off (called while it's still in its book).
    pub(super) fn take_kept_flag(&mut self, account: &str, book: &str, uid: &str) -> Option<ContactFlag> {
        let key = self.flag_key_in(account, book, uid);
        let own = self.prefs.contact_flags.remove(&card_ref(account, book, uid));
        self.prefs.contact_flags.remove(&key).or(own)
    }

    /// A contact's flag kept here (one kept already for it goes).
    pub(super) fn keep_flag(&mut self, account: &str, book: &str, uid: &str, flag: ContactFlag) {
        self.take_kept_flag(account, book, uid);
        let key = self.flag_key_in(account, book, uid);
        self.prefs.contact_flags.insert(key, flag);
    }

    /// Put a category on a contact (`on`, else the opposite of how it stands), or take it off.
    pub fn categorize_contact(&mut self, who: &str, category: &str, on: Option<bool>) -> CmdResult {
        let name: String = category.chars().filter(|c| !c.is_control()).collect::<String>().trim().chars().take(MAX_CATEGORY_CHARS).collect();
        if name.trim().is_empty() {
            return Err(CmdError::Params("`category` is a category's name".into()));
        }
        let card = self.find_person(who).map(|p| p.card).ok_or_else(|| self.no_contact(who))?;
        let uid = card.uid.clone();
        let has = card.categories.iter().any(|c| c.eq_ignore_ascii_case(name.trim()));
        let on = on.unwrap_or(!has);
        if on == has {
            return Ok(serde_json::json!({"uid": uid, "categories": card.categories}));
        }
        if on && card.categories.len() >= quatrelle_model::vcard::MAX_CARD_CATEGORIES {
            return Err(CmdError::Params(format!("a contact has at most {} categories", quatrelle_model::vcard::MAX_CARD_CATEGORIES)));
        }
        let name = name.trim().to_string();
        self.update_card(who, |c| {
            if on {
                c.categories.push(name.clone());
            } else {
                c.categories.retain(|x| !x.eq_ignore_ascii_case(&name));
            }
            c.categories = card_categories(c.categories.iter().map(String::as_str));
        })?;
        let now = self.find_person(who).map(|p| p.card.categories).unwrap_or_default();
        Ok(serde_json::json!({"uid": uid, "categories": now}))
    }

    /// Mark a contact private (`on`, else the opposite of how it stands), or not.
    pub fn set_contact_private(&mut self, who: &str, on: Option<bool>) -> CmdResult {
        let card = self.find_person(who).map(|p| p.card).ok_or_else(|| self.no_contact(who))?;
        if let Some(why) = self.contact_private_refused(who) {
            return Err(CmdError::Disabled(why.into()));
        }
        let on = on.unwrap_or(!card.private);
        if on != card.private {
            self.update_card(who, |c| c.private = on)?;
        }
        Ok(serde_json::json!({"uid": card.uid, "private": on}))
    }

    /// Flag a contact to follow up, mark it done, or clear its flag.
    pub fn flag_contact(&mut self, who: &str, change: FlagChange) -> CmdResult {
        let p = self.find_person(who).ok_or_else(|| self.no_contact(who))?;
        if self.person_read_only(who) {
            return Err(CmdError::Disabled("this contact is in a shared address book that can't be changed here".into()));
        }
        let was = self.contact_flag(who);
        let flag = match change {
            FlagChange::Due(due) => Some(ContactFlag { due, done: false }),
            FlagChange::Complete => Some(ContactFlag { due: was.as_ref().map(|f| f.due.clone()).unwrap_or_default(), done: true }),
            FlagChange::Clear => None,
        };
        if self.flag_on_card(&p.account, &p.book) {
            if p.card.flag != flag {
                let f = flag.clone();
                self.update_card(who, move |c| c.flag = f)?;
            }
        } else {
            match &flag {
                Some(f) => {
                    let full = |s: &Session| was.is_none() && s.prefs.contact_flags.len() >= MAX_CONTACT_FLAGS;
                    if full(self) {
                        self.drop_lost_flags();
                    }
                    if full(self) {
                        return Err(CmdError::Disabled(format!("at most {MAX_CONTACT_FLAGS} contacts are flagged on this computer")));
                    }
                    self.keep_flag(&p.account, &p.book, &p.card.uid, f.clone());
                }
                None => {
                    self.take_kept_flag(&p.account, &p.book, &p.card.uid);
                }
            }
            self.pim_revision = self.pim_revision.wrapping_add(1);
        }
        Ok(serde_json::json!({"uid": p.card.uid, "flag": flag}))
    }

    /// The flags kept here for contacts no longer here (deleted elsewhere), let go.
    fn drop_lost_flags(&mut self) {
        let cards = self.pim.iter().flat_map(|(a, p)| p.cards.iter().map(move |c| (a, c)));
        let here: std::collections::HashSet<String> =
            cards.flat_map(|(a, c)| [flag_key(a, &c.card.uid), card_ref(a, &c.book, &c.card.uid)]).collect();
        self.prefs.contact_flags.retain(|k, _| here.contains(k));
    }
}
