// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Contacts: a Graph contact read as a card, and a card written as Graph's JSON.

use super::*;

/// What is read of each contact.
pub(super) const CONTACT_FIELDS: &str = "id,changeKey,displayName,givenName,middleName,surname,generation,title,emailAddresses,businessPhones,homePhones,mobilePhone,companyName,department,jobTitle,profession,officeLocation,manager,assistantName,businessHomePage,imAddresses,nickName,spouseName,personalNotes,businessAddress,homeAddress,otherAddress,birthday,categories";

/// A Graph contact as a card.
pub fn card_of(v: &Value) -> Option<Card> {
    let id = s(v, "id");
    if id.is_empty() {
        return None;
    }
    let typed = |value: String, kind: &str| Typed { value, kind: kind.to_string() };
    let mut phones: Vec<Typed> = Vec::new();
    for (k, kind) in [("businessPhones", "work"), ("homePhones", "home")] {
        phones.extend(v.get(k).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(|p| typed(p.to_string(), kind)));
    }
    if let Some(m) = v.get("mobilePhone").and_then(Value::as_str).filter(|m| !m.is_empty()) {
        phones.push(typed(m.to_string(), "cell"));
    }
    let mut card = Card {
        uid: id,
        name: s(v, "displayName"),
        given: s(v, "givenName"),
        family: s(v, "surname"),
        emails: v
            .get("emailAddresses")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|e| s(e, "address"))
            .filter(|a| !a.is_empty())
            .map(|a| typed(a, ""))
            .collect(),
        phones,
        org: s(v, "companyName"),
        department: s(v, "department"),
        title: s(v, "jobTitle"),
        profession: s(v, "profession"),
        office: s(v, "officeLocation"),
        manager: s(v, "manager"),
        assistant: s(v, "assistantName"),
        web_pages: quatrelle_model::vcard::plain_links([s(v, "businessHomePage").as_str()]),
        ims: quatrelle_model::vcard::plain_links(v.get("imAddresses").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str)),
        nickname: s(v, "nickName"),
        spouse: s(v, "spouseName"),
        anniversary: quatrelle_jmap::utc_date(&s(v, "weddingAnniversary"))
            .map(|t| {
                let (y, m, d) = quatrelle_model::dates::civil_from_days((t + 12 * 3600 - 1).div_euclid(86_400));
                format!("{y:04}-{m:02}-{d:02}")
            })
            .unwrap_or_default(),
        note: s(v, "personalNotes"),
        addresses: [("businessAddress", "work"), ("homeAddress", "home"), ("otherAddress", "")]
            .into_iter()
            .filter_map(|(k, kind)| {
                let a = v.get(k)?;
                let a = PostalAddress {
                    kind: kind.into(),
                    street: s(a, "street"),
                    city: s(a, "city"),
                    region: s(a, "state"),
                    postcode: s(a, "postalCode"),
                    country: s(a, "countryOrRegion"),
                };
                (!a.is_empty()).then_some(a)
            })
            .collect(),
        // The start of the day where it was set, in UTC (or noon, as Quatrelle writes it).
        birthday: quatrelle_jmap::utc_date(&s(v, "birthday"))
            .map(|t| {
                let (y, m, d) = quatrelle_model::dates::civil_from_days((t + 12 * 3600 - 1).div_euclid(86_400));
                format!("{y:04}-{m:02}-{d:02}")
            })
            .and_then(|b| quatrelle_model::vcard::birthday_of(&b))
            .unwrap_or_default(),
        categories: quatrelle_model::vcard::card_categories(
            v.get("categories").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str),
        ),
        ..Card::default()
    };
    // The name's other parts: Graph's `title` is the prefix (`Dr.`), `generation` the suffix.
    card.set_name_extras(&s(v, "middleName"), &s(v, "title"), &s(v, "generation"));
    Some(card)
}

/// A card as Graph's JSON.
pub fn card_json(c: &Card) -> Value {
    let [middle, prefix, suffix] = c.name_extras();
    let phones = |kind: &str| c.phones.iter().filter(|p| p.kind.to_ascii_lowercase().contains(kind)).map(|p| p.value.clone()).collect::<Vec<_>>();
    let mut work = phones("work");
    let other: Vec<String> = c.phones.iter().filter(|p| p.kind.is_empty()).map(|p| p.value.clone()).collect();
    work.extend(other);
    let address = |kind: &str| {
        let a = c.addresses.iter().find(|a| if kind.is_empty() { !matches!(a.kind.as_str(), "work" | "home") } else { a.kind == kind });
        a.map_or_else(
            || json!({}),
            |a| json!({"street": a.street, "city": a.city, "state": a.region, "postalCode": a.postcode, "countryOrRegion": a.country}),
        )
    };
    json!({
        "displayName": c.display(),
        "givenName": c.given,
        "middleName": middle,
        "surname": c.family,
        "generation": suffix,
        "title": prefix,
        "emailAddresses": c.emails.iter().map(|e| json!({"address": e.value, "name": c.display()})).collect::<Vec<_>>(),
        "businessPhones": work,
        "homePhones": phones("home"),
        "mobilePhone": phones("cell").first().cloned().unwrap_or_default(),
        "companyName": c.org,
        "department": c.department,
        "jobTitle": c.title,
        "profession": c.profession,
        "officeLocation": c.office,
        "manager": c.manager,
        "assistantName": c.assistant,
        "businessHomePage": c.web_pages.first().map(|t| t.value.as_str()).unwrap_or_default(),
        "imAddresses": c.ims.iter().map(|t| t.value.trim()).filter(|v| !v.is_empty()).take(3).collect::<Vec<_>>(),
        "nickName": c.nickname,
        "spouseName": c.spouse,
        "personalNotes": c.note,
        "businessAddress": address("work"),
        "homeAddress": address("home"),
        "otherAddress": address(""),
        "birthday": quatrelle_model::vcard::birthday_for_exchange(&c.birthday).map(|b| format!("{b}T12:00:00Z")),
        "categories": quatrelle_model::vcard::card_categories(c.categories.iter().map(String::as_str)),
    })
}
