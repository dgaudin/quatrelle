// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A folder's permissions on Exchange through EWS: read with `GetFolder` (`folder:PermissionSet`;
//! a calendar's comes as its `CalendarPermissions`), written whole with `UpdateFolder`
//! (`SetFolderField`, which replaces the set), then read again by the caller. Only the account's
//! own mailbox's folders are named ([`target`]): its mail folders by their ids, its calendars,
//! address books and task lists by the ids the account keeps them under.
//!
//! What the server says is hostile: entries past [`MAX_PERMISSIONS`] mark the set cut, names are
//! cut and kept on one line, an address, SID or outside identity too long or with a control
//! character is left out (it can't be cut and still mean the same), a right with a value
//! Quatrelle doesn't know is read as the least and marks the entry unreadable. A set that can't be
//! carried back whole isn't written ([`PermissionSet::unwritable`], checked by the engine).

use quatrelle_model::job::{
    ItemAccess, Level, MAX_PERMISSIONS, MAX_UNKNOWN_ENTRIES, PERMISSION_ADDRESS_BYTES, PERMISSION_EXTERNAL_BYTES, PERMISSION_NAME_CHARS,
    PERMISSION_SID_BYTES, Permission, PermissionFolder, PermissionSet, ReadAccess, Rights, Role, Who,
};

use crate::ews::{Client, El, esc};
use crate::{NetError, Result};

mod answering;
mod delegates;
pub use answering::{identifier_of, received_by_someone_else, set_beside};
pub use delegates::{delegate_xml, delegates_of};

/// The longest id of a folder named in a request.
const MAX_FOLDER_ID: usize = 512;

/// A folder's permissions are asked of and written to: the element naming it, and the element of
/// its kind an update carries the set in (`Folder`, `CalendarFolder`, `ContactsFolder`,
/// `TasksFolder`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub element: String,
    pub kind: &'static str,
    pub calendar: bool,
}

/// The folder `folder` names in the account's own mailbox: a mail folder by the id its path has
/// (`mail_id`), the Calendar, Contacts or Tasks by their names, another of the account's own
/// calendars, address books or task lists by the server's id kept in theirs. Anything else (a
/// colleague's calendar, a public folder, a list kept here) is refused.
pub fn target(folder: &PermissionFolder, mail_id: impl Fn(&str) -> Option<String>) -> Result<Target> {
    let id = |id: &str| -> Result<String> {
        if id.is_empty() || id.len() > MAX_FOLDER_ID || id.chars().any(char::is_control) {
            return Err(NetError::No("not a folder of this mailbox".into()));
        }
        Ok(format!("<t:FolderId Id=\"{}\"/>", esc(id)))
    };
    let named = |name: &str| format!("<t:DistinguishedFolderId Id=\"{name}\"/>");
    let refused = || NetError::No("not a folder of this mailbox".into());
    let (element, kind, calendar) = match folder {
        PermissionFolder::Mail { path } => (id(&mail_id(path).ok_or_else(refused)?)?, "Folder", false),
        PermissionFolder::Calendar { id: c } if c == super::ews_pim::CALENDAR => (named("calendar"), "CalendarFolder", true),
        PermissionFolder::Calendar { id: c } => (id(super::ews_pim::own_folder(c).ok_or_else(refused)?)?, "CalendarFolder", true),
        PermissionFolder::Contacts { id: b } if b == super::ews_pim::CONTACTS => (named("contacts"), "ContactsFolder", false),
        PermissionFolder::Contacts { id: b } => (id(b.strip_prefix(super::ews_pim::BOOK).ok_or_else(refused)?)?, "ContactsFolder", false),
        PermissionFolder::Tasks { id: t } if t.is_empty() => (named("tasks"), "TasksFolder", false),
        PermissionFolder::Tasks { id: t } => (id(t.strip_prefix(super::ews_pim::TASK_LIST).ok_or_else(refused)?)?, "TasksFolder", false),
    };
    Ok(Target { element, kind, calendar })
}

/// A field's text, trimmed; left out (empty) when longer than `max` bytes or holding a control
/// character.
fn exact(text: Option<&str>, max: usize) -> String {
    let t = text.unwrap_or("").trim();
    if t.len() > max || t.chars().any(char::is_control) { String::new() } else { t.to_string() }
}

