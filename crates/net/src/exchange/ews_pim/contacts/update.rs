// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A contact changed here, written where Exchange keeps it: only what changed since the server
//! last had it ([`CardBase`]), field by field (`UpdateItem`), so what Quatrelle doesn't read of
//! the item stays — its files, its picture while it isn't changed here ([`photo`]), the numbers and addresses it has no place for, the
//! fields it doesn't know, its notes' formatting while they don't change. Its book changed, the
//! item is then moved (`MoveItem`), which keeps all of it. A contact group (`DistributionList`,
//! or any item of its class) is never written as a person: it has its own way ([`group`]). A new
//! contact is made (`CreateItem`), as is one
//! deleted on the server meanwhile (as before: what's here isn't lost).
//!
//! The item is read first: the entries it keeps tell where each address and number goes, and its
//! kind whether it's a person.

use quatrelle_model::pim::CardBase;
use quatrelle_model::vcard::{GroupMember, card_categories};

use super::*;

mod group;

/// The contacts changed here, sent: each changed in place, moved, or made.
pub(in crate::exchange::ews_pim) fn push_cards(c: &Client, pim: &Pim, out: &mut DavSync) {
    for k in pim.cards.iter().filter(|k| k.dirty) {
        if k.card.is_group() && !k.href.is_empty() {
            push_group(c, pim, k, out);
            continue;
        }
        let result = match k.href.strip_prefix("contact:").filter(|id| !id.is_empty()) {
            Some(id) => match write(c, pim, k, id, &mut out.errors) {
                // Deleted on the server meanwhile (in Outlook): made again with what's here.
                Err(NetError::Gone(why)) => {
                    log::info!("{}: not on the server any more ({why}): made again", k.card.display());
                    create(c, k, &mut out.errors)
                }
                r => r,
            },
            None => create(c, k, &mut out.errors),
        };
        match result {
            Ok(mut stored) => {
                kept_ims(c, &mut stored, out);
                out.card_stored(k, stored);
            }
            Err(e) => out.errors.push(format!("{}: {e}", k.card.display())),
        }
    }
}

/// A contact group changed here, sent: changed in place, or moved. Gone from the server
/// meanwhile, it goes here too, a copy kept: only its server knew its members, and made again it
/// would lose them. Refused, the server's comes back, a copy of the change kept.
fn push_group(c: &Client, pim: &Pim, k: &StoredCard, out: &mut DavSync) {
    let id = k.href.trim_start_matches("contact:");
    match group::write(c, pim, k, id, &mut out.errors) {
        Ok(group::Written::Done(stored)) => out.card_stored(k, *stored),
        Ok(group::Written::Refused(theirs, why)) => {
            out.errors.push(format!("{}: {why}", k.card.display()));
            out.cards_set_aside.push((k.book.clone(), k.card.uid.clone()));
            out.cards.push(*theirs);
        }
        Err(NetError::Gone(why)) => {
            log::info!("{}: a contact group not on the server any more ({why})", k.card.display());
            out.gone_cards.push(k.href.clone());
        }
        Err(e) => out.errors.push(format!("{}: {e}", k.card.display())),
    }
}

/// A contact sent with more than one instant-messaging address, read back: a server may keep
/// only the first, without a word (grommunio; Exchange keeps three). The card sent then holds
/// what the server kept, and [`DavSync::ims_kept_first`] says so.
fn kept_ims(c: &Client, stored: &mut StoredCard, out: &mut DavSync) {
    let sent = im_values(&stored.card).len();
    if sent < 2 {
        return;
    }
    let Some(id) = stored.href.strip_prefix("contact:").filter(|id| !id.is_empty()) else {
        return;
    };
    let theirs = match item(c, id) {
        Ok(it) => card_of(&it).map(|k| k.ims).unwrap_or_default(),
        Err(e) => {
            log::info!("{}: its instant-messaging addresses not read back ({e})", stored.card.display());
            return;
        }
    };
    if theirs.len() < sent {
        log::info!("{}: the server kept {} of its {sent} instant-messaging addresses", stored.card.display(), theirs.len());
        stored.card.ims = theirs;
        out.ims_kept_first.push(stored.card.uid.clone());
    }
}

