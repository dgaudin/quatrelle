// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! EWS: one EWS operation per watch signal — `GetDelegate`, the Inbox's `PermissionSet` (as the
//! folder permissions read it), a deep `FindFolder` asking `PR_ATTR_HIDDEN` (0x10F4), and the
//! experimental `FindItem Traversal="Associated"` on the Inbox for `IPM.Rule.*` items. Each
//! request as the schema has it; every count is capped, and the pages are asked for one after the
//! other, each after the last one read.

use super::*;
use quatrelle_model::job::{ReadAccess, Who};
use quatrelle_model::organize::rulewatch::signals::PermSignal;

pub const MAX_DELEGATES: usize = 50;
pub const MAX_PERMS: usize = 100;
pub const MAX_HIDDEN: usize = 500;
pub const MAX_ASSOC: usize = 100;
const PAGE: usize = 100;
/// The longest folder name or item class kept, and the longest item id.
pub const MAX_NAME: usize = 255;
const MAX_ID: usize = 1024;

/// Whom a permission names, as the watch says it: `Default`, `Anonymous`, or the address (else
/// the name, the SID, the outside identity).
fn who_named(who: &Who) -> String {
    match who {
        Who::Default => "Default".into(),
        Who::Anonymous => "Anonymous".into(),
        Who::User { address, name, sid } => [address, name, sid].into_iter().find(|x| !x.trim().is_empty()).cloned().unwrap_or_default(),
        Who::External { identity } => identity.clone(),
        Who::Principal { .. } => who.shown().to_string(),
    }
}

/// Whether a folder of this class holds mail. The server hides folders of its own for settings,
/// contacts and files (« Quick Step Settings », `IPF.Configuration`…): not the watch's business.
fn holds_mail(class: &str) -> bool {
    let class = class.trim();
    class.is_empty() || class == "IPF.Note"
}

impl Client {
    /// `GetDelegate`: the addresses with delegate rights on this mailbox ([`delegates_listed`]).
    pub(super) fn delegate_list(&self) -> Result<Vec<String>> {
        let doc = self.call(&format!(
            "<m:GetDelegate IncludePermissions=\"false\"><m:Mailbox><t:EmailAddress>{}</t:EmailAddress></m:Mailbox></m:GetDelegate>",
            esc(&self.email)
        ))?;
        delegates_listed(&doc)
    }

    /// Who may read the Inbox's mail, from its `PermissionSet` ([`readers_of`]).
    pub(super) fn inbox_permissions(&self) -> Result<Vec<PermSignal>> {
        let inbox = crate::ews_sharing::Target { element: "<t:DistinguishedFolderId Id=\"inbox\"/>".into(), kind: "Folder", calendar: false };
        Ok(readers_of(&self.folder_permissions(&inbox)?))
    }

    /// `FindFolder` deep, with `PR_ATTR_HIDDEN` (0x10F4) asked as an extended property and the
    /// folders' names and classes: the mail folders the server keeps hidden ([`hidden_listed`]),
    /// page after page.
    pub(super) fn hidden_folders(&self) -> Result<Vec<String>> {
        let mut out: Vec<String> = Vec::new();
        let mut offset = 0usize;
        loop {
            let doc = self.call(&format!(
                "<m:FindFolder Traversal=\"Deep\"><m:FolderShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>\
                 <t:FieldURI FieldURI=\"folder:DisplayName\"/><t:FieldURI FieldURI=\"folder:FolderClass\"/>\
                 <t:ExtendedFieldURI PropertyTag=\"0x10F4\" PropertyType=\"Boolean\"/></t:AdditionalProperties></m:FolderShape>\
                 <m:IndexedPageFolderView MaxEntriesReturned=\"{PAGE}\" Offset=\"{offset}\" BasePoint=\"Beginning\"/>\
                 <m:ParentFolderIds><t:DistinguishedFolderId Id=\"msgfolderroot\"/></m:ParentFolderIds></m:FindFolder>"
            ))?;
            let page = hidden_listed(&doc, &mut out)?;
            // The next page starts after the folders this one gave (not after one of them).
            offset = offset.saturating_add(page.read);
            if page.last || page.read == 0 || out.len() >= MAX_HIDDEN || offset >= MAX_HIDDEN * 4 {
                break;
            }
        }
        out.truncate(MAX_HIDDEN);
        Ok(out)
    }

    /// `FindItem Traversal="Associated"` on the Inbox: the items associated with it, which is
    /// where a rule hidden from `GetInboxRules` can sit (`IPM.Rule.*`, [`associated_listed`]).
    /// Experimental.
    pub(super) fn associated_rule_items(&self) -> Result<Vec<String>> {
        let mut out: Vec<String> = Vec::new();
        let mut offset = 0usize;
        loop {
            let doc = self.call(&format!(
                "<m:FindItem Traversal=\"Associated\"><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>\
                 <t:FieldURI FieldURI=\"item:ItemClass\"/></t:AdditionalProperties></m:ItemShape>\
                 <m:IndexedPageItemView MaxEntriesReturned=\"{PAGE}\" Offset=\"{offset}\" BasePoint=\"Beginning\"/>\
                 <m:ParentFolderIds><t:DistinguishedFolderId Id=\"inbox\"/></m:ParentFolderIds></m:FindItem>"
            ))?;
            let page = associated_listed(&doc, &mut out)?;
            offset = offset.saturating_add(page.read);
            if page.last || page.read == 0 || out.len() >= MAX_ASSOC || offset >= MAX_ASSOC * 10 {
                break;
            }
        }
        out.truncate(MAX_ASSOC);
        Ok(out)
    }
}