/// A name, on one line and cut to its length.
fn name(text: Option<&str>) -> String {
    let one: String = text.unwrap_or("").chars().map(|c| if c.is_control() { ' ' } else { c }).take(PERMISSION_NAME_CHARS).collect();
    one.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whom a `UserId` names.
fn who_of(u: Option<&El>) -> Who {
    let Some(u) = u else { return Who::User { address: String::new(), name: String::new(), sid: String::new() } };
    match u.text_of("DistinguishedUser").map(str::trim) {
        Some("Default") => return Who::Default,
        Some("Anonymous") => return Who::Anonymous,
        _ => {}
    }
    let address = exact(u.text_of("PrimarySmtpAddress"), PERMISSION_ADDRESS_BYTES);
    let external = exact(u.text_of("ExternalUserIdentity"), PERMISSION_EXTERNAL_BYTES);
    if address.is_empty() && !external.is_empty() {
        return Who::External { identity: external };
    }
    Who::User { address, name: name(u.text_of("DisplayName")), sid: exact(u.text_of("SID"), PERMISSION_SID_BYTES) }
}

/// One entry of the set, its rights as given; `calendar`, a calendar's.
fn permission_of(e: &El, calendar: bool) -> Permission {
    let mut unreadable = false;
    let mut flag = |field: &str| match e.text_of(field).map(str::trim) {
        None => false,
        Some(v) if v.eq_ignore_ascii_case("true") => true,
        Some(v) if v.eq_ignore_ascii_case("false") => false,
        Some(_) => {
            unreadable = true;
            false
        }
    };
    let (create_items, create_subfolders, folder_owner, folder_visible, folder_contact) =
        (flag("CanCreateItems"), flag("CanCreateSubFolders"), flag("IsFolderOwner"), flag("IsFolderVisible"), flag("IsFolderContact"));
    let mut access = |field: &str| match e.text_of(field) {
        None => ItemAccess::None,
        Some(v) => ItemAccess::from_ews(v).unwrap_or_else(|| {
            unreadable = true;
            ItemAccess::None
        }),
    };
    let (edit, delete) = (access("EditItems"), access("DeleteItems"));
    let read = match e.text_of("ReadItems") {
        None => ReadAccess::None,
        // Only a calendar is read by its availability.
        Some(v) => match ReadAccess::from_ews(v) {
            Some(r) if calendar || !r.calendar_only() => r,
            _ => {
                unreadable = true;
                ReadAccess::None
            }
        },
    };
    let rights = Rights { create_items, create_subfolders, folder_owner, folder_contact, folder_visible, edit, delete, read, role: Role::Plain };
    let label = e.text_of(if calendar { "CalendarPermissionLevel" } else { "PermissionLevel" }).and_then(Level::from_ews);
    let said = label.filter(|l| *l != Level::Custom && *l != Level::of(&rights, calendar));
    Permission { who: who_of(e.child("UserId")), rights, said, unreadable }
}

/// The permissions of the folder a `GetFolder` response message gives, within the caps; the
/// server's refusal (or an answer without them) as an `Err`, its words on one line.
pub fn permissions_of(m: &El) -> std::result::Result<PermissionSet, String> {
    if m.attr("ResponseClass") == Some("Error") {
        // Masked as for the log: the error is logged as it is by callers, and a hostile server
        // may reflect a token in its code.
        let code = crate::ews::masked(m.text_of("ResponseCode").unwrap_or("no code"));
        return Err(format!("the server refused: {}", code.trim()));
    }
    let folder = m.child("Folders").and_then(|f| f.kids.first()).ok_or("the server named no folder")?;
    let set = folder.child("PermissionSet").ok_or("the server gave no permissions for this folder")?;
    let calendar = folder.name == "CalendarFolder" || set.child("CalendarPermissions").is_some();
    let (list, each) = if calendar { ("CalendarPermissions", "CalendarPermission") } else { ("Permissions", "Permission") };
    let given: Vec<&El> = set.child(list).map(|l| l.children(each).take(MAX_PERMISSIONS + 1).collect()).unwrap_or_default();
    let cut = given.len() > MAX_PERMISSIONS;
    let entries = given.into_iter().take(MAX_PERMISSIONS).map(|e| permission_of(e, calendar)).collect();
    let unknown = set
        .child("UnknownEntries")
        .map(|u| u.children("UnknownEntry").take(MAX_UNKNOWN_ENTRIES).map(|x| name(Some(&x.text))).filter(|x| !x.is_empty()).collect())
        .unwrap_or_default();
    Ok(PermissionSet { calendar, entries, unknown, cut, terms: None })
}

/// The first response message of a whole `GetFolder` answer read as [`permissions_of`] (what the
/// fuzz target reads).
pub fn permissions_listed(doc: &El) -> std::result::Result<PermissionSet, String> {
    let messages = crate::ews::messages(doc);
    let m = messages.first().ok_or("an empty answer")?;
    permissions_of(m)
}

/// An entry as an update carries it: a named level alone (the server gives its rights), any
/// other set of rights right by right as Custom, in the schema's order. `None` when the server
/// can't be told who it's for.
pub fn permission_xml(p: &Permission, calendar: bool) -> Option<String> {
    let user = match &p.who {
        Who::Default => "<t:DistinguishedUser>Default</t:DistinguishedUser>".to_string(),
        Who::Anonymous => "<t:DistinguishedUser>Anonymous</t:DistinguishedUser>".to_string(),
        Who::User { address, .. } if !address.is_empty() => format!("<t:PrimarySmtpAddress>{}</t:PrimarySmtpAddress>", esc(address)),
        Who::User { sid, .. } if !sid.is_empty() => format!("<t:SID>{}</t:SID>", esc(sid)),
        Who::External { identity } if !identity.is_empty() => format!("<t:ExternalUserIdentity>{}</t:ExternalUserIdentity>", esc(identity)),
        Who::User { .. } | Who::External { .. } | Who::Principal { .. } => return None,
    };
    let (each, level_field) = if calendar { ("CalendarPermission", "CalendarPermissionLevel") } else { ("Permission", "PermissionLevel") };
    // A right read oddly goes back as the rights read, never as a level they may not be.
    let level = p.level(calendar);
    let body = if level != Level::Custom && !p.unreadable {
        format!("<t:{level_field}>{}</t:{level_field}>", level.ews())
    } else {
        let r = &p.rights;
        let b = |v: bool| if v { "true" } else { "false" };
        format!(
            "<t:CanCreateItems>{}</t:CanCreateItems><t:CanCreateSubFolders>{}</t:CanCreateSubFolders><t:IsFolderOwner>{}</t:IsFolderOwner>\
             <t:IsFolderVisible>{}</t:IsFolderVisible><t:IsFolderContact>{}</t:IsFolderContact><t:EditItems>{}</t:EditItems>\
             <t:DeleteItems>{}</t:DeleteItems><t:ReadItems>{}</t:ReadItems><t:{level_field}>Custom</t:{level_field}>",
            b(r.create_items),
            b(r.create_subfolders),
            b(r.folder_owner),
            b(r.folder_visible),
            b(r.folder_contact),
            r.edit.ews(),
            r.delete.ews(),
            r.read.ews()
        )
    };
    Some(format!("<t:{each}><t:UserId>{user}</t:UserId>{body}</t:{each}>"))
}

/// A whole set as an update carries it; refused when any entry can't be carried.
pub fn permission_set_xml(set: &[Permission], calendar: bool) -> Result<String> {
    let entries = set.iter().map(|p| permission_xml(p, calendar)).collect::<Option<String>>();
    let entries = entries.ok_or_else(|| NetError::No("someone in these permissions can't be named to the server".into()))?;
    let list = if calendar { "CalendarPermissions" } else { "Permissions" };
    Ok(format!("<t:PermissionSet><t:{list}>{entries}</t:{list}></t:PermissionSet>"))
}

impl Client {
    /// A folder's permissions as the server lists them now.
    pub fn folder_permissions(&self, t: &Target) -> Result<PermissionSet> {
        let doc = self.call(&format!(
            "<m:GetFolder><m:FolderShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>\
             <t:FieldURI FieldURI=\"folder:PermissionSet\"/></t:AdditionalProperties></m:FolderShape>\
             <m:FolderIds>{}</m:FolderIds></m:GetFolder>",
            t.element
        ))?;
        let messages = crate::ews::messages(&doc);
        let m = messages.first().ok_or_else(|| NetError::Protocol("an empty answer".into()))?;
        crate::ews::check_message(m)?;
        permissions_of(m).map_err(NetError::Protocol)
    }

    /// Write `set` as the folder's whole set of permissions (what isn't in it is taken off).
    pub fn set_folder_permissions(&self, t: &Target, set: &[Permission]) -> Result<()> {
        let xml = permission_set_xml(set, t.calendar)?;
        let kind = t.kind;
        self.call_one(&format!(
            "<m:UpdateFolder><m:FolderChanges><t:FolderChange>{}<t:Updates><t:SetFolderField>\
             <t:FieldURI FieldURI=\"folder:PermissionSet\"/><t:{kind}>{xml}</t:{kind}></t:SetFolderField></t:Updates>\
             </t:FolderChange></m:FolderChanges></m:UpdateFolder>",
            t.element
        ))
        .map(drop)
    }
}

#[cfg(test)]
mod tests;
