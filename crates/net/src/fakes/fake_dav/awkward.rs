// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Syncs with a server that fails, refuses or changed something meanwhile: what's right still
//! syncs, and nothing is asked, or said, over and over.

use quatrelle_model::ical::{self, CalEvent};
use quatrelle_model::pim::Pim;
use quatrelle_model::zone::Zone;

use super::*;
use crate::dav::{Dav, sync};

/// A session for the fake server's account, trusting the server.
fn session(server: &Server, password: &str) -> Dav {
    let acc = quatrelle_model::AccountConfig { email: USER.into(), ..Default::default() };
    Dav::new(USER, password, quatrelle_model::addr::trust::Trust::of(&acc, &[&server.base]))
}

/// The account's homes on the server, found before: nothing is looked for out on the network.
fn pim(server: &Server) -> Pim {
    let home = |k: &str| Some(format!("{}/dav/{k}/", server.base));
    let mut pim = Pim { caldav_home: home("cal"), carddav_home: home("card"), dav_checked: Some(100), ..Default::default() };
    pim.ensure_defaults();
    pim
}

fn event(uid: &str) -> String {
    let start = 1_800_000_000;
    ical::write(&[CalEvent { uid: uid.into(), summary: uid.into(), start, end: start + 3600, ..Default::default() }], None, 0)
}

/// A server answered 500 to the whole listing of the calendars when one of them, subscribed to
/// and gone, couldn't say its tag, and the account had no calendars at all (and here, as the
/// listing's error stopped the sync, no contacts either). Listed without the tags, all of them
/// are read, the broken one by its items' etags.
#[test]
fn a_calendar_whose_tag_fails_hides_no_other() {
    let server = serve();
    {
        let mut d = server.data.lock().unwrap();
        d.home = true;
        d.put(&format!("{CAL}a.ics"), &event("Review"));
        d.put(&format!("{HOME}b.ics"), &event("Dentist"));
        d.broken_tag = Some(HOME.into());
    }
    let dav = session(&server, PASSWORD);
    let mut pim = pim(&server);
    let out = sync(&dav, USER, "imap.example", &pim, 100, Zone::UTC).unwrap();
    let calendars = out.calendars.clone().unwrap();
    assert_eq!(calendars.iter().map(|c| (c.name.as_str(), c.ctag.is_empty())).collect::<Vec<_>>(), [("Work", false), ("Home", true)]);
    let mut read: Vec<&str> = out.events.iter().map(|e| e.event.summary.as_str()).collect();
    read.sort_unstable();
    assert_eq!((read, out.errors.len()), (vec!["Dentist", "Review"], 0), "{:?}", out.errors);
    assert_eq!(out.books.as_ref().map(Vec::len), Some(1), "the contacts are read too");

    // Synced again: the one with a tag is left alone, and the other's items aren't read again.
    (pim.calendars, pim.events) = (calendars, out.events);
    let out = sync(&dav, USER, "imap.example", &pim, 200, Zone::UTC).unwrap();
    assert_eq!((out.unchanged_calendars, out.events.len(), out.kept.len()), (vec![format!("{}{CAL}", server.base)], 0, 1));

    // The home itself gone (every listing refused): said, as before.
    pim.caldav_home = Some(format!("{}/dav/nowhere/", server.base));
    let e = sync(&dav, USER, "imap.example", &pim, 300, Zone::UTC).unwrap_err().to_string();
    assert!(e.contains("404"), "{e}");
}