/// A new contact, made in its own address book, then given its picture. One the server refuses is
/// said in `errors`, and the contact handed back without it: the picture alone is left to send.
/// So are the members of a new group the server made without them: still here, they're sent again
/// at the next sync, and set aside with a copy if it doesn't keep them then either.
fn create(c: &Client, k: &StoredCard, errors: &mut Vec<String>) -> Result<StoredCard> {
    let (folder, book) = super::super::contact_folders::folder_of(&k.book);
    let m = c.call_one(&format!(
        "<m:CreateItem><m:SavedItemFolderId>{folder}</m:SavedItemFolderId><m:Items>{}</m:Items></m:CreateItem>",
        if k.card.is_group() { group::group_xml(&k.card) } else { contact_xml(&k.card) }
    ))?;
    let (mut id, mut etag) = new_id(&m);
    let mut card = k.card.clone();
    if card.is_group() {
        let (people, _) = quatrelle_model::vcard::member_changes(&Card::default(), &card);
        let there = if people.is_empty() || id.is_empty() { None } else { group::there_now(c, &id) };
        if let Some(there) = there {
            let missing = |a: &str| !there.contains(&a.to_lowercase());
            if card.remove_members(|m| matches!(m, GroupMember::Address(a) if missing(&a.email))) > 0 {
                errors.push(format!("{}: made on the server without all its members: they are sent again at the next sync", card.display()));
            }
        }
    } else if card.photo.is_some() && !id.is_empty() {
        match photo::put(c, &id, card.photo.as_ref()) {
            Ok(Some(now)) => (id, etag) = now,
            Ok(None) => {}
            Err(e) => {
                errors.push(format!("{}: its picture: {e}", k.card.display()));
                card.photo = None;
            }
        }
    }
    Ok(StoredCard { book: book.into(), href: format!("contact:{id}"), etag, card, dirty: false })
}

/// Contact `k`, item `id` on the server: what changed since its base written there, then moved to
/// its book's folder when that changed. A change the server can't take on a contact group is said
/// in `errors` and let go.
fn write(c: &Client, pim: &Pim, k: &StoredCard, id: &str, errors: &mut Vec<String>) -> Result<StoredCard> {
    let it = item(c, id)?;
    // As the server last had it; one changed by a version that didn't keep that, weighed against
    // what the server has now.
    let base = pim.card_bases.get(&k.href).cloned().unwrap_or_else(|| CardBase { book: k.book.clone(), card: card_of(&it).unwrap_or_default() });
    let mut changes = updates(&base.card, &k.card, &it);
    let picture = base.card.photo != k.card.photo;
    // Written as a person only when it is one: a `Contact` whose class isn't a group's. What a
    // group was given here is let go, and the card goes back to what the server has.
    let refused = (it.name != "Contact" || is_group_item(&it)) && (picture || !changes.is_empty());
    if refused {
        errors.push(format!("{}: a contact group isn't changed as a person", k.card.display()));
        changes.clear();
    }
    let (mut id, mut etag) = (id.to_string(), k.etag.clone());
    if !changes.is_empty() {
        let m = super::super::push::call_item(
            c,
            &format!(
                "<m:UpdateItem ConflictResolution=\"AlwaysOverwrite\"><m:ItemChanges><t:ItemChange><t:ItemId Id=\"{}\"/>\
                 <t:Updates>{}</t:Updates></t:ItemChange></m:ItemChanges></m:UpdateItem>",
                esc(&id),
                changes.concat()
            ),
        )?;
        let (new, key) = new_id(&m);
        if !new.is_empty() {
            id = new;
        }
        etag = key;
    }
    if picture
        && !refused
        && let Some(now) = photo::put(c, &id, k.card.photo.as_ref())?
    {
        (id, etag) = now;
    }
    let (folder, book) = super::super::contact_folders::folder_of(&k.book);
    let (_, was_in) = super::super::contact_folders::folder_of(&base.book);
    if book != was_in {
        let (new, key) = super::super::move_item(c, &id, &folder)?;
        if !new.is_empty() {
            id = new;
            etag = key;
        }
    }
    let card = match card_of(&it).filter(|_| refused) {
        Some(theirs) => Card { uid: k.card.uid.clone(), ..theirs },
        None => k.card.clone(),
    };
    Ok(StoredCard { book: book.into(), href: format!("contact:{id}"), etag, card, dirty: false })
}

