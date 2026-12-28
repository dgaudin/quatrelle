// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A contact moved to another address book, and one forwarded as a vCard on a new message.
//!
//! A move within an account, between two of its server's books, keeps the contact as it is,
//! with its item there: the next sync moves the item (Exchange's `MoveItem`, which keeps all of
//! it), or makes the card in its new book and then deletes the old one (CardDAV, the deletion
//! only once the copy is made). To another account, or between the server and a book kept here,
//! it's made in the other and deleted from the first (under a uid of its own in another account;
//! from a server to another account's, the original deleted only once the copy is made there)
//! — never for a contact Exchange has, of which Quatrelle doesn't read everything. Never out of a
//! book shared with the user (it can't be deleted there).
//!
//! Forwarded, the card goes as a file on a new message the user then addresses and sends:
//! nothing is sent on its own, and what Quatrelle keeps beside the card (a flag kept on this
//! computer, the files a `.pst` import kept with it) stays out.

use quatrelle_model::pim::{CardMoveOut, HeldKind, MAX_MOVES_OUT, is_local_book, plain_name};
use quatrelle_model::vcard;

use super::*;

/// The longest subject given to a forwarded card's message, in characters.
const SUBJECT_MAX: usize = 255;

/// The longest name of a forwarded card's file, in characters (before `.vcf`).
const FILE_NAME_CHARS: usize = 60;

/// A file name for `name`'s card: its letters, digits, spaces and a few signs, never a path.
fn card_file_name(name: &str) -> String {
    let safe: String =
        name.chars().map(|c| if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '\'') { c } else { ' ' }).take(FILE_NAME_CHARS).collect();
    // Words of dots alone (`..`) go: never a way up.
    let safe = safe.split_whitespace().filter(|w| !w.chars().all(|c| c == '.')).collect::<Vec<_>>().join(" ");
    let safe = safe.trim_matches('.').trim();
    format!("{}.vcf", if safe.is_empty() { "contact" } else { safe })
}

/// `m` kept until its copy is made; the oldest let go of past [`MAX_MOVES_OUT`] (its original
/// comes back where it was).
fn hold_move_out(moves: &mut Vec<CardMoveOut>, m: CardMoveOut) {
    moves.retain(|x| x.was.href != m.was.href);
    moves.push(m);
    let over = moves.len().saturating_sub(MAX_MOVES_OUT);
    moves.drain(..over);
}

impl Session {
    /// Contacts moved to `to` from another account's server ([`Pim::moves_out`]), after a sync
    /// of `to`: the original is deleted where it was once the copy is on `to`'s server; once
    /// `to` no longer has the copy (deleted before it was made), it's let go of, and the original
    /// is read back where it was at the next sync.
    pub(crate) fn settle_moves_out(&mut self, to: &str) {
        let made: HashMap<String, bool> =
            self.pim.get(to).map(|p| p.cards.iter().map(|c| (c.card.uid.clone(), !c.href.is_empty())).collect()).unwrap_or_default();
        let froms: Vec<String> = self.pim.iter().filter(|(_, p)| p.moves_out.iter().any(|m| m.to == to)).map(|(a, _)| a.clone()).collect();
        for from in froms {
            let p = self.pim_mut(&from);
            let mut settled = false;
            for m in std::mem::take(&mut p.moves_out) {
                match made.get(&m.uid).filter(|_| m.to == to) {
                    Some(true) => {
                        if !p.deleted.iter().any(|t| t.href == m.was.href) {
                            p.deleted.push(m.was);
                        }
                        settled = true;
                    }
                    None if m.to == to => settled = true,
                    _ => p.moves_out.push(m),
                }
            }
            if settled {
                self.after_pim_change(&from, true);
            }
        }
    }

