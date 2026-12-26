// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The fake EWS server's `FindItem` on mail folders: the messages a folder lists, a page at a time,
//! narrowed by a query (`QueryString`) or the restrictions Exchange knows.

use super::*;

impl Data {
    /// `FindItem` in mail folders: its response messages.
    pub(super) fn find_items(&mut self, op: &El) -> Vec<String> {
        let err =
            |code: &str| format!("<m:R ResponseClass=\"Error\"><m:MessageText>{code}</m:MessageText><m:ResponseCode>{code}</m:ResponseCode></m:R>");
        let mut out = Vec::new();
        // A folder the mailbox hasn't (a Notes folder, say): as Exchange answers.
        let wanted_folders: Vec<String> =
            op.child("ParentFolderIds").map(|p| p.kids.iter().filter_map(|f| self.folder_id(f)).collect()).unwrap_or_default();
        if wanted_folders.is_empty() {
            out.push(err("ErrorFolderNotFound"));
            return out;
        }
        if wanted_folders.iter().any(|f| self.unrouted(f)) {
            out.push(err("ErrorFolderNotFound"));
            return out;
        }
        let view = op.child("IndexedPageItemView");
        let max: usize = view.and_then(|v| v.attr("MaxEntriesReturned")).and_then(|o| o.parse().ok()).unwrap_or(1000);
        // Pages by offset, as Exchange does (up to 1000 at a time).
        let offset: usize = view.and_then(|v| v.attr("Offset")).and_then(|o| o.parse().ok()).unwrap_or(0);
        let max = max.min(1000);
        if self.found_in.len() < 100_000 {
            self.found_in.extend(wanted_folders.iter().map(|f| (f.clone(), offset, max)));
        }
        let mut list: Vec<&It> = self.items.iter().filter(|i| wanted_folders.contains(&i.folder)).collect();
        // A query: Exchange's own index (AQS words), over subjects, addresses and bodies. A
        // grommunio server ignores it, and lists every item of the folders.
        if let Some(q) = op.child("QueryString")
            && !self.grommunio.ignores_words
        {
            list.retain(|i| crate::fakes::fake_graph::words_match(&q.text, &i.raw));
        }
        // A restriction the server knows: a message found by its `Message-ID`, or the
        // read and flag state.
        if let Some(restriction) = op.find("Restriction") {
            if fields::restriction_refused(restriction) {
                out.push(err("ErrorInvalidRequest"));
                return out;
            }
            // Words looked for in a field (`Contains`), as a search refused by its words is
            // asked again: grommunio refuses it on the body.
            if let Some(words) = contains_of(restriction) {
                if self.grommunio.refuses_body_contains && words.on_body() {
                    out.push(err("ErrorInvalidRestriction"));
                    return out;
                }
                list.retain(|i| words.admits(i));
            }
            let uri = restriction.find("FieldURI").and_then(|f| f.attr("FieldURI")).unwrap_or_default();
            let value = restriction.find("Constant").and_then(|c| c.attr("Value")).unwrap_or_default();
            if uri == "message:InternetMessageId" {
                let want = value.trim_matches(['<', '>']).to_ascii_lowercase();
                list.retain(|i| quatrelle_mime::parse(&i.raw).is_some_and(|p| p.message_id.to_ascii_lowercase() == want));
            }
            // Mail received since then (Cached Exchange Mode's mail kept offline); the
            // times are all written alike, so they compare as text.
            let mut from = Vec::new();
            restriction.all("IsGreaterThanOrEqualTo", &mut from);
            if let Some(cond) = from.iter().find(|c| c.find("FieldURI").and_then(|f| f.attr("FieldURI")) == Some("item:DateTimeReceived")) {
                let since = cond.find("Constant").and_then(|c| c.attr("Value")).unwrap_or_default().to_string();
                list.retain(|i| i.received.as_str() >= since.as_str());
            }
            // What may be more than mail, or was replied to all (an `Or` of classes by
            // their start and of last verbs): refused, or the messages it finds.
            if let Some(kinds) = fields::kinds_search(restriction) {
                self.calls.push("FindItem kinds".into());
                if self.kinds_refused {
                    out.push(err("ErrorInvalidRestriction"));
                    return out;
                }
                list.retain(|i| kinds.admits(i));
            }
            // Replied to or forwarded (`PidTagLastVerbExecuted` within a range).
            if let Some((lo, hi)) = fields::verb_range(restriction) {
                list.retain(|i| i.verb.last.as_deref().and_then(|v| v.parse::<i64>().ok()).is_some_and(|v| (lo..=hi).contains(&v)));
                self.calls.push("FindItem replied".into());
            }
            // Those carrying categories.
            if restriction.find("Exists").and_then(|e| e.find("FieldURI")).and_then(|f| f.attr("FieldURI")) == Some("item:Categories") {
                list.retain(|i| !i.categories.is_empty());
                self.calls.push("FindItem categorized".into());
            }
            // And older than that (read on the server, past what's kept).
            if let Some(cond) = restriction.find("IsLessThan")
                && cond.find("FieldURI").and_then(|f| f.attr("FieldURI")) == Some("item:DateTimeReceived")
            {
                let before = cond.find("Constant").and_then(|c| c.attr("Value")).unwrap_or_default().to_string();
                list.retain(|i| i.received.as_str() < before.as_str());
            }
            let mut all = Vec::new();
            restriction.all("IsEqualTo", &mut all);
            for cond in all {
                let value = cond.find("Constant").and_then(|c| c.attr("Value")).unwrap_or("");
                if cond.find("FieldURI").and_then(|f| f.attr("FieldURI")) == Some("message:IsRead") {
                    let want = value == "true";
                    list.retain(|i| i.read == want);
                } else if cond.find("ExtendedFieldURI").and_then(|e| e.attr("PropertyTag")) == Some("0x1090") {
                    // `PidTagFlagStatus`: 1 complete, 2 flagged.
                    let negated = restriction.find("Not").is_some();
                    if value == "1" {
                        list.retain(|i| i.complete != negated);
                        self.calls.push("FindItem completed".into());
                    } else {
                        list.retain(|i| i.flagged != negated);
                        self.calls.push("FindItem followUps".into());
                    }
                }
            }
        }
        list.sort_by(|a, b| b.received.cmp(&a.received));
        // With the headers asked for (a search): the fields a list shows, and the folder
        // each message is in.
        let mut uris = Vec::new();
        op.all("FieldURI", &mut uris);
        let asked = |u: &str| uris.iter().any(|f| f.attr("FieldURI") == Some(u));
        let with_fields = asked("item:Subject");
        let with_parent = asked("item:ParentFolderId");
        // One answer for each folder asked, in the order asked, each with its own page: as
        // Exchange answers a search of several folders.
        for folder in &wanted_folders {
            let list: Vec<&It> = list.iter().filter(|i| i.folder == *folder).copied().collect();
            out.push(self.found_page(&list, op, offset, max, with_fields, with_parent));
        }
        out
    }

