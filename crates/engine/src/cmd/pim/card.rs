// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A contact from the contact form's and the commands' params.

use super::*;

/// A card from command params, starting from `c`.
pub(crate) fn card_from(v: &Value, mut c: quatrelle_model::vcard::Card) -> Result<quatrelle_model::vcard::Card, CmdError> {
    let list = |k: &str| -> Option<Vec<String>> {
        match v.get(k)? {
            Value::String(s) => Some(s.split([',', ';', '\n']).map(str::trim).filter(|x| !x.is_empty()).map(str::to_string).collect()),
            Value::Array(a) => Some(a.iter().filter_map(Value::as_str).map(str::trim).filter(|x| !x.is_empty()).map(str::to_string).collect()),
            _ => None,
        }
    };
    // Long enough for whatever another client wrote: a value cut short would be changed.
    let short = |x: &str| -> String { x.trim().chars().take(1000).collect() };
    // The parts of the name, any of them given (the contact form gives them all, upstream #324).
    let parts = ["given", "middle", "family", "prefix", "suffix"].map(|k| p::str(v, k).map(short));
    let made_of_parts = composed(&c);
    // The name as shown, sent back unchanged (the contact form always sends it), keeps its parts;
    // changed alone, it has none.
    let renamed = p::str(v, "name").is_some_and(|n| n.trim() != c.display());
    if let Some(n) = p::str(v, "name").filter(|_| renamed) {
        c.name = short(n);
        if parts.iter().all(Option::is_none) {
            c.given.clear();
            c.family.clear();
            c.name_rest.clear();
        }
    }
    if parts.iter().any(Option::is_some) {
        let [given, middle, family, prefix, suffix] = parts;
        let [middle_was, prefix_was, suffix_was] = c.name_extras();
        let (middle, prefix, suffix) = (middle.unwrap_or(middle_was), prefix.unwrap_or(prefix_was), suffix.unwrap_or(suffix_was));
        if let Some(g) = given {
            c.given = g;
        }
        if let Some(f) = family {
            c.family = f;
        }
        c.set_name_extras(&middle, &prefix, &suffix);
        // The name shown follows its parts while it was what they made (Outlook's Full Name).
        if !renamed && !c.name.trim().is_empty() && c.name.trim() == made_of_parts {
            c.name = composed(&c);
        }
    }
    use quatrelle_model::vcard::{MAX_CARD_LINKS, MAX_LINK_CHARS, PostalAddress, Typed};
    // A list of values, each a string or {"value", "kind"} (a phone's kind: work, home, cell,
    // fax, pager, or none), each at most `longest` characters.
    let typed = |k: &str, longest: usize| -> Option<Vec<Typed>> {
        match v.get(k)? {
            Value::Array(a) => Some(
                a.iter()
                    .filter_map(|x| match x {
                        Value::String(s) => Some(Typed { value: s.trim().to_string(), kind: String::new() }),
                        Value::Object(_) => Some(Typed {
                            value: p::str(x, "value").or_else(|| p::str(x, "number")).unwrap_or_default().trim().to_string(),
                            kind: p::str(x, "kind").unwrap_or_default().trim().to_ascii_lowercase(),
                        }),
                        _ => None,
                    })
                    .filter(|t| !t.value.is_empty())
                    .map(|mut t| {
                        t.value = t.value.chars().take(longest).collect();
                        t.kind = t.kind.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(20).collect();
                        t
                    })
                    .collect(),
            ),
            Value::String(_) => list(k).map(|l| l.into_iter().map(|value| Typed { value, kind: String::new() }).collect()),
            _ => None,
        }
    };
    // Given as text (the contact form's), a value keeps the kind it had.
    let bare =
        |k: &str| matches!(v.get(k), Some(Value::String(_))) || v.get(k).and_then(Value::as_array).is_some_and(|a| a.iter().all(Value::is_string));
    let kinds_kept = |list: Vec<Typed>, had: &[Typed], bare: bool| -> Vec<Typed> {
        list.into_iter()
            .map(|mut t| {
                if bare && let Some(old) = had.iter().find(|o| o.value == t.value) {
                    t.kind.clone_from(&old.kind);
                }
                t
            })
            .collect()
    };
    if let Some(e) = typed("emails", 300) {
        c.emails = kinds_kept(e.into_iter().take(quatrelle_model::vcard::MAX_CARD_EMAILS).collect(), &c.emails, bare("emails"));
    }
    if let Some(ph) = typed("phones", 300) {
        c.phones = ph.into_iter().take(quatrelle_model::vcard::MAX_CARD_PHONES).collect();
    }
    if let Some(list) = v.get("addresses").and_then(Value::as_array) {
        let field = |a: &Value, k: &str| p::str(a, k).unwrap_or_default().trim().chars().take(500).collect::<String>();
        c.addresses = list
            .iter()
            .filter(|a| a.is_object())
            .map(|a| PostalAddress {
                kind: field(a, "kind").to_ascii_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect(),
                street: field(a, "street"),
                city: field(a, "city"),
                region: field(a, "region"),
                postcode: field(a, "postcode"),
                country: field(a, "country"),
            })
            .filter(|a| !a.is_empty())
            .take(quatrelle_model::vcard::MAX_CARD_ADDRESSES)
            .collect();
    }
    // Web pages and IM addresses, each with its kind (upstream #324); `web` and `im`, as before
    // there were lists, the first of each.
    if let Some(pages) = typed("webPages", MAX_LINK_CHARS) {
        c.web_pages = kinds_kept(pages.into_iter().take(MAX_CARD_LINKS).collect(), &c.web_pages, bare("webPages"));
    }
    if let Some(ims) = typed("ims", 1000) {
        c.ims = kinds_kept(ims.into_iter().take(MAX_CARD_LINKS).collect(), &c.ims, bare("ims"));
    }
    for (k, list, given) in [("web", &mut c.web_pages, "webPages"), ("im", &mut c.ims, "ims")] {
        let Some(x) = p::str(v, k).filter(|_| v.get(given).is_none()).map(|x| x.trim().chars().take(1000).collect::<String>()) else { continue };
        match list.first_mut() {
            Some(first) if !x.is_empty() => first.value = x,
            Some(_) => {
                list.drain(..1);
            }
            None if !x.is_empty() => list.push(Typed { value: x, kind: String::new() }),
            None => {}
        }
    }
    c.drop_unused_lines();
    if let Some(list) = super::categories(v) {
        c.categories = quatrelle_model::vcard::card_categories(list.iter().map(String::as_str));
    }
    if let Some(b) = p::str(v, "birthday") {
        c.birthday = if b.trim().is_empty() {
            String::new()
        } else {
            quatrelle_model::vcard::birthday_of(b).ok_or_else(|| CmdError::Params(format!("`{b}` is not a date (YYYY-MM-DD)")))?
        };
    }
    for (k, field) in [
        ("org", &mut c.org),
        ("title", &mut c.title),
        ("note", &mut c.note),
        ("department", &mut c.department),
        ("office", &mut c.office),
        ("manager", &mut c.manager),
        ("assistant", &mut c.assistant),
        ("profession", &mut c.profession),
        ("nickname", &mut c.nickname),
        ("spouse", &mut c.spouse),
    ] {
        if let Some(x) = p::str(v, k) {
            *field = x.chars().take(10_000).collect();
        }
    }
    if let Some(a) = p::str(v, "anniversary") {
        c.anniversary = if a.trim().is_empty() {
            String::new()
        } else {
            quatrelle_model::vcard::birthday_of(a).ok_or_else(|| CmdError::Params(format!("`{a}` is not a date (YYYY-MM-DD)")))?
        };
    }
    if let Some(x) = p::str(v, "photo") {
        c.set_photo(photo_of(x)?.as_ref().map(|(kind, bytes)| (*kind, bytes.as_slice())));
    }
    Ok(c)
}

