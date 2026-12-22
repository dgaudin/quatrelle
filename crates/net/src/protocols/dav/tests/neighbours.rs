// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! GHSA-fqq8-f723-24r4: at a shared host, the account's mail server (`ssl0.hoster.example`) has
//! neighbours on its site that anyone may rent (`vps123456.hoster.example`). What discovery finds
//! there (a principal, a home, a start an SRV record names, a calendar a home lists, the rooms'
//! principal, a home kept from before) gets nothing: neither the password nor any request. A
//! server of the account's named for its service beside it (`caldav.hoster.example`) still does.
//! Both names reach the one fake server (`stream::TEST_LOOPBACK`), which notes each request's
//! host and whether it carried the password.

use quatrelle_model::{Security, ServerConfig};

use super::*;

/// The account's mail server, its neighbour, and a server of its own named for its service.
const SERVER: &str = "ssl0.hoster.example";
const NEIGHBOUR: &str = "vps123456.hoster.example";
const SERVICE: &str = "caldav.hoster.example";
/// The website of the address's domain, which someone else than the mail's host may keep.
const WEBSITE: &str = "studio.example";

/// The fake server, and an account at `domain` whose mail server is [`SERVER`].
fn hosted(domain: &str) -> (fake_dav::Server, AccountConfig) {
    crate::stream::test_loopback(&[SERVER, NEIGHBOUR, SERVICE, WEBSITE]);
    let mail = ServerConfig { host: SERVER.into(), port: 993, security: Security::Tls };
    let acc = AccountConfig { email: format!("me@{domain}"), imap: mail.clone(), smtp: ServerConfig { port: 465, ..mail }, ..Default::default() };
    (fake_dav::serve(), acc)
}

/// The fake server's address under another name.
fn on(s: &fake_dav::Server, host: &str) -> String {
    s.base.replace("127.0.0.1", host)
}

/// The requests a name of the fake server was sent: all of them, and those with the password.
fn sent_to(s: &fake_dav::Server, host: &str) -> (usize, usize) {
    let d = s.data.lock().unwrap();
    let to: Vec<bool> = d.seen.iter().filter(|(h, _)| h == host).map(|(_, signed)| *signed).collect();
    (to.len(), to.iter().filter(|s| **s).count())
}

/// Nothing at all went to the neighbour.
fn nothing_to_the_neighbour(s: &fake_dav::Server) {
    assert_eq!(sent_to(s, NEIGHBOUR), (0, 0), "requests to the neighbour, and with the password: {:?}", s.data.lock().unwrap().seen);
}

/// The account's session, as a sync makes it.
fn session(acc: &AccountConfig, pim: &Pim) -> Dav {
    Dav::for_account(USER, PASSWORD, acc, pim)
}

/// Path 1: the principal a calendar server names on a neighbour gets nothing, and no home is
/// found there.
#[test]
fn a_principal_named_on_a_neighbour_gets_nothing() {
    let (s, acc) = hosted("studio.example");
    s.data.lock().unwrap().principal_at = on(&s, NEIGHBOUR);
    let found = session(&acc, &Pim::default()).home_from(Kind::Calendars, &format!("{}/.well-known/caldav", on(&s, SERVER)));
    nothing_to_the_neighbour(&s);
    assert!(sent_to(&s, SERVER).1 > 0, "the account's server had the password");
    assert!(matches!(found, Err(NetError::Refused(_))), "{found:?}");
}

/// Path 1: a home named on a neighbour isn't taken, nor synced at each sync after.
#[test]
fn a_home_named_on_a_neighbour_is_not_taken() {
    let (s, acc) = hosted("studio.example");
    s.data.lock().unwrap().homes_at = on(&s, NEIGHBOUR);
    let start = format!("{}/.well-known/caldav", on(&s, SERVER));
    let starts = |kind: Kind| if kind == Kind::Calendars { vec![start.clone()] } else { Vec::new() };
    let out = syncing::sync_from(&session(&acc, &Pim::default()), &starts, Me::default(), &Pim::default(), 100, Zone::UTC).unwrap();
    nothing_to_the_neighbour(&s);
    assert_eq!(out.caldav_home, None);
    assert!(out.errors.iter().any(|e| e.contains(NEIGHBOUR)), "said: {:?}", out.errors);
}

