// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The fake EWS server's `UpdateItem`: a navigation shortcut's fields, a calendar item's, a
//! contact's or a task's (each on a copy, so a change refused leaves the item as it was), a
//! message's marks; and a calendar item, contact or task moved (`MoveItem`) under a new id, as
//! Exchange moves one.

use super::*;

impl Data {
    /// `UpdateItem`'s answers, one for each item change asked.
    pub(super) fn update_items(&mut self, op: &El) -> Vec<String> {
        let ok = |inner: String| format!("<m:R ResponseClass=\"Success\"><m:ResponseCode>NoError</m:ResponseCode>{inner}</m:R>");
        let err =
            |code: &str| format!("<m:R ResponseClass=\"Error\"><m:MessageText>{code}</m:MessageText><m:ResponseCode>{code}</m:ResponseCode></m:R>");
        let mut out = Vec::new();
        for ch in op.child("ItemChanges").map(|c| c.kids.clone()).unwrap_or_default() {
            let id = ch.child("ItemId").and_then(|i| i.attr("Id")).unwrap_or_default().to_string();
            // A navigation shortcut ([MS-OXOCFG] 2.2.9): its fields changed as asked.
            if let Some(pos) = self.wlinks.iter().position(|w| wlink_id(w).as_deref() == Some(id.as_str())) {
                // A message's update names what becomes of it, as Exchange requires
                // ("MessageDisposition attribute is required").
                if op.attr("MessageDisposition").is_none() {
                    out.push(err("ErrorMessageDispositionRequired"));
                    continue;
                }
                let mut e = parse(&self.wlinks[pos]);
                let mut item = e.kids.remove(0);
                let updates = ch.child("Updates").map(|u| u.kids.clone()).unwrap_or_default();
                let mut refused = false;
                for u in updates {
                    if u.name != "SetItemField" {
                        continue;
                    }
                    if let Some(field) = u.find("FieldURI").and_then(|f| f.attr("FieldURI")) {
                        let field = field.split(':').nth(1).unwrap_or("").to_string();
                        if !field.is_empty() {
                            let value = u.kids.iter().find(|k| k.name != "FieldURI").and_then(|w| w.kids.first()).cloned();
                            item.kids.retain(|k| k.name != field);
                            if let Some(v) = value {
                                if field == "Subject" {
                                    set_ext(&mut item, "0xE1D", "String", &v.text);
                                }
                                item.kids.push(v);
                            }
                        }
                    }
                    if let Some(tag) = u.child("ExtendedFieldURI").and_then(|f| f.attr("PropertyTag"))
                        && let Some(value) = u.find("ExtendedProperty").and_then(|p| p.text_of("Value"))
                    {
                        let kind = u.child("ExtendedFieldURI").and_then(|f| f.attr("PropertyType")).unwrap_or("String");
                        if wlinks::refuses_wlink_property(tag, kind, value) {
                            refused = true;
                            break;
                        }
                        set_ext(&mut item, tag, kind, value);
                    }
                }
                if refused {
                    out.push(err("ErrorInvalidPropertyValue"));
                    continue;
                }
                self.wlinks[pos] = xml(&item);
                out.push(ok(String::new()));
                continue;
            }
            if !self.may_change(&id) {
                out.push(err("ErrorAccessDenied"));
                continue;
            }
            // As Exchange: resolving against the item as last seen needs its change key.
            let keyed = ch.child("ItemId").and_then(|i| i.attr("ChangeKey")).is_some_and(|k| !k.is_empty());
            if op.attr("ConflictResolution") == Some("AutoResolve") && !keyed {
                out.push(err("ErrorChangeKeyRequiredForWriteOperations"));
                continue;
            }
            if let Some(how) = op.attr("SendMeetingInvitationsOrCancellations").filter(|_| self.pim.iter().any(|(i, _, _)| *i == id)) {
                self.meeting_sends.push(how.to_string());
            }
            // Changed by someone else since it was last read: refused, but to who overwrites.
            if let Some(at) = self.changed_since.iter().position(|(i, _)| *i == id) {
                let (_, theirs) = self.changed_since.remove(at);
                if let Some(slot) = self.pim.iter_mut().find(|(i, _, _)| *i == id) {
                    slot.2 = theirs;
                }
                if op.attr("ConflictResolution") != Some("AlwaysOverwrite") {
                    out.push(err("ErrorIrresolvableConflict"));
                    continue;
                }
            }
            // Changed on a copy: a change the server refuses leaves the item as it was.
            if let Some(pos) = self.pim.iter().position(|(i, _, _)| *i == id) {
                let Some(mut item) = self.pim.get(pos).map(|(_, _, el)| el.clone()) else { continue };
                let el = &mut item;
                let updates = ch.child("Updates").map(|u| u.kids.clone()).unwrap_or_default();
                if updates.iter().filter_map(|u| u.find("FieldURI").and_then(|f| f.attr("FieldURI"))).any(|uri| !field_uri_is_known(uri)) {
                    out.push(err("ErrorInvalidRequest"));
                    continue;
                }
                if let Some(refused) = Data::refuses_zone(el, &updates) {
                    out.push(refused);
                    continue;
                }
                if el.name == "CalendarItem" {
                    let uri = |u: &El| u.find("FieldURI").and_then(|f| f.attr("FieldURI")).unwrap_or("").to_string();
                    self.appointment_changes.push(updates.iter().map(uri).collect());
                }
                if let Some(refused) = self.refuses_unsettable(el, &updates) {
                    out.push(refused);
                    continue;
                }
                if matches!(el.name.as_str(), "Contact" | "DistributionList") {
                    match contact_updates(el, &updates) {
                        Ok(()) => {
                            self.grommunio.kept_ims(el);
                            if self.drops_members {
                                item = self.pim.get(pos).map(|(_, _, el)| el.clone()).unwrap_or_default();
                            }
                            if let Some(slot) = self.pim.get_mut(pos) {
                                slot.2 = item;
                            }
                            out.push(ok(format!("<m:Items><t:Contact><t:ItemId Id=\"{id}\" ChangeKey=\"ck2\"/></t:Contact></m:Items>")));
                        }
                        Err(code) => out.push(err(code)),
                    }
                    continue;
                }
                for u in updates {
                    // A property of Quatrelle's own, known by its name: set on an appointment, in
                    // place of its namesake, or taken off it (noted in `calls`, for the tests to
                    // see what was asked).
                    if matches!(u.name.as_str(), "SetItemField" | "DeleteItemField")
                        && el.name == "CalendarItem"
                        && let Some(name) = u.child("ExtendedFieldURI").and_then(|f| f.attr("PropertyName")).map(str::to_string)
                    {
                        let named = |k: &El| k.child("ExtendedFieldURI").and_then(|f| f.attr("PropertyName")) == Some(name.as_str());
                        el.kids.retain(|k| k.name != "ExtendedProperty" || !named(k));
                        if u.name == "SetItemField" {
                            el.kids.extend(u.find("CalendarItem").into_iter().flat_map(|c| c.kids.iter().filter(|k| named(k)).cloned()));
                        } else {
                            self.calls.push(format!("DeleteItemField {name}"));
                        }
                        continue;
                    }
                    let field = u.find("FieldURI").and_then(|f| f.attr("FieldURI")).and_then(|f| f.split(':').nth(1)).unwrap_or("").to_string();
                    el.kids.retain(|k| k.name != field);
                    if u.name == "SetItemField"
                        && let Some(new) = u.kids.iter().find(|k| k.name != "FieldURI").and_then(|w| w.kids.first())
                    {
                        el.kids.push(new.clone());
                    }
                    if el.name == "Task" {
                        super::super::tasks::after_update(el, &u);
                    }
                }
                if let Some(refused) = self.refuses_recipients(&item, op.attr("SendMeetingInvitationsOrCancellations")) {
                    out.push(refused);
                    continue;
                }
                if self.drops_repeats {
                    item.kids.retain(|k| k.name != "Recurrence");
                }
                // Exchange's own part in a repeating task done, or its days changed: the series on
                // its next, and a task of its own for this one, which the answer names (Microsoft's
                // page on `UpdateItem` for a task).
                let was = self.pim.get(pos).map(|(_, _, el)| el.clone()).unwrap_or_default();
                let copy = if self.leaves_series_done { None } else { super::super::tasks::one_off(&was, &mut item) };
                let mut named = id.clone();
                if let Some(slot) = self.pim.get_mut(pos) {
                    slot.2 = item;
                }
                if let Some(copy) = copy {
                    let folder = self.pim.get(pos).map(|(_, f, _)| f.clone()).unwrap_or_default();
                    named = self.id("P");
                    self.pim.push((named.clone(), folder, copy));
                }
                out.push(ok(format!("<m:Items><t:CalendarItem><t:ItemId Id=\"{named}\" ChangeKey=\"ck2\"/></t:CalendarItem></m:Items>")));
                continue;
            }
            let stuck = self.between.stuck_read.contains(&id);
            let Some(it) = self.items.iter_mut().find(|i| i.id == id) else {
                out.push(err("ErrorItemNotFound"));
                continue;
            };
            for u in ch.child("Updates").map(|u| u.kids.clone()).unwrap_or_default() {
                if let Some(r) = u.find("IsRead")
                    && !stuck
                {
                    it.read = r.text == "true";
                }
                super::take_flag_update(it, &u);
                if u.find("FieldURI").and_then(|f| f.attr("FieldURI")) == Some("item:Categories") {
                    let set = u.find("Categories").filter(|_| u.name == "SetItemField");
                    it.categories = set.map(|c| c.children("String").map(|s| s.text.clone()).collect()).unwrap_or_default();
                }
                if u.find("ExtendedFieldURI").and_then(|e| e.attr("PropertyId")) == Some("34084") {
                    it.vote = u.find("Value").map(|v| v.text.clone()).unwrap_or_default();
                }
                if u.find("FieldURI").and_then(|f| f.attr("FieldURI")) == Some("item:Subject")
                    && let Some(subject) = u.find("Subject").map(|s| s.text.clone())
                {
                    it.raw = quatrelle_mime::with_subject(&it.raw, &subject);
                }
            }
            out.push(ok(format!("<m:Items><t:Message><t:ItemId Id=\"{id}\" ChangeKey=\"ck2\"/></t:Message></m:Items>")));
        }
        out
    }

