// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The fake EWS server's operations: each answered from the data, as Exchange would.

use super::*;

mod availability;
pub(super) mod between;
pub(super) mod deferred;
mod finding;
pub(super) mod folders;
mod grommunio;
mod mailtips;
pub(crate) mod mapi;
pub(super) mod options;
pub(super) mod permissions;
mod rules;
mod schema;
mod updating;
mod watch;
mod wlinks;
pub(super) mod work_time;

pub(crate) use grommunio::{GromAuth, Grommunio};
pub(super) use schema::in_schema_order;

impl Data {
    /// Answer one operation: (response element name, response messages).
    pub(super) fn route(&mut self, op: &El) -> (String, Vec<String>) {
        let ok = |inner: String| format!("<m:R ResponseClass=\"Success\"><m:ResponseCode>NoError</m:ResponseCode>{inner}</m:R>");
        let err =
            |code: &str| format!("<m:R ResponseClass=\"Error\"><m:MessageText>{code}</m:MessageText><m:ResponseCode>{code}</m:ResponseCode></m:R>");
        let err_text = |code: &str, text: &str| {
            format!("<m:R ResponseClass=\"Error\"><m:MessageText>{text}</m:MessageText><m:ResponseCode>{code}</m:ResponseCode></m:R>")
        };
        let ids = |el: Option<&El>| -> Vec<String> {
            el.map(|e| e.kids.iter().filter_map(|k| k.attr("Id").map(str::to_string)).collect()).unwrap_or_default()
        };
        let mut out = Vec::new();
        // Messages sent for later whose time has come go now (Delay Delivery).
        self.release_due();
        // A calendar no longer shared: whatever names its mailbox or its items is refused.
        if !self.withdrawn.is_empty() {
            let named = op.find("EmailAddress").map(|e| e.text.trim().to_ascii_lowercase()).is_some_and(|a| self.withdrawn.contains(&a));
            let theirs = ids(op.child("ItemIds")).iter().any(|id| {
                self.pim.iter().any(|(i, f, _)| i == id && f.strip_prefix("mailbox:").is_some_and(|w| self.withdrawn.iter().any(|x| x == w)))
            });
            if named || theirs {
                out.push(err("ErrorAccessDenied"));
                return (format!("{}Response", op.name), out);
            }
        }
        // Reading what's in a folder fails.
        if matches!(op.name.as_str(), "SyncFolderItems" | "FindItem") && self.refuse_ops.contains(&op.name) {
            out.push(err("ErrorInternalServerError"));
            return (format!("{}Response", op.name), out);
        }
        // A folder of another mailbox the account may not read.
        if self.reads_unreadable(op) {
            out.push(err("ErrorAccessDenied"));
            return (format!("{}Response", op.name), out);
        }
        // A distribution list has no mailbox (issue #320).
        if self.names_a_list(op) {
            out.push(
                "<m:R ResponseClass=\"Error\"><m:MessageText>No mailbox with such guid.</m:MessageText>\
                 <m:ResponseCode>ErrorNonExistentMailbox</m:ResponseCode></m:R>"
                    .into(),
            );
            return (format!("{}Response", op.name), out);
        }
        if let Some(done) = self
            .policy_route(op)
            .or_else(|| self.rooms_route(op))
            .or_else(|| self.permissions_route(op))
            .or_else(|| self.delegates_route(op))
            .or_else(|| self.answering_route(op))
            .or_else(|| self.group_route(op))
        {
            return done;
        }
        if let Some(done) = self.calendar_folders(op) {
            return (format!("{}Response", op.name), done);
        }
        if op.name == "FindFolder" && super::server::take_one(&mut self.find_folder_fails) {
            return ("FindFolderResponse".into(), vec![err("ErrorAccessDenied")]);
        }
        if let Some(done) = self.watch_route(op) {
            return (format!("{}Response", op.name), done);
        }
        if let Some(done) = self.folder_route(op).or_else(|| self.rules_route(op)) {
            return (format!("{}Response", op.name), done);
        }
        match op.name.as_str() {
            "GetAttachment" => out.extend(self.get_attachment(op)),
            "CreateAttachment" => out.push(self.create_attachment(op)),
            "DeleteAttachment" => out.extend(self.delete_attachment(op)),
            "GetUserPhoto" => {
                let email = op.text_of("Email").unwrap_or_default();
                if email.is_empty() || email.ends_with("@nophoto.example") {
                    out.push(err("ErrorItemNotFound"));
                } else {
                    // Three bytes of a JPEG marker: enough to be read as a picture.
                    out.push(ok("<m:PictureData>/9j/</m:PictureData>".into()));
                }
            }
            "FindItem" if op.attr("Traversal") == Some("Associated") => {
                if op.child("Restriction").is_some_and(super::fields::restriction_refused) {
                    out.push(err("ErrorInvalidRequest"));
                    return ("FindItemResponse".into(), out);
                }
                let folder = op.child("ParentFolderIds").and_then(|p| p.kids.first()).and_then(|f| self.folder_id(f)).unwrap_or_default();
                let mut items: Vec<&String> = if folder == "COMMON-VIEWS" {
                    let hidden = &self.hidden_wlinks;
                    self.wlinks.iter().filter(|w| !wlink_id(w).is_some_and(|id| hidden.contains(&id))).collect()
                } else {
                    Vec::new()
                };
                // A restriction on the message class is honored, as a client looking for the
                // navigation shortcuts asks ([MS-OXOCFG] 2.2.9).
                if let Some(class) = class_wanted(op) {
                    items.retain(|w| wlink_class(w).as_deref() == Some(class.as_str()));
                }
                // One page, and whether more follow, as Exchange answers an indexed page.
                let view = op.child("IndexedPageItemView");
                let max: usize = view.and_then(|v| v.attr("MaxEntriesReturned")).and_then(|o| o.parse().ok()).unwrap_or(1000);
                let offset: usize = view.and_then(|v| v.attr("Offset")).and_then(|o| o.parse().ok()).unwrap_or(0);
                let total = items.len();
                let wanted = wanted_props(op);
                let page: String = items.iter().skip(offset).take(max).map(|w| props_only(w, &wanted)).collect();
                let last = !self.wlinks_more && offset.saturating_add(max) >= total;
                out.push(ok(format!("<m:RootFolder IncludesLastItemInRange=\"{last}\"><t:Items>{page}</t:Items></m:RootFolder>")));
            }
            "ResolveNames" => return self.resolve_names(op),
            "ExpandDL" => return self.expand_dl(op),
            "FindPeople" => return self.find_people(op),
            // As Exchange: CalendarItemType can't be searched on.
            "FindItem" if op.find("FieldURI").is_some_and(|f| f.attr("FieldURI") == Some("calendar:CalendarItemType")) => {
                out.push(err("ErrorUnsupportedPathForQuery"));
            }
            "FindItem" if self.pim_folder(op.child("ParentFolderIds").and_then(|p| p.kids.first())) => {
                let folder = op.child("ParentFolderIds").and_then(|p| p.kids.first()).and_then(|f| self.folder_id(f)).unwrap_or_default();
                if self.unrouted(&folder) {
                    out.push(err("ErrorFolderNotFound"));
                    return ("FindItemResponse".into(), out);
                }
                // A calendar asked for from a date: what ends then or later, and recurring series.
                let since = op.find("Constant").and_then(|c| c.attr("Value")).filter(|v| v.contains('T')).map(str::to_string);
                let wanted = |e: &El| since.as_deref().is_none_or(|s| e.text_of("End").is_none_or(|end| end >= s) || e.child("Recurrence").is_some());
                // Occurrences that became items of their own are listed by their series, not
                // by the folder.
                let own = |e: &El| !matches!(e.text_of("CalendarItemType"), Some("Occurrence" | "Exception"));
                let items: String = self
                    .pim
                    .iter()
                    .filter(|(_, f, e)| *f == folder && wanted(e) && own(e))
                    .map(|(id, _, _)| format!("<t:Item><t:ItemId Id=\"{id}\"/></t:Item>"))
                    .collect();
                out.push(ok(format!("<m:RootFolder IncludesLastItemInRange=\"true\"><t:Items>{items}</t:Items></m:RootFolder>")));
            }
            // What changed since a state: here the state is the folder as it was (its messages'
            // ids and marks), and the changes are what differs now — as Exchange answers them.
            "SyncFolderItems" => out.extend(self.sync_folder_items(op)),
            "FindItem" if op.find("DistinguishedFolderId").is_some_and(|f| f.attr("Id") == Some("recoverableitemsdeletions")) => {
                out.push(self.recoverable_page(op));
            }
            "FindItem" => out.extend(self.find_items(op)),
            "GetItem" => {
                let mime = op.find("IncludeMimeContent").is_some_and(|m| m.text == "true");
                let text = super::fields_named(op).contains(&"item:Body");
                // An occurrence of a series by its place in it: its own item, made on demand.
                let occurrences: Vec<(String, usize)> = op
                    .child("ItemIds")
                    .map(|l| {
                        l.children("OccurrenceItemId")
                            .filter_map(|o| Some((o.attr("RecurringMasterId")?.to_string(), o.attr("InstanceIndex")?.parse().ok()?)))
                            .collect()
                    })
                    .unwrap_or_default();
                for (master, index) in occurrences {
                    if self.occurrence_deleted(&master, index) {
                        out.push(err("ErrorCalendarOccurrenceIsDeletedFromRecurrence"));
                        continue;
                    }
                    match self.occurrence_item(&master, index) {
                        Some(id) => {
                            // Its start, and its start in the series, when asked for.
                            let asked = super::fields_named(op);
                            let el = self.pim.iter().find(|(i, _, _)| *i == id).map(|(_, _, e)| e);
                            let times: String = ["Start", "OriginalStart"]
                                .iter()
                                .filter(|n| asked.contains(&format!("calendar:{n}").as_str()))
                                .filter_map(|n| el.and_then(|e| e.child(n)).map(|t| format!("<t:{n}>{}</t:{n}>", t.text)))
                                .collect();
                            out.push(ok(format!(
                                "<m:Items><t:CalendarItem><t:ItemId Id=\"{id}\" ChangeKey=\"ck\"/>{times}</t:CalendarItem></m:Items>"
                            )))
                        }
                        // As Exchange: a series deleted is an item not found.
                        None if !self.pim.iter().any(|(i, _, _)| *i == master) => out.push(err("ErrorItemNotFound")),
                        None => out.push(err("ErrorCalendarOccurrenceIndexIsOutOfRecurrenceRange")),
                    }
                }
                for id in ids(op.child("ItemIds")) {
                    if self.pim.iter().any(|(i, f, _)| *i == id && self.unrouted(f)) {
                        out.push(err("ErrorItemNotFound"));
                        continue;
                    }
                    if let Some((_, code)) = self.unsaid.iter().find(|(i, _)| *i == id) {
                        out.extend((!code.is_empty()).then(|| err(code)));
                        continue;
                    }
                    if self.refused.contains(&id) {
                        out.push(err("ErrorAccessDenied"));
                        continue;
                    }
                    if let Some(at) = self.unread_copies.iter().position(|i| *i == id) {
                        self.unread_copies.remove(at);
                        out.push(err("ErrorInternalServerError"));
                        continue;
                    }
                    if self.refuse_fields_each && self.item_shapes.last().is_some_and(|s| s == "fields") {
                        out.push(err("ErrorInvalidPropertyRequest"));
                        continue;
                    }
                    if let Some((_, _, el)) = self.pim.iter().find(|(i, _, _)| *i == id) {
                        let mut el = el.clone();
                        attachments::listed(&mut el);
                        if self.unsaid_members && el.name == "DistributionList" {
                            el.kids.retain(|k| k.name != "Members");
                            el.kids.push(El { name: "ItemClass".into(), text: "IPM.DistList".into(), ..Default::default() });
                            el.name = "Item".into();
                        }
                        // A series lists the occurrences that became items of their own.
                        if el.child("Recurrence").is_some() {
                            el.kids.extend(parse(&self.modified_occurrences(&id)).kids);
                        }
                        el.kids.insert(
                            0,
                            El {
                                name: "ItemId".into(),
                                attrs: vec![("Id".into(), id.clone()), ("ChangeKey".into(), "ck".into())],
                                ..Default::default()
                            },
                        );
                        // Each item's own rights (`item:EffectiveRights`), when asked for.
                        let mut fields = Vec::new();
                        op.all("FieldURI", &mut fields);
                        // An appointment's time zones only when asked for, as Exchange gives them.
                        if !fields.iter().any(|f| f.attr("FieldURI") == Some("calendar:StartTimeZone")) {
                            el.kids.retain(|k| k.name != "StartTimeZone" && k.name != "EndTimeZone");
                        }
                        self.grommunio.as_given(&mut el, op.find("AdditionalProperties"));
                        if fields.iter().any(|f| f.attr("FieldURI") == Some("item:EffectiveRights")) {
                            let edit = self.may_change(&id);
                            let rights = parse(&format!(
                                "<t:EffectiveRights><t:CreateAssociated>false</t:CreateAssociated><t:CreateContents>false</t:CreateContents>\
                                 <t:CreateHierarchy>false</t:CreateHierarchy><t:Delete>{edit}</t:Delete><t:Modify>{edit}</t:Modify><t:Read>true</t:Read></t:EffectiveRights>"
                            ));
                            el.kids.extend(rights.kids);
                        }
                        out.push(ok(format!("<m:Items>{}</m:Items>", xml(&el))));
                        continue;
                    }
                    if let Some(folder) = self.items.iter().find(|i| i.id == id).map(|i| i.folder.clone())
                        && !self.unrouted(&folder)
                        && !self.unanchored(&folder)
                        && self.given_from.len() < 100_000
                    {
                        self.given_from.push(folder);
                    }
                    match self.items.iter().find(|i| i.id == id) {
                        Some(i) if self.unrouted(&i.folder) || self.unanchored(&i.folder) => out.push(err("ErrorItemNotFound")),
                        Some(i) if mime && self.unreadable.contains(&i.id) => out.push(err("ErrorInternalServerError")),
                        Some(_) if self.previews == Previews::RefusedEach && super::fields_named(op).contains(&"item:Preview") => {
                            out.push(err("ErrorInvalidPropertyRequest"));
                        }
                        Some(_) if text && self.refuse_text_each => out.push(
                            "<m:R ResponseClass=\"Error\"><m:MessageText>The property can't be used with this type of item.</m:MessageText>\
                             <m:ResponseCode>ErrorInvalidPropertyRequest</m:ResponseCode></m:R>"
                                .to_string(),
                        ),
                        Some(i) => {
                            let x = options::with_options(super::fields::with_kind(self.item_xml(i, mime, text), i, op, text), i, op);
                            let mut x = self.with_preview(self.deferred_fields(op, &i.id, x), i, op);
                            // Its files alone, asked by their list.
                            if !text && super::fields_named(op).contains(&"item:Attachments") {
                                let p = quatrelle_mime::parse(&i.raw).unwrap_or_default();
                                x = x.replacen("</t:Message>", &format!("{}</t:Message>", super::fields::files_xml(i, &p)), 1);
                                self.files_listed.push(i.id.clone());
                            }
                            out.push(ok(format!("<m:Items>{}</m:Items>", self.with_item_policy(op, &i.id, x))))
                        }
                        None => out.push(err("ErrorItemNotFound")),
                    }
                }
            }
            "CreateItem" => {
                let send = options::sends(op);
                if let Some(how) = op.attr("SendMeetingInvitations") {
                    self.meeting_sends.push(how.to_string());
                }
                let folder = op.child("SavedItemFolderId").and_then(|s| s.kids.first()).and_then(|f| self.folder_id(f)).unwrap_or_default();
                for mut m in op.child("Items").map(|i| i.kids.clone()).unwrap_or_default() {
                    // A navigation shortcut in the Common Views folder ([MS-OXOCFG] 2.2.9): an
                    // associated item, made with its item id and the properties FindItem asks for.
                    if folder == "COMMON-VIEWS" {
                        // As Exchange: a property of the wrong type, or a value its type can't hold.
                        if wlinks::refuses_wlink_item(&m) {
                            out.push(err("ErrorInvalidPropertyValue"));
                            continue;
                        }
                        let id = self.id("W");
                        let class = m.text_of("ItemClass").unwrap_or_default().to_string();
                        let subject = m.text_of("Subject").unwrap_or_default().to_string();
                        let mut stored = xml(&m);
                        stored = stored.replacen('>', &format!("><t:ItemId Id=\"{}\" ChangeKey=\"ck\"/>", esc(&id)), 1);
                        let extra = format!(
                            "<t:ExtendedProperty><t:ExtendedFieldURI PropertyTag=\"0x1A\" PropertyType=\"String\"/><t:Value>{}</t:Value></t:ExtendedProperty>\
                             <t:ExtendedProperty><t:ExtendedFieldURI PropertyTag=\"0xE1D\" PropertyType=\"String\"/><t:Value>{}</t:Value></t:ExtendedProperty>",
                            esc(&class),
                            esc(&subject)
                        );
                        stored = stored.replacen("</t:Message>", &format!("{extra}</t:Message>"), 1);
                        if self.hide_created_group {
                            self.hidden_wlinks.push(id.clone());
                        }
                        self.wlinks.push(stored);
                        out.push(ok(format!("<m:Items><t:Message><t:ItemId Id=\"{id}\" ChangeKey=\"ck\"/></t:Message></m:Items>")));
                        continue;
                    }
                    let sticky = m.text_of("ItemClass").is_some_and(|c| c.starts_with("IPM.StickyNote"));
                    // As Exchange: a message (a sticky note is one) is made with its disposition said.
                    if m.name == "Message" && op.attr("MessageDisposition").is_none() {
                        out.push(err("ErrorMessageDispositionRequired"));
                        continue;
                    }
                    if folder.strip_prefix("mailbox:").is_some_and(|who| !self.editors.iter().any(|e| e == who)) {
                        out.push(err("ErrorAccessDenied"));
                        continue;
                    }
                    // An answer to a meeting: noted; a declined one leaves the calendar.
                    if matches!(m.name.as_str(), "AcceptItem" | "TentativelyAcceptItem" | "DeclineItem") {
                        if let Some(theirs) = self.answers_for_someone(&m, send) {
                            out.push(theirs);
                            continue;
                        }
                        let reference = m.child("ReferenceItemId").and_then(|r| r.attr("Id")).unwrap_or_default().to_string();
                        if !self.pim.iter().any(|(id, _, _)| *id == reference) {
                            out.push(err("ErrorItemNotFound"));
                            continue;
                        }
                        if let Some(refused) = self.refuses_answer() {
                            out.push(refused);
                            continue;
                        }
                        if m.name == "DeclineItem" {
                            // One occurrence declined is one taken out of its series.
                            self.delete_occurrence(&reference);
                            self.pim.retain(|(id, _, _)| *id != reference);
                        }
                        // As the schema orders them: the words before what they answer.
                        let place = |n: &str| m.kids.iter().position(|k| k.name == n);
                        if place("Body") > place("ReferenceItemId") {
                            out.push(err("ErrorSchemaValidation"));
                            continue;
                        }
                        let note = m.child("Body").filter(|b| b.attr("BodyType") == Some("Text")).map(|b| b.text.clone()).unwrap_or_default();
                        let filed = op.child("SavedItemFolderId").and_then(|f| f.child("DistinguishedFolderId")).and_then(|f| f.attr("Id"));
                        self.answer_notes.push((note, filed.unwrap_or_default().to_string()));
                        self.answers.push((reference, m.name.clone(), send));
                        out.push(ok(String::new()));
                        continue;
                    }
                    // Exchange checks a new appointment's, task's or contact's fields against the
                    // schema's order.
                    if matches!(m.name.as_str(), "CalendarItem" | "Task" | "Contact" | "DistributionList") && !in_schema_order(&m) {
                        out.push(err("ErrorSchemaValidation"));
                        continue;
                    }
                    if let Some(refused) = self.refuses_recipients(&m, op.attr("SendMeetingInvitations")).or_else(|| self.refuses_note_size(&m)) {
                        out.push(refused);
                        continue;
                    }
                    if m.name == "CalendarItem" || matches!(m.name.as_str(), "Contact" | "DistributionList" | "Task") || sticky {
                        if m.name == "Task" {
                            super::tasks::after_create(&mut m);
                            if self.drops_repeats {
                                m.kids.retain(|k| k.name != "Recurrence");
                            }
                            if self.grommunio.ignores_reminder_due_by_on_create {
                                m.kids.retain(|k| k.name != "ReminderDueBy");
                            }
                        }
                        if m.name == "Contact" {
                            self.grommunio.kept_ims(&mut m);
                        }
                        if m.name == "DistributionList" {
                            if self.makes_groups_empty {
                                m.kids.retain(|k| k.name != "Members");
                            }
                            updating::key_members(&mut m);
                        }
                        let id = self.id("P");
                        out.push(ok(format!("<m:Items><t:{0}><t:ItemId Id=\"{id}\" ChangeKey=\"ck\"/></t:{0}></m:Items>", m.name)));
                        self.pim.push((id, folder.clone(), m));
                        continue;
                    }
                    // A reply made by Exchange from the original (a voting response starts so).
                    if m.name == "ReplyToItem" {
                        let reference = m.child("ReferenceItemId").and_then(|r| r.attr("Id")).unwrap_or_default().to_string();
                        let Some(orig) = self.items.iter().find(|i| i.id == reference).map(|i| quatrelle_mime::parse(&i.raw).unwrap_or_default())
                        else {
                            out.push(err("ErrorItemNotFound"));
                            continue;
                        };
                        let raw = format!(
                            "From: riley@contoso.example\r\nTo: {}\r\nSubject: RE: {}\r\nIn-Reply-To: <{}>\r\n\r\n",
                            orig.from.email, orig.subject, orig.message_id
                        );
                        let id = self.id("I");
                        self.items.push(It {
                            id: id.clone(),
                            folder: folder.clone(),
                            raw: raw.into_bytes(),
                            read: true,
                            flagged: false,
                            complete: false,
                            complete_time: None,
                            follow_up: Default::default(),
                            verb: super::Verb::default(),
                            draft: true,
                            received: "2026-10-15T12:00:00Z".into(),
                            voting: Vec::new(),
                            vote: String::new(),
                            categories: Vec::new(),
                            class: "IPM.Note".into(),
                        });
                        out.push(ok(format!("<m:Items><t:Message><t:ItemId Id=\"{id}\" ChangeKey=\"ck\"/></t:Message></m:Items>")));
                        continue;
                    }
                    let raw = m.child("MimeContent").and_then(|c| unb64(&c.text)).unwrap_or_default();
                    if send && String::from_utf8_lossy(&raw).contains("nobody@") {
                        out.push(err("ErrorInvalidRecipients"));
                        continue;
                    }
                    if send && let Err(code) = self.sending_options(op, &m, &folder) {
                        out.push(err(code));
                        continue;
                    }
                    let draft = m.children("ExtendedProperty").any(|p| {
                        p.child("ExtendedFieldURI").and_then(|u| u.attr("PropertyTag")).is_some_and(|t| t.eq_ignore_ascii_case("0x0E07"))
                            && p.text_of("Value") == Some("8")
                    });
                    // Read or not, and received when, as its properties say (a copy filed in
                    // another mailbox); or not kept at all, or kept wrong, as a test asks.
                    let (mut read, received) = between::filed_state(&m);
                    if !send && self.between.create_refused.contains(&folder) {
                        out.push(err("ErrorAccessDenied"));
                        continue;
                    }
                    if !send && self.between.quota_after == Some(0) {
                        out.push(err_text("ErrorQuotaExceeded", "The mailbox is full."));
                        continue;
                    }
                    if !send {
                        self.between.quota_after = self.between.quota_after.map(|n| n - 1);
                    }
                    // Voting buttons sent with it (the verb stream, PidLidVerbStream).
                    let verbs = m
                        .children("ExtendedProperty")
                        .find(|p| p.child("ExtendedFieldURI").and_then(|u| u.attr("PropertyId")) == Some("34080"))
                        .and_then(|p| p.text_of("Value"))
                        .and_then(unb64)
                        .unwrap_or_default();
                    // From another address: only one the account may send from.
                    let author = m.child("From").and_then(|f| f.find("EmailAddress")).map(|e| e.text.to_ascii_lowercase()).unwrap_or_default();
                    if send && !author.is_empty() && !self.send_as.contains(&author) {
                        out.push(err("ErrorSendAsDenied"));
                        continue;
                    }
                    // Sent for later (Delay Delivery): held in the Outbox until its time; saved with
                    // its time (a draft to send later): the time kept with it.
                    let held = match if send { self.deferred_route(&m) } else { Ok(None) } {
                        Ok(held) => held,
                        Err(code) => {
                            out.push(err(code));
                            continue;
                        }
                    };
                    let given = match if send { Ok(None) } else { self.deferred_given(&m) } {
                        Ok(given) => given,
                        Err(code) => {
                            out.push(err(code));
                            continue;
                        }
                    };
                    let id = self.id("I");
                    if !send && self.between.creates_dropped {
                        out.push(ok(format!("<m:Items><t:Message><t:ItemId Id=\"{id}\"/></t:Message></m:Items>")));
                        continue;
                    }
                    let raw = if !send && self.between.files_dropped { between::short_of_a_file(&raw) } else { raw };
                    if !send && self.between.creates_wrong_read {
                        read = !read;
                        self.between.stuck_read.push(id.clone());
                    }
                    if send && held.is_none() {
                        self.delivered.push(self.grommunio.delivered(&raw));
                        self.sent.push(raw.clone());
                        self.sent_from.push(author);
                    }
                    // No copy is kept of one only sent.
                    if op.attr("MessageDisposition") == Some("SendOnly") {
                        out.push(ok(String::new()));
                        continue;
                    }
                    let mut filed = It {
                        id: id.clone(),
                        folder: held.as_ref().map_or_else(|| folder.clone(), |(outbox, _)| outbox.clone()),
                        raw,
                        read,
                        flagged: false,
                        complete: false,
                        complete_time: None,
                        follow_up: Default::default(),
                        verb: super::Verb::default(),
                        draft,
                        received: received.unwrap_or_else(|| "2026-10-15T12:00:00Z".into()),
                        voting: verbs,
                        vote: String::new(),
                        categories: Vec::new(),
                        class: "IPM.Note".into(),
                    };
                    between::filed_marks(&m, &mut filed);
                    self.items.push(filed);
                    if let Some((_, at)) = held {
                        self.deferred.held.push((id.clone(), at));
                    }
                    if let Some(given) = given {
                        self.deferred.given.push((id.clone(), given));
                    }
                    if !send {
                        self.delivery_given(&m, &id);
                    }
                    let id = self.between.create_lies.take_if(|_| !send).unwrap_or(id);
                    out.push(ok(if send { String::new() } else { format!("<m:Items><t:Message><t:ItemId Id=\"{id}\"/></t:Message></m:Items>") }));
                }
            }
            "UpdateItem" => out.extend(self.update_items(op)),
            "SendItem" => {
                let to = op.child("SavedItemFolderId").and_then(|t| t.kids.first()).and_then(|f| self.folder_id(f)).unwrap_or_default();
                for id in ids(op.child("ItemIds")) {
                    // A draft given a time still ahead (Delay Delivery): held in the Outbox.
                    if self.deferred_send(&id) {
                        out.push(ok(String::new()));
                        continue;
                    }
                    match self.items.iter_mut().find(|i| i.id == id) {
                        Some(it) => {
                            it.folder = to.clone();
                            it.draft = false;
                            let subject = quatrelle_mime::parse(&it.raw).map(|p| p.subject).unwrap_or_default();
                            let (raw, vote) = (it.raw.clone(), it.vote.clone());
                            let delivered = self.grommunio.delivered(&raw);
                            self.delivered.push(delivered);
                            self.sent.push(raw);
                            self.votes.push((subject, vote));
                            out.push(ok(String::new()));
                        }
                        None => out.push(err("ErrorItemNotFound")),
                    }
                }
            }
            // Each message copied under a new id; into another mailbox, refused as a move is.
            "CopyItem" => {
                let to = op.child("ToFolderId").and_then(|t| t.kids.first()).and_then(|f| self.folder_id(f)).unwrap_or_default();
                for id in ids(op.child("ItemIds")) {
                    if self.refuses_move_between(&id, &to) {
                        out.push(err("ErrorCrossMailboxMoveCopy").replace("</m:R>", "<m:Items/></m:R>"));
                        continue;
                    }
                    let Some(it) = self.items.iter().find(|i| i.id == id).cloned() else {
                        out.push(err("ErrorItemNotFound"));
                        continue;
                    };
                    let new = self.id("I");
                    self.items.push(It { id: new.clone(), folder: to.clone(), ..it });
                    out.push(ok(format!("<m:Items><t:Message><t:ItemId Id=\"{new}\"/></t:Message></m:Items>")));
                }
            }
            "MoveItem" => {
                let to = op.child("ToFolderId").and_then(|t| t.kids.first()).and_then(|f| self.folder_id(f)).unwrap_or_default();
                for id in ids(op.child("ItemIds")) {
                    if self.grommunio.refuses_copy_move_item {
                        out.push(
                            err_text("ErrorAccessDenied", "E-3167: The delegate has no right to create items in that folder")
                                .replace("</m:R>", "<m:Items/></m:R>"),
                        );
                        continue;
                    }
                    if self.refuses_move_between(&id, &to) {
                        out.push(err("ErrorCrossMailboxMoveCopy").replace("</m:R>", "<m:Items/></m:R>"));
                        continue;
                    }
                    if let Some(new) = self.move_pim_item(&id, &to) {
                        out.push(ok(format!("<m:Items><t:Item><t:ItemId Id=\"{new}\" ChangeKey=\"ck\"/></t:Item></m:Items>")));
                        continue;
                    }
                    let new = self.id("I");
                    // Out of Recoverable Items: back into a folder, as Recover Deleted Items does.
                    if let Some(at) = self.recoverable.iter().position(|i| i.id == id) {
                        let mut it = self.recoverable.remove(at);
                        it.id = new.clone();
                        it.folder = to.clone();
                        self.items.push(it);
                        out.push(ok(format!("<m:Items><t:Message><t:ItemId Id=\"{new}\"/></t:Message></m:Items>")));
                        continue;
                    }
                    match self.items.iter_mut().find(|i| i.id == id) {
                        Some(it) => {
                            // Exchange gives a moved item a new id.
                            it.id = new.clone();
                            it.folder = to.clone();
                            out.push(ok(format!("<m:Items><t:Message><t:ItemId Id=\"{new}\"/></t:Message></m:Items>")));
                        }
                        None => out.push(err("ErrorItemNotFound")),
                    }
                }
            }
            "DeleteItem" => {
                for id in ids(op.child("ItemIds")) {
                    // A navigation shortcut ([MS-OXOCFG] 2.2.9) goes.
                    if self.delete_busy.contains(&id) && self.wlinks.iter().any(|w| wlink_id(w).as_deref() == Some(id.as_str())) {
                        out.push(err("ErrorServerBusy"));
                        continue;
                    }
                    if let Some(pos) = self.wlinks.iter().position(|w| wlink_id(w).as_deref() == Some(id.as_str())) {
                        // An associated item goes for good or not at all, as Exchange requires
                        // ("The DisposalType must be set to HardDelete when deleting associated
                        // items").
                        if op.attr("DeleteType") != Some("HardDelete") {
                            out.push(err("ErrorInvalidRequest"));
                            continue;
                        }
                        self.wlinks.remove(pos);
                        self.hidden_wlinks.retain(|h| h != &id);
                        out.push(ok(String::new()));
                        continue;
                    }
                    let to_trash = op.attr("DeleteType") == Some("MoveToDeletedItems");
                    if !self.may_change(&id) || self.undeletable.contains(&id) {
                        out.push(err("ErrorAccessDenied"));
                        continue;
                    }
                    // Its mailbox's Deleted Items refusing it: Exchange says rights, grommunio
                    // the move failing.
                    if to_trash && self.trash_refused_for(&id) {
                        out.push(err(if self.grommunio.trash_move_fails { "ErrorMoveCopyFailed" } else { "ErrorAccessDenied" }));
                        continue;
                    }
                    // Not now: the server is busy with it (until the test clears `delete_busy`).
                    if self.delete_busy.contains(&id) {
                        out.push(err("ErrorServerBusy"));
                        continue;
                    }
                    // One the server doesn't have (deleted in Outlook meanwhile).
                    if !self.items.iter().any(|i| i.id == id)
                        && !self.recoverable.iter().any(|i| i.id == id)
                        && !self.pim.iter().any(|(i, _, _)| *i == id)
                    {
                        out.push(err("ErrorItemNotFound"));
                        continue;
                    }
                    // A task goes only when told which of its occurrences do, an appointment when
                    // told who hears of it; wherever they are, Deleted Items among the mail too.
                    let is = |el: &str, class: &str| {
                        self.pim.iter().any(|(i, _, e)| *i == id && e.name == el)
                            || self.items.iter().chain(&self.recoverable).any(|i| i.id == id && i.class.starts_with(class))
                    };
                    if is("Task", "IPM.Task") && op.attr("AffectedTaskOccurrences").is_none() {
                        out.push(err("ErrorAffectedTaskOccurrencesRequired"));
                        continue;
                    }
                    if is("CalendarItem", "IPM.Appointment") && op.attr("SendMeetingCancellations").is_none() {
                        out.push(err("ErrorSendMeetingCancellationsRequired"));
                        continue;
                    }
                    // Purged from Recoverable Items (`HardDelete`): out of the user's reach.
                    if op.attr("DeleteType") == Some("HardDelete") && self.recoverable.iter().any(|i| i.id == id) {
                        let (gone, kept): (Vec<It>, Vec<It>) = std::mem::take(&mut self.recoverable).into_iter().partition(|i| i.id == id);
                        self.recoverable = kept;
                        self.purged.extend(gone);
                        out.push(ok(String::new()));
                        continue;
                    }
                    if self.items.iter().any(|i| i.id == id && i.class.starts_with("IPM.Appointment")) {
                        self.cancellations.push((id.clone(), op.attr("SendMeetingCancellations").unwrap_or_default().to_string()));
                    }
                    self.take_items(op, |i| i.id == id);
                    if self.pim.iter().any(|(i, _, el)| *i == id && el.name == "CalendarItem") {
                        self.cancellations.push((id.clone(), op.attr("SendMeetingCancellations").unwrap_or_default().to_string()));
                        self.delete_occurrence(&id);
                    }
                    self.pim.retain(|(i, _, _)| *i != id);
                    out.push(ok(String::new()));
                }
            }
            "GetUserConfiguration" => out.push(self.user_configuration(op)),
            "CreateUserConfiguration" | "UpdateUserConfiguration" => out.push(self.put_work_hours(op, op.name.starts_with("Create"))),
            "GetUserAvailabilityRequest" => return ("GetUserAvailabilityResponse".into(), vec![self.availability(op)]),
            "GetMailTips" if self.mail_tips_refused => out.push(err("ErrorInvalidOperation")),
            "GetMailTips" => out.push(self.mail_tips(op)),
            "GetUserOofSettingsRequest" => {
                let (state, start, end, msg, outside, audience) = self.oof.clone();
                return (
                    "GetUserOofSettingsResponse".into(),
                    vec![format!(
                        "<ResponseMessage ResponseClass=\"Success\"><ResponseCode>NoError</ResponseCode></ResponseMessage>\
                         <OofSettings><OofState>{state}</OofState><ExternalAudience>{audience}</ExternalAudience>\
                         <Duration><StartTime>{start}</StartTime><EndTime>{end}</EndTime></Duration>\
                         <InternalReply><Message>{}</Message></InternalReply><ExternalReply><Message>{}</Message></ExternalReply></OofSettings>",
                        esc(&msg),
                        esc(&outside)
                    )],
                );
            }
            "SetUserOofSettingsRequest" => {
                let s = op.child("UserOofSettings");
                let get = |n: &str| s.and_then(|s| s.find(n)).map(|e| e.text.clone()).unwrap_or_default();
                let msg = s.and_then(|s| s.find("InternalReply")).and_then(|r| r.child("Message")).map(|m| m.text.clone()).unwrap_or_default();
                if msg == "refuse" {
                    let refused = "<ResponseMessage ResponseClass=\"Error\"><MessageText>refused</MessageText><ResponseCode>ErrorInvalidParameter</ResponseCode></ResponseMessage>";
                    return ("SetUserOofSettingsResponse".into(), vec![refused.into()]);
                }
                let outside = s.and_then(|s| s.find("ExternalReply")).and_then(|r| r.child("Message")).map(|m| m.text.clone()).unwrap_or_default();
                self.oof = (get("OofState"), get("StartTime"), get("EndTime"), msg, outside, get("ExternalAudience"));
                return (
                    "SetUserOofSettingsResponse".into(),
                    vec!["<ResponseMessage ResponseClass=\"Success\"><ResponseCode>NoError</ResponseCode></ResponseMessage>".into()],
                );
            }
            other => {
                out.push(err(&format!("ErrorInvalidOperation:{other}")));
            }
        }
        (format!("{}Response", op.name), out)
    }
}

