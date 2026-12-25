// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Google Contacts' numbered columns: `E-mail 1 - Value` and its `E-mail 1 - Label`.

use super::super::super::{MAX_CARD_ADDRESSES, MAX_CARD_EMAILS, MAX_CARD_LINKS, MAX_CARD_PHONES};
use super::{Binding, Kind, Part, Target};

/// Split a folded numbered Google name (`email1value`) into its zero-based slot and suffix.
fn numbered<'a>(name: &'a str, prefix: &str) -> Option<(usize, &'a str)> {
    let rest = name.strip_prefix(prefix)?;
    let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
    let (number, suffix) = rest.split_at_checked(digits)?;
    if number.is_empty() {
        return None;
    }
    let slot = number.parse::<usize>().ok()?.checked_sub(1)?;
    Some((slot, suffix))
}

fn value(target: Target, slot: usize, kind: Kind) -> Binding {
    match target {
        Target::Email => Binding::Email(slot, kind),
        Target::Phone => Binding::Phone(slot, kind),
        Target::Web => Binding::Web(slot, kind),
        Target::Address => Binding::Address(slot, kind, Part::Formatted),
    }
}

/// Google's numbered values and labels, and its numbered postal addresses and organization.
pub(super) fn numbered_column(name: &str) -> Option<Binding> {
    for (prefix, target, max) in [
        ("email", Target::Email, MAX_CARD_EMAILS),
        ("phone", Target::Phone, MAX_CARD_PHONES),
        ("website", Target::Web, MAX_CARD_LINKS),
        ("webpage", Target::Web, MAX_CARD_LINKS),
    ] {
        if let Some((slot, suffix)) = numbered(name, prefix) {
            if slot >= max {
                return None;
            }
            return match suffix {
                "value" => Some(value(target, slot, Kind::Label(target, slot))),
                "label" | "type" => Some(Binding::Label(target, slot)),
                // `Web Page 3`, `E-mail 4 Address`.
                "" if target == Target::Web => Some(value(target, slot, Kind::Fixed(""))),
                "" | "address" if target == Target::Email => Some(value(target, slot, Kind::Fixed(""))),
                _ => None,
            };
        }
    }
    if let Some((slot, suffix)) = numbered(name, "address") {
        if slot >= MAX_CARD_ADDRESSES {
            return None;
        }
        let kind = Kind::Label(Target::Address, slot);
        return match suffix {
            "label" | "type" => Some(Binding::Label(Target::Address, slot)),
            "formatted" => Some(Binding::Address(slot, kind, Part::Formatted)),
            "street" => Some(Binding::Address(slot, kind, Part::Street(0))),
            "street2" | "extendedaddress" => Some(Binding::Address(slot, kind, Part::Street(1))),
            "pobox" => Some(Binding::Address(slot, kind, Part::PoBox)),
            "city" => Some(Binding::Address(slot, kind, Part::City)),
            "region" | "state" => Some(Binding::Address(slot, kind, Part::Region)),
            "postalcode" | "zip" | "zipcode" => Some(Binding::Address(slot, kind, Part::Postcode)),
            "country" => Some(Binding::Address(slot, kind, Part::Country)),
            _ => None,
        };
    }
    if let Some((0, suffix)) = numbered(name, "organization") {
        return match suffix {
            "name" => Some(Binding::Org),
            "department" => Some(Binding::Department),
            "title" => Some(Binding::Title),
            _ => None,
        };
    }
    None
}
