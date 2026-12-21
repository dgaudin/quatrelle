// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! EWS contacts and sticky notes: items read as cards and notes, and written back.

use super::*;
use quatrelle_model::vcard::plain_links;

mod photo;
mod update;

pub(super) use update::push_cards;

/// A contact's fields of plain text, as Exchange's schema names them (`ContactItemType`), in its
/// order, with what of a card each holds: those before its addresses and numbers, then those
/// after (the birthday, the instant-messaging address and the anniversary go between, in
/// [`contact_xml`]).
fn plain_fields(c: &Card) -> ([(&'static str, String); 5], [(&'static str, String); 10]) {
    let [middle, _, suffix] = c.name_extras();
    (
        [
            ("DisplayName", c.display()),
            ("GivenName", c.given.clone()),
            ("MiddleName", middle),
            ("Nickname", c.nickname.clone()),
            ("CompanyName", c.org.clone()),
        ],
        [
            ("AssistantName", c.assistant.clone()),
            // Exchange has a field for one web page, the first; the second is its personal home
            // page ([`PERSONAL_HOME_PAGE`]).
            ("BusinessHomePage", c.web_pages.first().map(|t| t.value.clone()).unwrap_or_default()),
            ("Department", c.department.clone()),
            ("Generation", suffix),
            ("JobTitle", c.title.clone()),
            ("Manager", c.manager.clone()),
            ("OfficeLocation", c.office.clone()),
            ("Profession", c.profession.clone()),
            ("SpouseName", c.spouse.clone()),
            ("Surname", c.family.clone()),
        ],
    )
}

/// A card's addresses by the entry Exchange keeps each in (one each of business, home and
/// other: a second of a kind isn't kept).
fn address_entries(c: &Card) -> Vec<(&'static str, &PostalAddress)> {
    ["Business", "Home", "Other"]
        .into_iter()
        .filter_map(|key| {
            let kind = match key {
                "Business" => "work",
                "Home" => "home",
                _ => "",
            };
            c.addresses
                .iter()
                .find(|a| !a.is_empty() && (a.kind == kind || (key == "Other" && !matches!(a.kind.as_str(), "work" | "home"))))
                .map(|a| (key, a))
        })
        .collect()
}

/// An address's parts, as Exchange names them.
fn address_parts(a: &PostalAddress) -> [(&'static str, &str); 5] {
    [("Street", &a.street), ("City", &a.city), ("State", &a.region), ("CountryOrRegion", &a.country), ("PostalCode", &a.postcode)]
}

/// The kind of number a phone's kind is, as Exchange's entries are told apart.
fn phone_kind(kind: &str) -> &'static str {
    match kind {
        "cell" | "mobile" => "cell",
        "home" => "home",
        "fax" => "fax",
        "pager" => "pager",
        "work" => "work",
        _ => "",
    }
}

/// A day of a card (`YYYY-MM-DD`; a birthday without its year as Exchange keeps one) as the
/// moment Exchange keeps: midday UTC, so it's the same day everywhere.
fn birthday_at(day: &str) -> Option<String> {
    quatrelle_model::vcard::birthday_for_exchange(day).map(|b| format!("{b}T12:00:00Z"))
}

fn anniversary_at(day: &str) -> Option<String> {
    quatrelle_model::vcard::birthday_of(day).filter(|b| !b.starts_with("--")).map(|a| format!("{a}T12:00:00Z"))
}