    /// Why a contact can't be moved to `book` of `account` (`None`: it can).
    pub fn contact_move_refused(&self, who: &str, account: &str, book: &str) -> Option<&'static str> {
        let Some((from, c)) = self.stored_card(who) else { return Some("no such contact") };
        let p = PersonRef { account: from, book: &c.book, card: &c.card };
        if self.person_read_only(who) {
            return Some("a contact in an address book shared with you can't be moved from it");
        }
        if p.account == account && p.book == book {
            return Some("the contact is in that address book already");
        }
        let target = self.pim.get(account).and_then(|x| x.books.iter().find(|b| b.id == book));
        match target {
            None => return Some("no such address book"),
            Some(b) if b.read_only => return Some("an address book shared with you can't be changed here"),
            Some(_) => {}
        }
        // Made again elsewhere, an Exchange contact would lose what Quatrelle doesn't read of it.
        let on_exchange = self.book_server(p.account) == Some(BookServer::Exchange) && !is_local_book(p.book);
        if on_exchange && !c.href.is_empty() && (p.account != account || is_local_book(book)) {
            return Some(
                "an Exchange contact moves only to another of its account's address books: elsewhere, what Quatrelle doesn't read of it would be lost",
            );
        }
        if let Some(why) = self.group_move_refused(who, account, book) {
            return Some(why);
        }
        // Changed by a version that didn't keep where the server has it: sent first.
        let within = p.account == account && !is_local_book(p.book) && !is_local_book(book);
        let unsent = c.dirty && !c.href.is_empty() && !self.pim.get(p.account).is_some_and(|x| x.card_bases.contains_key(&c.href));
        if within && unsent {
            return Some("a change to this contact is still being sent: try again after the next sync");
        }
        None
    }

    /// Move a contact to `book` of `account` (its own account when none).
    pub fn move_contact(&mut self, who: &str, account: Option<&str>, book: &str) -> CmdResult {
        let from = self.find_person(who).ok_or_else(|| self.no_contact(who))?;
        let uid = from.card.uid.as_str();
        let account = match account {
            Some(a) => self.pim_account(Some(a))?,
            None => from.account.clone(),
        };
        if let Some(why) = self.contact_move_refused(who, &account, book) {
            return Err(CmdError::Disabled(why.into()));
        }
        // Another contact of that uid is in the book already, or its item still is, moved out of it
        // here, or a sync may be making it there, deleted here meanwhile: under one of its own
        // there, or it would be stored over that one, or taken for it.
        let this = self.card_place(who);
        let taken = self.pim.get(&account).is_some_and(|p| {
            let there = |book_of: &str, c: &Card| book_of == book && c.uid == uid;
            let was_there = |c: &StoredCard| p.card_bases.get(&c.href).is_some_and(|b| there(&b.book, &b.card));
            let another = |i: usize| !this.as_ref().is_some_and(|(a, at)| *a == account && *at == i);
            p.cards.iter().enumerate().any(|(i, c)| another(i) && (there(&c.book, &c.card) || was_there(c)))
                || p.held.iter().any(|h| h.kind == HeldKind::Card && h.uid == uid && h.book == book)
        });
        // Between two of the account's server's books: moved where it is.
        if from.account == account && !is_local_book(&from.book) && !is_local_book(book) {
            let new_uid = if taken { self.new_uid() } else { uid.to_string() };
            return self.move_contact_within(&from, who, book, new_uid);
        }
        let flag = self.contact_flag(who);
        let elsewhere = from.card.is_group().then(|| self.group_for_elsewhere(&from.account, &from.book, from.card.clone()));
        // Into the other book: made there at the next sync (a uid of its own in another account,
        // where it mustn't meet the one it came from).
        let new_uid = if from.account == account && !taken { uid.to_string() } else { self.new_uid() };
        let remote = !is_local_book(book);
        let gone = || named::nobody(who);
        let (_, at) = self.card_place(who).ok_or_else(gone)?;
        self.take_kept_flag(&from.account, &from.book, uid);
        let src = self.pim_mut(&from.account);
        if at >= src.cards.len() {
            return Err(gone());
        }
        let first = src.cards.remove(at);
        // Out of where it was: deleted there at the next sync, or held until a sync that may be
        // making it says where.
        let src_remote = !first.href.is_empty();
        if src_remote {
            let was = deleting::card_to_delete(src, &first);
            // To another account's server, made there by another sync: the original goes only
            // once the copy is made (deleted first, a copy refused there was the contact lost).
            if from.account != account && remote {
                hold_move_out(&mut src.moves_out, CardMoveOut { was, to: account.clone(), uid: new_uid.clone() });
            } else {
                src.deleted.push(was);
            }
        } else if !is_local_book(&first.book) {
            deleting::hold_card(&mut src.held, &first.book, uid);
        }
        let mut card = first.card;
        // The cards a group names as its members stay in the account it leaves.
        if from.account != account || (remote && self.book_server(&account) == Some(BookServer::Exchange)) {
            card = elsewhere.unwrap_or(card);
        }
        card.uid.clone_from(&new_uid);
        let dst_on_card = self.book_server(&account) == Some(BookServer::Exchange) && remote;
        card.flag = if dst_on_card { flag.clone() } else { None };
        let dst = self.pim_mut(&account);
        dst.cards.push(StoredCard { book: book.to_string(), href: String::new(), etag: String::new(), card, dirty: remote });
        if !dst_on_card && let Some(f) = flag {
            self.keep_flag(&account, book, &new_uid, f);
        }
        if from.account != account {
            self.after_pim_change(&from.account, src_remote);
        }
        self.after_pim_change(&account, remote || src_remote);
        Ok(serde_json::json!({"uid": new_uid, "account": account, "book": book, "ref": card_ref(&account, book, &new_uid)}))
    }

    /// `from` moved to `book`, another of its account's server's books: the card keeps its item
    /// there, and the book it's in there ([`Pim::card_bases`]), for the next sync to move it.
    fn move_contact_within(&mut self, from: &Person, who: &str, book: &str, new_uid: String) -> CmdResult {
        let account = from.account.as_str();
        let gone = || named::nobody(who);
        let (_, at) = self.card_place(who).ok_or_else(gone)?;
        let flag = self.take_kept_flag(account, &from.book, &from.card.uid);
        let p = self.pim_mut(account);
        let Some(c) = p.cards.get_mut(at) else { return Err(gone()) };
        // (One changed by a version that didn't keep where the server has it was refused.)
        if !c.href.is_empty() && !c.dirty && !p.card_bases.contains_key(&c.href) {
            p.card_bases.insert(c.href.clone(), quatrelle_model::pim::CardBase { book: c.book.clone(), card: c.card.clone() });
        }
        // Never stored yet, a sync may be making it there under the uid it had: that one goes.
        if c.href.is_empty() && c.card.uid != new_uid {
            deleting::hold_card(&mut p.held, &c.book, &c.card.uid);
        }
        c.book = book.to_string();
        c.card.uid.clone_from(&new_uid);
        c.dirty = true;
        if let Some(f) = flag {
            self.keep_flag(account, book, &new_uid, f);
        }
        self.after_pim_change(account, true);
        Ok(serde_json::json!({"uid": new_uid, "account": account, "book": book, "ref": card_ref(account, book, &new_uid)}))
    }

    /// A contact's card as a vCard file on a new message (from the contact's account when it
    /// sends mail, else the one on screen), named after them: left for the user to address and
    /// send. Where messages aren't written in a window of their own, Mail shows it.
    pub fn forward_contact(&mut self, who: &str, account: Option<&str>) -> CmdResult {
        let p = self.find_person(who).ok_or_else(|| self.no_contact(who))?;
        let mut card = p.card.clone();
        // Quatrelle's own, not the person's: their flag on Exchange's item.
        card.flag = None;
        let data = vcard::write(&card).into_bytes();
        let name = card_file_name(&card.display());
        let from = account.map(str::to_string).or_else(|| self.account(&p.account).filter(|a| !a.is_local()).map(|_| p.account.clone()));
        let c = self.new_compose(from.as_deref())?;
        c.subject = plain_name(&card.display()).chars().take(SUBJECT_MAX).collect();
        c.attachments.push(quatrelle_mime::OutAttachment { name: name.clone(), mime: "text/vcard".into(), data, ..Default::default() });
        let (id, window) = (c.id, c.window);
        if !window {
            self.module = Module::Mail;
        }
        Ok(serde_json::json!({"compose": id, "attached": name}))
    }
}

#[cfg(test)]
mod tests {
    use super::card_file_name;

    #[test]
    fn a_cards_file_is_never_a_path() {
        assert_eq!(card_file_name("Ana Lima"), "Ana Lima.vcf");
        assert_eq!(card_file_name("../../etc/passwd"), "etc passwd.vcf");
        assert_eq!(card_file_name("..."), "contact.vcf");
        assert_eq!(card_file_name("a\\b:c*d?\"e<f>|\u{202E}g"), "a b c d e f g.vcf");
        assert_eq!(card_file_name(&"é".repeat(500)).chars().count(), FILE_NAME_CHARS_FOR_TEST + 4);
    }

    const FILE_NAME_CHARS_FOR_TEST: usize = super::FILE_NAME_CHARS;
}