/// A start a DNS answer chooses (the SRV record's target) on a neighbour gets nothing.
#[test]
fn a_start_an_srv_record_names_on_a_neighbour_gets_nothing() {
    let (s, acc) = hosted("srv-neighbour.example");
    let port: u16 = s.base.rsplit(':').next().and_then(|p| p.parse().ok()).unwrap();
    crate::dns::TEST_SRVS.lock().unwrap().push(("_caldavs._tcp.srv-neighbour.example".into(), vec![(NEIGHBOUR.into(), port)]));
    let first = super::super::discovery::starts(Kind::Calendars, &acc.email, SERVER).remove(0);
    assert_eq!(first, format!("https://{NEIGHBOUR}:{port}/.well-known/caldav"), "the SRV target comes first");
    // The fake server speaks plain HTTP.
    let found = session(&acc, &Pim::default()).home_from(Kind::Calendars, &first.replace("https://", "http://"));
    nothing_to_the_neighbour(&s);
    assert!(matches!(found, Err(NetError::Refused(_))), "{found:?}");
}

/// Path 5: a calendar a home on the account's server lists on a neighbour is neither read nor
/// written to.
#[test]
fn a_calendar_listed_on_a_neighbour_is_not_read() {
    let (s, acc) = hosted("studio.example");
    let review = CalEvent { uid: "a".into(), summary: "Review".into(), start: 1_800_000_000, end: 1_800_003_600, ..Default::default() };
    {
        let mut d = s.data.lock().unwrap();
        d.put(&format!("{CAL}a.ics"), &quatrelle_model::ical::write(&[review], None, 0));
        d.collections_at = on(&s, NEIGHBOUR);
    }
    let pim = Pim {
        caldav_home: Some(format!("{}/dav/cal/", on(&s, SERVER))),
        carddav_home: Some(String::new()),
        dav_checked: Some(100),
        ..Default::default()
    };
    let out = syncing::sync_from(&session(&acc, &pim), &|_| Vec::new(), Me::default(), &pim, 100, Zone::UTC).unwrap();
    nothing_to_the_neighbour(&s);
    assert!(out.events.is_empty(), "nothing read from there");
    assert_eq!(out.calendars.map(|c| c.len()), Some(0));
}

/// Path 4: the rooms aren't asked of a principal named on a neighbour.
#[test]
fn the_rooms_are_not_asked_of_a_principal_on_a_neighbour() {
    let (s, acc) = hosted("studio.example");
    {
        let mut d = s.data.lock().unwrap();
        d.principal_at = on(&s, NEIGHBOUR);
        d.rooms_searchable = true;
    }
    let home = format!("{}/dav/cal/", on(&s, SERVER));
    let pim = Pim { caldav_home: Some(home.clone()), carddav_home: Some(String::new()), ..Default::default() };
    let rooms = session(&acc, &pim).rooms(&home);
    nothing_to_the_neighbour(&s);
    assert!(rooms.is_err(), "{rooms:?}");
}

/// A home a version from before found on a neighbour, and kept: the next sync sends it nothing
/// and looks for the home again, finding it on the account's own server. A deletion waiting for
/// an item there is dropped, never sent.
#[test]
fn a_home_kept_on_a_neighbour_from_before_is_looked_for_again() {
    let (s, acc) = hosted("studio.example");
    let there = format!("{}/dav/cal/work/a.ics", on(&s, NEIGHBOUR));
    let pim = Pim {
        caldav_home: Some(format!("{}/dav/cal/", on(&s, NEIGHBOUR))),
        carddav_home: Some(String::new()),
        dav_checked: Some(100),
        deleted: vec![Tombstone { href: there.clone(), etag: "\"1\"".into(), ..Default::default() }],
        ..Default::default()
    };
    let start = format!("{}/.well-known/caldav", on(&s, SERVER));
    let starts = |kind: Kind| if kind == Kind::Calendars { vec![start.clone()] } else { Vec::new() };
    let out = syncing::sync_from(&session(&acc, &pim), &starts, Me::default(), &pim, 100, Zone::UTC).unwrap();
    nothing_to_the_neighbour(&s);
    assert_eq!(out.caldav_home, Some(format!("{}/dav/cal/", on(&s, SERVER))), "found again where it is");
    assert_eq!(out.deleted, [there]);
    assert!(out.homes_checked);
}

