// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A folder's permissions as Exchange answers them (`GetFolder` with `folder:PermissionSet`, a
//! calendar's `CalendarPermissions`), read as hostile XML: entries, names, addresses, SIDs,
//! outside identities and the entries the server can't name within their caps, on one line where
//! they're shown; a refusal an `Err`; who may read its mail, as the rule watch says it. The set
//! read is written back as an update carries it, and that XML, answered as a server echoing it
//! would, reads back with the same people and levels.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_net::ews;
use quatrelle_net::ews_sharing::{permission_set_xml, permissions_listed};
use quatrelle_model::job::{
    Level, MAX_PERMISSIONS, MAX_UNKNOWN_ENTRIES, PERMISSION_ADDRESS_BYTES, PERMISSION_EXTERNAL_BYTES, PERMISSION_NAME_CHARS, PERMISSION_SID_BYTES, Who,
};

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let Ok(set) = permissions_listed(&ews::parse(&text)) else { return };
    assert!(set.entries.len() <= MAX_PERMISSIONS && set.unknown.len() <= MAX_UNKNOWN_ENTRIES);
    for p in &set.entries {
        match &p.who {
            Who::User { address, name, sid } => {
                assert!(address.len() <= PERMISSION_ADDRESS_BYTES && sid.len() <= PERMISSION_SID_BYTES);
                assert!(name.chars().count() <= PERMISSION_NAME_CHARS && !name.chars().any(char::is_control));
                assert!(!address.chars().any(char::is_control) && !sid.chars().any(char::is_control));
            }
            Who::External { identity } => assert!(identity.len() <= PERMISSION_EXTERNAL_BYTES && !identity.chars().any(char::is_control)),
            Who::Default | Who::Anonymous => {}
            Who::Principal { .. } => panic!("a calendar server's alone: {p:?}"),
        }
        // Only a calendar is read by its availability.
        assert!(set.calendar || !p.rights.read.calendar_only(), "{p:?}");
        assert!(p.said.is_none_or(|l| l != Level::Custom && l != p.level(set.calendar)));
    }
    assert!(set.unknown.iter().all(|u| !u.chars().any(char::is_control)));
    // Who may read the folder's mail, as the rule watch says it: at most its cap, each named.
    let readers = ews::readers_of(&set);
    assert!(readers.len() <= ews::MAX_PERMS && readers.iter().all(|r| !r.user.is_empty()));
    // Written back whole, when it can be; what a server echoing it gives reads the same.
    if set.unwritable().is_some() {
        return;
    }
    let Ok(xml) = permission_set_xml(&set.entries, set.calendar) else { return };
    let kind = if set.calendar { "CalendarFolder" } else { "Folder" };
    let back = ews::parse(&format!(
        "<s:Envelope><s:Body><m:GetFolderResponse><m:ResponseMessages><m:GetFolderResponseMessage ResponseClass=\"Success\">\
         <m:Folders><t:{kind}>{xml}</t:{kind}></m:Folders></m:GetFolderResponseMessage></m:ResponseMessages></m:GetFolderResponse></s:Body></s:Envelope>"
    ));
    let again = permissions_listed(&back).expect("the set written reads back");
    assert_eq!(again.entries.len(), set.entries.len());
    for (a, b) in set.entries.iter().zip(&again.entries) {
        assert_eq!(a.who.key(), b.who.key(), "{a:?} / {b:?}");
        match a.level(set.calendar) {
            Level::Custom => assert!(b.rights == a.rights || a.unreadable, "{a:?} / {b:?}"),
            level if a.unreadable => assert_eq!(b.rights, a.rights, "{level:?}"),
            level => assert_eq!(b.said.unwrap_or(b.level(set.calendar)), level),
        }
    }
});
