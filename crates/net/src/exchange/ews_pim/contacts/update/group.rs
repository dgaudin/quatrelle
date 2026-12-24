// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A contact group (`DistributionList`) made and changed where Exchange keeps it ([MS-OXWSDLIST]
//! 3.1.4). Its members are never written as a list: those added here are appended
//! (`AppendToItemField` on `distributionlist:Members`), those taken out here deleted one by one
//! by their key (`distributionlist:Members:Member`), so a member this client can't read (a
//! public folder, a member kept as a MAPI entry) stays, as does one added elsewhere meanwhile.
//!
//! The group is read first and changed only as it was read (`NeverOverwrite` with its change
//! key): changed in between, it's read again. A name or a note changed on both sides stays the
//! server's. After its members change it's read back: a server that took the change without
//! keeping it is not believed.

use quatrelle_model::EmailAddress;
use quatrelle_model::vcard::{member_changes, plain_address};

use super::*;

/// What a server that didn't keep a change of members is said to have done.
const NOT_KEPT: &str = "the server didn't keep the change of its members";
const MEMBERS_UNSAID: &str = "this server doesn't say who is in it, so no one can be taken out of it here";
const ANOTHER_NAME: &str = "renamed elsewhere too: the server's name is kept";
const ANOTHER_NOTE: &str = "its note was changed elsewhere too: the server's is kept";
/// The answer to a change of an item that changed since it was read.
const CONFLICT: &str = "ErrorIrresolvableConflict";

/// What became of a group's change.
pub(super) enum Written {
    Done(Box<StoredCard>),
    /// Refused for good: the server's group, to have back here, and why.
    Refused(Box<StoredCard>, String),
}

/// A group as a new item, its fields in the schema's order.
pub(super) fn group_xml(c: &Card) -> String {
    let categories = card_categories(c.categories.iter().map(String::as_str));
    let list: String = categories.iter().map(|n| format!("<t:String>{}</t:String>", esc(n))).collect();
    let categories = if list.is_empty() { list } else { format!("<t:Categories>{list}</t:Categories>") };
    let (people, _) = member_changes(&Card::default(), c);
    let members = if people.is_empty() { String::new() } else { members_xml(&people) };
    format!(
        "<t:DistributionList><t:Body BodyType=\"Text\">{}</t:Body>{categories}<t:DisplayName>{}</t:DisplayName>{members}</t:DistributionList>",
        esc(&c.note),
        esc(c.display().trim())
    )
}

/// `people` as members, each by its address alone (a one-off member, as Outlook keeps an address
/// typed).
fn members_xml(people: &[EmailAddress]) -> String {
    let each: String = people
        .iter()
        .map(|a| {
            let name = if a.name.is_empty() { &a.email } else { &a.name };
            format!(
                "<t:Member><t:Mailbox><t:Name>{}</t:Name><t:EmailAddress>{}</t:EmailAddress><t:RoutingType>SMTP</t:RoutingType>\
                 <t:MailboxType>OneOff</t:MailboxType></t:Mailbox></t:Member>",
                esc(name),
                esc(&a.email)
            )
        })
        .collect();
    format!("<t:Members>{each}</t:Members>")
}

/// The group's item as the server has it now, its members too when it says them.
fn group_item(c: &Client, id: &str) -> Result<El> {
    let m = super::super::super::push::call_item(
        c,
        &format!(
            "<m:GetItem><m:ItemShape><t:BaseShape>AllProperties</t:BaseShape><t:BodyType>Text</t:BodyType><t:AdditionalProperties>{CONTACT_FIELDS}\
             <t:FieldURI FieldURI=\"distributionlist:Members\"/></t:AdditionalProperties></m:ItemShape>\
             <m:ItemIds><t:ItemId Id=\"{}\"/></m:ItemIds></m:GetItem>",
            esc(id)
        ),
    );
    match m {
        Ok(m) => m.child("Items").and_then(|i| i.kids.first()).cloned().ok_or_else(|| NetError::Protocol("the contact group wasn't given".into())),
        // A server that doesn't know the members' field: read without it.
        Err(NetError::No(why)) => {
            log::info!("ews: a contact group's members' field refused ({why}): read without it");
            item(c, id)
        }
        Err(e) => Err(e),
    }
}

/// The group's members with an address: it in lower case, and the key the server knows each by.
fn members(it: &El) -> Option<Vec<(String, String)>> {
    let list = it.child("Members")?;
    let address = |m: &El| m.child("Mailbox").and_then(|b| b.text_of("EmailAddress")).unwrap_or("").trim().to_lowercase();
    Some(list.children("Member").map(|m| (address(m), m.attr("Key").unwrap_or("").to_string())).filter(|(a, _)| plain_address(a)).collect())
}

fn put(uri: &str, inner: &str) -> String {
    format!("<t:SetItemField>{}<t:DistributionList>{inner}</t:DistributionList></t:SetItemField>", super::super::super::tasks::path(uri))
}

