// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of a folder's permissions as EWS gives and takes them: hostile answers read within
//! their caps, and the XML a set goes back as.

use super::*;
use crate::ews::parse;

/// A `GetFolder` answer for one folder (`kind`) whose set holds `entries` (and `extra` after).
fn answer(kind: &str, list: &str, entries: &str, extra: &str) -> El {
    parse(&format!(
        "<s:Envelope><s:Body><m:GetFolderResponse><m:ResponseMessages><m:GetFolderResponseMessage ResponseClass=\"Success\">\
         <m:ResponseCode>NoError</m:ResponseCode><m:Folders><t:{kind}><t:FolderId Id=\"F1\"/><t:PermissionSet><t:{list}>{entries}</t:{list}>{extra}\
         </t:PermissionSet></t:{kind}></m:Folders></m:GetFolderResponseMessage></m:ResponseMessages></m:GetFolderResponse></s:Body></s:Envelope>"
    ))
}

fn entry(each: &str, user: &str, rights: &str, level_field: &str, level: &str) -> String {
    format!("<t:{each}><t:UserId>{user}</t:UserId>{rights}<t:{level_field}>{level}</t:{level_field}></t:{each}>")
}

const REVIEWER: &str = "<t:CanCreateItems>false</t:CanCreateItems><t:CanCreateSubFolders>false</t:CanCreateSubFolders><t:IsFolderOwner>false</t:IsFolderOwner>\
     <t:IsFolderVisible>true</t:IsFolderVisible><t:IsFolderContact>false</t:IsFolderContact><t:EditItems>None</t:EditItems><t:DeleteItems>None</t:DeleteItems>\
     <t:ReadItems>FullDetails</t:ReadItems>";

#[test]
fn a_folders_permissions_are_read_as_the_server_gives_them() {
    let entries = [
        entry("Permission", "<t:DistinguishedUser>Default</t:DistinguishedUser>", "", "PermissionLevel", "None"),
        entry("Permission", "<t:DistinguishedUser>Anonymous</t:DistinguishedUser>", "", "PermissionLevel", "None"),
        entry(
            "Permission",
            "<t:SID>S-1-5-21-1</t:SID><t:PrimarySmtpAddress>anne@studio.example</t:PrimarySmtpAddress><t:DisplayName>Anne\nDupont</t:DisplayName>",
            REVIEWER,
            "PermissionLevel",
            "Reviewer",
        ),
    ]
    .concat();
    let set = permissions_listed(&answer("Folder", "Permissions", &entries, "")).unwrap();
    assert!(!set.calendar && !set.cut && set.unknown.is_empty());
    assert_eq!(set.entries.len(), 3);
    assert_eq!(set.entries[0].who, Who::Default);
    assert_eq!(set.entries[1].who, Who::Anonymous);
    let anne = &set.entries[2];
    assert_eq!(anne.who, Who::User { address: "anne@studio.example".into(), name: "Anne Dupont".into(), sid: "S-1-5-21-1".into() });
    assert_eq!(anne.level(false), Level::Reviewer);
    assert!(anne.said.is_none() && !anne.unreadable);
    assert_eq!(set.unwritable(), None);
}

#[test]
fn a_calendars_permissions_have_its_levels_of_availability() {
    let busy = "<t:ReadItems>TimeOnly</t:ReadItems>";
    let entries = [
        entry("CalendarPermission", "<t:DistinguishedUser>Default</t:DistinguishedUser>", busy, "CalendarPermissionLevel", "FreeBusyTimeOnly"),
        entry(
            "CalendarPermission",
            "<t:PrimarySmtpAddress>bo@studio.example</t:PrimarySmtpAddress>",
            "<t:ReadItems>TimeAndSubjectAndLocation</t:ReadItems>",
            "CalendarPermissionLevel",
            "FreeBusyTimeAndSubjectAndLocation",
        ),
    ]
    .concat();
    let set = permissions_listed(&answer("CalendarFolder", "CalendarPermissions", &entries, "")).unwrap();
    assert!(set.calendar);
    assert_eq!(set.entries[0].level(true), Level::FreeBusyTimeOnly);
    assert_eq!(set.entries[1].level(true), Level::FreeBusyTimeAndSubjectAndLocation);
    // A calendar's availability in another folder's set isn't read as it: the least, and unreadable.
    let set = permissions_listed(&answer(
        "Folder",
        "Permissions",
        &entry("Permission", "<t:DistinguishedUser>Default</t:DistinguishedUser>", busy, "PermissionLevel", "None"),
        "",
    ))
    .unwrap();
    assert_eq!(set.entries[0].rights.read, ReadAccess::None);
    assert!(set.entries[0].unreadable);
}

