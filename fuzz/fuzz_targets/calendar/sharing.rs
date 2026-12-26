// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Whom a calendar is shared with, as a server that isn't Exchange answers: a CalDAV server's
//! `invite` in either dialect, the people its search finds, Microsoft 365's
//! `calendarPermissions`. Everyone kept is named within the caps, without control or bidi
//! characters, and nobody twice among those found; whoever a CalDAV server listed can be named
//! back to it, in XML that reads the same. And the calendars shared with the account's owner, as a
//! server holds them until they answer: each on one line within its caps, its answer giving back
//! the same invitation.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::job::{MAX_PERMISSIONS, MAX_SHARE_INVITATIONS, MAX_SHAREES, MAX_UNKNOWN_ENTRIES, PERMISSION_EXTERNAL_BYTES, PERMISSION_NAME_CHARS, PermissionSet, Who};
use quatrelle_net::dav::{Dialect, invitation_in, multistatus, notifications_in, reply_xml, share_xml, sharees_in, sharing_in};

fn named_safely(who: &Who) {
    let plain = |t: &str| !t.chars().any(|c| c.is_control() || quatrelle_model::pim::teams::is_invisible(c));
    assert!(plain(&who.key()) && plain(who.shown()), "{who:?}");
    assert!(who.shown().chars().count() <= PERMISSION_NAME_CHARS.max(PERMISSION_EXTERNAL_BYTES));
}

fn bounded(set: &PermissionSet) {
    assert!(set.entries.len() <= MAX_PERMISSIONS && set.unknown.len() <= MAX_PERMISSIONS.max(MAX_UNKNOWN_ENTRIES) + 1);
    set.entries.iter().for_each(|p| named_safely(&p.who));
}

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    for dialect in [Dialect::Nextcloud, Dialect::CalendarServer] {
        let Ok(Some(said)) = sharing_in(&text, dialect, true) else { continue };
        bounded(&said.set);
        // Given back as they are, but for those whose level it doesn't say.
        let given: Vec<_> = said.set.entries.iter().filter(|p| !p.unreadable).cloned().collect();
        let xml = share_xml(dialect, &said.name, &given, &[]).expect("whoever is listed can be named");
        let doc = quatrelle_net::ews::parse(&xml);
        let named: Vec<&str> = doc.child("share").map(|s| s.children("set").filter_map(|x| x.text_of("href")).collect()).unwrap_or_default();
        assert_eq!(named.len(), given.len());
        for (p, href) in given.iter().zip(named) {
            match &p.who {
                Who::Principal { href: own, .. } => assert_eq!(own, href),
                other => assert_eq!(other.address(), href.strip_prefix("mailto:")),
            }
        }
    }
    let found = sharees_in(&multistatus(&text), "/principals/users/me/");
    assert!(found.people.len() <= MAX_SHAREES);
    found.people.iter().for_each(named_safely);
    let keys: std::collections::HashSet<String> = found.people.iter().map(Who::key).collect();
    assert_eq!(keys.len(), found.people.len());
    if let Ok((hrefs, _)) = notifications_in(&text) {
        assert!(hrefs.len() <= MAX_SHARE_INVITATIONS);
    }
    if let Some((i, _)) = invitation_in(&text) {
        for t in [&i.uid, &i.host, &i.to, &i.from, &i.address, &i.calendar] {
            assert!(t.len() <= 1024.max(PERMISSION_NAME_CHARS * 4) && !t.chars().any(|c| c.is_control() || quatrelle_model::pim::teams::is_invisible(c)), "{i:?}");
        }
        assert!(!i.uid.is_empty() && !i.host.is_empty() && !i.address.is_empty());
        for accept in [true, false] {
            let doc = quatrelle_net::ews::parse(&reply_xml(&i, accept.then_some(i.calendar.as_str())));
            let said = doc.child("invite-reply").expect("an answer");
            assert_eq!(said.text_of("in-reply-to"), Some(i.uid.as_str()));
            assert_eq!(said.child("hosturl").and_then(|h| h.text_of("href")), Some(i.host.as_str()));
            assert_eq!(said.child("invite-accepted").is_some(), accept);
        }
    }
    if let Ok(serde_json::Value::Array(list)) = serde_json::from_slice(data) {
        let shared = quatrelle_net::graph_pim::sharing::shared_in(&list);
        bounded(&shared.set);
    }
});