/// Group `k`, item `id` on the server: what changed here since its base written there, then moved
/// to its book's folder when that changed. What the server's own change won over is said in
/// `errors`.
pub(super) fn write(c: &Client, pim: &Pim, k: &StoredCard, id: &str, errors: &mut Vec<String>) -> Result<Written> {
    let base = pim.card_bases.get(&k.href).cloned().unwrap_or_else(|| CardBase { book: k.book.clone(), card: k.card.clone() });
    let (add, remove) = member_changes(&base.card, &k.card);
    let mut again = true;
    let (mut id, mut etag) = (id.to_string(), k.etag.clone());
    let mut card = k.card.clone();
    loop {
        let it = group_item(c, &id)?;
        let theirs = card_of(&it).unwrap_or_default();
        let refused = |why: &str| {
            let card = Card { uid: k.card.uid.clone(), ..theirs.clone() };
            let etag = it.child("ItemId").and_then(|i| i.attr("ChangeKey")).unwrap_or("").to_string();
            Ok(Written::Refused(Box::new(StoredCard { book: base.book.clone(), href: k.href.clone(), etag, card, dirty: false }), why.to_string()))
        };
        if !is_group_item(&it) {
            return refused("it isn't a contact group on the server");
        }
        let mut updates = Vec::new();
        let mut said = Vec::new();
        let (was, mine, now) = (base.card.display(), k.card.display(), theirs.display());
        card.name.clone_from(&mine);
        if was != mine && now != mine {
            if now == was {
                updates.push(put("contacts:DisplayName", &format!("<t:DisplayName>{}</t:DisplayName>", esc(mine.trim()))));
            } else {
                card.name = now;
                said.push(ANOTHER_NAME);
            }
        }
        card.note.clone_from(&k.card.note);
        let (was, mine, now) = (base.card.note.trim(), k.card.note.trim(), theirs.note.trim());
        if was != mine && now != mine {
            if now == was {
                updates.push(put("item:Body", &format!("<t:Body BodyType=\"Text\">{}</t:Body>", esc(mine))));
            } else {
                card.note.clone_from(&theirs.note);
                said.push(ANOTHER_NOTE);
            }
        }
        let there = members(&it);
        if there.is_none() && !remove.is_empty() {
            return refused(MEMBERS_UNSAID);
        }
        let there = there.unwrap_or_default();
        for (_, key) in there.iter().filter(|(a, _)| remove.iter().any(|r| r.eq_ignore_ascii_case(a))) {
            if key.is_empty() {
                return refused(MEMBERS_UNSAID);
            }
            updates.push(unset(&indexed("distributionlist:Members:Member", &esc(key))));
        }
        let new: Vec<EmailAddress> = add.iter().filter(|a| !there.iter().any(|(t, _)| t.eq_ignore_ascii_case(&a.email))).cloned().collect();
        if !new.is_empty() {
            updates.push(format!(
                "<t:AppendToItemField><t:FieldURI FieldURI=\"distributionlist:Members\"/><t:DistributionList>{}</t:DistributionList></t:AppendToItemField>",
                members_xml(&new)
            ));
        }
        if !updates.is_empty() {
            let key = it.child("ItemId").and_then(|i| i.attr("ChangeKey")).unwrap_or("");
            let sent = super::super::super::push::call_item(
                c,
                &format!(
                    "<m:UpdateItem ConflictResolution=\"NeverOverwrite\"><m:ItemChanges><t:ItemChange><t:ItemId Id=\"{}\" ChangeKey=\"{}\"/>\
                     <t:Updates>{}</t:Updates></t:ItemChange></m:ItemChanges></m:UpdateItem>",
                    esc(&id),
                    esc(key),
                    updates.concat()
                ),
            );
            let m = match sent {
                Ok(m) => m,
                // Changed since it was just read: read again, once; then at the next sync.
                Err(e) if e.to_string().contains(CONFLICT) => {
                    if std::mem::take(&mut again) {
                        continue;
                    }
                    return Err(NetError::Later("this contact group keeps changing on the server".into()));
                }
                Err(NetError::No(why)) => return refused(&format!("the server refused the change ({why})")),
                Err(e) => return Err(e),
            };
            let (new_id, new_key) = new_id(&m);
            if !new_id.is_empty() {
                id = new_id;
            }
            etag = new_key;
            if !(add.is_empty() && remove.is_empty()) && !kept(c, &id, &add, &remove) {
                return refused(NOT_KEPT);
            }
        }
        errors.extend(said.into_iter().map(|s| format!("{}: {s}", k.card.display())));
        break;
    }
    let (folder, book) = super::super::super::contact_folders::folder_of(&k.book);
    let (_, was_in) = super::super::super::contact_folders::folder_of(&base.book);
    if book != was_in {
        let (new, key) = super::super::super::move_item(c, &id, &folder)?;
        if !new.is_empty() {
            (id, etag) = (new, key);
        }
    }
    Ok(Written::Done(Box::new(StoredCard { book: book.into(), href: format!("contact:{id}"), etag, card, dirty: false })))
}

/// The addresses of the group's members now, in lower case: `None` when they aren't known, the
/// server not saying them (neither with the group nor when it's expanded) or the group not read
/// just now. Such a server is taken at its word: its members are read again when they're shown.
pub(super) fn there_now(c: &Client, id: &str) -> Option<Vec<String>> {
    let it = match group_item(c, id) {
        Ok(it) => it,
        Err(e) => {
            log::info!("ews: a contact group not read back after its change ({e})");
            return None;
        }
    };
    if let Some(there) = members(&it) {
        return Some(there.into_iter().map(|(a, _)| a).collect());
    }
    // Not said with the group: one with no members, or a server that says them another way.
    match c.expand_list("", Some(id)) {
        Ok((there, false, _)) => Some(there.into_iter().map(|a| a.address.trim().to_lowercase()).collect()),
        Ok(_) => None,
        Err(e) => {
            log::info!("ews: a contact group's members not known after its change ({e})");
            None
        }
    }
}

/// Whether the group has now everyone in `add` and no one in `remove`, as far as it's known.
fn kept(c: &Client, id: &str, add: &[EmailAddress], remove: &[String]) -> bool {
    let Some(there) = there_now(c, id) else { return true };
    let has = |x: &str| there.iter().any(|t| *t == x.to_lowercase());
    add.iter().all(|a| has(&a.email)) && !remove.iter().any(|r| has(r))
}