#[test]
fn a_hostile_answer_is_read_within_its_caps() {
    // More entries than kept: cut, and the set can't go back.
    let one = entry("Permission", "<t:PrimarySmtpAddress>x@studio.example</t:PrimarySmtpAddress>", REVIEWER, "PermissionLevel", "Reviewer");
    let set = permissions_listed(&answer("Folder", "Permissions", &one.repeat(MAX_PERMISSIONS + 40), "")).unwrap();
    assert!(set.cut && set.entries.len() == MAX_PERMISSIONS);
    assert!(set.unwritable().is_some());
    // A name too long is cut and on one line; an address too long or with a control character is
    // left out, which leaves an entry with nothing to send back.
    let huge = format!(
        "<t:PrimarySmtpAddress>{}@studio.example</t:PrimarySmtpAddress><t:DisplayName>{}</t:DisplayName>",
        "a".repeat(400),
        "N\r\n".repeat(400)
    );
    let set = permissions_listed(&answer("Folder", "Permissions", &entry("Permission", &huge, REVIEWER, "PermissionLevel", "Reviewer"), "")).unwrap();
    let Who::User { address, name, sid } = &set.entries[0].who else { panic!("{:?}", set.entries[0].who) };
    assert!(address.is_empty() && sid.is_empty() && name.chars().count() <= PERMISSION_NAME_CHARS && !name.contains('\n'));
    assert!(set.unwritable().is_some_and(|w| w.contains("no address")));
    // A label that isn't what the rights are: the rights win, the label is kept to say.
    let set = permissions_listed(&answer(
        "Folder",
        "Permissions",
        &entry(
            "Permission",
            "<t:PrimarySmtpAddress>y@studio.example</t:PrimarySmtpAddress>",
            REVIEWER.replace("<t:CanCreateItems>false", "<t:CanCreateItems>true").as_str(),
            "PermissionLevel",
            "Reviewer",
        ),
        "",
    ))
    .unwrap();
    assert_eq!(set.entries[0].level(false), Level::Custom);
    assert_eq!(set.entries[0].said, Some(Level::Reviewer));
    // A value of a right nobody knows: the least, and unreadable.
    let odd = REVIEWER.replace("<t:EditItems>None", "<t:EditItems>Sometimes").replace(">true<", ">maybe<");
    let set = permissions_listed(&answer("Folder", "Permissions", &entry("Permission", "<t:SID>S-1</t:SID>", &odd, "PermissionLevel", "Weird"), ""))
        .unwrap();
    let p = &set.entries[0];
    assert!(p.unreadable && p.rights.edit == ItemAccess::None && !p.rights.folder_visible && p.said.is_none());
    // The same person twice.
    let set = permissions_listed(&answer("Folder", "Permissions", &one.repeat(2), "")).unwrap();
    assert!(set.unwritable().is_some_and(|w| w.contains("twice")));
    // Entries the server can't name, within their cap.
    let unknown =
        format!("<t:UnknownEntries>{}</t:UnknownEntries>", "<t:UnknownEntry>NT User:S-1-5-21-77</t:UnknownEntry>".repeat(MAX_UNKNOWN_ENTRIES + 9));
    let set = permissions_listed(&answer("Folder", "Permissions", &one, &unknown)).unwrap();
    assert_eq!(set.unknown.len(), MAX_UNKNOWN_ENTRIES);
    // Someone outside, by their identity alone.
    let set = permissions_listed(&answer(
        "Folder",
        "Permissions",
        &entry("Permission", "<t:ExternalUserIdentity>ext:partner</t:ExternalUserIdentity>", REVIEWER, "PermissionLevel", "Reviewer"),
        "",
    ))
    .unwrap();
    assert_eq!(set.entries[0].who, Who::External { identity: "ext:partner".into() });
}