/// A person, in the order EWS wants a contact's fields (Exchange refuses them in any other).
pub(super) fn contact_xml(c: &Card) -> String {
    let [_, prefix, _] = c.name_extras();
    // The item's own fields first, in the schema's order: its sensitivity, its notes, its
    // categories, then its extended properties.
    let sensitivity = if c.private { "Private" } else { "Normal" };
    let mut x = format!("<t:Contact><t:Sensitivity>{sensitivity}</t:Sensitivity><t:Body BodyType=\"Text\">{}</t:Body>", esc(&c.note));
    let categories = quatrelle_model::vcard::card_categories(c.categories.iter().map(String::as_str));
    if !categories.is_empty() {
        let list: String = categories.iter().map(|n| format!("<t:String>{}</t:String>", esc(n))).collect();
        x.push_str(&format!("<t:Categories>{list}</t:Categories>"));
    }
    x.push_str(&flag_xml(c.flag.as_ref()));
    // The prefix has no field of its own to write (Exchange gives it back in `CompleteName`): it
    // is its MAPI property, as Outlook keeps it.
    if !prefix.is_empty() {
        x.push_str(&format!("<t:ExtendedProperty>{NAME_PREFIX}<t:Value>{}</t:Value></t:ExtendedProperty>", esc(&prefix)));
    }
    let personal = second_page(c);
    if !personal.is_empty() {
        x.push_str(&format!("<t:ExtendedProperty>{PERSONAL_HOME_PAGE}<t:Value>{}</t:Value></t:ExtendedProperty>", esc(personal)));
    }
    let (before, after) = plain_fields(c);
    let put = |x: &mut String, name: &str, value: &str| {
        if !value.trim().is_empty() {
            x.push_str(&format!("<t:{name}>{}</t:{name}>", esc(value.trim())));
        }
    };
    for (name, value) in &before {
        put(&mut x, name, value);
    }
    if !c.emails.is_empty() {
        x.push_str("<t:EmailAddresses>");
        for (i, e) in c.emails.iter().take(3).enumerate() {
            x.push_str(&format!("<t:Entry Key=\"EmailAddress{}\">{}</t:Entry>", i + 1, esc(&e.value)));
        }
        x.push_str("</t:EmailAddresses>");
    }
    let addresses = address_entries(c);
    if !addresses.is_empty() {
        x.push_str("<t:PhysicalAddresses>");
        for (key, a) in addresses {
            x.push_str(&format!("<t:Entry Key=\"{key}\">"));
            for (name, v) in address_parts(a) {
                put(&mut x, name, v);
            }
            x.push_str("</t:Entry>");
        }
        x.push_str("</t:PhysicalAddresses>");
    }
    if !c.phones.is_empty() {
        x.push_str("<t:PhoneNumbers>");
        let mut used: Vec<&str> = Vec::new();
        for p in &c.phones {
            if let Some(key) = free_phone_key(phone_kind(&p.kind), &used) {
                used.push(key);
                x.push_str(&format!("<t:Entry Key=\"{key}\">{}</t:Entry>", esc(&p.value)));
            }
        }
        x.push_str("</t:PhoneNumbers>");
    }
    let [assistant, after @ ..] = &after;
    put(&mut x, assistant.0, &assistant.1);
    if let Some(b) = birthday_at(&c.birthday) {
        x.push_str(&format!("<t:Birthday>{b}</t:Birthday>"));
    }
    // Its web page, department and suffix come before the instant-messaging address; the rest
    // after it.
    let (early, late) = after.split_at(3);
    for (name, value) in early {
        put(&mut x, name, value);
    }
    let ims = im_values(c);
    if !ims.is_empty() {
        x.push_str("<t:ImAddresses>");
        for (key, im) in IM_KEYS.iter().zip(&ims) {
            x.push_str(&format!("<t:Entry Key=\"{key}\">{}</t:Entry>", esc(im)));
        }
        x.push_str("</t:ImAddresses>");
    }
    for (name, value) in late {
        put(&mut x, name, value);
    }
    if let Some(a) = anniversary_at(&c.anniversary) {
        x.push_str(&format!("<t:WeddingAnniversary>{a}</t:WeddingAnniversary>"));
    }
    x.push_str("</t:Contact>");
    x
}

/// Exchange's three IM address entries (`ImAddressDictionaryEntryType`'s keys).
const IM_KEYS: [&str; 3] = ["ImAddress1", "ImAddress2", "ImAddress3"];

/// The card's IM addresses Exchange keeps: the first three.
fn im_values(c: &Card) -> Vec<&str> {
    c.ims.iter().map(|t| t.value.trim()).filter(|v| !v.is_empty()).take(IM_KEYS.len()).collect()
}

/// The first of Exchange's phone entries free for a number of `kind` (one of a kind already full
/// goes to Other), `used` taken already.
fn free_phone_key(kind: &str, used: &[&str]) -> Option<&'static str> {
    PHONE_KEYS
        .iter()
        .find(|(k, kd)| *kd == kind && !used.contains(k))
        .or_else(|| PHONE_KEYS.iter().find(|(k, _)| *k == "OtherTelephone" && !used.contains(k)))
        .map(|(k, _)| *k)
}