/// The id of a navigation shortcut kept as its XML.
fn wlink_id(w: &str) -> Option<String> {
    parse(w).find("ItemId")?.attr("Id").map(str::to_string)
}

/// Set an extended property of a shortcut kept as an element, replacing its namesake.
fn set_ext(item: &mut El, tag: &str, kind: &str, value: &str) {
    item.kids.retain(|k| {
        !(k.name == "ExtendedProperty" && k.child("ExtendedFieldURI").and_then(|u| u.attr("PropertyTag")).is_some_and(|t| crate::ews::is_tag(t, tag)))
    });
    if let Some(e) = parse(&format!(
        "<t:ExtendedProperty><t:ExtendedFieldURI PropertyTag=\"{tag}\" PropertyType=\"{kind}\"/><t:Value>{}</t:Value></t:ExtendedProperty>",
        esc(value)
    ))
    .kids
    .first()
    {
        item.kids.push(e.clone());
    }
}

/// The message class a `FindItem` restriction asks for, when it asks for one (`IsEqualTo` on
/// `item:ItemClass`).
fn class_wanted(op: &El) -> Option<String> {
    let eq = op.child("Restriction")?.child("IsEqualTo")?;
    if eq.find("FieldURI")?.attr("FieldURI")? != "item:ItemClass" {
        return None;
    }
    Some(eq.find("Constant")?.attr("Value")?.to_string())
}