/// A home found by a version from before on the domain above the address's (an SRV record of
/// `eu.corp.example` naming `cloud.corp.example`), whose calendars have been read there since,
/// goes on as it was: asked nothing, looked for nowhere. One nothing was ever read from is looked
/// for again.
#[test]
fn a_home_kept_from_before_on_the_domain_above_goes_on() {
    const CLOUD: &str = "cloud.corp.example";
    crate::stream::test_loopback(&[CLOUD]);
    let s = fake_dav::serve();
    let acc = AccountConfig {
        email: "ana@eu.corp.example".into(),
        imap: ServerConfig { host: "imap.corp.example".into(), port: 993, security: Security::Tls },
        ..Default::default()
    };
    let home = format!("{}/dav/cal/", on(&s, CLOUD));
    let event = CalEvent { uid: "a".into(), summary: "Review".into(), start: 1_800_000_000, end: 1_800_003_600, ..Default::default() };
    s.data.lock().unwrap().put(&format!("{CAL}a.ics"), &quatrelle_model::ical::write(&[event], None, 0));
    let mut pim = Pim { caldav_home: Some(home.clone()), carddav_home: Some(String::new()), dav_checked: Some(100), ..Default::default() };
    let nowhere = |_: Kind| Vec::new();
    let sync = |pim: &Pim| syncing::sync_from(&session(&acc, pim), &nowhere, Me::default(), pim, 100, Zone::UTC).unwrap();
    assert_eq!(sync(&pim).caldav_home, None, "nothing was ever read from it");
    assert_eq!(sent_to(&s, CLOUD), (0, 0));

    pim.calendars = vec![quatrelle_model::pim::CalendarInfo { id: format!("{}{CAL}", on(&s, CLOUD)), name: "Work".into(), ..Default::default() }];
    // As that version kept it, and this one reads it back.
    let pim: Pim = serde_json::from_str(&serde_json::to_string(&pim).unwrap()).unwrap();
    assert!(!pim.dav_homes_checked, "kept by a version from before");
    let out = sync(&pim);
    assert_eq!(out.caldav_home.as_deref(), Some(home.as_str()));
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert_eq!(out.events.iter().map(|e| e.event.summary.as_str()).collect::<Vec<_>>(), ["Review"]);
}

/// A home a version from before found on a host its provider named as it liked, beside the mail
/// server, and has read since: the mail server still redirects there, so it goes on, nothing
/// asked. The website of the address's domain redirecting there isn't enough: whoever keeps it
/// could have put a neighbour there then.
#[test]
fn a_home_kept_from_before_goes_on_once_the_mail_server_names_it_again() {
    let (s, acc) = hosted(WEBSITE);
    let there = on(&s, NEIGHBOUR);
    {
        let mut d = s.data.lock().unwrap();
        d.well_known = Some(format!("{there}/dav/"));
        d.open_principals = true;
    }
    let pim = Pim {
        caldav_home: Some(format!("{there}/dav/cal/")),
        carddav_home: Some(String::new()),
        dav_checked: Some(100),
        calendars: vec![quatrelle_model::pim::CalendarInfo { id: format!("{there}{CAL}"), name: "Work".into(), ..Default::default() }],
        ..Default::default()
    };
    let sync = |pim: &Pim, start: &str| {
        let start = format!("{start}/.well-known/caldav");
        let starts = |kind: Kind| if kind == Kind::Calendars { vec![start.clone()] } else { Vec::new() };
        syncing::sync_from(&session(&acc, pim), &starts, Me::default(), pim, 100, Zone::UTC).unwrap()
    };
    let website = sync(&pim, &on(&s, WEBSITE));
    nothing_to_the_neighbour(&s);
    assert_eq!(website.caldav_home, None);
    // One never read there is no one's, whoever names it.
    let never_read = Pim { calendars: Vec::new(), ..pim.clone() };
    assert_eq!(sync(&never_read, &on(&s, SERVER)).caldav_home, None);
    nothing_to_the_neighbour(&s);

    let again = sync(&pim, &on(&s, SERVER));
    assert_eq!(again.caldav_home, pim.caldav_home);
    assert!(again.errors.is_empty() && again.homes_checked, "{:?}", again.errors);
    assert!(sent_to(&s, NEIGHBOUR).1 > 0, "read there, signed in");
}

