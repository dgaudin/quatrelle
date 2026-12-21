// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake EWS server's attachments of calendar and contact items: an item lists them
//! (`Attachments`, each its id, name, type and size, never its bytes), and `GetAttachment` gives
//! them, a file's bytes (`Content`) and an attached item with its source when asked for it
//! (`IncludeMimeContent`), as Exchange does. `CreateAttachment` puts files on an item and
//! `DeleteAttachment` takes one off, the item staying the one it is. An item keeps them as they were put in its element,
//! bytes included; the attachments asked for are counted.

use super::*;

/// What an item's list says of each attachment: the rest (its bytes, the attached item) only
/// `GetAttachment` gives.
const LISTED: [&str; 8] = ["AttachmentId", "Name", "ContentType", "ContentId", "Size", "LastModifiedTime", "IsInline", "IsContactPhoto"];

/// An item's element as `GetItem` gives it: its attachments listed without their bytes.
pub(super) fn listed(el: &mut El) {
    for list in el.kids.iter_mut().filter(|k| k.name == "Attachments") {
        for a in &mut list.kids {
            a.kids.retain(|k| LISTED.contains(&k.name.as_str()));
        }
    }
}

impl Data {
    /// `GetAttachment`'s answers, one for each id asked, in order: the attachment with its bytes
    /// (a contact's picture made without them gives three bytes of a JPEG), or not found.
    pub(super) fn get_attachment(&mut self, op: &El) -> Vec<String> {
        let mime = op.child("AttachmentShape").and_then(|s| s.text_of("IncludeMimeContent")).is_some_and(|v| v.trim() == "true");
        let asked: Vec<String> =
            op.child("AttachmentIds").map(|l| l.kids.iter().filter_map(|k| k.attr("Id").map(str::to_string)).collect()).unwrap_or_default();
        let mut out = Vec::new();
        for id in asked {
            self.attachments_given.push(id.clone());
            let found = self.pim.iter().find_map(|(_, _, el)| {
                el.children("Attachments")
                    .flat_map(|l| l.kids.iter())
                    .find(|a| a.child("AttachmentId").and_then(|i| i.attr("Id")) == Some(id.as_str()))
                    .cloned()
            });
            let Some(mut a) = found else {
                out.push(
                    "<m:R ResponseClass=\"Error\"><m:MessageText>The attachment could not be found.</m:MessageText>\
                     <m:ResponseCode>ErrorItemNotFound</m:ResponseCode></m:R>"
                        .to_string(),
                );
                continue;
            };
            if a.name == "FileAttachment" && a.child("Content").is_none() {
                a.kids.push(El { name: "Content".into(), text: "/9j/".into(), ..Default::default() });
            }
            // An attached item's source only when asked for.
            if !mime {
                for k in &mut a.kids {
                    k.kids.retain(|x| x.name != "MimeContent");
                }
            }
            out.push(format!(
                "<m:R ResponseClass=\"Success\"><m:ResponseCode>NoError</m:ResponseCode><m:Attachments>{}</m:Attachments></m:R>",
                xml(&a)
            ));
        }
        out
    }

    /// `CreateAttachment`: its files put on the item named, each given an id; refused as asked
    /// (`refuses_attachments`), or on an item that isn't there.
    pub(super) fn create_attachment(&mut self, op: &El) -> String {
        let parent = op.child("ParentItemId").and_then(|p| p.attr("Id")).unwrap_or_default().to_string();
        let refused = |code: &str| {
            format!("<m:R ResponseClass=\"Error\"><m:MessageText>{code}</m:MessageText><m:ResponseCode>{code}</m:ResponseCode><m:Attachments/></m:R>")
        };
        if self.refuses_attachments {
            return refused("ErrorAttachmentSizeLimitExceeded");
        }
        let mut given = String::new();
        let mut files = op.child("Attachments").map(|a| a.kids.clone()).unwrap_or_default();
        for f in &mut files {
            let id = self.id("AT");
            let kid = El { name: "AttachmentId".into(), attrs: vec![("Id".into(), id.clone())], ..Default::default() };
            f.kids.insert(0, kid);
            given.push_str(&format!(
                "<t:FileAttachment><t:AttachmentId Id=\"{id}\" RootItemId=\"{parent}\" RootItemChangeKey=\"ck\"/></t:FileAttachment>"
            ));
        }
        let Some((_, _, el)) = self.pim.iter_mut().find(|(i, _, _)| *i == parent) else { return refused("ErrorItemNotFound") };
        match el.kids.iter_mut().find(|k| k.name == "Attachments") {
            Some(list) => list.kids.extend(files),
            None => el.kids.push(El { name: "Attachments".into(), kids: files, ..Default::default() }),
        }
        format!("<m:R ResponseClass=\"Success\"><m:ResponseCode>NoError</m:ResponseCode><m:Attachments>{given}</m:Attachments></m:R>")
    }

    /// `DeleteAttachment`: each attachment named taken off its item, or not found.
    pub(super) fn delete_attachment(&mut self, op: &El) -> Vec<String> {
        let asked: Vec<String> =
            op.child("AttachmentIds").map(|l| l.kids.iter().filter_map(|k| k.attr("Id").map(str::to_string)).collect()).unwrap_or_default();
        let mut out = Vec::new();
        for id in asked {
            let mut root = None;
            for (item, _, el) in &mut self.pim {
                for list in el.kids.iter_mut().filter(|k| k.name == "Attachments") {
                    let had = list.kids.len();
                    list.kids.retain(|a| a.child("AttachmentId").and_then(|i| i.attr("Id")) != Some(id.as_str()));
                    if list.kids.len() < had {
                        root = Some(item.clone());
                    }
                }
            }
            out.push(match root {
                Some(item) => format!(
                    "<m:R ResponseClass=\"Success\"><m:ResponseCode>NoError</m:ResponseCode><m:RootItemId RootItemId=\"{item}\" RootItemChangeKey=\"ck\"/></m:R>"
                ),
                None => "<m:R ResponseClass=\"Error\"><m:MessageText>The attachment could not be found.</m:MessageText>\
                         <m:ResponseCode>ErrorItemNotFound</m:ResponseCode></m:R>"
                    .to_string(),
            });
        }
        out
    }
}
