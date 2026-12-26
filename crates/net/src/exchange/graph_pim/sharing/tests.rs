// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A Microsoft 365 calendar's sharing: listed with what each may be given, and what a hostile
//! listing comes to. (Written through the worker: `worker/changes/permissions/by_person/tests.rs`.)

use super::*;
use crate::fakes::fake_graph::sharing::entry;

#[test]
fn a_calendars_permissions_are_read_as_graph_gives_them() {
    let s = shared_in(&[
        entry("", "My Organization", "freeBusyRead"),
        entry("ana@contoso.example", "Ana", "read"),
        entry("bo@contoso.example", "Bo", "delegateWithPrivateEventAccess"),
        entry("cy@contoso.example", "Cy", "custom"),
    ]);
    let levels: Vec<(&str, Level, bool)> = s.set.entries.iter().map(|e| (e.who.shown(), e.level(true), e.unreadable)).collect();
    assert_eq!(
        levels,
        [
            ("Default", Level::FreeBusyTimeOnly, false),
            ("Ana", Level::Reviewer, false),
            ("Bo", Level::DelegateWithPrivate, false),
            ("Cy", Level::Custom, true)
        ]
    );
    // Everyone can be given nothing, and isn't taken off; a delegate isn't made from here.
    assert!(s.set.levels_for(&Who::Default).contains(&Level::None) && !s.set.removable(&Who::Default));
    let ana = &s.set.entries[1].who;
    assert!(s.set.removable(ana) && s.set.levels_for(ana) == GIVEN.as_slice());
}

#[test]
fn a_hostile_listing_names_nobody_wrongly() {
    let mut fixed = entry("dee@contoso.example", "Dee\u{202e}\n", "read");
    fixed["isRemovable"] = json!(false);
    let mut nameless = entry("eve@contoso.example", "Eve", "write");
    nameless["id"] = json!("");
    let s = shared_in(&[entry("a\u{202e}b@x.example", "Bad", "read"), json!(null), json!({"role": 7}), fixed, nameless]);
    assert_eq!(s.set.unknown, ["Bad", "?", "?"]);
    assert_eq!(s.set.entries[0].who.shown(), "Dee");
    assert!(!s.set.removable(&s.set.entries[0].who), "Graph says so");
    assert!(!s.set.removable(&s.set.entries[1].who) && s.set.levels_for(&s.set.entries[1].who).is_empty(), "no id: left as it is");
    let many: Vec<Value> = (0..MAX_PERMISSIONS + 3).map(|i| entry(&format!("u{i}@x.example"), "U", "read")).collect();
    assert!(shared_in(&many).set.cut);
}
