// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake EWS server's rule-watch operations: a FindFolder that asks for PR_ATTR_HIDDEN, and the
//! Inbox's associated items, answered as Exchange answers them — what the schema requires checked
//! (a view's `BasePoint`), one page at a time as the view asks, a folder's name and class only
//! when asked for. The rest falls through (the Inbox's permissions and the delegates are the
//! permissions route's).

use super::*;

/// The page a view asks for (`Offset`, `MaxEntriesReturned`), `None` when the schema refuses it.
fn page_of(op: &El, view: &str) -> Option<(usize, usize)> {
    let v = op.find(view)?;
    v.attr("BasePoint")?;
    let offset = v.attr("Offset").and_then(|o| o.parse().ok()).unwrap_or(0);
    let max = v.attr("MaxEntriesReturned").and_then(|m| m.parse().ok()).unwrap_or(1000).max(1);
    Some((offset, max))
}

impl Data {
    /// A watch operation answered; `None` for any other, which the normal routes answer.
    pub(super) fn watch_route(&mut self, op: &El) -> Option<Vec<String>> {
        let ok = |inner: String| format!("<m:R ResponseClass=\"Success\"><m:ResponseCode>NoError</m:ResponseCode>{inner}</m:R>");
        let err =
            |code: &str| format!("<m:R ResponseClass=\"Error\"><m:MessageText>{code}</m:MessageText><m:ResponseCode>{code}</m:ResponseCode></m:R>");
        let refused = |name: &str| self.refuse_ops.iter().any(|r| r == name);
        let asked = |field: &str| op.find("AdditionalProperties").is_some_and(|a| a.children("FieldURI").any(|f| f.attr("FieldURI") == Some(field)));
        let mut out = Vec::new();
        match op.name.as_str() {
            // A deep FindFolder asking for PR_ATTR_HIDDEN (0x10F4): the hidden folders.
            "FindFolder"
                if op.attr("Traversal") == Some("Deep") && op.find("ExtendedFieldURI").is_some_and(|f| f.attr("PropertyTag") == Some("0x10F4")) =>
            {
                let Some((offset, max)) = page_of(op, "IndexedPageFolderView") else {
                    out.push(err("ErrorSchemaValidation"));
                    return Some(out);
                };
                if refused("FindFolder") {
                    out.push(err("ErrorAccessDenied"));
                    return Some(out);
                }
                self.watch_pages += 1;
                let (name, class) = (asked("folder:DisplayName"), asked("folder:FolderClass"));
                let page: Vec<&(String, String)> = self.hidden_folders.iter().skip(offset).take(max).collect();
                let last = offset.saturating_add(page.len()) >= self.hidden_folders.len();
                let folders: String = page
                    .iter()
                    .enumerate()
                    .map(|(i, (n, c))| {
                        format!(
                            "<t:Folder><t:FolderId Id=\"h-{}\"/>{}{}<t:ExtendedProperty><t:ExtendedFieldURI PropertyTag=\"0x10F4\" PropertyType=\"Boolean\"/>\
                             <t:Value>true</t:Value></t:ExtendedProperty></t:Folder>",
                            offset + i,
                            if class { format!("<t:FolderClass>{}</t:FolderClass>", esc(c)) } else { String::new() },
                            if name { format!("<t:DisplayName>{}</t:DisplayName>", esc(n)) } else { String::new() },
                        )
                    })
                    .collect();
                out.push(ok(format!(
                    "<m:RootFolder IndexedPagingOffset=\"{}\" TotalItemsInView=\"{}\" IncludesLastItemInRange=\"{last}\"><t:Folders>{folders}</t:Folders></m:RootFolder>",
                    offset + page.len(),
                    self.hidden_folders.len()
                )));
                Some(out)
            }
            // The Inbox's associated items (the watch looks for IPM.Rule.* there).
            "FindItem"
                if op.attr("Traversal") == Some("Associated") && op.find("DistinguishedFolderId").is_some_and(|f| f.attr("Id") == Some("inbox")) =>
            {
                let Some((offset, max)) = page_of(op, "IndexedPageItemView") else {
                    out.push(err("ErrorSchemaValidation"));
                    return Some(out);
                };
                if refused("FindItem") {
                    out.push(err("ErrorAccessDenied"));
                    return Some(out);
                }
                self.watch_pages += 1;
                let page: Vec<&String> = self.associated.iter().skip(offset).take(max).collect();
                let last = offset.saturating_add(page.len()) >= self.associated.len();
                let items: String = page
                    .iter()
                    .map(|a| format!("<t:Message><t:ItemId Id=\"{}\"/><t:ItemClass>IPM.Rule.Message</t:ItemClass></t:Message>", esc(a)))
                    .collect();
                out.push(ok(format!("<m:RootFolder IncludesLastItemInRange=\"{last}\"><t:Items>{items}</t:Items></m:RootFolder>")));
                Some(out)
            }
            _ => None,
        }
    }
}
