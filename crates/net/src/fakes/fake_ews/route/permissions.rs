// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake EWS server's folder permissions: a folder's set (`GetFolder` asking for
//! `folder:PermissionSet`) and the set written in its place (`UpdateFolder` setting it), kept as
//! Exchange keeps them — a named level given its rights, Custom's rights as written, a named level
//! with rights of its own refused (`ErrorInvalidPermissionSettings`), Default and Anonymous always
//! there — and what a test scripts: a write refused, someone the server keeps whatever's written,
//! entries it can't name, a set it gives with someone twice.

use quatrelle_model::job::{ItemAccess, Level, Permission, ReadAccess, Rights, Who};

use super::*;

pub(in crate::fakes) mod answering;
pub(in crate::fakes) mod delegates;

/// What the server keeps of folders' permissions, and what a test scripts on them.
#[derive(Clone, Debug, Default)]
pub struct Acl {
    /// Each folder's set as written or scripted, by the folder's id here (`known:<name>` for a
    /// distinguished folder there's no folder for).
    pub sets: Vec<(String, Vec<Permission>)>,
    /// Writes refused (`ErrorAccessDenied`).
    pub refuse_writes: bool,
    /// Entries the server keeps on every folder whatever's written (it won't take them off).
    pub sticky: Vec<Permission>,
    /// Entries it can't name (`UnknownEntries`), on every folder until a set is written.
    pub unknown: Vec<String>,
    /// Each `PermissionSet` written, as its XML came.
    pub written: Vec<String>,
    /// How many sets were asked for.
    pub reads: usize,
    /// The answer lists its first entry twice.
    pub twice: bool,
}

/// Whom a `UserId` names, as Exchange resolves it.
fn who_of(u: Option<&El>) -> Option<Who> {
    let u = u?;
    match u.text_of("DistinguishedUser").map(str::trim) {
        Some("Default") => return Some(Who::Default),
        Some("Anonymous") => return Some(Who::Anonymous),
        Some(_) => return None,
        None => {}
    }
    if let Some(a) = u.text_of("PrimarySmtpAddress") {
        let address = a.trim().to_ascii_lowercase();
        let name = address.split('@').next().unwrap_or("").to_string();
        return Some(Who::User { address, name, sid: String::new() });
    }
    if let Some(s) = u.text_of("SID") {
        return Some(Who::User { address: String::new(), name: String::new(), sid: s.trim().to_string() });
    }
    u.text_of("ExternalUserIdentity").map(|i| Who::External { identity: i.trim().to_string() })
}

/// The rights fields an entry carries, right by right (none: absent).
const RIGHTS: [&str; 8] =
    ["CanCreateItems", "CanCreateSubFolders", "IsFolderOwner", "IsFolderVisible", "IsFolderContact", "EditItems", "DeleteItems", "ReadItems"];

/// An entry as written, as the server takes it; `Err` with Exchange's code when it wouldn't.
fn written(e: &El, calendar: bool) -> Result<Permission, &'static str> {
    let who = who_of(e.child("UserId")).ok_or("ErrorInvalidUserInfo")?;
    if who.address().is_some_and(|a| a.ends_with("@nobody.example")) {
        return Err("ErrorInvalidUserInfo");
    }
    let label = e.text_of(if calendar { "CalendarPermissionLevel" } else { "PermissionLevel" }).and_then(Level::from_ews);
    let given = RIGHTS.iter().any(|r| e.child(r).is_some());
    let rights = match label {
        Some(Level::Custom) | None => {
            let b = |f: &str| e.text_of(f).is_some_and(|v| v.trim() == "true");
            let a = |f: &str| e.text_of(f).and_then(ItemAccess::from_ews).unwrap_or_default();
            Rights {
                create_items: b("CanCreateItems"),
                create_subfolders: b("CanCreateSubFolders"),
                folder_owner: b("IsFolderOwner"),
                folder_visible: b("IsFolderVisible"),
                folder_contact: b("IsFolderContact"),
                edit: a("EditItems"),
                delete: a("DeleteItems"),
                read: e.text_of("ReadItems").and_then(ReadAccess::from_ews).unwrap_or_default(),
                role: Default::default(),
            }
        }
        // A level and rights of its own: Exchange won't say which wins.
        Some(_) if given => return Err("ErrorInvalidPermissionSettings"),
        Some(level) => level.rights().ok_or("ErrorInvalidPermissionSettings")?,
    };
    if !calendar && rights.read.calendar_only() {
        return Err("ErrorInvalidPermissionSettings");
    }
    Ok(Permission { who, rights, said: None, unreadable: false })
}

