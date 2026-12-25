// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message whose id this computer lost, looked for by its Message-ID on Exchange and on grommunio: another one
//! with it (a mailing list's copy, come later) is neither shown nor changed in its place.

use super::*;
use crate::ews::{fetch_body, find_lost};
use crate::jmap::State;

#[test]
fn another_message_with_the_message_id_of_one_lost_is_neither_shown_nor_changed() {
    for (dialect, grommunio) in [("Exchange", Grommunio::default()), ("grommunio", Grommunio::all())] {
        let mut d = Data { grommunio, ..Default::default() };
        let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
        let own = d.deliver(&inbox, &super::mail("Plans", "m1"), false, "2026-12-14T09:00:00Z");
        let server = serve(d);
        let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "riley@contoso.example").unwrap();
        let store = crate::fake::tests_store(&format!("ews-lost-ids-{}", dialect.len()));
        let mut st = State::on_its_own();
        crate::ews::list_folders(&c, &mut st, "a1").unwrap();
        crate::ews::sync_folder(&c, &mut st, &store, "a1", "INBOX", &crate::sync::SyncOptions { prefetch: 0, ..Default::default() }).unwrap();
        let key = store.load_folder("a1", "INBOX").unwrap().messages[0].key.clone();
        let lost = || {
            let mut lost = State::on_its_own();
            lost.mailboxes = st.mailboxes.clone();
            lost
        };
        // The id it's given again.
        let found = |mut st: State| {
            find_lost(&c, &mut st, &store, std::slice::from_ref(&key)).unwrap();
            st.id(key.uid)
        };
        let back = server.data.lock().unwrap().deliver(&inbox, &super::mail("Plans", "m1"), false, "2026-12-14T09:02:00Z");
        assert_eq!(found(lost()).as_deref(), Some(own.as_str()), "{dialect}: the one that came then");

        // Numbered already as another row here, it's read, and keeps its number.
        let mut other = lost();
        let n = key.uid + 5;
        other.set_number(&own, n);
        assert!(crate::ews::read_online(&c, &mut other, &store, &key).is_ok(), "{dialect}");
        assert_eq!((other.known(&own), other.id(key.uid)), (Some(n), None), "{dialect}");

        // It left the folder: the other isn't it.
        server.data.lock().unwrap().items.retain(|i| i.id != own);
        assert_eq!(found(lost()), None, "{dialect}");
        assert!(fetch_body(&c, &mut lost(), &store, &key).is_err() && !store.has_body(&key), "{dialect}: said to be gone");
        assert_eq!(crate::ews::find_by_message_id(&c, &st.mailboxes, &store, &key).unwrap(), None, "{dialect}: on a copy of the connection too");
        assert!(server.data.lock().unwrap().items.iter().any(|i| i.id == back));
        let _ = std::fs::remove_dir_all(store.root());
    }
}