/// The item as the server has it now.
fn item(c: &Client, id: &str) -> Result<El> {
    let m = super::super::push::call_item(
        c,
        &format!(
            "<m:GetItem><m:ItemShape><t:BaseShape>AllProperties</t:BaseShape><t:BodyType>Text</t:BodyType>\
             <t:AdditionalProperties>{CONTACT_FIELDS}</t:AdditionalProperties></m:ItemShape>\
             <m:ItemIds><t:ItemId Id=\"{}\"/></m:ItemIds></m:GetItem>",
            esc(id)
        ),
    )?;
    m.child("Items").and_then(|i| i.kids.first()).cloned().ok_or_else(|| NetError::Protocol("the contact wasn't given".into()))
}

fn set(uri: &str, inner: &str) -> String {
    format!("<t:SetItemField>{}<t:Contact>{inner}</t:Contact></t:SetItemField>", super::super::tasks::path(uri))
}

fn unset(uri: &str) -> String {
    format!("<t:DeleteItemField>{}</t:DeleteItemField>", super::super::tasks::path(uri))
}

/// One entry of one of a contact's lists (an address, a number), as an update names it.
fn indexed(uri: &str, key: &str) -> String {
    format!("<t:IndexedFieldURI FieldURI=\"{uri}\" FieldIndex=\"{key}\"/>")
}

/// The updates that make item `it` (whose card was `was`) hold card `now`: only the fields that
/// changed, each set or taken off; an address or a number in the entry the server keeps it in.
fn updates(was: &Card, now: &Card, it: &El) -> Vec<String> {
    let mut out = Vec::new();
    let (before_was, after_was) = plain_fields(was);
    let (before_now, after_now) = plain_fields(now);
    for ((name, a), (_, b)) in before_was.iter().chain(&after_was).zip(before_now.iter().chain(&after_now)) {
        if a.trim() != b.trim() {
            let uri = format!("contacts:{name}");
            out.push(if b.trim().is_empty() { unset(&uri) } else { set(&uri, &format!("<t:{name}>{}</t:{name}>", esc(b.trim()))) });
        }
    }
    if was.private != now.private {
        out.push(set("item:Sensitivity", &format!("<t:Sensitivity>{}</t:Sensitivity>", if now.private { "Private" } else { "Normal" })));
    }
    if was.note != now.note {
        out.push(set("item:Body", &format!("<t:Body BodyType=\"Text\">{}</t:Body>", esc(&now.note))));
    }
    let categories = |c: &Card| card_categories(c.categories.iter().map(String::as_str));
    if categories(was) != categories(now) {
        let list: String = categories(now).iter().map(|n| format!("<t:String>{}</t:String>", esc(n))).collect();
        out.push(if list.is_empty() { unset("item:Categories") } else { set("item:Categories", &format!("<t:Categories>{list}</t:Categories>")) });
    }
    let ([_, prefix_was, _], [_, prefix, _]) = (was.name_extras(), now.name_extras());
    if prefix_was.trim() != prefix.trim() {
        out.push(if prefix.trim().is_empty() {
            unset(NAME_PREFIX)
        } else {
            set(NAME_PREFIX, &format!("<t:ExtendedProperty>{NAME_PREFIX}<t:Value>{}</t:Value></t:ExtendedProperty>", esc(prefix.trim())))
        });
    }
    if was.flag != now.flag {
        out.extend(flag_updates(now.flag.as_ref()));
    }
    for (name, a, b) in [
        ("Birthday", birthday_at(&was.birthday), birthday_at(&now.birthday)),
        ("WeddingAnniversary", anniversary_at(&was.anniversary), anniversary_at(&now.anniversary)),
    ] {
        if a != b {
            let uri = format!("contacts:{name}");
            out.push(match b {
                Some(day) => set(&uri, &format!("<t:{name}>{day}</t:{name}>")),
                None => unset(&uri),
            });
        }
    }
    if im_values(was) != im_values(now) {
        out.extend(im_updates(now, it));
    }
    // The second web page against what the item holds (the first is a field of its own, above).
    let has = crate::ews::extended_text(it, "0x3A50").map_or("", str::trim);
    if was.web_pages != now.web_pages && has != second_page(now) {
        let personal = second_page(now);
        out.push(if personal.is_empty() {
            unset(PERSONAL_HOME_PAGE)
        } else {
            set(PERSONAL_HOME_PAGE, &format!("<t:ExtendedProperty>{PERSONAL_HOME_PAGE}<t:Value>{}</t:Value></t:ExtendedProperty>", esc(personal)))
        });
    }
    if was.emails != now.emails {
        out.extend(email_updates(now, it));
    }
    if was.phones != now.phones {
        out.extend(phone_updates(now, it));
    }
    if was.addresses != now.addresses {
        out.extend(address_updates(now, it));
    }
    out
}