/// An entry as the server answers it: its user, every right, and the level they are.
fn entry_xml(p: &Permission, calendar: bool) -> String {
    let user = match &p.who {
        Who::Default => "<t:DistinguishedUser>Default</t:DistinguishedUser>".to_string(),
        Who::Anonymous => "<t:DistinguishedUser>Anonymous</t:DistinguishedUser>".to_string(),
        Who::User { address, name, sid } => {
            let sid = if sid.is_empty() { String::new() } else { format!("<t:SID>{}</t:SID>", esc(sid)) };
            let address = if address.is_empty() { String::new() } else { format!("<t:PrimarySmtpAddress>{}</t:PrimarySmtpAddress>", esc(address)) };
            let name = if name.is_empty() { String::new() } else { format!("<t:DisplayName>{}</t:DisplayName>", esc(name)) };
            format!("{sid}{address}{name}")
        }
        Who::External { identity } => format!("<t:ExternalUserIdentity>{}</t:ExternalUserIdentity>", esc(identity)),
        // Not Exchange's: never kept here.
        Who::Principal { .. } => String::new(),
    };
    let r = &p.rights;
    let (each, field) = if calendar { ("CalendarPermission", "CalendarPermissionLevel") } else { ("Permission", "PermissionLevel") };
    format!(
        "<t:{each}><t:UserId>{user}</t:UserId><t:CanCreateItems>{}</t:CanCreateItems><t:CanCreateSubFolders>{}</t:CanCreateSubFolders>\
         <t:IsFolderOwner>{}</t:IsFolderOwner><t:IsFolderVisible>{}</t:IsFolderVisible><t:IsFolderContact>{}</t:IsFolderContact>\
         <t:EditItems>{}</t:EditItems><t:DeleteItems>{}</t:DeleteItems><t:ReadItems>{}</t:ReadItems><t:{field}>{}</t:{field}></t:{each}>",
        r.create_items,
        r.create_subfolders,
        r.folder_owner,
        r.folder_visible,
        r.folder_contact,
        r.edit.ews(),
        r.delete.ews(),
        r.read.ews(),
        Level::of(r, calendar).ews()
    )
}

impl Data {
    /// The folder an element names, for its permissions, and whether it's a calendar.
    fn acl_folder(&self, el: &El) -> Option<(String, bool)> {
        let known = (el.name == "DistinguishedFolderId" && el.child("Mailbox").is_none()).then(|| el.attr("Id")).flatten();
        // A folder that isn't there is refused, as Exchange refuses it.
        match self.folder_id(el).filter(|id| self.folders.iter().any(|f| f.id == *id)) {
            Some(id) => {
                let calendar = known == Some("calendar") || self.folders.iter().any(|f| f.id == id && f.class.starts_with("IPF.Appointment"));
                Some((id, calendar))
            }
            None => known
                .filter(|k| ["calendar", "contacts", "tasks", "inbox", "notes", "journal"].contains(k))
                .map(|k| (format!("known:{k}"), k == "calendar")),
        }
    }

    /// A folder's set as the server lists it: what's kept, Default and Anonymous whatever, and the
    /// entries it keeps whatever's written.
    fn acl_of(&self, id: &str, calendar: bool) -> Vec<Permission> {
        let usual = |who: Who, level: Level| Permission { who, rights: level.rights().unwrap_or_default(), said: None, unreadable: false };
        let mut set = self.acl.sets.iter().find(|(f, _)| f == id).map(|(_, s)| s.clone()).unwrap_or_default();
        if !set.iter().any(|p| p.who == Who::Default) {
            set.insert(0, usual(Who::Default, if calendar { Level::FreeBusyTimeOnly } else { Level::None }));
        }
        if !set.iter().any(|p| p.who == Who::Anonymous) {
            set.insert(1.min(set.len()), usual(Who::Anonymous, Level::None));
        }
        for s in &self.acl.sticky {
            if !set.iter().any(|p| p.who.key() == s.who.key()) {
                set.push(s.clone());
            }
        }
        set
    }