    /// One folder's page of a `FindItem`: its items from `offset`, `max` at most.
    fn found_page(&self, list: &[&It], op: &El, offset: usize, max: usize, with_fields: bool, with_parent: bool) -> String {
        let ok = |inner: String| format!("<m:R ResponseClass=\"Success\"><m:ResponseCode>NoError</m:ResponseCode>{inner}</m:R>");
        let mut uris = Vec::new();
        op.all("FieldURI", &mut uris);
        let asked = |u: &str| uris.iter().any(|f| f.attr("FieldURI") == Some(u));
        let kind_asked = fields::kind_asked(op);
        let mut tags = Vec::new();
        op.all("ExtendedFieldURI", &mut tags);
        let flags_asked = tags.iter().filter_map(|u| u.attr("PropertyTag")).any(|t| crate::ews::is_tag(t, "0x0E07"));
        let last = offset + max >= list.len();
        let items: String = list
            .iter()
            .skip(offset)
            .take(max)
            .map(|i| {
                if with_fields {
                    let mut x = options::with_options(fields::with_kind(self.item_xml(i, false, false), i, op, false), i, op);
                    x = self.with_preview(x, i, op);
                    if with_parent {
                        x = x.replace("</t:Message>", &format!("<t:ParentFolderId Id=\"{}\"/></t:Message>", i.folder));
                    }
                    if asked("item:DisplayTo") {
                        x = x.replace("</t:Message>", &format!("<t:DisplayTo>{}</t:DisplayTo></t:Message>", esc(&display_to(i))));
                    }
                    let sent = if asked("item:DateTimeSent") { quatrelle_mime::parse(&i.raw).map_or(0, |p| p.date) } else { 0 };
                    if sent > 0 && !x.contains("<t:DateTimeSent>") {
                        x = x.replace("</t:Message>", &format!("<t:DateTimeSent>{}</t:DateTimeSent></t:Message>", crate::graph::utc(sent)));
                    }
                    return x;
                }
                // The Message-ID, when asked for (as Exchange keeps it, in angle brackets).
                let mid = if asked("message:InternetMessageId") {
                    let p = quatrelle_mime::parse(&i.raw).unwrap_or_default();
                    format!("<t:InternetMessageId>&lt;{}&gt;</t:InternetMessageId>", esc(&p.message_id))
                } else {
                    String::new()
                };
                // Whether one in the Outbox was submitted (`PidTagMessageFlags`).
                let mid = match self.outbox_flags(i).filter(|_| flags_asked) {
                    Some(f) => format!(
                        "{mid}<t:ExtendedProperty><t:ExtendedFieldURI PropertyTag=\"0xe07\" PropertyType=\"Integer\"/><t:Value>{f}</t:Value></t:ExtendedProperty>"
                    ),
                    None => mid,
                };
                format!(
                    "<t:Message><t:ItemId Id=\"{}\" ChangeKey=\"ck\"/>{mid}<t:IsRead>{}</t:IsRead>{}{}{}</t:Message>",
                    i.id,
                    i.read,
                    flag_xml(i.flagged, i.complete, i.complete_time.as_deref(), &i.verb, &i.follow_up),
                    categories_xml(&i.categories),
                    fields::kind_xml(i, kind_asked.0, kind_asked.1)
                )
            })
            .collect();
        ok(format!("<m:RootFolder TotalItemsInView=\"{}\" IncludesLastItemInRange=\"{last}\"><t:Items>{items}</t:Items></m:RootFolder>", list.len()))
    }
}