/// The extended properties a `FindItem` asks for, by tag and type: a stored property is only
/// given back under the type it was stored with, as Exchange does.
fn wanted_props(op: &El) -> Vec<(String, String)> {
    op.find("AdditionalProperties")
        .map(|a| {
            a.children("ExtendedFieldURI")
                .filter_map(|u| Some((norm_tag(u.attr("PropertyTag")?), u.attr("PropertyType")?.to_ascii_lowercase())))
                .collect()
        })
        .unwrap_or_default()
}

/// A property tag as `0x` and four hex digits, whichever way it was written.
fn norm_tag(t: &str) -> String {
    let hex = t.trim().strip_prefix("0x").or_else(|| t.trim().strip_prefix("0X"));
    hex.and_then(|h| u32::from_str_radix(h, 16).ok()).map(|n| format!("0x{n:04X}")).unwrap_or_else(|| t.trim().to_ascii_lowercase())
}

/// A stored shortcut with only the extended properties asked for under their own type.
fn props_only(w: &str, wanted: &[(String, String)]) -> String {
    if wanted.is_empty() {
        return w.to_string();
    }
    let e = parse(w);
    let Some(mut m) = e.kids.first().cloned() else { return w.to_string() };
    m.kids.retain(|k| {
        if k.name != "ExtendedProperty" {
            return true;
        }
        let Some(u) = k.child("ExtendedFieldURI") else { return false };
        let tag = u.attr("PropertyTag").map(norm_tag);
        let ty = u.attr("PropertyType").map(str::to_ascii_lowercase);
        wanted.iter().any(|(wt, wy)| tag.as_deref() == Some(wt.as_str()) && ty.as_deref() == Some(wy.as_str()))
    });
    xml(&m)
}

/// A navigation shortcut's message class (`0x001A`), as it was kept.
fn wlink_class(w: &str) -> Option<String> {
    let e = parse(w);
    let m = e.kids.first()?;
    m.children("ExtendedProperty")
        .find(|p| p.child("ExtendedFieldURI").and_then(|u| u.attr("PropertyTag")).is_some_and(|t| crate::ews::is_tag(t, "0x001A")))
        .and_then(|p| p.text_of("Value"))
        .map(str::to_string)
}