/// A contact's follow-up flag as Outlook keeps it on the item ([MS-OXOFLAG] 2.2.1):
/// `PidTagFlagStatus` (2 flagged, 1 done), `PidTagFollowupIcon` (6, the red flag) while it's
/// open, and the day it's due as the task's start and due dates (the day's floating midnight).
fn flag_xml(flag: Option<&ContactFlag>) -> String {
    let Some(f) = flag else { return String::new() };
    let prop = |uri: &str, v: &str| format!("<t:ExtendedProperty>{uri}<t:Value>{v}</t:Value></t:ExtendedProperty>");
    let mut x = prop(FLAG_STATUS, if f.done { "1" } else { "2" });
    if !f.done {
        x.push_str(&prop(FOLLOWUP_ICON, "6"));
    }
    if quatrelle_model::job::is_day(&f.due) {
        let day = format!("{}T00:00:00Z", f.due);
        x.push_str(&prop(TASK_START, &day));
        x.push_str(&prop(TASK_DUE, &day));
    }
    x
}

/// The flag's properties, as EWS names them.
const FLAG_STATUS: &str = r#"<t:ExtendedFieldURI PropertyTag="0x1090" PropertyType="Integer"/>"#;
const FOLLOWUP_ICON: &str = r#"<t:ExtendedFieldURI PropertyTag="0x1095" PropertyType="Integer"/>"#;
const TASK_START: &str = r#"<t:ExtendedFieldURI DistinguishedPropertySetId="Task" PropertyId="33028" PropertyType="SystemTime"/>"#;
const TASK_DUE: &str = r#"<t:ExtendedFieldURI DistinguishedPropertySetId="Task" PropertyId="33029" PropertyType="SystemTime"/>"#;

/// What a contact is read with, besides all its properties: its flag and the day it's due, its
/// second web page, its categories, and its postal addresses part by part, in each of the three
/// entries. A server may
/// leave the categories out of `AllProperties`, and give the addresses only so, never whole
/// (grommunio): a contact read without them lost the server's categories when one was added
/// here, and kept there an address taken off here. Exchange gives them either way.
pub(super) const CONTACT_FIELDS: &str = concat!(
    r#"<t:ExtendedFieldURI PropertyTag="0x1090" PropertyType="Integer"/>"#,
    r#"<t:ExtendedFieldURI DistinguishedPropertySetId="Task" PropertyId="33029" PropertyType="SystemTime"/>"#,
    r#"<t:ExtendedFieldURI PropertyTag="0x3A50" PropertyType="String"/>"#,
    r#"<t:FieldURI FieldURI="item:Categories"/>"#,
    r#"<t:IndexedFieldURI FieldURI="contacts:PhysicalAddress:Street" FieldIndex="Business"/>"#,
    r#"<t:IndexedFieldURI FieldURI="contacts:PhysicalAddress:City" FieldIndex="Business"/>"#,
    r#"<t:IndexedFieldURI FieldURI="contacts:PhysicalAddress:State" FieldIndex="Business"/>"#,
    r#"<t:IndexedFieldURI FieldURI="contacts:PhysicalAddress:PostalCode" FieldIndex="Business"/>"#,
    r#"<t:IndexedFieldURI FieldURI="contacts:PhysicalAddress:CountryOrRegion" FieldIndex="Business"/>"#,
    r#"<t:IndexedFieldURI FieldURI="contacts:PhysicalAddress:Street" FieldIndex="Home"/>"#,
    r#"<t:IndexedFieldURI FieldURI="contacts:PhysicalAddress:City" FieldIndex="Home"/>"#,
    r#"<t:IndexedFieldURI FieldURI="contacts:PhysicalAddress:State" FieldIndex="Home"/>"#,
    r#"<t:IndexedFieldURI FieldURI="contacts:PhysicalAddress:PostalCode" FieldIndex="Home"/>"#,
    r#"<t:IndexedFieldURI FieldURI="contacts:PhysicalAddress:CountryOrRegion" FieldIndex="Home"/>"#,
    r#"<t:IndexedFieldURI FieldURI="contacts:PhysicalAddress:Street" FieldIndex="Other"/>"#,
    r#"<t:IndexedFieldURI FieldURI="contacts:PhysicalAddress:City" FieldIndex="Other"/>"#,
    r#"<t:IndexedFieldURI FieldURI="contacts:PhysicalAddress:State" FieldIndex="Other"/>"#,
    r#"<t:IndexedFieldURI FieldURI="contacts:PhysicalAddress:PostalCode" FieldIndex="Other"/>"#,
    r#"<t:IndexedFieldURI FieldURI="contacts:PhysicalAddress:CountryOrRegion" FieldIndex="Other"/>"#
);