    /// A permissions operation answered; `None` for any other.
    pub(super) fn permissions_route(&mut self, op: &El) -> Option<(String, Vec<String>)> {
        let ok = |inner: String| format!("<m:R ResponseClass=\"Success\"><m:ResponseCode>NoError</m:ResponseCode>{inner}</m:R>");
        let err =
            |code: &str| format!("<m:R ResponseClass=\"Error\"><m:MessageText>{code}</m:MessageText><m:ResponseCode>{code}</m:ResponseCode></m:R>");
        let names_set = op.find("FieldURI").is_some_and(|f| f.attr("FieldURI") == Some("folder:PermissionSet"));
        if !names_set || !matches!(op.name.as_str(), "GetFolder" | "UpdateFolder") {
            return None;
        }
        let mut out = Vec::new();
        if op.name == "GetFolder" {
            for f in op.child("FolderIds").map(|f| f.kids.clone()).unwrap_or_default() {
                self.acl.reads += 1;
                if self.refuse_ops.iter().any(|r| r == "GetFolder") {
                    out.push(err("ErrorAccessDenied"));
                    continue;
                }
                let Some((id, calendar)) = self.acl_folder(&f) else {
                    out.push(err("ErrorFolderNotFound"));
                    continue;
                };
                let mut set = self.acl_of(&id, calendar);
                if self.acl.twice
                    && let Some(first) = set.first().cloned()
                {
                    set.push(first);
                }
                let entries: String = set.iter().map(|p| entry_xml(p, calendar)).collect();
                let unknown = if self.acl.unknown.is_empty() {
                    String::new()
                } else {
                    let each: String = self.acl.unknown.iter().map(|u| format!("<t:UnknownEntry>{}</t:UnknownEntry>", esc(u))).collect();
                    format!("<t:UnknownEntries>{each}</t:UnknownEntries>")
                };
                let (kind, list) = if calendar { ("CalendarFolder", "CalendarPermissions") } else { ("Folder", "Permissions") };
                out.push(ok(format!(
                    "<m:Folders><t:{kind}><t:FolderId Id=\"{}\"/><t:PermissionSet><t:{list}>{entries}</t:{list}>{unknown}</t:PermissionSet></t:{kind}></m:Folders>",
                    esc(&id)
                )));
            }
            return Some(("GetFolderResponse".into(), out));
        }
        for change in op.find("FolderChanges").map(|c| c.kids.clone()).unwrap_or_default() {
            let Some((id, calendar)) = change.kids.first().and_then(|f| self.acl_folder(f)) else {
                out.push(err("ErrorFolderNotFound"));
                continue;
            };
            if self.acl.refuse_writes {
                out.push(err("ErrorAccessDenied"));
                continue;
            }
            if self.grommunio.refuses_permission_set {
                out.push(
                    err("ErrorAccessDenied")
                        .replace(">ErrorAccessDenied</m:MessageText>", ">E-3628: The delegate has no owner right on that folder</m:MessageText>"),
                );
                continue;
            }
            let Some(set) = change.find("PermissionSet") else {
                out.push(err("ErrorInvalidPropertySet"));
                continue;
            };
            self.acl.written.push(xml(set));
            let (list, each) = if calendar { ("CalendarPermissions", "CalendarPermission") } else { ("Permissions", "Permission") };
            let given: Result<Vec<Permission>, &str> =
                set.child(list).map(|l| l.children(each).map(|e| written(e, calendar)).collect()).unwrap_or_else(|| Ok(Vec::new()));
            match given {
                Ok(entries) => {
                    self.acl.sets.retain(|(f, _)| *f != id);
                    self.acl.sets.push((id, entries));
                    self.acl.unknown.clear();
                    out.push(ok(String::new()));
                }
                Err(code) => out.push(err(code)),
            }
        }
        Some(("UpdateFolderResponse".into(), out))
    }
}
