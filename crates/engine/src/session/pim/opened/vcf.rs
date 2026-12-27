// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Contact cards in one file (`.vcf`): read one at a time from a file of any length, and the
//! displayed people written one after the other, never held together: an address book's pictures
//! are hundreds of megabytes.
//!
//! The file holds what Quatrelle has of each: every address and number, the picture, the lines
//! other programs keep on a card. An Exchange or Microsoft 365 contact's own picture, and the
//! members of an Exchange group, are on the server until they're shown: those not here yet are
//! asked for, and counted ([`ContactsVcf::coming`]); so are those that won't come
//! ([`ContactsVcf::pictures_not_given`], [`ContactsVcf::pictures_past_held`]), apart.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, RandomState};
use std::io::{BufRead, Write};

use quatrelle_model::EmailAddress;
use quatrelle_model::vcard::{self, GroupMember};

use super::again;
use super::known::{Known, Twins};
use super::*;

/// The longest contacts file read or written: about two seconds' reading.
pub const MAX_CONTACTS_FILE: u64 = 256 << 20;
/// The most bytes of pictures and other programs' lines one file adds at once: past them, as past
/// [`MAX_FILE_CARDS`], the next ones wait for the file to be opened again.
const MAX_ADDED: usize = 64 << 20;
/// The most pictures one export asks a server for: the next ones wait for the next export.
const MAX_ASKED: usize = 500;
/// How many times in a row a server gives no answer about a picture before it's said to be missing.
const FAILED: u8 = 2;

const TOO_LONG: &str = "these contacts make a .vcf file of more than 256 MB: choose an address book, or search for some";
pub(super) const REFUSALS: [&str; 1] = [TOO_LONG];

/// What an export wrote ([`Session::write_contacts_vcf`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ContactsVcf {
    pub bytes: u64,
    /// The people in it, and the contact groups.
    pub contacts: usize,
    pub groups: usize,
    /// The groups left out: a member nothing here can read, or who has no address.
    pub groups_left_out: usize,
    /// The contacts in it without their picture, and the groups left out, that their server is
    /// being asked for: exported again in a moment, they're whole.
    pub coming: usize,
    /// The contacts in it without their picture, which the server was asked for more than once and
    /// didn't give (it's asked again all the same).
    pub pictures_not_given: usize,
    /// The contacts in it without their picture because all of theirs together are more than is
    /// kept at once: fewer of them have theirs.
    pub pictures_past_held: usize,
    /// The contacts in it whose picture is too big to be kept on this computer.
    pub pictures_left_out: usize,
}

impl ContactsVcf {
    /// What `contacts.exportVcf` answers of it, but where the file is.
    pub fn answer(&self) -> serde_json::Value {
        serde_json::json!({
            "bytes": self.bytes, "contacts": self.contacts, "groups": self.groups, "groupsLeftOut": self.groups_left_out, "coming": self.coming,
            "picturesNotGiven": self.pictures_not_given, "picturesPastHeld": self.pictures_past_held, "picturesLeftOut": self.pictures_left_out,
        })
    }
}

/// A contact group as it goes in a file.
enum Group {
    /// With every member by their address.
    Whole(Box<Card>),
    /// Its server is being asked for its members.
    Coming,
    LeftOut,
}

/// A file being written, held to `most` bytes.
struct Bounded<'a> {
    file: &'a mut dyn Write,
    written: u64,
    most: u64,
}

impl Bounded<'_> {
    fn write(&mut self, text: &str) -> Result<(), CmdError> {
        self.written = self.written.saturating_add(text.len() as u64);
        if self.written > self.most {
            return Err(CmdError::Params(TOO_LONG.into()));
        }
        self.file.write_all(text.as_bytes()).map_err(|e| CmdError::Failed(e.to_string()))
    }
}

/// What a card weighs: its picture, its note, and the lines kept as they're written.
fn weight(card: &Card) -> usize {
    let lines: usize = card.extra.iter().chain(card.as_written.values()).map(String::len).sum();
    card.photo.as_ref().map_or(0, |p| p.base64.len()).saturating_add(card.note.len()).saturating_add(lines)
}