/// A contact's flag as the item carries it (a status other than flagged or done is none).
fn flag_of(it: &El) -> Option<ContactFlag> {
    let done = match crate::ews::extended(it, "0x1090")? {
        2 => false,
        1 => true,
        _ => return None,
    };
    let due = crate::ews::lid_time(it, "Task", 33029);
    let due = if due > 0 {
        let (y, m, d) = quatrelle_model::dates::civil_from_days(due.div_euclid(86_400));
        format!("{y:04}-{m:02}-{d:02}")
    } else {
        String::new()
    };
    Some(ContactFlag { due, done })
}

/// PidTagDisplayNamePrefix (a contact's `Dr.`), which EWS has no field to set.
const NAME_PREFIX: &str = r#"<t:ExtendedFieldURI PropertyTag="0x3A45" PropertyType="String"/>"#;

/// PidTagPersonalHomePage: a contact's second web page, which EWS has no field for (its one,
/// `BusinessHomePage`, holds the first).
const PERSONAL_HOME_PAGE: &str = r#"<t:ExtendedFieldURI PropertyTag="0x3A50" PropertyType="String"/>"#;

/// A card's second web page, kept as its personal home page.
fn second_page(c: &Card) -> &str {
    c.web_pages.get(1).map_or("", |t| t.value.trim())
}

/// The entries of one of a contact's lists (`EmailAddresses`, `PhoneNumbers`): each one's key and
/// text.
fn entries(it: &El, list: &str) -> Vec<(String, String)> {
    it.child(list)
        .map(|l| l.children("Entry").map(|e| (e.attr("Key").unwrap_or("").to_string(), e.text.trim().to_string())).collect())
        .unwrap_or_default()
}

/// An email entry's address, without the kind Exchange may put before it.
fn plain_email(v: &str) -> &str {
    v.trim().trim_start_matches("SMTP:").trim_start_matches("smtp:")
}

/// Whether item `it` is a contact group. Exchange gives one as a `DistributionList`; a server
/// that gives it as another element (grommunio: an `Item`, its name in `Subject`) still says by
/// its class (`IPM.DistList`) what it is, and the class is what's believed.
pub(super) fn is_group_item(it: &El) -> bool {
    it.name == "DistributionList" || it.text_of("ItemClass").is_some_and(|c| c.trim().to_ascii_lowercase().starts_with("ipm.distlist"))
}