/// A flag set, changed or taken off, as [`flag_xml`] writes one.
fn flag_updates(flag: Option<&ContactFlag>) -> Vec<String> {
    let prop = |uri: &str, v: &str| set(uri, &format!("<t:ExtendedProperty>{uri}<t:Value>{v}</t:Value></t:ExtendedProperty>"));
    let Some(f) = flag else { return [FLAG_STATUS, FOLLOWUP_ICON, TASK_START, TASK_DUE].map(unset).to_vec() };
    let mut out = vec![prop(FLAG_STATUS, if f.done { "1" } else { "2" })];
    out.push(if f.done { unset(FOLLOWUP_ICON) } else { prop(FOLLOWUP_ICON, "6") });
    if quatrelle_model::job::is_day(&f.due) {
        let day = format!("{}T00:00:00Z", f.due);
        out.push(prop(TASK_START, &day));
        out.push(prop(TASK_DUE, &day));
    } else {
        out.push(unset(TASK_START));
        out.push(unset(TASK_DUE));
    }
    out
}

/// The card's addresses into the item's three email entries: those Quatrelle reads (an address
/// with an `@`) first, then the empty ones; one of the organisation's own form (no `@`) stays
/// where it is. Only an entry that changes is written.
fn email_updates(now: &Card, it: &El) -> Vec<String> {
    const KEYS: [&str; 3] = ["EmailAddress1", "EmailAddress2", "EmailAddress3"];
    let has = entries(it, "EmailAddresses");
    let value = |key: &str| has.iter().find(|(k, _)| k == key).map_or("", |(_, v)| v.as_str());
    let readable: Vec<&str> = KEYS.into_iter().filter(|k| value(k).contains('@')).collect();
    let mut slots = readable.iter().copied().chain(KEYS.into_iter().filter(|k| value(k).trim().is_empty()));
    let (mut out, mut used) = (Vec::new(), Vec::new());
    for e in now.emails.iter().map(|e| e.value.trim()).filter(|e| !e.is_empty()) {
        let Some(key) = slots.next() else { break };
        used.push(key);
        if plain_email(value(key)) != e {
            let entry = format!("<t:EmailAddresses><t:Entry Key=\"{key}\">{}</t:Entry></t:EmailAddresses>", esc(e));
            out.push(set(&indexed("contacts:EmailAddress", key), &entry));
        }
    }
    out.extend(readable.iter().filter(|k| !used.contains(k)).map(|k| unset(&indexed("contacts:EmailAddress", k))));
    out
}