#[test]
fn a_refusal_or_an_answer_without_a_set_is_said() {
    let refused = parse(
        "<s:Envelope><s:Body><m:GetFolderResponse><m:ResponseMessages><m:GetFolderResponseMessage ResponseClass=\"Error\">\
         <m:MessageText>no</m:MessageText><m:ResponseCode>ErrorAccessDenied</m:ResponseCode></m:GetFolderResponseMessage>\
         </m:ResponseMessages></m:GetFolderResponse></s:Body></s:Envelope>",
    );
    assert_eq!(permissions_listed(&refused).unwrap_err(), "the server refused: ErrorAccessDenied");
    // A code the server makes up can hide a token: masked before it is said.
    let token = "eyJhbGciOiJub25lIn0.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U";
    let refused = parse(&format!(
        "<s:Envelope><s:Body><m:GetFolderResponse><m:ResponseMessages><m:GetFolderResponseMessage ResponseClass=\"Error\">\
         <m:MessageText>no</m:MessageText><m:ResponseCode>{token}</m:ResponseCode></m:GetFolderResponseMessage>\
         </m:ResponseMessages></m:GetFolderResponse></s:Body></s:Envelope>"
    ));
    let said = permissions_listed(&refused).unwrap_err();
    assert!(!said.contains(token), "the token is masked: {said}");
    assert!(said.contains("<redacted>"), "the token is masked: {said}");
    let bare = parse(
        "<s:Envelope><s:Body><m:GetFolderResponse><m:ResponseMessages><m:GetFolderResponseMessage ResponseClass=\"Success\">\
         <m:Folders><t:Folder><t:FolderId Id=\"F1\"/></t:Folder></m:Folders></m:GetFolderResponseMessage></m:ResponseMessages>\
         </m:GetFolderResponse></s:Body></s:Envelope>",
    );
    assert!(permissions_listed(&bare).is_err());
    assert!(permissions_listed(&parse("<nothing/>")).is_err());
}

#[test]
fn a_set_goes_back_as_levels_or_rights() {
    let p = |who: Who, level: Level| Permission { who, rights: level.rights().unwrap_or_default(), said: None, unreadable: false };
    let anne = Who::User { address: "anne@studio.example".into(), name: "Anne".into(), sid: "S-1".into() };
    // A named level alone; the address rather than the SID.
    let x = permission_xml(&p(anne.clone(), Level::Editor), false).unwrap();
    assert_eq!(
        x,
        "<t:Permission><t:UserId><t:PrimarySmtpAddress>anne@studio.example</t:PrimarySmtpAddress></t:UserId><t:PermissionLevel>Editor</t:PermissionLevel></t:Permission>"
    );
    // A calendar's, in its own elements.
    let x = permission_xml(&p(Who::Default, Level::FreeBusyTimeOnly), true).unwrap();
    assert!(x.starts_with("<t:CalendarPermission><t:UserId><t:DistinguishedUser>Default</t:DistinguishedUser>"));
    assert!(x.contains("<t:CalendarPermissionLevel>FreeBusyTimeOnly</t:CalendarPermissionLevel>"));
    // Any other set of rights, right by right, in the schema's order, as Custom.
    let custom = Permission { rights: Rights { create_items: true, ..Level::Reviewer.rights().unwrap() }, ..p(anne.clone(), Level::None) };
    let x = permission_xml(&custom, false).unwrap();
    let order = [
        "CanCreateItems>true",
        "CanCreateSubFolders",
        "IsFolderOwner",
        "IsFolderVisible>true",
        "IsFolderContact",
        "EditItems>None",
        "DeleteItems",
        "ReadItems>FullDetails",
        "PermissionLevel>Custom",
    ];
    let at: Vec<usize> = order.iter().map(|o| x.find(o).unwrap_or_else(|| panic!("{o} in {x}"))).collect();
    assert!(at.windows(2).all(|w| w[0] < w[1]), "{x}");
    // An entry read unreadable goes back as its rights, never as a level it may not be.
    let odd = Permission { unreadable: true, ..p(anne.clone(), Level::Reviewer) };
    assert!(permission_xml(&odd, false).unwrap().contains("PermissionLevel>Custom"));
    // By SID when there's no address; an address escaped.
    let sid = Who::User { address: String::new(), name: String::new(), sid: "S-1-5".into() };
    assert!(permission_xml(&p(sid, Level::Author), false).unwrap().contains("<t:SID>S-1-5</t:SID>"));
    let odd = Who::User { address: "a<b>@x.example".into(), name: String::new(), sid: String::new() };
    assert!(permission_xml(&p(odd, Level::Author), false).unwrap().contains("a&lt;b&gt;@x.example"));
    // Nothing to name them by: not written, and the set refused whole.
    let nobody = Who::User { address: String::new(), name: "Someone".into(), sid: String::new() };
    assert!(permission_xml(&p(nobody.clone(), Level::Author), false).is_none());
    assert!(permission_set_xml(&[p(Who::Default, Level::None), p(nobody, Level::Author)], false).is_err());
    let all = permission_set_xml(&[p(Who::Default, Level::None), p(anne, Level::Author)], true).unwrap();
    assert!(
        all.starts_with("<t:PermissionSet><t:CalendarPermissions><t:CalendarPermission>")
            && all.ends_with("</t:CalendarPermissions></t:PermissionSet>")
    );
}