/// A contact as a card; a contact group (a `DistributionList`, or any item of its class) as one
/// marked so ([`Card::is_group`]), never written back as a person.
pub fn card_of(it: &El) -> Option<Card> {
    let group = is_group_item(it);
    let id = it.child("ItemId").and_then(|i| i.attr("Id"))?.to_string();
    let emails = entries(it, "EmailAddresses")
        .into_iter()
        .filter(|(_, v)| v.contains('@'))
        .map(|(_, v)| Typed { value: plain_email(&v).to_string(), kind: String::new() })
        .collect();
    let mut phones: Vec<Typed> =
        entries(it, "PhoneNumbers").into_iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| Typed { value: v, kind: key_kind(&k).into() }).collect();
    // As Outlook lists them: business, home, mobile, then the rest.
    phones.sort_by_key(|p| match p.kind.as_str() {
        "work" => 0,
        "home" => 1,
        "cell" => 2,
        _ => 3,
    });
    let addresses = it
        .child("PhysicalAddresses")
        .map(|l| {
            l.children("Entry")
                .map(|e| PostalAddress {
                    kind: match e.attr("Key").unwrap_or("") {
                        "Business" => "work",
                        "Home" => "home",
                        _ => "",
                    }
                    .into(),
                    street: e.text_of("Street").unwrap_or("").trim().replace("\r\n", "\n"),
                    city: e.text_of("City").unwrap_or("").trim().to_string(),
                    region: e.text_of("State").unwrap_or("").trim().to_string(),
                    postcode: e.text_of("PostalCode").unwrap_or("").trim().to_string(),
                    country: e.text_of("CountryOrRegion").unwrap_or("").trim().to_string(),
                })
                .filter(|a| !a.is_empty())
                .collect()
        })
        .unwrap_or_default();
    // Exchange keeps a birthday (and a wedding anniversary) as the start of that day where it
    // was set, in UTC (the evening before, east of Greenwich); Quatrelle writes noon. Either
    // way, the day from just after noon the day before to noon is the one.
    let day_of = |name: &str| -> String {
        it.text_of(name)
            .and_then(|b| quatrelle_jmap::utc_date(b.trim()))
            .map(|t| {
                let (y, m, d) = quatrelle_model::dates::civil_from_days((t + 12 * 3600 - 1).div_euclid(86_400));
                // The placeholder year Exchange stores for a day and month only isn't a year.
                quatrelle_model::vcard::birthday_of(&format!("{y:04}-{m:02}-{d:02}")).unwrap_or_else(|| format!("{y:04}-{m:02}-{d:02}"))
            })
            .unwrap_or_default()
    };
    let body = it.child("Body").map(|b| b.text.trim().to_string()).unwrap_or_default();
    let mut card = Card {
        uid: id,
        // A group given as another element has its name only as its subject.
        name: Some(text(it, "DisplayName")).filter(|n| !n.trim().is_empty() || !group).unwrap_or_else(|| text(it, "Subject")),
        given: text(it, "GivenName"),
        family: text(it, "Surname"),
        emails,
        phones,
        org: text(it, "CompanyName"),
        department: text(it, "Department"),
        title: text(it, "JobTitle"),
        profession: text(it, "Profession"),
        office: text(it, "OfficeLocation"),
        manager: text(it, "Manager"),
        assistant: text(it, "AssistantName"),
        web_pages: plain_links([text(it, "BusinessHomePage").as_str(), crate::ews::extended_text(it, "0x3A50").unwrap_or("")]),
        // In their keys' order, whichever the server gives first.
        ims: {
            let has = entries(it, "ImAddresses");
            plain_links(IM_KEYS.iter().filter_map(|k| has.iter().find(|(key, _)| key == k)).map(|(_, v)| v.as_str()))
        },
        nickname: text(it, "Nickname"),
        spouse: text(it, "SpouseName"),
        anniversary: day_of("WeddingAnniversary"),
        note: body,
        addresses,
        birthday: day_of("Birthday"),
        photo: None,
        categories: quatrelle_model::vcard::card_categories(
            it.child("Categories").map(|c| c.children("String").map(|s| s.text.as_str()).collect::<Vec<_>>()).unwrap_or_default(),
        ),
        private: matches!(private_kind(it), Some(PrivateKind::Private | PrivateKind::Confidential)),
        flag: flag_of(it),
        extra: if group { vec!["KIND:group".into()] } else { Vec::new() },
        ..Default::default()
    };
    // Its middle name and suffix have fields; its prefix is in the complete name Exchange makes.
    let prefix = it.child("CompleteName").map(|n| text(n, "Title")).unwrap_or_default();
    card.set_name_extras(&text(it, "MiddleName"), &prefix, &text(it, "Generation"));
    Some(card)
}

/// The kind of number one of Exchange's phone entries is read as (those Quatrelle has no kind
/// for, the assistant's or the car's, as other numbers).
fn key_kind(key: &str) -> &'static str {
    match key {
        "MobilePhone" => "cell",
        "HomePhone" | "HomePhone2" => "home",
        "BusinessFax" | "HomeFax" | "OtherFax" => "fax",
        "BusinessPhone" | "BusinessPhone2" | "CompanyMainPhone" => "work",
        "Pager" => "pager",
        _ => "",
    }
}

/// Exchange's phone entries, by the kind each takes (two of business and home).
const PHONE_KEYS: [(&str, &str); 9] = [
    ("BusinessPhone", "work"),
    ("BusinessPhone2", "work"),
    ("HomePhone", "home"),
    ("HomePhone2", "home"),
    ("MobilePhone", "cell"),
    ("BusinessFax", "fax"),
    ("HomeFax", "fax"),
    ("Pager", "pager"),
    ("OtherTelephone", ""),
];

