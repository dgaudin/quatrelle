// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A hostile list of people to write to, from a file: everyone in it is written to or said to be
//! left out, each at one address, and what it says of them goes in a text as it is, once, within
//! its bounds, never as a character the text gives a meaning to.
#![no_main]

use std::borrow::Cow;
use std::collections::BTreeMap;

use libfuzzer_sys::fuzz_target;
use quatrelle_model::merge::{List, PEOPLE_MAX, VALUE_MAX, fill, find, names, one_line, value, written};
use quatrelle_model::vcard::{csv, plain_address};

fuzz_target!(|data: &[u8]| {
    let Ok(rows) = csv::rows("list.csv", data) else { return };
    assert!(rows.rows.len() <= PEOPLE_MAX && rows.columns.len() <= csv::MAX_LIST_COLUMNS);
    let list = List::of_rows(&rows, &names(), |_| None);
    assert_eq!(list.people.len() + list.left_out.len(), rows.rows.len() + rows.unread.len(), "nobody is forgotten");
    assert!(list.people.iter().all(|p| plain_address(&p.who.email) && !p.who.to_string().contains(['\r', '\n'])));
    // A field a name, and each found where it's written.
    let text: String = list.fields.iter().map(|f| format!("|{}", written(&f.name))).collect();
    let found = find(&text, &list.fields);
    assert_eq!(found.spots.iter().map(|s| s.field).collect::<Vec<_>>(), (0..list.fields.len()).collect::<Vec<_>>(), "{text}");
    let none = BTreeMap::new();
    for n in 0..list.people.len().min(8) {
        let said: Vec<&str> = (0..list.fields.len()).map(|f| list.say(n, f, &none)).collect();
        for v in &said {
            assert!(v.chars().count() <= VALUE_MAX && value(v) == (v.to_string(), false), "{v:?}");
            assert!(!v.contains(['\r', '\0', '\u{fffc}', '\u{e001}', '\u{e005}', '\u{202e}']), "{v:?}");
            assert!(!one_line(v).contains('\n'));
        }
        let filled = fill(&text, &found.spots, |s| Cow::Borrowed(said[s.field]));
        assert_eq!(filled, said.iter().map(|v| format!("|{v}")).collect::<String>());
    }
    let kept = serde_json::to_string(&rows).ok().and_then(|j| serde_json::from_str(&j).ok());
    assert_eq!(kept.as_ref(), Some(&rows));
});