#[test]
fn a_set_read_goes_back_and_reads_the_same() {
    let entries = [
        entry(
            "CalendarPermission",
            "<t:DistinguishedUser>Default</t:DistinguishedUser>",
            "<t:ReadItems>TimeOnly</t:ReadItems>",
            "CalendarPermissionLevel",
            "FreeBusyTimeOnly",
        ),
        entry(
            "CalendarPermission",
            "<t:PrimarySmtpAddress>anne@studio.example</t:PrimarySmtpAddress>",
            REVIEWER,
            "CalendarPermissionLevel",
            "Reviewer",
        ),
        entry(
            "CalendarPermission",
            "<t:SID>S-1-5-9</t:SID>",
            &REVIEWER.replace("<t:EditItems>None", "<t:EditItems>Owned"),
            "CalendarPermissionLevel",
            "Custom",
        ),
    ]
    .concat();
    let read = permissions_listed(&answer("CalendarFolder", "CalendarPermissions", &entries, "")).unwrap();
    // What goes back is the set's own XML: as a server echoing it would answer, it reads the same.
    let xml = permission_set_xml(&read.entries, true).unwrap();
    let back = parse(&format!(
        "<s:Envelope><s:Body><m:GetFolderResponse><m:ResponseMessages><m:GetFolderResponseMessage ResponseClass=\"Success\">\
         <m:Folders><t:CalendarFolder>{xml}</t:CalendarFolder></m:Folders></m:GetFolderResponseMessage></m:ResponseMessages>\
         </m:GetFolderResponse></s:Body></s:Envelope>"
    ));
    let again = permissions_listed(&back).unwrap();
    // A named level comes back as its name alone (the server gives its rights); any other set,
    // right by right.
    assert_eq!(again.entries.len(), read.entries.len());
    for (a, b) in read.entries.iter().zip(&again.entries) {
        assert_eq!(a.who.key(), b.who.key());
        match a.level(true) {
            Level::Custom => assert_eq!(b.rights, a.rights),
            level => assert_eq!(b.said.unwrap_or(b.level(true)), level),
        }
    }
}

#[test]
fn only_the_accounts_own_folders_are_named() {
    let mail = |p: &str| (p == "Inbox").then(|| "AAMk=".to_string());
    let t = target(&PermissionFolder::Mail { path: "Inbox".into() }, mail).unwrap();
    assert_eq!((t.element.as_str(), t.kind, t.calendar), ("<t:FolderId Id=\"AAMk=\"/>", "Folder", false));
    assert!(target(&PermissionFolder::Mail { path: "Elsewhere".into() }, mail).is_err());
    let t = target(&PermissionFolder::Calendar { id: "ews:calendar".into() }, mail).unwrap();
    assert_eq!((t.element.as_str(), t.kind, t.calendar), ("<t:DistinguishedFolderId Id=\"calendar\"/>", "CalendarFolder", true));
    assert_eq!(target(&PermissionFolder::Calendar { id: "ews:folder:C\"2".into() }, mail).unwrap().element, "<t:FolderId Id=\"C&quot;2\"/>");
    assert_eq!(target(&PermissionFolder::Contacts { id: "ews:contacts".into() }, mail).unwrap().kind, "ContactsFolder");
    assert_eq!(target(&PermissionFolder::Contacts { id: "ews:book:B1".into() }, mail).unwrap().element, "<t:FolderId Id=\"B1\"/>");
    assert_eq!(target(&PermissionFolder::Tasks { id: String::new() }, mail).unwrap().element, "<t:DistinguishedFolderId Id=\"tasks\"/>");
    assert_eq!(target(&PermissionFolder::Tasks { id: "ews:tasks:T1".into() }, mail).unwrap().kind, "TasksFolder");
    // A colleague's calendar, a public folder, a list kept here, an id that's no id: refused.
    for f in [
        PermissionFolder::Calendar { id: "shared:anne@studio.example".into() },
        PermissionFolder::Calendar { id: "public:P1".into() },
        PermissionFolder::Calendar { id: "ews:folder:".into() },
        PermissionFolder::Contacts { id: "public:B".into() },
        PermissionFolder::Tasks { id: "local:3".into() },
        PermissionFolder::Tasks { id: format!("ews:tasks:{}", "x".repeat(600)) },
        PermissionFolder::Tasks { id: "ews:tasks:a\nb".into() },
    ] {
        assert!(target(&f, mail).is_err(), "{f:?}");
    }
}