/// A sticky note's colour and its window's size (MS-OXONOTE PidLidNoteColor 0x8B00,
/// PidLidNoteWidth 0x8B02, PidLidNoteHeight 0x8B03, in PSETID_Note), as EWS names them.
const NOTE_COLOR: &str = r#"<t:ExtendedFieldURI PropertySetId="0006200E-0000-0000-C000-000000000046" PropertyId="35584" PropertyType="Integer"/>"#;
const NOTE_WIDTH: &str = r#"<t:ExtendedFieldURI PropertySetId="0006200E-0000-0000-C000-000000000046" PropertyId="35586" PropertyType="Integer"/>"#;
const NOTE_HEIGHT: &str = r#"<t:ExtendedFieldURI PropertySetId="0006200E-0000-0000-C000-000000000046" PropertyId="35587" PropertyType="Integer"/>"#;
/// What a note is read with, besides all its properties: its colour and its window's size.
pub(super) const NOTE_FIELDS: &str = concat!(
    r#"<t:ExtendedFieldURI PropertySetId="0006200E-0000-0000-C000-000000000046" PropertyId="35584" PropertyType="Integer"/>"#,
    r#"<t:ExtendedFieldURI PropertySetId="0006200E-0000-0000-C000-000000000046" PropertyId="35586" PropertyType="Integer"/>"#,
    r#"<t:ExtendedFieldURI PropertySetId="0006200E-0000-0000-C000-000000000046" PropertyId="35587" PropertyType="Integer"/>"#
);

/// A note in Exchange's Notes folder (`IPM.StickyNote`).
pub fn note_of(it: &El) -> Option<StoredNote> {
    if !it.text_of("ItemClass").is_some_and(|c| c.starts_with("IPM.StickyNote")) {
        return None;
    }
    let id = it.child("ItemId")?;
    let href = format!("note:{}", id.attr("Id")?);
    let text = it.text_of("Body").map(str::to_string).filter(|b| !b.trim().is_empty()).unwrap_or_else(|| text(it, "Subject"));
    let named = |id: &str| {
        it.children("ExtendedProperty")
            .find(|p| p.find("ExtendedFieldURI").and_then(|f| f.attr("PropertyId")) == Some(id))
            .and_then(|p| p.text_of("Value"))
            .map(str::trim)
    };
    let color = named("35584")
        .and_then(|v| v.parse::<u8>().ok())
        .filter(|c| *c < quatrelle_model::pim::NOTE_COLORS)
        .unwrap_or(quatrelle_model::pim::NOTE_YELLOW);
    let side = |id: &str, min: u16| named(id).and_then(|v| v.parse::<i64>().ok()).map_or(0, |v| quatrelle_model::pim::note_side(v, min));
    let (width, height) = (side("35586", quatrelle_model::pim::NOTE_MIN_WIDTH), side("35587", quatrelle_model::pim::NOTE_MIN_HEIGHT));
    let modified = it.text_of("LastModifiedTime").and_then(quatrelle_jmap::utc_date).unwrap_or(0);
    Some(StoredNote {
        href: href.clone(),
        etag: id.attr("ChangeKey").unwrap_or("").to_string(),
        note: Note { uid: href, text: text.replace("\r\n", "\n"), color, modified, width, height },
        dirty: false,
    })
}

/// A note as EWS creates it: a message of class `IPM.StickyNote`, its first line the subject;
/// its window's size when it has one and `sized`.
pub(super) fn note_xml(n: &Note, sized: bool) -> String {
    let subject: String = n.title().chars().take(255).collect();
    let size = n
        .size()
        .filter(|_| sized)
        .map(|(w, h)| {
            format!(
                "<t:ExtendedProperty>{NOTE_WIDTH}<t:Value>{w}</t:Value></t:ExtendedProperty><t:ExtendedProperty>{NOTE_HEIGHT}<t:Value>{h}</t:Value></t:ExtendedProperty>"
            )
        })
        .unwrap_or_default();
    format!(
        "<t:Message><t:ItemClass>IPM.StickyNote</t:ItemClass><t:Subject>{}</t:Subject><t:Body BodyType=\"Text\">{}</t:Body>\
         <t:ExtendedProperty>{NOTE_COLOR}<t:Value>{}</t:Value></t:ExtendedProperty>{size}</t:Message>",
        esc(&subject),
        esc(&n.text),
        n.color
    )
}