/// What one page of a listing gave: how many entries it held, and whether it was the last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Page {
    pub read: usize,
    pub last: bool,
}

/// The delegates a `GetDelegate` answer names (their primary addresses, each once, at most
/// [`MAX_DELEGATES`]): a mailbox without delegates is answered with no message at all — none,
/// not an error; a refusal (the response's own class, as Exchange answers, or its one
/// message's) is. Read as hostile XML: public for the fuzz target.
pub fn delegates_listed(doc: &El) -> Result<Vec<String>> {
    if let Some(r) = doc.find("GetDelegateResponse") {
        check_message(r)?;
    }
    let mut users = Vec::new();
    doc.all("DelegateUser", &mut users);
    if users.is_empty()
        && let Some(m) = messages(doc).first()
    {
        check_message(m)?;
    }
    let mut out = Vec::new();
    for u in users {
        let addr = u.find("PrimarySmtpAddress").map(|a| a.text.trim().to_string()).unwrap_or_default();
        if addr.contains('@') && addr.len() <= MAX_ADDRESS && !addr.chars().any(char::is_control) && !out.contains(&addr) {
            out.push(addr);
            if out.len() >= MAX_DELEGATES {
                break;
            }
        }
    }
    Ok(out)
}

/// The longest address a delegate is kept with.
const MAX_ADDRESS: usize = 320;

/// Who may read a folder's mail, from its permissions: seeing the folder (what sharing one of its
/// subfolders needs) or dropping items in (Contributor) reads nothing, left out; at most
/// [`MAX_PERMS`]. Public for the fuzz target.
pub fn readers_of(set: &quatrelle_model::job::PermissionSet) -> Vec<PermSignal> {
    set.entries
        .iter()
        .filter(|p| p.rights.read == ReadAccess::FullDetails)
        .take(MAX_PERMS)
        .map(|p| PermSignal { folder: "Inbox".into(), user: who_named(&p.who), level: p.level(false).ews().to_string() })
        .filter(|p| !p.user.is_empty())
        .collect()
}

/// One page of a deep `FindFolder` asking `PR_ATTR_HIDDEN`: the names of the mail folders it
/// says are hidden, added to `out` once each (at most [`MAX_HIDDEN`] in all). A refusal is an
/// `Err`. Public for the fuzz target.
pub fn hidden_listed(doc: &El, out: &mut Vec<String>) -> Result<Page> {
    let m = operation(doc, "FindFolderResponse")?;
    check_message(m)?;
    let root = m.find("RootFolder").ok_or_else(|| NetError::Protocol("no RootFolder".into()))?;
    let folders = root.folders();
    for f in &folders {
        let hidden = f.find("ExtendedProperty").and_then(|e| e.find("Value")).is_some_and(|v| v.text.trim() == "true");
        let name: String = f.text_of("DisplayName").unwrap_or("").trim().chars().filter(|c| !c.is_control()).take(MAX_NAME).collect();
        if hidden && holds_mail(f.text_of("FolderClass").unwrap_or("")) && !name.is_empty() && !out.contains(&name) && out.len() < MAX_HIDDEN {
            out.push(name);
        }
    }
    Ok(Page { read: folders.len(), last: root.attr("IncludesLastItemInRange").is_none_or(|v| v == "true") })
}

/// One page of the Inbox's associated items: those of a rule's class (`IPM.Rule.*`), as their
/// class and id, added to `out` once each (at most [`MAX_ASSOC`] in all). A refusal is an `Err`.
/// Public for the fuzz target.
pub fn associated_listed(doc: &El, out: &mut Vec<String>) -> Result<Page> {
    let m = operation(doc, "FindItemResponse")?;
    check_message(m)?;
    let root = m.find("RootFolder").ok_or_else(|| NetError::Protocol("no RootFolder".into()))?;
    // The items of the page, whatever their kind (`Item`, `Message`…).
    let items: Vec<&El> = root.child("Items").map(|i| i.kids.iter().collect()).unwrap_or_default();
    for it in &items {
        let class: String = it.text_of("ItemClass").unwrap_or("").trim().chars().take(MAX_NAME).collect();
        if class.starts_with("IPM.Rule") && !class.chars().any(char::is_control) {
            let id = it.child("ItemId").and_then(|i| i.attr("Id")).filter(|i| i.len() <= MAX_ID).unwrap_or("");
            let what = if id.is_empty() { class.clone() } else { format!("{class} {id}") };
            if !out.contains(&what) && out.len() < MAX_ASSOC {
                out.push(what);
            }
        }
    }
    Ok(Page { read: items.len(), last: root.attr("IncludesLastItemInRange").is_none_or(|v| v == "true") })
}
