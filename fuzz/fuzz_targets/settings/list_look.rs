// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! How the message list looks, as the preferences' file keeps it (a hostile, damaged or newer
//! file): its columns, their order, widths and sort, those folders keep of their own, and the
//! rules that change how a row looks. Read within their caps, written and read back the same, no
//! rule kept that the list can't answer; then each tried on a message made of the bytes after
//! the first zero.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_engine::{FOLDER_LISTS_MAX, FORMATTING_MAX, Prefs, Session, list_answers};
use quatrelle_model::dates::Clock;
use quatrelle_model::{Flags, MessageKey};
use serde_json::Value;

const NOW: i64 = 1_792_000_000;

fuzz_target!(|data: &[u8]| {
    let head = data.iter().position(|b| *b == 0).unwrap_or(data.len());
    let (file, message) = data.split_at(head);
    let Ok(saved) = serde_json::from_slice::<Value>(file) else { return };
    let Some((prefs, _)) = Prefs::from_saved(&saved) else { return };
    assert!(prefs.folder_lists.len() <= FOLDER_LISTS_MAX && prefs.formatting.len() <= FORMATTING_MAX);
    for r in &prefs.formatting {
        assert!(r.conditions.iter().all(list_answers), "{r:?}");
    }
    let (again, _) = Prefs::from_saved(&prefs.to_saved()).expect("what is written reads");
    assert_eq!(again.formatting, prefs.formatting);
    assert_eq!(again.folder_lists, prefs.folder_lists);
    for look in prefs.folder_lists.values() {
        let columns = look.columns();
        assert!(columns.iter().enumerate().all(|(i, c)| !columns[..i].contains(c)), "a column twice: {columns:?}");
    }
    let key = MessageKey { account: "me".into(), folder: "INBOX".into(), validity: 1, uid: 1 };
    let flags = Flags { flagged: data.len() % 2 == 1, ..Default::default() };
    let m = quatrelle_mime::summary_from_full(message, key, flags, 1, NOW);
    let mut s = Session::open(None, Clock::new(NOW, 0));
    s.prefs = prefs;
    let style = s.row_style(&m, data.len() % 3 == 0);
    assert!(style.names.len() <= s.prefs.formatting.len());
    assert!(s.formats_rows() || style.names.is_empty());
});