/// The card's first three IM addresses into the item's three entries, in order: only an entry
/// that changes is written, one left empty taken off.
fn im_updates(now: &Card, it: &El) -> Vec<String> {
    let has = entries(it, "ImAddresses");
    let wanted = im_values(now);
    let mut out = Vec::new();
    for (i, key) in IM_KEYS.iter().enumerate() {
        let was = has.iter().find(|(k, _)| k == key).map_or("", |(_, v)| v.trim());
        let want = wanted.get(i).copied().unwrap_or_default();
        if was == want {
            continue;
        }
        let uri = indexed("contacts:ImAddress", key);
        out.push(if want.is_empty() {
            unset(&uri)
        } else {
            set(&uri, &format!("<t:ImAddresses><t:Entry Key=\"{key}\">{}</t:Entry></t:ImAddresses>", esc(want)))
        });
    }
    out
}

/// The card's numbers into the item's phone entries: a number the item has under the same kind
/// stays in its entry (the assistant's and the car's, which Quatrelle shows as other numbers,
/// included); one taken off the card goes; a new one takes the first entry free for its kind.
fn phone_updates(now: &Card, it: &El) -> Vec<String> {
    let has: Vec<(String, String)> = entries(it, "PhoneNumbers").into_iter().filter(|(_, v)| !v.is_empty()).collect();
    let mut wanted: Vec<&Typed> = now.phones.iter().filter(|p| !p.value.trim().is_empty()).collect();
    let (mut kept, mut gone): (Vec<&str>, Vec<&str>) = (Vec::new(), Vec::new());
    for (key, value) in &has {
        match wanted.iter().position(|p| p.value.trim() == value.trim() && phone_kind(&p.kind) == key_kind(key)) {
            Some(i) => {
                wanted.remove(i);
                kept.push(key);
            }
            None => gone.push(key),
        }
    }
    let (mut out, mut written): (Vec<String>, Vec<&str>) = (Vec::new(), Vec::new());
    for p in wanted {
        let taken: Vec<&str> = kept.iter().chain(&written).copied().collect();
        match free_phone_key(phone_kind(&p.kind), &taken) {
            Some(key) => {
                written.push(key);
                let entry = format!("<t:PhoneNumbers><t:Entry Key=\"{key}\">{}</t:Entry></t:PhoneNumbers>", esc(p.value.trim()));
                out.push(set(&indexed("contacts:PhoneNumber", key), &entry));
            }
            None => log::info!("a contact's number has no entry free on Exchange: not written"),
        }
    }
    out.extend(gone.iter().filter(|k| !written.contains(k)).map(|k| unset(&indexed("contacts:PhoneNumber", k))));
    out
}