/// What still works: a home on a server of the account's named for its service, beside its mail
/// server (a provider's `caldav.` host), is found and synced with the password.
#[test]
fn a_home_on_the_accounts_own_servers_still_syncs() {
    let (s, acc) = hosted("studio.example");
    s.data.lock().unwrap().principal_at = on(&s, SERVICE);
    let start = format!("{}/.well-known/caldav", on(&s, SERVER));
    let starts = |kind: Kind| if kind == Kind::Calendars { vec![start.clone()] } else { Vec::new() };
    let out = syncing::sync_from(&session(&acc, &Pim::default()), &starts, Me::default(), &Pim::default(), 100, Zone::UTC).unwrap();
    assert_eq!(out.caldav_home, Some(format!("{}/dav/cal/", on(&s, SERVICE))), "its home on the principal's server");
    assert!(sent_to(&s, SERVICE).1 > 0, "the service's server had the password");
    nothing_to_the_neighbour(&s);
}

/// A sync whose look for calendars starts at `start`'s well-known address.
fn sync_starting_at(acc: &AccountConfig, start: &str) -> quatrelle_model::pim::DavSync {
    let start = format!("{start}/.well-known/caldav");
    let starts = |kind: Kind| if kind == Kind::Calendars { vec![start.clone()] } else { Vec::new() };
    syncing::sync_from(&session(acc, &Pim::default()), &starts, Me::default(), &Pim::default(), 100, Zone::UTC).unwrap()
}

/// Path 6: the website of the address's domain redirects the look for calendars to a neighbour
/// of the mail server. A redirect is a server's to give, as an address in its answer is: nothing
/// goes there, no home is found there, and it is said.
#[test]
fn a_redirect_of_the_addresss_website_to_a_neighbour_is_not_followed() {
    let (s, acc) = hosted(WEBSITE);
    {
        let mut d = s.data.lock().unwrap();
        // The website answers anyone; the neighbour asks for the password once it has a home.
        d.open_principals = true;
        d.well_known = Some(format!("{}/dav/", on(&s, NEIGHBOUR)));
    }
    let out = sync_starting_at(&acc, &on(&s, WEBSITE));
    nothing_to_the_neighbour(&s);
    assert_eq!(out.caldav_home, None);
    assert!(out.errors.iter().any(|e| e.contains(NEIGHBOUR)), "said: {:?}", out.errors);
}

/// The same from the account's own mail server: it has the password already, but a neighbour it
/// names, in a redirect as in an answer, isn't the account's.
#[test]
fn a_redirect_of_the_mail_server_to_a_neighbour_is_not_followed() {
    let (s, acc) = hosted("studio.example");
    s.data.lock().unwrap().well_known = Some(format!("{}/dav/", on(&s, NEIGHBOUR)));
    let out = sync_starting_at(&acc, &on(&s, SERVER));
    nothing_to_the_neighbour(&s);
    assert_eq!(out.caldav_home, None);
    assert!(out.errors.iter().any(|e| e.contains(NEIGHBOUR)), "said: {:?}", out.errors);
}

/// What still works: a redirect within the server, to a server of the account's named for its
/// service, or to a neighbour once the user allowed the site.
#[test]
fn a_redirect_to_the_accounts_own_servers_is_followed() {
    let (s, acc) = hosted("studio.example");
    assert_eq!(sync_starting_at(&acc, &on(&s, SERVER)).caldav_home, Some(format!("{}/dav/cal/", on(&s, SERVER))), "the same server");
    s.data.lock().unwrap().well_known = Some(format!("{}/dav/", on(&s, SERVICE)));
    assert_eq!(sync_starting_at(&acc, &on(&s, SERVER)).caldav_home, Some(format!("{}/dav/cal/", on(&s, SERVICE))), "its service's");
    nothing_to_the_neighbour(&s);
    s.data.lock().unwrap().well_known = Some(format!("{}/dav/", on(&s, NEIGHBOUR)));
    let allowed = AccountConfig { trusted_domains: vec!["hoster.example".into()], ..acc };
    assert_eq!(sync_starting_at(&allowed, &on(&s, SERVER)).caldav_home, Some(format!("{}/dav/cal/", on(&s, NEIGHBOUR))), "allowed");
    assert!(sent_to(&s, NEIGHBOUR).1 > 0);
}

/// Path 3, closed already: a copy found by its uid is taken only in the calendar searched.
#[test]
fn a_copy_found_by_its_uid_elsewhere_is_not_taken() {
    let calendar = format!("http://{SERVER}:8080/dav/cal/work/");
    assert!(syncing::in_home(&format!("{calendar}a.ics"), &calendar));
    assert!(!syncing::in_home(&format!("http://{NEIGHBOUR}:8080/dav/cal/work/a.ics"), &calendar));
}