    /// A calendar item, contact or task moved to folder `to`, under a new id there as Exchange
    /// gives a moved item: that id; `None` when it has no such item.
    pub(super) fn move_pim_item(&mut self, id: &str, to: &str) -> Option<String> {
        let at = self.pim.iter().position(|(i, _, _)| i == id)?;
        let new = self.id("P");
        let slot = self.pim.get_mut(at)?;
        (slot.0, slot.1) = (new.clone(), to.to_string());
        Some(new)
    }
}

/// Each of a contact group's members given a key of its own, as Exchange gives them.
pub(super) fn key_members(group: &mut El) {
    let Some(l) = group.kids.iter_mut().find(|k| k.name == "Members") else { return };
    let first = l.kids.iter().filter_map(|m| m.attr("Key")?.strip_prefix('m')?.parse::<usize>().ok()).max().map_or(0, |n| n + 1);
    for (next, m) in (first..).zip(l.kids.iter_mut().filter(|m| m.attr("Key").is_none())) {
        m.attrs.push(("Key".into(), format!("m{next}")));
    }
}

/// A contact's changes, as Exchange makes them: each field set or taken off, an entry of its lists
/// (an address, a number) on its own, a property by what names it. A change written as another
/// kind of item than the one it is (a person's fields on a contact group) is refused, as is an
/// entry given under another key than the one named.
fn contact_updates(el: &mut El, updates: &[El]) -> Result<(), &'static str> {
    for u in updates {
        let set = u.name == "SetItemField";
        let given = u.kids.iter().find(|k| !k.name.ends_with("FieldURI"));
        if set && given.is_none_or(|g| g.name != el.name) {
            return Err("ErrorInvalidPropertySet");
        }
        let value = given.and_then(|g| g.kids.first());
        // A contact group's members: more of them, or one off by its key.
        if u.name == "AppendToItemField" {
            let members = given.filter(|g| g.name == el.name && g.name == "DistributionList").and_then(|g| g.child("Members"));
            let named = u.child("FieldURI").and_then(|f| f.attr("FieldURI")) == Some("distributionlist:Members");
            let Some(members) = members.filter(|_| named) else { return Err("ErrorInvalidPropertyAppend") };
            if !el.kids.iter().any(|k| k.name == "Members") {
                el.kids.push(El { name: "Members".into(), ..Default::default() });
            }
            if let Some(l) = el.kids.iter_mut().find(|k| k.name == "Members") {
                l.kids.extend(members.kids.iter().cloned());
            }
            key_members(el);
            continue;
        }
        if let Some(key) =
            u.child("IndexedFieldURI").filter(|f| f.attr("FieldURI") == Some("distributionlist:Members:Member")).and_then(|f| f.attr("FieldIndex"))
        {
            let Some(l) = el.kids.iter_mut().find(|k| k.name == "Members").filter(|_| !set) else { return Err("ErrorInvalidPropertySet") };
            let had = l.kids.len();
            l.kids.retain(|m| m.attr("Key") != Some(key));
            if l.kids.len() == had {
                return Err("ErrorItemNotFound");
            }
            continue;
        }
        if let Some(f) = u.child("IndexedFieldURI") {
            let (uri, key) = (f.attr("FieldURI").unwrap_or(""), f.attr("FieldIndex").unwrap_or(""));
            let (list, part) = match uri.strip_prefix("contacts:") {
                Some("EmailAddress") => ("EmailAddresses", None),
                Some("PhoneNumber") => ("PhoneNumbers", None),
                Some("ImAddress") => ("ImAddresses", None),
                Some(p) if p.starts_with("PhysicalAddress:") => ("PhysicalAddresses", p.strip_prefix("PhysicalAddress:")),
                _ => return Err("ErrorInvalidRequest"),
            };
            let entry = value.and_then(|l| l.child("Entry"));
            if set && entry.is_none_or(|e| e.attr("Key") != Some(key)) {
                return Err("ErrorInvalidPropertySet");
            }
            if !el.kids.iter().any(|k| k.name == list) {
                el.kids.push(El { name: list.into(), ..Default::default() });
            }
            if let Some(l) = el.kids.iter_mut().find(|k| k.name == list) {
                match part {
                    None => {
                        l.kids.retain(|e| e.attr("Key") != Some(key));
                        if set {
                            l.kids.extend(entry.cloned());
                        }
                    }
                    Some(part) => {
                        if !l.kids.iter().any(|e| e.attr("Key") == Some(key)) {
                            l.kids.push(El { name: "Entry".into(), attrs: vec![("Key".into(), key.into())], ..Default::default() });
                        }
                        if let Some(e) = l.kids.iter_mut().find(|e| e.attr("Key") == Some(key)) {
                            e.kids.retain(|k| k.name != part);
                            if set {
                                e.kids.extend(entry.and_then(|x| x.child(part)).cloned());
                            }
                        }
                        l.kids.retain(|e| !e.kids.is_empty() || e.attr("Key") != Some(key));
                    }
                }
            }
            el.kids.retain(|k| k.name != list || !k.kids.is_empty());
            continue;
        }
        if let Some(f) = u.child("ExtendedFieldURI") {
            let same = |k: &El| k.name == "ExtendedProperty" && k.child("ExtendedFieldURI").is_some_and(|x| x.attrs == f.attrs);
            el.kids.retain(|k| !same(k));
            if set {
                el.kids.extend(given.and_then(|g| g.child("ExtendedProperty")).cloned());
            }
            continue;
        }
        let field = u.child("FieldURI").and_then(|f| f.attr("FieldURI")).and_then(|f| f.split(':').nth(1)).unwrap_or("");
        if field.is_empty() {
            return Err("ErrorInvalidRequest");
        }
        el.kids.retain(|k| k.name != field);
        if set {
            el.kids.extend(value.cloned());
        }
    }
    Ok(())
}
