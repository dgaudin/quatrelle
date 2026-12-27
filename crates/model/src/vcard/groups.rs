// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Contact groups: a card marked as one, and its members, each a line of the card kept as
//! written ([`Card::extra`]). vCard 4 has `KIND:group` and a `MEMBER` for each, a URI (RFC 6350
//! §6.1.4, §6.6.5): the `mailto:` of an address, or the `urn:uuid:` of another card. vCard 3 has
//! neither: the servers and clients that know only it use `X-ADDRESSBOOKSERVER-KIND` and
//! `X-ADDRESSBOOKSERVER-MEMBER`, whose value is the member card's `urn:uuid:`.
//!
//! A line that isn't understood is a member that can't be read: it's told apart, and stays as it
//! is whatever else changes.

use super::written::{params_of, prop_of, split_line};
use super::*;
use crate::addr::{EmailAddress, is_valid_email};
use crate::pim::plain_name;

/// The most members a group read keeps, and the most bytes of their lines: past them the group
/// is known to have more ([`Card::members_left_out`]) and isn't changed here.
pub const MAX_GROUP_MEMBERS: usize = 5_000;
pub const MAX_MEMBER_BYTES: usize = 1 << 20;

/// The longest name kept for a member, in characters, and the longest address, in bytes.
const MAX_MEMBER_NAME: usize = 200;
const MAX_MEMBER_ADDRESS: usize = 320;

const KINDS: [&str; 2] = ["KIND", "X-ADDRESSBOOKSERVER-KIND"];
const MEMBERS: [&str; 2] = ["MEMBER", "X-ADDRESSBOOKSERVER-MEMBER"];

/// A member as its line says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GroupMember {
    /// An address, with the name it was given (empty: none).
    Address(EmailAddress),
    /// Another card, by its UID: a contact, or a group in turn.
    Card(String),
    /// Anything else (a telephone, a line cut short): it can't be written to.
    Unread(String),
}

/// Whether a content line of the property `name` (upper case) is a member's.
pub(super) fn is_member_prop(name: &str) -> bool {
    MEMBERS.contains(&name)
}

/// An address someone can be written to at: valid, not over-long, with no character that hides
/// or turns around what is read.
pub fn plain_address(address: &str) -> bool {
    address.len() <= MAX_MEMBER_ADDRESS && is_valid_email(address) && !address.chars().any(|c| c.is_control() || crate::pim::teams::is_invisible(c))
}

/// A member's name as it's shown and kept: on one line, without control or bidi characters, cut;
/// none when it holds an address that isn't the member's own (it would be read as theirs).
pub fn member_name(name: &str, address: &str) -> String {
    let name: String = plain_name(name).chars().take(MAX_MEMBER_NAME).collect();
    let name = name.replace('"', "'").trim().to_string();
    let deceives = name.contains(['@', '\u{FF20}', '\u{FE6B}']) && !name.eq_ignore_ascii_case(address);
    if deceives || name.eq_ignore_ascii_case(address) { String::new() } else { name }
}