/// A picture given for a contact where it isn't kept (a Microsoft 365 account's contacts, upstream
/// issue #307): refused, rather than shown until the next sync takes it away.
pub(super) fn picture_kept(s: &Session, account: Option<&str>, uid: Option<&str>, v: &Value) -> Result<(), CmdError> {
    if p::str(v, "photo").is_some_and(|x| !x.trim().is_empty()) && !s.keeps_contact_picture(account, uid) {
        return Err(CmdError::Disabled("a picture isn't kept in a Microsoft 365 account's contacts".into()));
    }
    Ok(())
}

/// A contact's picture as `contact.create` and `contact.update` take it: a `data:` URI of a PNG,
/// JPEG, GIF or WebP picture in base64, its kind and bytes; `None` for "" (taken away). The bytes
/// must start as a picture of the kind said does: the card goes to its server, and other
/// programs decode it.
fn photo_of(x: &str) -> Result<Option<(&'static str, Vec<u8>)>, CmdError> {
    let x = x.trim();
    if x.is_empty() {
        return Ok(None);
    }
    let refused =
        || CmdError::Params("`photo` is a picture as a data: URI (PNG, JPEG, GIF or WebP in base64, at most 512 KB), or \"\" to take it away".into());
    let (head, data) = x.split_once(',').ok_or_else(refused)?;
    let head = head.to_ascii_lowercase();
    let kind = ["png", "jpeg", "gif", "webp"].into_iter().find(|k| head == format!("data:image/{k};base64")).ok_or_else(refused)?;
    // Larger than a picture's text could be: not decoded at all.
    if data.len() > quatrelle_model::vcard::MAX_PHOTO.saturating_mul(2) {
        return Err(refused());
    }
    let bytes = quatrelle_model::vcard::base64_decode(data)
        .filter(|b| !b.is_empty() && b.len() <= quatrelle_model::vcard::MAX_PHOTO && picture_kind(b) == Some(kind))
        .ok_or_else(refused)?;
    Ok(Some((kind, bytes)))
}

/// The kind of picture `bytes` start as (PNG, JPEG, GIF or WebP), by their signature.
fn picture_kind(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG") {
        Some("png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("jpeg")
    } else if bytes.starts_with(b"GIF8") {
        Some("gif")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("webp")
    } else {
        None
    }
}

/// The name its parts make, as Outlook's Full Name: prefix, given, middle and family names,
/// suffix.
fn composed(c: &quatrelle_model::vcard::Card) -> String {
    let [middle, prefix, suffix] = c.name_extras();
    [prefix.trim(), c.given.trim(), middle.trim(), c.family.trim(), suffix.trim()].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" ")
}