/// A card a stranger wrote, as it's added: an address nobody can be written to goes to its note
/// (the whole card was refused for one). `None`: it names nobody.
fn tidy(mut card: Card) -> Option<Card> {
    let mut lines = Vec::new();
    card.emails.retain(|e| {
        let good = addr::is_valid_email(e.value.trim());
        if !good {
            lines.push(format!("EMAIL: {}", e.value));
        }
        good
    });
    if !lines.is_empty() {
        if !card.note.is_empty() {
            lines.insert(0, std::mem::take(&mut card.note));
        }
        card.note = lines.join("\n");
        card.drop_unused_lines();
    }
    without_googles_group(&mut card);
    (!card.display().is_empty()).then_some(card)
}

impl Session {
    /// What a file of contact cards would add, and to which address book: the
    /// first ones that aren't there. A card is there by its identifier; one without, as a line of
    /// a CSV is ([`Known`]); and where the server gives its own ([`Twins`]), by what it says.
    pub(crate) fn file_cards(&mut self, file: &mut impl BufRead, into: FileInto<'_>) -> Result<FromFile<Card>, CmdError> {
        let account = self.pim_account(into.account)?;
        let (book, book_name) = self.file_book(&account, into.place)?;
        let renames = matches!(self.book_server(&account), Some(BookServer::Exchange | BookServer::Microsoft365));
        let p = self.pim_mut(&account);
        let mut held = FromFile::new(account.clone(), book, book_name);
        // By the identifier each came with first: here, or in another account ([`again`]).
        let there: HashSet<&str> = p.cards.iter().map(|c| again::origin(&c.card.uid)).collect();
        let (mut seen, mut known, mut twins) = (HashSet::new(), None, None);
        let hasher = RandomState::new();
        let mut added = 0usize;
        vcard::read_each(file, |card| {
            let Some(card) = card.and_then(tidy) else {
                held.unreadable = held.unreadable.saturating_add(1);
                return true;
            };
            let uid = card.uid.trim();
            let already = if uid.is_empty() {
                known.get_or_insert_with(|| Known::of(own_people(p))).seen(&card)
            } else {
                // (One known by its identifier is taken too: it's no other card's twin.)
                let twin = renames && twins.get_or_insert_with(|| Twins::of(own_cards(p))).take(&card);
                there.contains(again::origin(uid)) || !seen.insert(hasher.hash_one(uid)) || twin
            };
            let (before, size) = (held.items.len(), weight(&card));
            held.take(card, already, if added < MAX_ADDED { MAX_FILE_CARDS } else { before });
            if held.items.len() > before {
                added = added.saturating_add(size);
            }
            true
        })
        .map_err(|e| CmdError::Failed(e.to_string()))?;
        Ok(held)
    }

    /// The people matching `query`, optionally in exactly one account and book, written to `file`
    /// as contact cards, one after the other. What isn't here is asked of its server and said.
    /// Refused past [`MAX_CONTACTS_FILE`].
    pub fn write_contacts_vcf(
        &mut self,
        query: &str,
        account: Option<&str>,
        book: Option<&str>,
        file: &mut dyn Write,
    ) -> Result<ContactsVcf, CmdError> {
        self.write_vcf_within(query, (account, book), Bounded { file, written: 0, most: MAX_CONTACTS_FILE })
    }