/// A message's `To` names, as Exchange's `DisplayTo` gives them (`; ` between).
fn display_to(i: &It) -> String {
    let p = quatrelle_mime::parse(&i.raw).unwrap_or_default();
    p.to.iter().map(|a| if a.name.is_empty() { a.email.clone() } else { a.name.clone() }).collect::<Vec<_>>().join("; ")
}

/// A restriction looking for words in fields (`Contains`, under `And`, `Or` and `Not`), read as
/// Exchange reads it; `None` when it looks for none (the search for what messages are looks
/// for the start of a class, which isn't this).
fn contains_of(restriction: &El) -> Option<Words> {
    let mut found = Vec::new();
    restriction.all("Contains", &mut found);
    let words = found.iter().any(|c| c.find("FieldURI").and_then(|f| f.attr("FieldURI")).is_some_and(|u| u != "item:ItemClass"));
    words.then(|| Words(restriction.kids.first().cloned().unwrap_or_default()))
}

/// The condition a search by words was asked again with.
struct Words(El);

impl Words {
    /// Whether it looks in a message's body.
    fn on_body(&self) -> bool {
        let mut uris = Vec::new();
        self.0.all("FieldURI", &mut uris);
        uris.iter().any(|u| u.attr("FieldURI") == Some("item:Body"))
    }

    fn admits(&self, i: &It) -> bool {
        let p = quatrelle_mime::parse(&i.raw).unwrap_or_default();
        holds(&self.0, &p).unwrap_or(true)
    }
}

/// Whether a message meets a condition; `None` for a condition this doesn't read (left out).
fn holds(c: &El, p: &quatrelle_mime::Parsed) -> Option<bool> {
    let addr = |a: &quatrelle_model::EmailAddress| format!("{} {}", a.name, a.email);
    match c.name.as_str() {
        "And" => Some(c.kids.iter().filter_map(|k| holds(k, p)).all(|b| b)),
        "Or" => Some(c.kids.iter().filter_map(|k| holds(k, p)).any(|b| b)),
        "Not" => c.kids.first().and_then(|k| holds(k, p)).map(|b| !b),
        "Contains" => {
            let field = c.find("FieldURI").and_then(|f| f.attr("FieldURI")).unwrap_or_default();
            let word = c.find("Constant").and_then(|k| k.attr("Value")).unwrap_or_default().to_lowercase();
            let hay = match field {
                "item:Subject" => p.subject.clone(),
                "message:From" => addr(&p.from),
                "item:DisplayTo" => p.to.iter().map(addr).collect::<Vec<_>>().join(" "),
                "item:DisplayCc" => p.cc.iter().map(addr).collect::<Vec<_>>().join(" "),
                "item:Body" => p.text.clone(),
                _ => return None,
            };
            Some(hay.to_lowercase().contains(&word))
        }
        _ => None,
    }
}