/// An address in a `mailto:` URI: what RFC 6068 leaves as it is, the rest percent-encoded.
fn mailto(address: &str) -> String {
    let mut out = String::from("mailto:");
    for b in address.bytes() {
        if b.is_ascii_alphanumeric() || b"@.-_~+!$'*".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Whether a card's UID is another's as a member names it (`urn:uuid:` before one, or neither).
pub fn same_uid(a: &str, b: &str) -> bool {
    bare_uid(a).eq_ignore_ascii_case(bare_uid(b))
}

/// A UID without the `urn:uuid:` before it.
pub fn bare_uid(uid: &str) -> &str {
    let uid = uid.trim();
    match uid.get(..9) {
        Some(p) if p.eq_ignore_ascii_case("urn:uuid:") => uid.get(9..).unwrap_or_default(),
        _ => uid,
    }
}

fn read_member(line: &str) -> Option<GroupMember> {
    let (head, value) = split_line(line)?;
    if !is_member_prop(&prop_of(head)) {
        return None;
    }
    let value = value.trim();
    let unread = || Some(GroupMember::Unread(value.chars().take(MAX_MEMBER_NAME).collect()));
    if value.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("mailto:")) {
        let rest = value.get(7..).unwrap_or_default().split('?').next().unwrap_or_default();
        let address = crate::mailto::percent_decode(rest).trim().to_string();
        if !plain_address(&address) {
            return unread();
        }
        let name = params_of(head).into_iter().find(|(k, _)| k == "X-CN" || k == "CN").map(|(_, v)| v).unwrap_or_default();
        let name = member_name(name.trim().trim_matches('"'), &address);
        return Some(GroupMember::Address(EmailAddress { name, email: address }));
    }
    let uid = bare_uid(value);
    let names_a_card = uid.len() < value.len() || !value.contains(':');
    if names_a_card && !uid.is_empty() && uid.len() <= 1024 { Some(GroupMember::Card(uid.to_string())) } else { unread() }
}

impl Card {
    /// Whether it's a contact group rather than a person: vCard 4's `KIND:group`, or the form
    /// vCard 3 has for it (an Exchange contact group, a `DistributionList`, is read with the
    /// first).
    pub fn is_group(&self) -> bool {
        self.extra.iter().any(|l| {
            l.split_once(':').is_some_and(|(name, value)| {
                name.split(';').next().is_some_and(|n| KINDS.iter().any(|k| n.trim().eq_ignore_ascii_case(k)))
                    && value.trim().eq_ignore_ascii_case("group")
            })
        })
    }

    /// Whether it's written as vCard 3 writes a group.
    fn older_group(&self) -> bool {
        self.version == "3.0" || self.extra.iter().any(|l| l.get(..24).is_some_and(|p| p.eq_ignore_ascii_case(KINDS[1])))
    }

    /// The card marked as a contact group.
    pub fn mark_group(&mut self) {
        if !self.is_group() {
            self.extra.push(format!("{}:group", KINDS[usize::from(self.older_group())]));
        }
    }

    /// The group's members, in the card's order.
    pub fn group_members(&self) -> Vec<GroupMember> {
        self.extra.iter().filter_map(|l| read_member(l)).collect()
    }

    /// Put `who` in the group, unless their address is there or isn't one ([`plain_address`]).
    /// Whether they were.
    pub fn add_member(&mut self, who: &EmailAddress) -> bool {
        self.add_members(std::slice::from_ref(who)) == 1
    }

    /// [`Card::add_member`] for each of `who`: how many went in ([`MAX_GROUP_MEMBERS`] at most in
    /// all).
    pub fn add_members(&mut self, who: &[EmailAddress]) -> usize {
        let mut there = std::collections::HashSet::new();
        let mut count = 0usize;
        for m in self.group_members() {
            count += 1;
            if let GroupMember::Address(a) = m {
                there.insert(a.email.to_lowercase());
            }
        }
        let prop = MEMBERS[usize::from(self.older_group())];
        let mut added = 0;
        for a in who {
            let address = a.email.trim();
            if count >= MAX_GROUP_MEMBERS || !plain_address(address) || !there.insert(address.to_lowercase()) {
                continue;
            }
            let name = member_name(&a.name, address);
            let cn = if name.is_empty() { String::new() } else { format!(";X-CN=\"{name}\"") };
            self.extra.push(format!("{prop}{cn}:{}", mailto(address)));
            count += 1;
            added += 1;
        }
        added
    }

    /// Take out of the group every member `gone` says; the others' lines stay as written.
    pub fn remove_members(&mut self, gone: impl Fn(&GroupMember) -> bool) -> usize {
        let before = self.extra.len();
        self.extra.retain(|l| !read_member(l).is_some_and(|m| gone(&m)));
        before - self.extra.len()
    }

    /// The members named by their card's UID follow it where it's another now: `now`, given the
    /// UID as the member's line has it, bare.
    pub fn members_follow(&mut self, now: impl Fn(&str) -> Option<String>) {
        for l in &mut self.extra {
            if let Some(GroupMember::Card(uid)) = read_member(l)
                && let Some(new) = now(&uid)
                && let Some((head, _)) = split_line(l)
            {
                *l = format!("{head}:urn:uuid:{}", bare_uid(&new));
            }
        }
    }

    /// The group as a server that knows only vCard 3 is given it: its kind and members under the
    /// names vCard 3's clients use, an address that `uid_of` finds among the cards of its book as
    /// that card, the way those clients name every member.
    pub fn as_older_group(&self, uid_of: impl Fn(&str) -> Option<String>) -> Card {
        let mut out = Card { version: "3.0".into(), extra: Vec::with_capacity(self.extra.len()), ..self.clone() };
        for l in &self.extra {
            let Some((head, value)) = split_line(l) else {
                out.extra.push(l.clone());
                continue;
            };
            let prop = prop_of(head);
            let params = head.split_once(';').map(|(_, p)| format!(";{p}")).unwrap_or_default();
            out.extra.push(if prop == KINDS[0] {
                format!("{}:{value}", KINDS[1])
            } else if !is_member_prop(&prop) {
                l.clone()
            } else {
                match read_member(l) {
                    Some(GroupMember::Address(a)) => match uid_of(&a.email) {
                        Some(uid) => format!("{}:urn:uuid:{}", MEMBERS[1], bare_uid(&uid)),
                        None => format!("{}{params}:{value}", MEMBERS[1]),
                    },
                    _ => format!("{}{params}:{value}", MEMBERS[1]),
                }
            });
        }
        out
    }
}

/// What changed in a group's members between `was` and `now`: those to add, and the addresses to
/// take out.
pub fn member_changes(was: &Card, now: &Card) -> (Vec<EmailAddress>, Vec<String>) {
    let addresses = |c: &Card| -> Vec<EmailAddress> {
        c.group_members().into_iter().filter_map(|m| if let GroupMember::Address(a) = m { Some(a) } else { None }).collect()
    };
    let (was, now) = (addresses(was), addresses(now));
    let set = |l: &[EmailAddress]| l.iter().map(|a| a.email.to_lowercase()).collect::<std::collections::HashSet<_>>();
    let (in_was, in_now) = (set(&was), set(&now));
    (
        now.into_iter().filter(|a| !in_was.contains(&a.email.to_lowercase())).collect(),
        was.into_iter().filter(|a| !in_now.contains(&a.email.to_lowercase())).map(|a| a.email).collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(lines: &str) -> Card {
        parse(&format!("BEGIN:VCARD\r\nVERSION:4.0\r\nUID:g\r\nFN:Team\r\n{lines}END:VCARD\r\n")).remove(0)
    }

    /// A name a parameter's quotes hold is read whole: a `;` in it doesn't end it.
    #[test]
    fn a_members_name_keeps_its_semicolon() {
        let mut c = Card { uid: "g".into(), name: "Team".into(), ..Default::default() };
        c.mark_group();
        c.add_members(&[EmailAddress::new("Dupont; Jean", "jean@studio.example")]);
        for c in [c.clone(), c.as_older_group(|_| None)] {
            let back = parse(&write(&c)).remove(0);
            assert_eq!(back.group_members(), [GroupMember::Address(EmailAddress::new("Dupont; Jean", "jean@studio.example"))]);
        }
    }

    #[test]
    fn members_go_both_ways() {
        let mut c = Card { uid: "g".into(), name: "Team".into(), ..Default::default() };
        c.mark_group();
        let people = [EmailAddress::new("Park, Zoe: \"Z\"", "zoe@studio.example"), EmailAddress::new("", "a&b%c@studio.example")];
        assert_eq!(c.add_members(&people), 2);
        assert!(!c.add_member(&EmailAddress::new("Other", "ZOE@studio.example")), "there already");
        let back = parse(&write(&c)).remove(0);
        assert!(back.is_group());
        assert_eq!(
            back.group_members(),
            [
                GroupMember::Address(EmailAddress::new("Park, Zoe: 'Z'", "zoe@studio.example")),
                GroupMember::Address(EmailAddress::new("", "a&b%c@studio.example"))
            ]
        );
    }

    /// The two forms are read; what isn't understood is told apart and stays when another goes.
    #[test]
    fn what_isnt_understood_stays() {
        let c = "X-ADDRESSBOOKSERVER-KIND:group\r\nX-ADDRESSBOOKSERVER-MEMBER:urn:uuid:AB-1\r\n\
                 MEMBER:tel:+33-1\r\nMEMBER:mailto:ana@studio.example\r\nMEMBER;PREF=1:mailto:bo@studio.example?subject=x\r\n";
        let mut c = group(c);
        assert!(c.is_group());
        assert_eq!(c.group_members().len(), 4);
        assert_eq!(c.group_members()[0], GroupMember::Card("AB-1".into()));
        assert_eq!(c.group_members()[1], GroupMember::Unread("tel:+33-1".into()));
        assert_eq!(c.remove_members(|m| matches!(m, GroupMember::Address(a) if a.email.starts_with("ana"))), 1);
        let text = write(&c);
        assert!(text.contains("MEMBER:tel:+33-1") && text.contains("MEMBER;PREF=1:mailto:bo@studio.example?subject=x"), "{text}");
        assert!(!text.contains("ana@"));
    }

    /// A name can't pass for another's address, turn the text around or start a line; an address
    /// that isn't plainly one is no address.
    #[test]
    fn hostile_names_and_addresses() {
        let mut c = group("KIND:group\r\n");
        assert!(!c.add_member(&EmailAddress::new("Zoe", "zoe@studio.example\r\nEND:VCARD")));
        assert!(!c.add_member(&EmailAddress::new("Zoe", "zo\u{202E}e@studio.example")));
        assert!(!c.add_member(&EmailAddress::new("Zoe", "zo\u{200B}e@studio.example")));
        assert!(c.add_member(&EmailAddress::new("boss@studio.example", "evil@other.example")));
        assert!(c.add_member(&EmailAddress::new("Z\u{202E}oe\r\nMEMBER:mailto:x@y.example", "zoe@studio.example")));
        let back = parse(&write(&c)).remove(0).group_members();
        assert_eq!(back.len(), 2, "{back:?}");
        assert!(matches!(&back[0], GroupMember::Address(a) if a.name.is_empty()));
        let c = group("KIND:group\r\nMEMBER:mailto:a%0D%0Ab@studio.example\r\nMEMBER;X-CN=\"ceo@studio.example\":mailto:x@evil.example\r\n");
        assert!(matches!(&c.group_members()[0], GroupMember::Unread(_)));
        assert!(matches!(&c.group_members()[1], GroupMember::Address(a) if a.name.is_empty()));
    }

    /// A big group is read whole, beside its other lines; past the bound, it's known to have more.
    #[test]
    fn a_big_group_is_never_cut_unsaid() {
        let lines = |n: usize| (0..n).map(|i| format!("MEMBER:mailto:p{i}@studio.example\r\n")).collect::<String>();
        let c = group(&format!("KIND:group\r\n{}X-OTHER:kept\r\n", lines(1000)));
        assert_eq!((c.group_members().len(), c.members_left_out), (1000, false));
        assert!(c.extra.iter().any(|l| l == "X-OTHER:kept"));
        let c = group(&format!("KIND:group\r\n{}", lines(MAX_GROUP_MEMBERS + 1)));
        assert_eq!((c.group_members().len(), c.members_left_out), (MAX_GROUP_MEMBERS, true));
    }

    #[test]
    fn the_older_form_names_the_cards_it_can() {
        let mut c = group("KIND:group\r\nX-OTHER:kept\r\n");
        c.add_members(&[EmailAddress::new("Zoe", "zoe@studio.example"), EmailAddress::new("Bo", "bo@studio.example")]);
        let old = c.as_older_group(|a| a.starts_with("zoe").then(|| "urn:uuid:Z-1".to_string()));
        let text = write(&old);
        assert!(text.contains("VERSION:3.0") && text.contains("X-ADDRESSBOOKSERVER-KIND:group") && text.contains("X-OTHER:kept"), "{text}");
        assert!(text.contains("X-ADDRESSBOOKSERVER-MEMBER:urn:uuid:Z-1") && !text.contains("\r\nMEMBER"), "{text}");
        let back = parse(&text).remove(0).group_members();
        assert_eq!(back, [GroupMember::Card("Z-1".into()), GroupMember::Address(EmailAddress::new("Bo", "bo@studio.example"))]);
    }
}