    fn write_vcf_within(&mut self, query: &str, scope: (Option<&str>, Option<&str>), mut out: Bounded) -> Result<ContactsVcf, CmdError> {
        let (account, book) = scope;
        let mut said = ContactsVcf::default();
        // Asked first, of a list of its own: asking changes the session.
        let (mut groups, mut pictures) = (Vec::new(), Vec::new());
        let (mut held, mut here) = (0usize, HashSet::new());
        for (account, there) in self.shown_people(query, account, book)? {
            let uid = there.card.uid.clone();
            if there.card.is_group() {
                groups.push((account.to_string(), uid));
            } else if let Some(awaited) = self.own_photo_awaited(account, there) {
                held = held.saturating_add(awaited.let_go);
                pictures.push((awaited, uid));
            } else if there.card.photo.is_none()
                && let Some(photo) = self.own_photo(&there.card)
            {
                held = held.saturating_add(photo.base64.len());
                here.insert(uid);
            }
        }
        // More than is kept at once: asking for those let go would only have others go in turn.
        if held > Self::photos_held_at_most() {
            let all = pictures.len();
            pictures.retain(|(awaited, _)| awaited.let_go == 0);
            said.pictures_past_held = all.saturating_sub(pictures.len());
        } else if !pictures.is_empty() {
            self.keep_photos_of(&here);
        }
        said.pictures_not_given = pictures.iter().filter(|(awaited, _)| awaited.failed >= FAILED).count();
        said.coming = pictures.len().saturating_sub(said.pictures_not_given);
        // Those that failed the least first: a server that never gives some keeps nobody else's.
        pictures.sort_by_key(|(awaited, _)| awaited.failed);
        for (_, uid) in pictures.iter().take(MAX_ASKED) {
            self.ask_own_photo(uid);
        }
        let mut read = HashMap::new();
        for (account, uid) in groups {
            let group = self.group_for_a_file(&account, &uid);
            read.insert((account, uid), group);
        }
        // One contact in two accounts, copied or brought in from one file: once when both say
        // the same, else each under an identifier of its own, or the second would be the first.
        let hasher = RandomState::new();
        let mut uids: HashMap<u64, u64> = HashMap::new();
        for (account, there) in self.shown_people(query, account, book)? {
            let mut card = Cow::Borrowed(&there.card);
            if there.card.is_group() {
                match read.get(&(account.to_string(), there.card.uid.clone())) {
                    Some(Group::Whole(group)) => card = Cow::Borrowed(group),
                    Some(Group::Coming) => {
                        said.coming = said.coming.saturating_add(1);
                        continue;
                    }
                    Some(Group::LeftOut) | None => {
                        said.groups_left_out = said.groups_left_out.saturating_add(1);
                        continue;
                    }
                }
            } else if card.photo.is_none()
                && let Some(photo) = self.own_photo(&there.card)
            {
                card.to_mut().photo = Some(photo.clone());
            }
            let mut text = vcard::write(&card);
            let uid = card.uid.trim().to_string();
            if !uid.is_empty() {
                let print = hasher.hash_one(&text);
                match uids.insert(hasher.hash_one(&uid), print) {
                    Some(first) if first == print => continue,
                    Some(_) => {
                        card.to_mut().uid = format!("{uid}-{print:016x}");
                        text = vcard::write(&card);
                    }
                    None => {}
                }
            }
            out.write(&text)?;
            if card.photo_left_out && card.photo.is_none() {
                said.pictures_left_out = said.pictures_left_out.saturating_add(1);
            }
            let kind = if there.card.is_group() { &mut said.groups } else { &mut said.contacts };
            *kind = kind.saturating_add(1);
        }
        said.bytes = out.written;
        Ok(said)
    }

    /// A contact group with all its members by their addresses: nothing in it points to a card
    /// that may not be where it's read.
    fn group_for_a_file(&mut self, account: &str, uid: &str) -> Group {
        let there = self.pim.get(account).and_then(|p| p.cards.iter().find(|c| c.card.uid == uid && c.card.is_group()));
        let Some(mut card) = there.map(|c| c.card.clone()) else { return Group::LeftOut };
        let people: Vec<EmailAddress> = match self.whole_group(account, uid) {
            Ok(people) => people,
            Err(_) if self.group_awaited(uid) => return Group::Coming,
            Err(_) => return Group::LeftOut,
        };
        // Its addresses stay as they're written; a contact or a group it names goes by theirs.
        card.remove_members(|m| !matches!(m, GroupMember::Address(_)));
        card.add_members(&people);
        let mut there = HashSet::new();
        for member in card.group_members() {
            if let GroupMember::Address(a) = member {
                there.insert(a.email.to_lowercase());
            }
        }
        if people.iter().all(|a| there.contains(&a.email.trim().to_lowercase())) { Group::Whole(Box::new(card)) } else { Group::LeftOut }
    }
}

#[cfg(test)]
mod tests;