/// The card's addresses into the item's business, home and other entries, part by part: only a
/// part that changes is written.
fn address_updates(now: &Card, it: &El) -> Vec<String> {
    let wanted = address_entries(now);
    let none = PostalAddress::default();
    let mut out = Vec::new();
    for key in ["Business", "Home", "Other"] {
        let want = wanted.iter().find(|(k, _)| *k == key).map_or(&none, |(_, a)| *a);
        let has = it.child("PhysicalAddresses").and_then(|l| l.children("Entry").find(|e| e.attr("Key") == Some(key)));
        for (name, value) in address_parts(want) {
            let (value, was) = (value.trim(), has.and_then(|e| e.text_of(name)).unwrap_or("").trim().replace("\r\n", "\n"));
            if value == was {
                continue;
            }
            let uri = indexed(&format!("contacts:PhysicalAddress:{name}"), key);
            out.push(if value.is_empty() {
                unset(&uri)
            } else {
                set(&uri, &format!("<t:PhysicalAddresses><t:Entry Key=\"{key}\"><t:{name}>{}</t:{name}></t:Entry></t:PhysicalAddresses>", esc(value)))
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ews::parse;

    fn full() -> Card {
        let mut c = Card {
            uid: "C1".into(),
            name: "Ana Lima".into(),
            given: "Ana".into(),
            family: "Lima".into(),
            nickname: "Nana".into(),
            org: "Contoso".into(),
            department: "Achats".into(),
            title: "Acheteuse".into(),
            profession: "Ingénieure".into(),
            office: "B2".into(),
            manager: "Zoe".into(),
            assistant: "Léa".into(),
            web_pages: vec![Typed { value: "https://contoso.example".into(), kind: "work".into() }],
            ims: ["sip:ana@contoso.example", "ana@chat.example", "ana@talk.example", "ana@fourth.example"]
                .map(|value| Typed { value: value.into(), kind: String::new() })
                .to_vec(),
            spouse: "Paul".into(),
            birthday: "1990-07-12".into(),
            anniversary: "2015-06-20".into(),
            emails: vec![Typed { value: "ana@contoso.example".into(), kind: String::new() }],
            phones: vec![Typed { value: "+33 1".into(), kind: "work".into() }],
            addresses: vec![PostalAddress { kind: "work".into(), city: "Nantes".into(), ..Default::default() }],
            ..Default::default()
        };
        c.set_name_extras("Maria", "Dr.", "Jr.");
        c
    }

    /// Every field in the order Exchange's schema has them (it refuses a contact in any other),
    /// under their schema names; read back the same.
    #[test]
    fn a_contact_is_written_in_the_schemas_order() {
        let xml = contact_xml(&full());
        let order = [
            "<t:Sensitivity>",
            "<t:Body ",
            "<t:ExtendedProperty>",
            "<t:DisplayName>",
            "<t:GivenName>",
            "<t:MiddleName>",
            "<t:Nickname>",
            "<t:CompanyName>",
            "<t:EmailAddresses>",
            "<t:PhysicalAddresses>",
            "<t:PhoneNumbers>",
            "<t:AssistantName>",
            "<t:Birthday>",
            "<t:BusinessHomePage>",
            "<t:Department>",
            "<t:Generation>",
            "<t:ImAddresses>",
            "<t:JobTitle>",
            "<t:Manager>",
            "<t:OfficeLocation>",
            "<t:Profession>",
            "<t:SpouseName>",
            "<t:Surname>",
            "<t:WeddingAnniversary>",
        ];
        let at: Vec<usize> = order.iter().map(|t| xml.find(t).unwrap_or_else(|| panic!("{t} missing: {xml}"))).collect();
        assert!(at.windows(2).all(|w| w[0] < w[1]), "{xml}");
        let back = card_of(parse(&xml.replace("<t:Contact>", "<t:Contact><t:ItemId Id=\"C1\"/>")).find("Contact").unwrap()).unwrap();
        let want = full();
        assert_eq!((back.nickname, back.spouse, back.anniversary), (want.nickname, want.spouse, want.anniversary));
        // Exchange keeps three IM addresses and one web page (its kind its own).
        assert_eq!(back.ims, want.ims[..3]);
        assert_eq!(back.web_pages.iter().map(|t| t.value.as_str()).collect::<Vec<_>>(), ["https://contoso.example"]);
    }

    /// Nothing changed, nothing written; one field changed, that field alone.
    #[test]
    fn only_what_changed_is_written() {
        let card = full();
        let it = parse(&contact_xml(&card));
        let it = it.find("Contact").unwrap();
        assert!(updates(&card, &card, it).is_empty());
        let mut changed = card.clone();
        changed.office = String::new();
        changed.private = true;
        let u = updates(&card, &changed, it);
        assert_eq!(u.len(), 2, "{u:?}");
        assert!(u[0].starts_with("<t:DeleteItemField><t:FieldURI FieldURI=\"contacts:OfficeLocation\"/>"), "{u:?}");
        assert!(u[1].contains("item:Sensitivity") && u[1].contains("<t:Contact><t:Sensitivity>Private</t:Sensitivity></t:Contact>"), "{u:?}");
    }
}
